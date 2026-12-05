//! Updates from the GitHub releases (tauri-plugin-updater): look for a newer
//! release when the widget starts (setting `updateCheck`), install it when the
//! user says so, and go back to the release before the running one.
//!
//! Every package is signed (minisign; the private key never enters the repo,
//! see scripts/wsl/build.sh). The updater checks each download against the
//! public key in tauri.conf.json, so another address (the test variables
//! below) can never bring in a foreign program.
//!
//! Only copies that own their files replace themselves: the installed Windows
//! app (per user, `uninstall.exe` next to it) and the AppImage. Everything else
//! (rpm, tar.gz, `dist\aar-desktop.exe` started directly) only hears about the
//! new release and links to its page – packages belong to the package manager.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Manifest of the newest release (`latest.json`, written by scripts/wsl/latest-json.py).
const LATEST: &str = "https://github.com/fischerf/aar-desktop/releases/latest/download/latest.json";
/// Releases list for the rollback (newest first, also older ones).
const RELEASES_API: &str = "https://api.github.com/repos/fischerf/aar-desktop/releases?per_page=50";
const RELEASES_PAGE: &str = "https://github.com/fischerf/aar-desktop/releases";

/// Tests (Windows Sandbox) point these at a local server; the signature check stays.
const ENV_LATEST: &str = "AAR_DESKTOP_UPDATE_URL";
const ENV_RELEASES: &str = "AAR_DESKTOP_RELEASES_URL";
/// `1` = no automatic check (sandbox tests); "Check now" still works.
const ENV_OFF: &str = "AAR_DESKTOP_NO_UPDATE";

/// The release found by the last check (or the one to roll back to) and,
/// once downloaded, its package.
#[derive(Default)]
pub struct Pending {
    update: Mutex<Option<Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
}

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// A release to install was found (newer one, or the older one for a rollback).
    pub available: bool,
    pub version: String,
    pub current: String,
    /// This copy can replace itself; otherwise the user gets the release page.
    pub self_install: bool,
    /// Automatic checks are off in this process (debug build, test variable).
    pub disabled: bool,
}

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: u64,
}

fn env_or(var: &str, default: &str) -> String {
    std::env::var(var).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

/// Debug builds and test runs do not look for updates by themselves.
fn auto_disabled() -> bool {
    cfg!(debug_assertions) || std::env::var(ENV_OFF).is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

/// Can this copy replace itself with a new release?
pub fn self_install() -> bool {
    #[cfg(windows)]
    {
        // Installed by the setup: its uninstaller sits next to the program.
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("uninstall.exe").is_file()))
            .unwrap_or(false)
    }
    #[cfg(target_os = "linux")]
    {
        // Set by the AppImage runtime (path of the .AppImage file).
        std::env::var_os("APPIMAGE").is_some_and(|p| !p.is_empty())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

/// `1.2.3` → (1, 2, 3); pre-releases (`1.2.3-rc1`) and other tags → None.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let mut it = s.trim().trim_start_matches('v').split('.');
    let v = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(v)
}

/// The release to go back to: the newest published release older than
/// `current` that carries an update manifest (`latest.json`; releases before
/// the updater have none and are left to the release page).
/// Returns (version, manifest URL).
pub fn pick_rollback(releases: &serde_json::Value, current: &str) -> Option<(String, String)> {
    let cur = parse_version(current)?;
    releases
        .as_array()?
        .iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false) && !r["prerelease"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let v = parse_version(r["tag_name"].as_str()?)?;
            if v >= cur {
                return None;
            }
            let url = r["assets"]
                .as_array()?
                .iter()
                .find(|a| a["name"].as_str() == Some("latest.json"))?["browser_download_url"]
                .as_str()?;
            Some((v, url.to_string()))
        })
        .max_by_key(|(v, _)| *v)
        .map(|((a, b, c), url)| (format!("{a}.{b}.{c}"), url))
}

fn failed(e: impl std::fmt::Display) -> String {
    trf!(
        "Die Suche nach einer neuen Version hat nicht geklappt: {e}",
        "Looking for a new version did not work: {e}",
        "检查新版本失败：{e}"
    )
}

/// Ask the manifest at `url`. `any_version`: also an older release (rollback).
async fn check_at(app: &AppHandle, url: &str, any_version: bool) -> Result<Option<Update>, String> {
    let url: Url = url.parse().map_err(failed)?;
    let mut builder = app.updater_builder().endpoints(vec![url]).map_err(failed)?.timeout(Duration::from_secs(30));
    if any_version {
        builder = builder.version_comparator(|current, release| release.version != current);
    }
    builder.build().map_err(failed)?.check().await.map_err(failed)
}

/// Remember the release for `update_download` and describe it for the widget.
fn offer(app: &AppHandle, update: Option<Update>) -> UpdateInfo {
    let pending = app.state::<Pending>();
    *pending.bytes.lock().unwrap() = None;
    let info = UpdateInfo {
        available: update.is_some(),
        version: update.as_ref().map(|u| u.version.clone()).unwrap_or_default(),
        current: app.package_info().version.to_string(),
        self_install: self_install(),
        disabled: false,
    };
    *pending.update.lock().unwrap() = update;
    info
}

/// Is there a newer release? `manual` = "Check now" (also in debug builds).
#[tauri::command]
pub async fn update_check(app: AppHandle, manual: bool) -> Result<UpdateInfo, String> {
    if !manual && auto_disabled() {
        return Ok(UpdateInfo {
            current: app.package_info().version.to_string(),
            disabled: true,
            ..Default::default()
        });
    }
    let update = check_at(&app, &env_or(ENV_LATEST, LATEST), false).await?;
    Ok(offer(&app, update))
}

