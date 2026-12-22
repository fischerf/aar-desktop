//! Photo search (Settings → Photos): the folders the user chose are described
//! once by a local vision model (Ollama, or the chat model on an own
//! OpenAI-compatible server) into an index; aar searches it via the bundled MCP server `python -m aar_desktop.photos serve`. The index lives
//! in `%LOCALAPPDATA%\de.aar.ui\photos` (index.sqlite, thumbs\, progress.json).

use base64::Engine as _;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::agent_process::{EnvVar, McpServer};
use crate::i18n::tr;
use crate::llm_config::{generic_chat_url, read_aar_config, same_machine, server_place, AarConfigInfo, ServerPlace};
use crate::settings::Settings;
use crate::setup::OLLAMA_URL;

pub fn photo_db_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("photos"))
}

/// The model that describes the photos and how it relates to the chat.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLlm {
    /// `ollama` or `openai` (OpenAI-compatible server).
    pub api: &'static str,
    /// Server address; for `openai` the full chat endpoint.
    pub url: String,
    pub model: String,
    pub key: String,
    /// The chat model answers on the same computer: photos wait for the chat.
    pub shared: bool,
    /// Another model than the chat's: needs memory of its own.
    pub separate: bool,
}

/// Connection of the chat: `(kind, address, model, key)` from the settings, else
/// from the profile of the aar config. Kind "" = nothing set (Ollama).
fn chat_connection(s: &Settings, info: &AarConfigInfo) -> (String, String, String, String) {
    let keys: Vec<String> = info.profiles.iter().map(|p| p.key.clone()).collect();
    if let Some(c) = s.direct_connection(&keys) {
        return c;
    }
    let wanted = if s.provider.trim().is_empty() { info.default_profile.as_str() } else { s.provider.trim() };
    let profile = info.profiles.iter().find(|p| p.key == wanted).or(info.default_inline.as_ref());
    let or = |own: &str, theirs: Option<&String>| {
        if own.trim().is_empty() { theirs.cloned().unwrap_or_default() } else { own.trim().to_string() }
    };
    (
        profile.map(|p| p.kind.clone()).unwrap_or_default(),
        or(&s.base_url, profile.map(|p| &p.base_url)),
        or(&s.model, profile.map(|p| &p.model)),
        profile.map(|p| p.api_key.clone()).unwrap_or_default(),
    )
}

