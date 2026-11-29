//! Other ACP agents instead of aar (Settings → Agent, setup wizard).
//!
//! Every agent here speaks ACP over stdio, either natively (`gemini --acp`,
//! `hermes acp`, …) or through an npm adapter (Claude Code, Codex, pi). An agent
//! counts as available when its CLI is on the PATH; adapters the user did not
//! install globally are installed by the widget into
//! `%LOCALAPPDATA%\de.aar.ui\agents\<id>` and run with the portable Node.js.
//! Launch data follows the ACP registry
//! (`cdn.agentclientprotocol.com/registry/v1/latest/registry.json`).

use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use crate::agent_process::resolve_program;

/// An npm package that turns an agent's CLI into an ACP server.
pub struct Adapter {
    pub spec: &'static str,
    pub bin: &'static str,
}

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// Programs that show the agent is installed (the first one found is shown).
    pub cli: &'static [&'static str],
    /// Programs that speak ACP themselves, with their arguments (first found wins).
    pub native: &'static [(&'static str, &'static [&'static str])],
    pub adapter: Option<Adapter>,
    pub login: Login,
}

/// How the user signs in to the agent (shown when a session cannot start).
#[derive(Clone, Copy, Serialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Login {
    /// `<cli>` in a terminal, then its login command (e.g. `/login`).
    Terminal,
    /// The agent's own config/API key; nothing the widget can explain better.
    Own,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "claude",
        name: "Claude Code",
        cli: &["claude", "claude-agent-acp", "claude-code-acp"],
        // A globally installed adapter (also the old, renamed Zed package).
        native: &[("claude-agent-acp", &[]), ("claude-code-acp", &[])],
        adapter: Some(Adapter { spec: "@agentclientprotocol/claude-agent-acp", bin: "claude-agent-acp" }),
        login: Login::Terminal,
    },
    Preset {
        id: "codex",
        name: "OpenAI Codex",
        cli: &["codex", "codex-acp"],
        native: &[("codex-acp", &[])],
        adapter: Some(Adapter { spec: "@agentclientprotocol/codex-acp", bin: "codex-acp" }),
        login: Login::Terminal,
    },
    Preset {
        id: "gemini",
        name: "Gemini CLI",
        cli: &["gemini"],
        native: &[("gemini", &["--acp"])],
        adapter: None,
        login: Login::Terminal,
    },
    Preset {
        id: "copilot",
        name: "GitHub Copilot",
        cli: &["copilot"],
        native: &[("copilot", &["--acp"])],
        adapter: None,
        login: Login::Terminal,
    },
    Preset {
        id: "pi",
        name: "pi",
        // The adapter drives the `pi` CLI, so pi itself must be there.
        cli: &["pi"],
        native: &[("pi-acp", &[])],
        adapter: Some(Adapter { spec: "pi-acp", bin: "pi-acp" }),
        login: Login::Own,
    },
    Preset {
        id: "hermes",
        name: "Hermes Agent",
        cli: &["hermes", "hermes-acp"],
        native: &[("hermes", &["acp"]), ("hermes-acp", &[])],
        adapter: None,
        login: Login::Own,
    },
    Preset {
        id: "goose",
        name: "goose",
        cli: &["goose"],
        native: &[("goose", &["acp"])],
        adapter: None,
        login: Login::Own,
    },
    Preset {
        id: "opencode",
        name: "OpenCode",
        cli: &["opencode"],
        native: &[("opencode", &["acp"])],
        adapter: None,
        login: Login::Own,
    },
    Preset {
        id: "qwen",
        name: "Qwen Code",
        cli: &["qwen"],
        native: &[("qwen", &["--acp"])],
        adapter: None,
        login: Login::Terminal,
    },
    Preset {
        id: "cursor",
        name: "Cursor Agent",
        cli: &["cursor-agent"],
        native: &[("cursor-agent", &["acp"])],
        adapter: None,
        login: Login::Terminal,
    },
    Preset {
        id: "kimi",
        name: "Kimi",
        cli: &["kimi"],
        native: &[("kimi", &["acp"])],
        adapter: None,
        login: Login::Terminal,
    },
    Preset {
        id: "vibe",
        name: "Mistral Vibe",
        // Only `vibe-acp` speaks ACP; `vibe` alone could not be started.
        cli: &["vibe-acp"],
        native: &[("vibe-acp", &[])],
        adapter: None,
        login: Login::Own,
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// Where the widget installs adapters (`agents\<id>`, with `launch.json`).
pub fn agents_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("agents"))
}