/// The release before the running one (see `pick_rollback`); `available` is
/// false when there is none that the widget can install itself.
#[tauri::command]
pub async fn update_rollback_find(app: AppHandle) -> Result<UpdateInfo, String> {
    let current = app.package_info().version.to_string();
    let url = env_or(ENV_RELEASES, RELEASES_API);
    let list = tauri::async_runtime::spawn_blocking(move || {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build()
            .get(&url)
            .set("User-Agent", "aar-desktop")
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(failed)?
            .into_json::<serde_json::Value>()
            .map_err(failed)
    })
    .await
    .map_err(failed)??;
    let Some((version, manifest)) = pick_rollback(&list, &current) else {
        return Ok(offer(&app, None));
    };
    let update = check_at(&app, &manifest, true).await?;
    // The manifest must describe exactly that release.
    if update.as_ref().is_some_and(|u| u.version != version) {
        return Err(failed(format!("latest.json of {version}")));
    }
    Ok(offer(&app, update))
}

/// The release the last lookup found – if it is the one the user agreed to.
fn pending(app: &AppHandle, version: &str) -> Result<Update, String> {
    match app.state::<Pending>().update.lock().unwrap().clone() {
        Some(u) if u.version == version => Ok(u),
        _ => Err(format!("no pending update {version}")),
    }
}

/// Download (and verify) the release found before; progress as `update://progress`.
#[tauri::command]
pub async fn update_download(app: AppHandle, version: String) -> Result<(), String> {
    let update = pending(&app, &version)?;
    let emitter = app.clone();
    let (mut done, mut shown) = (0u64, 0u64);
    let bytes = update
        .download(
            move |chunk, total| {
                done += chunk as u64;
                let total = total.unwrap_or(0);
                if done - shown >= 512 * 1024 || done == total {
                    shown = done;
                    let _ = emitter.emit("update://progress", Progress { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| {
            trf!("Der Download hat nicht geklappt: {e}", "The download did not work: {e}", "下载失败：{e}")
        })?;
    *app.state::<Pending>().bytes.lock().unwrap() = Some(bytes);
    Ok(())
}

/// Install the downloaded release. Everything that runs from the program folder
/// ends first (aar and its tool servers, photo indexer, add-on helpers); on
/// Windows the setup takes over and starts the new version, the AppImage is
/// replaced and restarted.
#[tauri::command]
pub async fn update_apply(app: AppHandle, version: String) -> Result<(), String> {
    let update = pending(&app, &version)?;
    let bytes = app.state::<Pending>().bytes.lock().unwrap().take().ok_or("not downloaded")?;
    if !self_install() {
        return Err("this copy cannot update itself".into());
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::stop_children(&handle);
        for w in handle.webview_windows().values() {
            let _ = w.hide();
        }
        // Windows: starts the setup (/UPDATE, passive) and ends this process.
        update.install(&bytes)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
        }
        trf!("Die Installation hat nicht geklappt: {e}", "The installation did not work: {e}", "安装失败：{e}")
    })?;
    app.restart();
}

/// Open the release page (`version` = that release, else the list).
#[tauri::command]
pub fn update_open_page(version: Option<String>) -> Result<(), String> {
    let url = match version.as_deref().and_then(parse_version) {
        Some((a, b, c)) => format!("{RELEASES_PAGE}/tag/v{a}.{b}.{c}"),
        None => RELEASES_PAGE.to_string(),
    };
    crate::platform::open(std::path::Path::new(&url), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, manifest: bool) -> serde_json::Value {
        let mut assets = vec![json!({"name": format!("Aar_{}_x64-setup.exe", tag.trim_start_matches('v')), "browser_download_url": "x"})];
        if manifest {
            assets.push(json!({"name": "latest.json", "browser_download_url": format!("https://example/{tag}/latest.json")}));
        }
        json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": assets})
    }

    #[test]
    fn versions_parse() {
        assert_eq!(parse_version("0.1.7"), Some((0, 1, 7)));
        assert_eq!(parse_version("v0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("0.1.7-rc1"), None);
        assert_eq!(parse_version("0.1"), None);
        assert_eq!(parse_version("0.1.7.1"), None);
    }

    #[test]
    fn rollback_takes_the_newest_older_release_with_a_manifest() {
        let list = json!([
            release("v0.1.10", true),
            release("v0.1.9", true),
            release("v0.1.8", true),
            release("v0.1.7", true),
            release("v0.1.6", false),
        ]);
        // 0.1.10 > 0.1.9 numerically, not as text.
        assert_eq!(pick_rollback(&list, "0.1.10"), Some(("0.1.9".into(), "https://example/v0.1.9/latest.json".into())));
        assert_eq!(pick_rollback(&list, "0.1.9").map(|r| r.0), Some("0.1.8".into()));
        // Releases before the updater have no manifest: nothing to install.
        assert_eq!(pick_rollback(&list, "0.1.7"), None);
        // A development version between releases goes back to the last release.
        assert_eq!(pick_rollback(&list, "0.1.11").map(|r| r.0), Some("0.1.10".into()));
    }

    #[test]
    fn rollback_skips_drafts_and_prereleases() {
        let mut draft = release("v0.1.8", true);
        draft["draft"] = json!(true);
        let mut pre = release("v0.1.7", true);
        pre["prerelease"] = json!(true);
        let list = json!([draft, pre, release("v0.1.6", true)]);
        assert_eq!(pick_rollback(&list, "0.1.9").map(|r| r.0), Some("0.1.6".into()));
        assert_eq!(pick_rollback(&json!({"message": "rate limit"}), "0.1.9"), None);
    }
}