/// Ollama passes these on to its own servers on the internet (`…:cloud`, `…:120b-cloud`).
fn ollama_cloud_model(model: &str) -> bool {
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

fn no_cloud() -> String {
    tr(
        "Dieses Modell läuft bei einem Anbieter im Internet, und dorthin schickt Aar deine Fotos nicht. Wähle ein Modell, das auf diesem PC läuft.",
        "This model runs at a provider on the internet, and Aar does not send your photos there. Choose a model that runs on this PC.",
        "此模型由互联网上的提供方运行，Aar 不会把你的照片发送到那里。请选择在这台电脑上运行的模型。",
    )
    .into()
}

/// Model for describing photos: the photo model from the settings (always
/// Ollama), else the chat model if it runs on this PC or in the own network.
/// Err = why there is none (cloud provider: photos never go there).
fn resolve(s: &Settings, info: &AarConfigInfo) -> Result<PhotoLlm, String> {
    let (kind, base_url, chat_model, key) = chat_connection(s, info);
    let ollama_chat = kind.is_empty() || kind == "ollama";
    let base = base_url.trim().trim_end_matches('/');
    let chat_url = if ollama_chat && base.is_empty() { OLLAMA_URL } else { base };
    let (chat_model, photo_model) = (chat_model.trim(), s.photo_model.trim());
    let cloud_provider = !ollama_chat
        && (!matches!(kind.as_str(), "openai" | "generic") || server_place(chat_url) == ServerPlace::Internet);
    let mut llm = if !photo_model.is_empty() {
        let url = if ollama_chat { chat_url } else { OLLAMA_URL };
        PhotoLlm {
            api: "ollama",
            url: url.into(),
            model: photo_model.into(),
            key: String::new(),
            shared: false,
            separate: !(ollama_chat && chat_model == photo_model),
        }
    } else {
        if cloud_provider {
            return Err(no_cloud());
        }
        if chat_model.is_empty() {
            return Err(tr("Kein Modell eingestellt.", "No model set.", "未设置模型。").into());
        }
        let (api, url) = if ollama_chat {
            ("ollama", chat_url.to_string())
        } else if chat_url.ends_with("/chat/completions") || kind == "generic" {
            ("openai", generic_chat_url(chat_url))
        } else {
            ("openai", format!("{chat_url}/chat/completions")) // like the OpenAI SDK
        };
        let key = if ollama_chat { String::new() } else { key };
        PhotoLlm { api, url, model: chat_model.into(), key, shared: false, separate: false }
    };
    if llm.api == "ollama" && ollama_cloud_model(&llm.model) {
        return Err(no_cloud());
    }
    // Another agent (Claude Code, …) answers somewhere else; if it uses a model on
    // this PC after all, the indexer notices the load of the graphics card.
    llm.shared = s.foreign_agent().is_none()
        && !cloud_provider
        && !(ollama_chat && ollama_cloud_model(chat_model))
        && same_machine(chat_url, &llm.url);
    Ok(llm)
}

pub fn resolve_llm(app: &AppHandle, s: &Settings) -> Result<PhotoLlm, String> {
    resolve(s, &read_aar_config(&s.aar_config_file(app)))
}

/// Ollama server whose models can be chosen for the photos.
pub fn ollama_url(app: &AppHandle, s: &Settings) -> String {
    resolve_llm(app, s).ok().filter(|l| l.api == "ollama").map(|l| l.url).unwrap_or_else(|| OLLAMA_URL.into())
}

/// The key of an own server goes to our helper and to aar (which has it anyway),
/// not to other agents.
fn photo_env(app: &AppHandle, s: &Settings, with_key: bool) -> Vec<EnvVar> {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let db = photo_db_dir(app).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let mut env = vec![("DIRS", s.photo_folders.join(sep)), ("DB", db)];
    if let Ok(llm) = resolve_llm(app, s) {
        // Only this PC's graphics card can be watched.
        let gpu = if server_place(&llm.url) == ServerPlace::Pc { crate::setup::main_gpu_luid() } else { String::new() };
        env.extend([
            ("API", llm.api.to_string()),
            ("MODEL", llm.model),
            ("GPU", gpu),
            ("UNLOAD", if llm.shared && llm.separate { "1" } else { "" }.to_string()),
        ]);
        if with_key && !llm.key.is_empty() {
            env.push(("KEY", llm.key));
        }
        env.push(("URL", llm.url));
    }
    env.into_iter()
        .map(|(n, value)| EnvVar {
            name: if n == "URL" { "AAR_DESKTOP_OLLAMA_URL".into() } else { format!("AAR_DESKTOP_PHOTO_{n}") },
            value,
        })
        .collect()
}

/// Seconds photos still wait after an answer: the next question often follows.
const CHAT_PAUSE: u64 = 15;
/// While an answer runs: valid for this long, renewed this often. So a crashed
/// widget does not block the photos for long.
const CHAT_VALID: u64 = 30;
const CHAT_RENEW: Duration = Duration::from_secs(10);
/// Counts starts and ends of answers; the renewal of an older one stops.
static CHAT_TURN: AtomicU64 = AtomicU64::new(0);

/// An answer starts (`busy`) or has ended. If the chat model runs on the same
/// computer, the indexer has to wait.
pub fn chat_busy(app: &AppHandle, s: &Settings, busy: bool) {
    let Some(dir) = photo_db_dir(app) else { return };
    let wait = !s.photo_folders.is_empty() && resolve_llm(app, s).is_ok_and(|l| l.shared);
    tell_indexer(&dir, wait.then_some(busy), CHAT_RENEW);
}

/// `chat-busy` in the index folder = time until which the chat needs the model
/// (read by `aar_desktop.photos.chat_busy`). None = nothing to wait for.
fn tell_indexer(dir: &Path, busy: Option<bool>, renew: Duration) {
    let turn = CHAT_TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let file = dir.join("chat-busy");
    let Some(busy) = busy else {
        let _ = std::fs::remove_file(file);
        return;
    };
    let _ = std::fs::create_dir_all(dir); // the very first run may start during this answer
    let until = move |secs: u64| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = std::fs::write(&file, (now + secs).to_string());
    };
    if !busy {
        return until(CHAT_PAUSE);
    }
    until(CHAT_VALID);
    std::thread::spawn(move || loop {
        std::thread::sleep(renew);
        if CHAT_TURN.load(Ordering::SeqCst) != turn {
            return;
        }
        until(CHAT_VALID);
    });
}

