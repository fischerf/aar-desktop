//! Tool servers Windows itself offers to agents: the On-Device Agent Registry
//! (ODR, Windows 11 build 26220.7262 and later, preview). Apps register MCP
//! servers there ("agent connectors"), Windows brings its own (File Explorer,
//! Settings); `odr.exe list` prints them as JSON and a host starts a listed
//! server over stdio with its `mcp_config` command and arguments.
//!
//! They come with "Programme bedienen": aar gets them together with the full
//! desktop server, after the user's yes in that conversation. Without
//! `odr.exe` (older Windows, feature off, Linux) there are none.
//!
//! Microsoft documents only part of the list format (the host quickstart reads
//! `manifest.server.mcp_config.command/args`), so the parsing is lenient and
//! drops what it does not understand.

use crate::agent_process::{EnvVar, McpServer};
use std::sync::OnceLock;

/// Registered servers, asked for once per widget start (`odr.exe` takes a moment).
pub fn servers() -> Vec<McpServer> {
    static CACHE: OnceLock<Vec<McpServer>> = OnceLock::new();
    CACHE.get_or_init(|| list().map(|json| parse(&json)).unwrap_or_default()).clone()
}

#[cfg(windows)]
fn list() -> Option<String> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let odr = crate::agent_process::resolve_program("odr").ok()?;
    // The documented command first, then the form the host quickstart uses.
    for args in [&["mcp", "list"][..], &["list"][..]] {
        let mut child = std::process::Command::new(&odr)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()?;
        // Never hold up a session start for long.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while std::time::Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if child.try_wait().ok().flatten().is_none() {
            crate::platform::kill_tree(&mut child);
            return None;
        }
        let out = child.wait_with_output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().trim_start_matches('\u{feff}').to_string();
        if out.status.success() && (text.starts_with('[') || text.starts_with('{')) {
            return Some(text);
        }
    }
    None
}

#[cfg(not(windows))]
fn list() -> Option<String> {
    None
}

/// The servers in `odr.exe list` output (an array, or an object holding one).
pub fn parse(json: &str) -> Vec<McpServer> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let entries = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => ["servers", "items", "value"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default(),
        _ => vec![],
    };
    let mut out: Vec<McpServer> = vec![];
    for entry in &entries {
        let manifest = entry.get("manifest").unwrap_or(entry);
        let server = manifest.get("server").unwrap_or(manifest);
        let Some(cfg) = server.get("mcp_config").or_else(|| server.get("mcpConfig")) else { continue };
        let Some(command) = cfg.get("command").and_then(|c| c.as_str()).filter(|c| !c.trim().is_empty()) else {
            continue;
        };
        let args = cfg
            .get("args")
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let env = cfg
            .get("env")
            .and_then(|e| e.as_object())
            .map(|e| {
                e.iter()
                    .filter_map(|(k, v)| v.as_str().map(|v| EnvVar { name: k.clone(), value: v.into() }))
                    .collect()
            })
            .unwrap_or_default();
        let label = ["display_name", "displayName", "name", "id"]
            .iter()
            .find_map(|k| manifest.get(*k).or_else(|| entry.get(*k)).and_then(|v| v.as_str()))
            .unwrap_or(command);
        let mut name = tool_prefix(label);
        // Unique names: the agent prefixes clashing tool names with them.
        let base = name.clone();
        let mut n = 2;
        while out.iter().any(|s| s.name == name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        out.push(McpServer { name, command: command.into(), args, env });
    }
    out
}

/// A short, safe server name from a label: `win-` + lowercase letters, digits, `-`.
fn tool_prefix(label: &str) -> String {
    let mut s = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(24).collect();
    format!("win-{}", if s.is_empty() { "connector" } else { s.trim_end_matches('-') })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_servers_the_way_the_host_quickstart_does() {
        let json = r#"[
          {"id": "MicrosoftWindows.Client.FileExplorer_cw5n1h2txyewy",
           "manifest": {"name": "File Explorer", "server": {"mcp_config": {
             "command": "C:\\Windows\\System32\\odr.exe", "args": ["mcp", "run", "--id", "fe"],
             "env": {"A": "1", "N": 2}}}}},
          {"manifest": {"display_name": "Windows Settings", "server": {"mcp_config": {"command": "settings-mcp.exe"}}}},
          {"manifest": {"name": "Broken", "server": {}}},
          {"manifest": {"name": "File Explorer", "server": {"mcp_config": {"command": "other.exe", "args": [1, "x"]}}}}
        ]"#;
        let s = parse(json);
        assert_eq!(s.len(), 3, "{s:?}");
        assert_eq!(s[0].name, "win-file-explorer");
        assert_eq!(s[0].command, "C:\\Windows\\System32\\odr.exe");
        assert_eq!(s[0].args, ["mcp", "run", "--id", "fe"]);
        assert_eq!(s[0].env.len(), 1, "only string values");
        assert_eq!(s[1].name, "win-windows-settings");
        assert!(s[1].args.is_empty());
        assert_eq!(s[2].name, "win-file-explorer-2", "names stay unique");
        assert_eq!(s[2].args, ["x"]);
    }

    #[test]
    fn an_object_with_a_list_or_garbage_is_fine() {
        let wrapped = r#"{"servers": [{"server": {"mcpConfig": {"command": "x.exe"}}, "id": "a/b c"}]}"#;
        let s = parse(wrapped);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "win-a-b-c");
        for bad in ["", "null", "42", "{}", "[1, 2]", "not json"] {
            assert!(parse(bad).is_empty(), "{bad}");
        }
    }
}
