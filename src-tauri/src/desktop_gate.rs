//! "Programme bedienen" is switched on by the user, per conversation.
//!
//! The Windows desktop server (`windows_mcp`, aar >= feat/desktop-gate) gets
//! the path of a small JSON file in `WINDOWS_MCP_GATE` and reads it before
//! every tool call. The widget writes one file per conversation
//! (`%LOCALAPPDATA%\de.aar.ui\desktop-gate\<token>.json`): off until the user
//! switches it on (🖱 in the header), and with the user's own browser – real
//! profile, real logins – off limits until they allow that too. A switch takes
//! effect at the next tool call, also in the middle of a turn and with agents
//! that cannot reload a conversation.
//!
//! The server refuses when the file is missing or unreadable, so everything
//! here fails closed: the folder is emptied at every start of the widget.
//! The Aar window itself is always off limits – an agent that can click must
//! not be able to press "Erlauben" on its own permission cards.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// Environment variable the desktop server reads the file name from.
pub const GATE_ENV: &str = "WINDOWS_MCP_GATE";

/// Marks in the messages below: the widget finds them in a tool's answer and
/// offers the switch right in the conversation (`src/desktop.ts`).
pub const MARK_OFF: &str = "[aar:desktop-off]";
pub const MARK_BROWSER: &str = "[aar:browser-off]";

/// Browsers (process names without `.exe`) that hold the user's logins.
const BROWSERS: &[&str] = &[
    "msedge", "chrome", "firefox", "brave", "opera", "opera_gx", "vivaldi", "chromium", "iexplore", "arc", "librewolf",
    "waterfox", "thorium", "zen", "floorp", "tor", "duckduckgo",
];

fn dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("desktop-gate"))
}

/// Forget every conversation's switch (start of the widget): agents left over
/// from an earlier run lose desktop control with their file.
pub fn purge(app: &AppHandle) {
    if let Some(d) = dir(app) {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A new file name part: unique, nothing to guess from.
fn new_token() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

/// Tokens come back from the webview: only our own hex names reach the disk.
pub fn valid_token(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn path(app: &AppHandle, token: &str) -> Option<PathBuf> {
    valid_token(token).then(|| dir(app).map(|d| d.join(format!("{token}.json")))).flatten()
}

/// This program's name as the desktop server sees it (`aar-desktop`).
fn own_process() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .unwrap_or_else(|| "aar-desktop".into())
}

/// What the desktop server reads (`Gate` in aar's `tools/windows_mcp/core.py`).
/// The messages are for the model, hence English.
pub fn content(enabled: bool, browser: bool, own: &str) -> serde_json::Value {
    let mut blocked = serde_json::Map::new();
    blocked.insert(own.to_string(), "own".into());
    if !browser {
        for b in BROWSERS {
            blocked.insert((*b).to_string(), "browser".into());
        }
    }
    let browser_off = format!(
        "The user's own browser is off limits for you in this conversation. To look something up or read a \
         page use your web tools. Only if the task really needs the user's own browser (a page where they \
         are signed in): tell them in one short sentence that they can allow it with the 🖱 button at the \
         top of the Aar window, then stop. Do not look for a way around it. {MARK_BROWSER}"
    );
    serde_json::json!({
        "enabled": enabled,
        "blocked": blocked,
        "blockUrls": !browser,
        "messages": {
            "off": format!(
                "Operating programs is switched off for this conversation. Do not look for another way to \
                 do it (no commands, no scripts). Tell the user in one short sentence that they can switch \
                 it on with the 🖱 button at the top of the Aar window, then stop. {MARK_OFF}"
            ),
            "browser": browser_off,
            "urls": browser_off,
            "own": "This is the Aar window itself (the chat the user talks to you in). You must not operate it.",
        },
    })
}

fn write_file(file: &Path, value: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // In one piece where possible (the server reads at any moment); a reader
    // holding the old file open can make the rename fail on Windows – then
    // write in place (a torn read counts as "off" for that one call).
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, file).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(file, text).map_err(|e| e.to_string())
}

/// A switch for a new conversation: off.
pub fn create(app: &AppHandle) -> Result<String, String> {
    let token = new_token();
    set(app, &token, false, false)?;
    Ok(token)
}

/// The user's choice for the conversation behind `token`.
pub fn set(app: &AppHandle, token: &str, enabled: bool, browser: bool) -> Result<(), String> {
    let file = path(app, token).ok_or("invalid desktop gate")?;
    write_file(&file, &content(enabled, enabled && browser, &own_process()))
}

/// The bundled desktop server knows the gate. An older runtime would ignore
/// the file and operate programs although the widget shows "off" – such a
/// server is not handed to the agent at all.
pub fn supported(resource_dir: &Path) -> bool {
    let core = resource_dir.join("python").join("aar-tools").join("windows_mcp").join("core.py");
    std::fs::read_to_string(core).is_ok_and(|t| t.contains(GATE_ENV))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_hex_and_nothing_else_is_a_file_name() {
        let (a, b) = (new_token(), new_token());
        assert!(valid_token(&a) && valid_token(&b) && a != b, "{a} {b}");
        for bad in ["", "abc", "../../../../windows/system32/x", &a.to_uppercase(), &format!("{a}0"), &format!("{}/", &a[..31])] {
            assert!(!valid_token(bad), "{bad}");
        }
    }

    #[test]
    fn off_by_default_and_the_browser_needs_its_own_yes() {
        let off = content(false, false, "aar-desktop");
        assert_eq!(off["enabled"], false);
        assert!(off["messages"]["off"].as_str().unwrap().contains(MARK_OFF));

        let on = content(true, false, "aar-desktop");
        assert_eq!(on["enabled"], true);
        assert_eq!(on["blockUrls"], true);
        for b in ["msedge", "chrome", "firefox"] {
            assert_eq!(on["blocked"][b], "browser", "{b}");
        }
        assert!(on["messages"]["browser"].as_str().unwrap().contains(MARK_BROWSER));
        assert!(on["messages"]["urls"].as_str().unwrap().contains(MARK_BROWSER));

        let all = content(true, true, "aar-desktop");
        assert_eq!(all["blockUrls"], false);
        assert!(all["blocked"].get("msedge").is_none());
        // The Aar window is never the agent's to click (its own permission cards).
        for c in [&off, &on, &all] {
            assert_eq!(c["blocked"]["aar-desktop"], "own");
            assert!(c["messages"]["own"].as_str().is_some());
        }
    }

    #[test]
    fn files_are_written_whole_and_replaced() {
        let base = std::env::temp_dir().join(format!("aar-ui-gate-{}", std::process::id()));
        let file = base.join("gate").join("x.json");
        write_file(&file, &content(false, false, "aar-desktop")).unwrap();
        write_file(&file, &content(true, true, "aar-desktop")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["enabled"], true);
        assert!(!file.with_extension("tmp").exists());
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn an_old_desktop_server_is_not_handed_out() {
        let base = std::env::temp_dir().join(format!("aar-ui-gate-rt-{}", std::process::id()));
        let dir = base.join("python").join("aar-tools").join("windows_mcp");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!supported(&base), "no server");
        std::fs::write(dir.join("core.py"), "class WinMcpError(Exception): ...").unwrap();
        assert!(!supported(&base), "server without the gate");
        std::fs::write(dir.join("core.py"), "GATE_ENV = \"WINDOWS_MCP_GATE\"").unwrap();
        assert!(supported(&base));
        std::fs::remove_dir_all(base).ok();
    }
}