/// The photo MCP server for aar (only when photo folders are set up).
pub fn mcp_server(app: &AppHandle, s: &Settings) -> Option<McpServer> {
    if s.photo_folders.is_empty() {
        return None;
    }
    let rt = crate::helpers::runtime(app, s).ok()?;
    let mut env: Vec<EnvVar> = rt.env().into_iter().map(|(name, value)| EnvVar { name, value }).collect();
    env.extend(photo_env(app, s, s.foreign_agent().is_none()));
    Some(McpServer {
        name: "photos".into(),
        command: rt.python.to_string_lossy().into_owned(),
        args: vec!["-m".into(), "aar_desktop.photos".into(), "serve".into()],
        env,
    })
}

fn helper(app: &AppHandle, s: &Settings, args: &[&str]) -> Result<Command, String> {
    let mut cmd = crate::helpers::runtime(app, s)?.command();
    cmd.args(["-m", "aar_desktop.photos"]).args(args);
    for e in photo_env(app, s, true) {
        cmd.env(e.name, e.value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(cmd)
}

/// Index state for the settings page (`aar_desktop.photos status`).
pub fn status(app: &AppHandle, s: &Settings) -> Result<serde_json::Value, String> {
    let out = helper(app, s, &["status"])?.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v: serde_json::Value = text
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("@@JSON "))
        .and_then(|j| serde_json::from_str(j).ok())
        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string())?;
    let llm = resolve_llm(app, s);
    if let Ok(l) = &llm {
        v["model"] = l.model.clone().into();
        v["shared"] = l.shared.into();
        v["separate"] = l.separate.into();
        v["place"] = serde_json::json!(server_place(&l.url));
        v["server"] = l.url.split('/').nth(2).unwrap_or_default().into();
    } else {
        v["model"] = "".into();
    }
    // What "same as the chat model" stands for, also while another one is chosen.
    let chat = resolve_llm(app, &Settings { photo_model: String::new(), ..s.clone() });
    v["chatModel"] = chat.map(|l| l.model).unwrap_or_default().into();
    v["modelProblem"] = llm.err().map(serde_json::Value::from).unwrap_or(serde_json::Value::Null);
    Ok(v)
}

/// Start indexing in the background (keeps running when aar restarts).
pub fn index_start(app: &AppHandle, s: &Settings) -> Result<(), String> {
    if s.photo_folders.is_empty() {
        return Err(tr("Bitte zuerst einen Fotoordner hinzufügen.", "Please add a photo folder first.", "请先添加照片文件夹。").into());
    }
    resolve_llm(app, s)?;
    let mut cmd = helper(app, s, &["index"])?;
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    *INDEXER.lock().unwrap() = Some(child);
    Ok(())
}

/// The indexer started by this widget (it runs the bundled Python).
static INDEXER: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// End the indexer at once (before an update replaces the runtime it runs
/// from); it continues where it stopped on its next start.
pub fn index_kill() {
    if let Some(mut child) = INDEXER.lock().unwrap().take() {
        if child.try_wait().ok().flatten().is_none() {
            crate::platform::kill_tree(&mut child);
        }
    }
}

/// Delete the index entries (and thumbnails) outside the photo folders.
pub fn prune(app: &AppHandle, s: &Settings) -> Result<u32, String> {
    if !photo_db_dir(app).is_some_and(|d| d.join("index.sqlite").is_file()) {
        return Ok(0);
    }
    let out = helper(app, s, &["prune"])?.output().map_err(|e| e.to_string())?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("@@JSON "))
        .and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok())
        .and_then(|v| v["removed"].as_u64())
        .map(|n| n as u32)
        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string())
}