/// An agent found on this computer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundAgent {
    pub id: String,
    pub name: String,
    /// The CLI that was found (full path).
    pub program: String,
    /// It can start right away (native ACP or adapter installed).
    pub ready: bool,
    /// The widget has to install the npm adapter first.
    pub needs_adapter: bool,
    pub login: Login,
    /// First program of `cli` (what the user types in a terminal to sign in).
    pub cli: String,
}

/// Entry file of an installed adapter (`launch.json` from `aar_desktop.node install`).
fn adapter_launch(dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join("launch.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let bin = dir.join(v.get("bin")?.as_str()?);
    bin.is_file().then_some(bin)
}

/// Node.js for adapters: the portable one, else `node` from the PATH.
fn node_exe(app: &AppHandle) -> Option<PathBuf> {
    let portable = crate::addons::node_dir(app)
        .map(|d| d.join(if cfg!(windows) { "node.exe" } else { "bin/node" }))
        .filter(|p| p.is_file());
    portable.or_else(|| resolve_program("node").ok())
}

fn find(names: &[&str], lookup: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    names.iter().find_map(|n| lookup(n))
}

/// How a preset starts: program + arguments. `None` = not installed / adapter missing.
fn launch_with(
    p: &Preset,
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
    installed: Option<PathBuf>,
    node: Option<PathBuf>,
) -> Option<(PathBuf, Vec<String>)> {
    for (prog, args) in p.native {
        if let Some(path) = lookup(prog) {
            return Some((path, args.iter().map(|a| a.to_string()).collect()));
        }
    }
    let (bin, node) = (installed?, node?);
    Some((node, vec![bin.to_string_lossy().into_owned()]))
}

fn detect_with(
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
    installed: &dyn Fn(&str) -> Option<PathBuf>,
    node: Option<PathBuf>,
) -> Vec<FoundAgent> {
    PRESETS
        .iter()
        .filter_map(|p| {
            let program = find(p.cli, lookup)?;
            let ready = launch_with(p, lookup, installed(p.id), node.clone()).is_some();
            Some(FoundAgent {
                id: p.id.into(),
                name: p.name.into(),
                program: program.to_string_lossy().into_owned(),
                ready,
                needs_adapter: !ready && p.adapter.is_some(),
                login: p.login,
                cli: p.cli[0].into(),
            })
        })
        .collect()
}

/// Agents available on this computer (only those whose CLI is installed).
pub fn detect(app: &AppHandle) -> Vec<FoundAgent> {
    let root = agents_dir(app);
    let installed = |id: &str| root.as_ref().and_then(|r| adapter_launch(&r.join(id)));
    detect_with(&|n| resolve_program(n).ok(), &installed, node_exe(app))
}

/// Program and arguments to start preset `id`.
pub fn launch(app: &AppHandle, id: &str) -> Result<(PathBuf, Vec<String>), String> {
    let p = preset(id).ok_or_else(|| format!("unknown agent: {id}"))?;
    let installed = agents_dir(app).and_then(|r| adapter_launch(&r.join(id)));
    if let Some(l) = launch_with(p, &|n| resolve_program(n).ok(), installed.clone(), node_exe(app)) {
        return Ok(l);
    }
    let name = p.name;
    if installed.is_some() {
        return Err(trf!(
            "Für {name} fehlt Node.js. Bitte die Einstellungen (⚙) öffnen und speichern – Aar richtet es dann ein.",
            "Node.js is missing for {name}. Please open the settings (⚙) and save – Aar then sets it up.",
            "{name} 缺少 Node.js。请打开设置（⚙）并保存，Aar 会自动完成设置。"
        ));
    }
    if p.adapter.is_some() && find(p.cli, &|n| resolve_program(n).ok()).is_some() {
        return Err(trf!(
            "{name} ist noch nicht für Aar eingerichtet. Bitte die Einstellungen (⚙) öffnen und speichern – Aar richtet es dann ein.",
            "{name} is not set up for Aar yet. Please open the settings (⚙) and save – Aar then sets it up.",
            "{name} 尚未为 Aar 设置。请打开设置（⚙）并保存，Aar 会自动完成设置。"
        ));
    }
    Err(trf!(
        "{name} wurde auf diesem Computer nicht gefunden. Ist es installiert und im PATH?",
        "{name} was not found on this computer. Is it installed and on the PATH?",
        "在此计算机上找不到 {name}。它是否已安装并在 PATH 中？"
    ))
}

/// Install the npm adapter of preset `id` (portable Node.js is fetched first if needed).
pub fn install(app: &AppHandle, id: &str) -> Result<crate::addons::HelperResult, String> {
    let p = preset(id).ok_or_else(|| format!("unknown agent: {id}"))?;
    let a = p.adapter.as_ref().ok_or_else(|| format!("{id} needs no adapter"))?;
    let dir = agents_dir(app).ok_or("no data dir")?.join(id);
    crate::addons::npm_install(app, &dir, a.spec, a.bin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(names: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> {
        move |n: &str| names.contains(&n).then(|| PathBuf::from(format!("/bin/{n}")))
    }

    #[test]
    fn only_installed_agents_are_offered() {
        let lookup = fake(&["claude", "gemini", "hermes"]);
        let none = |_: &str| None;
        let found = detect_with(&lookup, &none, Some("/bin/node".into()));
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["claude", "gemini", "hermes"]);
        let claude = &found[0];
        assert!(!claude.ready && claude.needs_adapter, "Claude Code needs the adapter");
        assert_eq!(claude.program, "/bin/claude");
        assert!(found[1].ready && !found[1].needs_adapter, "gemini speaks ACP itself");
    }

    #[test]
    fn launch_prefers_a_global_adapter_then_the_installed_one() {
        let claude = preset("claude").unwrap();
        let (prog, args) = launch_with(claude, &fake(&["claude", "claude-code-acp"]), None, None).unwrap();
        assert_eq!(prog, PathBuf::from("/bin/claude-code-acp"));
        assert!(args.is_empty());
        let installed = Some(PathBuf::from("/data/agents/claude/node_modules/x/dist/index.js"));
        let (prog, args) = launch_with(claude, &fake(&["claude"]), installed.clone(), Some("/n/node".into())).unwrap();
        assert_eq!(prog, PathBuf::from("/n/node"));
        assert_eq!(args, ["/data/agents/claude/node_modules/x/dist/index.js"]);
        assert!(launch_with(claude, &fake(&["claude"]), installed, None).is_none(), "no Node.js");
        let (prog, args) = launch_with(preset("hermes").unwrap(), &fake(&["hermes"]), None, None).unwrap();
        assert_eq!((prog, args), (PathBuf::from("/bin/hermes"), vec!["acp".to_string()]));
    }

    #[test]
    fn presets_are_consistent() {
        let mut ids: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len(), "unique ids");
        for p in PRESETS {
            assert!(!p.cli.is_empty() && (!p.native.is_empty() || p.adapter.is_some()), "{}", p.id);
            assert!(p.id != "aar" && p.id != "custom", "reserved: {}", p.id);
            // Without an adapter every program that makes the agent "found" must
            // be startable, else it is offered and then fails to start.
            if p.adapter.is_none() {
                for c in p.cli {
                    assert!(p.native.iter().any(|(n, _)| n == c), "{}: {c} cannot be started", p.id);
                }
            }
            if let Some(a) = &p.adapter {
                assert!(crate::addons::valid_npm_spec(a.spec) && crate::addons::valid_npm_spec(a.bin), "{}", p.id);
            }
        }
    }
}