pub fn index_stop(app: &AppHandle) -> Result<(), String> {
    let dir = photo_db_dir(app).ok_or("no data dir")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("stop"), b"stop").map_err(|e| e.to_string())
}

/// Delete the whole index (descriptions and thumbnails).
pub fn clear(app: &AppHandle) -> Result<(), String> {
    let dir = photo_db_dir(app).ok_or("no data dir")?;
    let _ = index_stop(app);
    // The indexer needs a moment to notice the stop file and close index.sqlite;
    // until then Windows refuses to delete it. Retry for a few seconds.
    let started = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if started.elapsed() > Duration::from_secs(8) => {
                return Err(trf!(
                    "Der Index konnte nicht ganz gelöscht werden (wird gerade benutzt?): {e}",
                    "The index could not be deleted completely (still in use?): {e}",
                    "无法完全删除索引（仍在使用中？）：{e}"
                ))
            }
            Err(_) => {}
        }
    }
}

/// FNV-1a 64 of the lower-cased path – the thumbnail name used by
/// `aar_desktop.photos.path_key`.
pub fn path_key(path: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Thumbnail of an indexed photo as a data: URL (only from the index's own
/// thumbnail folder, never the photo itself).
pub fn thumb(app: &AppHandle, path: &str) -> Option<String> {
    let file = photo_db_dir(app)?.join("thumbs").join(format!("{}.jpg", path_key(path)));
    let bytes = std::fs::read(file).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Vision-capable models of the Ollama server (for the model picker).
#[derive(Serialize)]
pub struct VisionModels {
    pub models: Vec<String>,
    pub error: Option<String>,
}

pub fn vision_models(url: &str) -> VisionModels {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
    let tags: Result<serde_json::Value, String> = agent
        .get(&format!("{url}/api/tags"))
        .call()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json().map_err(|e| e.to_string()));
    let tags = match tags {
        Ok(t) => t,
        Err(e) => return VisionModels { models: vec![], error: Some(e) },
    };
    let names: Vec<String> = tags["models"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
        .unwrap_or_default();
    let models = names
        .into_iter()
        .filter(|name| {
            agent
                .post(&format!("{url}/api/show"))
                .send_json(serde_json::json!({ "model": name }))
                .ok()
                .and_then(|r| r.into_json::<serde_json::Value>().ok())
                .and_then(|v| v["capabilities"].as_array().map(|c| c.iter().any(|x| x == "vision")))
                .unwrap_or(false)
        })
        .collect();
    VisionModels { models, error: None }
}

pub fn valid_folder(p: &str) -> bool {
    let path = Path::new(p.trim());
    path.is_absolute() && path.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm_config::Profile;

    fn settings(provider: &str, model: &str, base_url: &str, photo_model: &str) -> Settings {
        Settings {
            provider: provider.into(),
            model: model.into(),
            base_url: base_url.into(),
            photo_model: photo_model.into(),
            ..Default::default()
        }
    }

    #[test]
    fn chat_model_on_an_own_server_describes_photos() {
        let none = AarConfigInfo::default();
        let mut s = settings("generic", "qwen4", "http://127.0.0.1:8085/v1", "");
        s.api_keys.insert("generic".into(), "k".into());
        let l = resolve(&s, &none).unwrap();
        assert_eq!((l.api, l.url.as_str()), ("openai", "http://127.0.0.1:8085/v1/chat/completions"));
        assert_eq!((l.model.as_str(), l.key.as_str(), l.shared, l.separate), ("qwen4", "k", true, false));
        let l = resolve(&settings("openai", "m", "http://gpu-box:8000/v1/", ""), &none).unwrap();
        assert_eq!((l.url.as_str(), l.shared), ("http://gpu-box:8000/v1/chat/completions", true));
        // A small model on this PC's Ollama next to it; the chat on another computer.
        let l = resolve(&settings("generic", "qwen4", "http://127.0.0.1:8085/v1", "moondream:1.8b"), &none).unwrap();
        assert_eq!((l.api, l.url.as_str(), l.shared, l.separate), ("ollama", OLLAMA_URL, true, true));
        assert!(!resolve(&settings("generic", "m", "http://gpu-box:8000/v1", "moondream:1.8b"), &none).unwrap().shared);
    }

    #[test]
    fn photos_never_go_to_a_cloud_provider() {
        let none = AarConfigInfo::default();
        for (provider, url) in [("anthropic", ""), ("openai", ""), ("gemini", ""), ("generic", "https://llm.example.com/v1"),
                                ("anthropic", "http://127.0.0.1:1")] {
            assert!(resolve(&settings(provider, "m", url, ""), &none).is_err(), "{provider} {url}");
            let l = resolve(&settings(provider, "m", url, "qwen3.5:4b"), &none).unwrap();
            assert_eq!((l.api, l.url.as_str()), ("ollama", OLLAMA_URL));
        }
        assert!(!resolve(&settings("anthropic", "m", "", "qwen3.5:4b"), &none).unwrap().shared);
        // Ollama's cloud models look local but are not.
        for cloud in ["qwen3-vl:235b-cloud", "kimi:cloud"] {
            assert!(resolve(&settings("ollama", cloud, "", ""), &none).is_err());
            assert!(resolve(&settings("ollama", "gemma4", "", cloud), &none).is_err());
            assert!(!resolve(&settings("ollama", cloud, "", "qwen3.5:4b"), &none).unwrap().shared);
        }
    }

    #[test]
    fn indexer_waits_as_long_as_the_answer() {
        let dir = std::env::temp_dir().join(format!("aar-photos-busy-{}", std::process::id()));
        let left = || -> Option<i64> {
            let until: i64 = std::fs::read_to_string(dir.join("chat-busy")).ok()?.parse().ok()?;
            Some(until - std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64)
        };
        let renew = Duration::from_millis(100);
        tell_indexer(&dir, Some(true), renew);
        assert!(left().unwrap() >= 29);
        std::fs::write(dir.join("chat-busy"), "0").unwrap();
        std::thread::sleep(renew * 4);
        assert!(left().unwrap() >= 29, "renewed while the answer runs");
        tell_indexer(&dir, Some(false), renew);
        std::thread::sleep(renew * 4);
        assert!((13..=15).contains(&left().unwrap()), "short pause, no more renewal");
        tell_indexer(&dir, None, renew);
        assert!(left().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn profile_and_other_agents() {
        let info = AarConfigInfo {
            default_profile: "home".into(),
            profiles: vec![Profile {
                key: "home".into(),
                kind: "ollama".into(),
                model: "gemma4".into(),
                base_url: "http://localhost:11434/".into(),
                context_window: 0,
                api_key: String::new(),
            }],
            ..Default::default()
        };
        let l = resolve(&settings("", "", "", ""), &info).unwrap();
        assert_eq!((l.api, l.url.as_str(), l.model.as_str()), ("ollama", "http://localhost:11434", "gemma4"));
        assert!(l.shared && !l.separate);
        assert!(!resolve(&settings("", "", "", "gemma4"), &info).unwrap().separate);
        // Claude Code answers in the cloud: nothing to wait for.
        let s = Settings { agent: "claude-code".into(), ..settings("", "", "", "") };
        assert!(!resolve(&s, &info).unwrap().shared);
        assert!(resolve(&settings("", "", "", ""), &AarConfigInfo::default()).is_err());
    }

    #[test]
    fn thumbnail_key_matches_python() {
        // Values computed with aar_desktop.photos.path_key (Python).
        assert_eq!(path_key(""), "cbf29ce484222325");
        assert_eq!(path_key("a"), "af63dc4c8601ec8c");
        assert_eq!(path_key("/tmp/ph/fotos/esszimmer.jpg"), "080178268d40799b");
        assert_eq!(path_key("C:\\Users\\Max\\Bilder\\Größe Ä.JPG"), "e355232bc9d40881");
        assert_eq!(path_key("C:\\Fotos\\A.JPG"), path_key("c:\\fotos\\a.jpg"));
    }
}
