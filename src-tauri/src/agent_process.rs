//! Child process running `aar acp`.
//!
//! The Rust side is a dumb pipe: every stdout line (one JSON-RPC message) is
//! forwarded to the webview as an `agent://message` event and every
//! `agent_send` call writes one line to stdin. All protocol logic lives in the
//! frontend (`src/acp.ts`).

use serde::Serialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use tauri::{AppHandle, Emitter, Manager};

use crate::agent_log::{log_path, AgentLog};
use crate::llm_config::ServerFacts;
use crate::settings::{valid_server_id, Settings, UserMcpServer};

const STDERR_TAIL: usize = 200;
/// How long aar may take to exit after its stdin closed before it is killed.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Default)]
pub struct AgentProcess {
    child: Mutex<Option<Arc<Mutex<Child>>>>,
    stdin: Mutex<Option<ChildStdin>>,
    generation: AtomicU64,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    /// stderr lines ever read (never reset): a turn remembers it to get only its
    /// own log lines, even when the rolling tail is full.
    stderr_total: Arc<AtomicU64>,
    log: Arc<AgentLog>,
    /// See `server_context()`.
    server_context: Mutex<Option<ServerContext>>,
}

#[derive(Clone, Serialize)]
struct MessagePayload {
    generation: u64,
    line: String,
}

#[derive(Clone, Serialize)]
struct ExitPayload {
    generation: u64,
    code: Option<i32>,
    stderr: String,
}

/// Python runtime shipped with the installer (`<install dir>/python/python.exe`).
pub fn bundled_python(resource_dir: &Path) -> Option<PathBuf> {
    let exe = resource_dir.join("python").join(if cfg!(windows) { "python.exe" } else { "bin/python3" });
    exe.is_file().then_some(exe)
}

/// The resource folder for the CLI modes (no Tauri app there), resolved like
/// Tauri does: Windows = the exe's folder; Linux = `../lib/Aar` next to the
/// binary (rpm, tar.gz), the AppImage's `usr/lib/Aar`, else `/usr/lib/Aar`.
pub fn resource_dir_from_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    if cfg!(windows) {
        return Some(dir);
    }
    if let Ok(p) = dir.join("../lib/Aar").canonicalize() {
        return Some(p);
    }
    if let Some(appdir) = std::env::var_os("APPDIR") {
        return Some(PathBuf::from(appdir).join("usr/lib/Aar"));
    }
    Some(PathBuf::from("/usr/lib/Aar"))
}

/// An MCP server the widget hands to aar in ACP `session/new` (stdio transport).
#[derive(Debug, Clone, Serialize)]
pub struct McpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// ACP `HttpMcpServer` (`type: "http"`).
#[derive(Debug, Clone, Serialize)]
pub struct HttpMcpServer {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    pub url: String,
    pub headers: Vec<EnvVar>,
}

/// One entry of ACP `mcpServers`.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum AcpMcpServer {
    Stdio(McpServer),
    Http(HttpMcpServer),
}

/// Aar Desktop's Python helpers next to the bundled runtime
/// (`python/aar-tools/aar_desktop`, see `python/aar_desktop` in the repo).
pub fn bundled_helpers(resource_dir: &Path) -> bool {
    resource_dir.join("python").join("aar-tools").join("aar_desktop").join("boot.py").is_file()
}

fn python_env() -> Vec<EnvVar> {
    vec![
        EnvVar { name: "PYTHONNOUSERSITE".into(), value: "1".into() },
        EnvVar { name: "PYTHONIOENCODING".into(), value: "utf-8".into() },
        EnvVar { name: "PYTHONUTF8".into(), value: "1".into() },
    ]
}

/// Where installed MCP servers, their data and the portable Node.js live.
pub struct McpDirs {
    pub root: PathBuf,
    pub state: PathBuf,
    pub node: PathBuf,
    pub browsers: crate::addons::Browsers,
}

impl McpDirs {
    /// `{edge}`, `{chrome}`, `{state}` in an argument or env value. Unknown
    /// browsers stay as they are (the server then reports a clear error).
    fn expand(&self, id: &str, value: &str) -> String {
        let mut v = value.to_string();
        if v.contains("{state}") {
            let dir = self.state.join(id);
            let _ = std::fs::create_dir_all(&dir);
            let d = dir.to_string_lossy();
            // `{state}\file` (older catalog entries) must not become a file named
            // `memory\memory.jsonl` next to the folder on Linux.
            let sep = std::path::MAIN_SEPARATOR;
            v = v
                .replace("{state}\\", &format!("{d}{sep}"))
                .replace("{state}/", &format!("{d}{sep}"))
                .replace("{state}", &d);
        }
        for (key, path) in [("{edge}", &self.browsers.edge), ("{chrome}", &self.browsers.chrome)] {
            if let Some(p) = path {
                v = v.replace(key, p);
            }
        }
        v
    }

    fn node_exe(&self) -> PathBuf {
        self.node.join(if cfg!(windows) { "node.exe" } else { "bin/node" })
    }
}

/// Entry file of an npm-installed server (`launch.json` written by `aar_desktop.node`).
fn node_launch(dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join("launch.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let bin = dir.join(v.get("bin")?.as_str()?);
    bin.is_file().then_some(bin)
}

/// MCP servers the user added in the settings. Package servers that are not
/// installed (yet) are left out; aar reports servers that fail to start.
pub fn user_mcp_servers(py_rt: Option<&crate::helpers::PyRuntime>, dirs: &McpDirs, servers: &[UserMcpServer]) -> Vec<AcpMcpServer> {
    let mcp_root = &dirs.root;
    let mut out = vec![];
    for s in servers.iter().filter(|s| s.enabled && valid_server_id(&s.id)) {
        let user_env: Vec<EnvVar> = s
            .env
            .iter()
            .filter(|e| !e.name.trim().is_empty())
            .map(|e| EnvVar { name: e.name.trim().into(), value: dirs.expand(&s.id, &e.value) })
            .collect();
        let user_args: Vec<String> = s.args.iter().map(|a| dirs.expand(&s.id, a)).collect();
        match s.kind.as_str() {
            "node" => {
                let Some(bin) = node_launch(&mcp_root.join(&s.id)) else { continue };
                let node = dirs.node_exe();
                if !node.is_file() {
                    continue;
                }
                out.push(AcpMcpServer::Stdio(McpServer {
                    name: s.id.clone(),
                    command: node.to_string_lossy().into_owned(),
                    args: std::iter::once(bin.to_string_lossy().into_owned()).chain(user_args).collect(),
                    env: user_env,
                }));
            }
            "package" => {
                let Some(rt) = py_rt else { continue };
                let dir = mcp_root.join(&s.id);
                if !dir.is_dir() || s.script.trim().is_empty() {
                    continue;
                }
                let mut args: Vec<String> = vec!["-m".into(), "aar_desktop.mcp".into(), "run".into()];
                args.push(dir.to_string_lossy().into_owned());
                args.push(s.script.trim().into());
                args.extend(user_args.iter().cloned());
                out.push(AcpMcpServer::Stdio(McpServer {
                    name: s.id.clone(),
                    command: rt.python.to_string_lossy().into_owned(),
                    args,
                    env: rt.env().into_iter().map(|(name, value)| EnvVar { name, value }).chain(user_env).collect(),
                }));
            }
            "command" => {
                let cmd = s.command.trim();
                if cmd.is_empty() {
                    continue;
                }
                // `npx` is `npx.cmd` on Windows: hand aar the full path.
                let program = resolve_program(cmd)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| cmd.into());
                out.push(AcpMcpServer::Stdio(McpServer {
                    name: s.id.clone(),
                    command: program,
                    args: user_args,
                    env: user_env,
                }));
            }
            "http" => {
                let url = s.url.trim();
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    continue;
                }
                out.push(AcpMcpServer::Http(HttpMcpServer {
                    kind: "http",
                    name: s.id.clone(),
                    url: url.into(),
                    headers: s
                        .headers
                        .iter()
                        .filter(|h| !h.name.trim().is_empty())
                        .map(|h| EnvVar { name: h.name.trim().into(), value: h.value.clone() })
                        .collect(),
                }));
            }
            _ => {}
        }
    }
    out
}

/// MCP servers shipped with the bundled runtime (currently: Windows desktop
/// automation in `python/aar-tools/windows_mcp`).
///
/// `offer`: while the user has not switched desktop control on, the agent gets
/// `windows_mcp.offer` instead – one tool to ask for it rather than 14 tool
/// descriptions (~4000 tokens) in every request. Runtimes without it get the
/// full server as before.
pub fn bundled_mcp_servers(resource_dir: &Path, offer: bool) -> Vec<McpServer> {
    let Some(py) = bundled_python(resource_dir) else { return vec![] };
    let dir = resource_dir.join("python").join("aar-tools").join("windows_mcp");
    if !cfg!(windows) || !dir.join("server.py").is_file() {
        return vec![];
    }
    let module = if offer && dir.join("offer.py").is_file() { OFFER_MODULE } else { "windows_mcp.server" };
    vec![McpServer {
        name: "windows".into(),
        command: py.to_string_lossy().into_owned(),
        args: vec!["-m".into(), module.into()],
        env: python_env(),
    }]
}

/// Module of the desktop server's stand-in while desktop control is off.
pub const OFFER_MODULE: &str = "windows_mcp.offer";

/// `site-packages` of a `pip install --prefix <dir>` tree: `Lib\site-packages`
/// on Windows, `lib/python3.X/site-packages` elsewhere (all versions found, so
/// it does not matter which Python installed them).
pub fn prefix_site_dirs(prefix: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        return vec![prefix.join("Lib").join("site-packages")];
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(prefix.join("lib"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("python"))
                .map(|e| e.path().join("site-packages"))
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

/// Decide how to launch aar. Empty/`auto` command = bundled runtime if present,
/// else `aar` from PATH. Returns the program and arguments that precede the
/// user's `agent_args` (e.g. `-m agent.transports.cli` for the bundled Python).
pub fn resolve_agent(app: &AppHandle, command: &str) -> Result<(PathBuf, Vec<String>), String> {
    let command = command.trim();
    if command.is_empty() || command.eq_ignore_ascii_case("auto") {
        let bundled = app.path().resource_dir().ok().and_then(|d| bundled_python(&d));
        if let Some(py) = bundled {
            // boot = aar's CLI plus the extensions installed via the settings.
            let module = match app.path().resource_dir() {
                Ok(d) if bundled_helpers(&d) => "aar_desktop.boot",
                _ => "agent.transports.cli",
            };
            return Ok((py, vec!["-m".into(), module.into()]));
        }
        return resolve_program("aar").map(|p| (p, vec![]));
    }
    resolve_program(command).map(|p| (p, vec![]))
}

/// Which aar the settings start, for the agent picker and the "outdated" card.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOrigin {
    pub bundled: bool,
    /// Version of the bundled aar (empty = this copy has no runtime).
    pub bundled_version: String,
    /// Program that gets started (empty = none found).
    pub program: String,
}

pub fn agent_origin(app: &AppHandle, command: &str) -> AgentOrigin {
    let resolved = resolve_agent(app, command).ok();
    AgentOrigin {
        bundled: resolved.as_ref().is_some_and(|(_, prefix)| !prefix.is_empty()),
        bundled_version: app.path().resource_dir().ok().and_then(|d| bundled_aar_version(&d)).unwrap_or_default(),
        program: resolved.map(|(p, _)| p.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// Version of the aar in the bundled runtime, from its `aar_agent-<version>.dist-info`.
fn bundled_aar_version(resource_dir: &Path) -> Option<String> {
    bundled_python(resource_dir)?;
    let python = resource_dir.join("python");
    // Windows: Lib\site-packages; Linux: lib/python3.13/site-packages.
    let mut sites = vec![python.join("Lib").join("site-packages")];
    if let Ok(entries) = std::fs::read_dir(python.join("lib")) {
        sites.extend(entries.flatten().map(|e| e.path().join("site-packages")));
    }
    sites.iter().filter_map(|s| std::fs::read_dir(s).ok()).flat_map(|d| d.flatten()).find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        Some(name.strip_prefix("aar_agent-")?.strip_suffix(".dist-info")?.to_string())
    })
}

/// Find the agent executable ourselves instead of leaving it to `CreateProcess`.
///
/// Windows searches the *calling program's directory* before `PATH`, so a bare
/// `aar` could resolve to this widget's own exe (that is exactly what happened
/// when the widget was named `Aar.exe`). We search `PATH` with `PATHEXT` and
/// skip our own executable.
pub fn resolve_program(command: &str) -> Result<PathBuf, String> {
    let command = command.trim();
    let path = Path::new(command);
    if path.is_absolute() || path.components().count() > 1 {
        return if path.is_file() {
            Ok(path.to_path_buf())
        } else {
            Err(trf!(
                "Agent-Programm '{command}' existiert nicht",
                "Agent program '{command}' does not exist",
                "代理程序“{command}”不存在"
            ))
        };
    }
    let own_exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let extensions: Vec<String> = if cfg!(windows) && path.extension().is_none() {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    let search = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&search) {
        for ext in &extensions {
            let candidate = dir.join(format!("{command}{ext}"));
            if !candidate.is_file() {
                continue;
            }
            let is_self = match (&own_exe, candidate.canonicalize()) {
                (Some(own), Ok(c)) => own == &c,
                _ => false,
            };
            if !is_self {
                return Ok(candidate);
            }
        }
    }
    Err(trf!(
        "'{command}' wurde nicht gefunden. Ist aar installiert (pip install \"aar-agent[acp]\") und im PATH?",
        "'{command}' was not found. Is aar installed (pip install \"aar-agent[acp]\") and on the PATH?",
        "找不到“{command}”。aar 是否已安装（pip install \"aar-agent[acp]\"）并在 PATH 中？"
    ))
}

/// Program + arguments of another ACP agent: a preset (`agents.rs`) or the
/// user's own program (`custom`, taken as it is).
fn foreign_launch(app: &AppHandle, settings: &Settings, id: &str) -> Result<(PathBuf, Vec<String>), String> {
    if id != "custom" {
        return crate::agents::launch(app, id);
    }
    let command = settings.custom_command.trim();
    if command.is_empty() {
        return Err(crate::i18n::tr(
            "Bitte unter ⚙ → Allgemein → Agent das Programm eintragen.",
            "Please enter the program under ⚙ → General → Agent.",
            "请在 ⚙ → 常规 → 代理 中填写程序。",
        )
        .to_string());
    }
    let program = resolve_program(command).map_err(|_| {
        trf!(
            "Agent-Programm '{command}' wurde nicht gefunden.",
            "Agent program '{command}' was not found.",
            "找不到代理程序“{command}”。"
        )
    })?;
    Ok((program, settings.custom_args.clone()))
}

/// What the last aar start asked an own OpenAI-compatible server about its
/// context size (log line, hint in the settings).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerContext {
    pub kind: String,
    pub base_url: String,
    pub model: String,
    /// Tokens the server reported; 0 = it reported none or did not answer in time.
    pub size: u64,
}

impl ServerContext {
    fn log_line(&self) -> String {
        if self.size > 0 {
            format!("=== Kontextgröße vom Server ({}, {}): {} Tokens", self.base_url, self.model, self.size)
        } else {
            format!(
                "=== Kontextgröße unbekannt: {} meldet für {} keine (oder antwortete nicht rechtzeitig) – aar startet \
                 ohne --context-window, kompaktiert lange Aufgaben nicht, sie brechen am Serverlimit ab. \
                 Abhilfe: ⚙ → Sprachmodell-Verbindung → Kontextgröße eintragen.",
                self.base_url, self.model
            )
        }
    }
}

/// Ask an own OpenAI-compatible server about the model. No context size set: take
/// the server's, so aar shortens long conversations in time (without a size it
/// never does, and the server rejects them at its limit). The last value says
/// whether the model sees images; aar would guess from the model's name.
/// `detect` = `llm_config::detect_server` (replaced in tests).
fn with_server_facts(
    settings: &Settings,
    profiles: &[String],
    detect: impl Fn(&str, &str, &str, &str) -> ServerFacts,
) -> (Settings, Option<ServerContext>, Option<bool>) {
    let mut s = settings.clone();
    let Some((kind, base_url, model, key)) = s.direct_connection(profiles) else { return (s, None, None) };
    if !crate::llm_config::asks_server(&kind, &base_url) {
        return (s, None, None);
    }
    let ServerFacts { context: size, vision } = detect(&kind, &base_url, &key, &model);
    if s.context_window > 0 {
        return (s, None, vision);
    }
    s.context_window = u32::try_from(size).unwrap_or(u32::MAX);
    let probe = ServerContext { kind, base_url: base_url.trim().to_string(), model, size };
    (s, Some(probe), vision)
}

impl AgentProcess {
    /// Start (or restart) the agent. Returns the new generation id.
    pub fn start(&self, app: &AppHandle, settings: &Settings) -> Result<u64, String> {
        self.stop();
        // Tool servers removed while the old aar still ran them (files were in use).
        crate::addons::purge_removed(app);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let cwd = settings.resolved_working_dir(app);

        let (mut cmd, program, shown_args, probe, vision) = match settings.foreign_agent() {
            Some(id) => {
                let (program, args) = foreign_launch(app, settings, id)?;
                let mut cmd = crate::platform::command(&program);
                cmd.args(&args)
                    .env("AAR_LAUNCHED_BY", "aar-ui")
                    // npm adapters fetch over HTTPS (company proxies with their own CA).
                    .env("NODE_USE_SYSTEM_CA", "1");
                (cmd, program, args, None, None)
            }
            None => {
                let (program, prefix) = resolve_agent(app, &settings.agent_command)?;
                let profiles: Vec<String> = crate::llm_config::read_aar_config(&settings.aar_config_file(app))
                    .profiles
                    .into_iter()
                    .map(|p| p.key)
                    .collect();
                let (settings, probe, vision) = with_server_facts(settings, &profiles, crate::llm_config::detect_server);
                let mut cmd = Self::aar_command(app, &settings, &program, &prefix, &profiles);
                if let Some(sees) = vision {
                    // Not a flag: an own older aar would refuse to start with it.
                    cmd.env("AAR_VISION", if sees { "1" } else { "0" });
                }
                let shown = prefix.iter().chain(settings.effective_args().iter()).cloned().collect();
                (cmd, program, shown, probe, vision)
            }
        };
        *self.server_context.lock().unwrap() = probe.clone();
        cmd.current_dir(&cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        if let Some(path) = log_path(app) {
            self.log.open(&path);
        }
        self.log.line(&format!(
            "=== Aar Desktop {}: Agent starten: {} {} (Ordner {})",
            app.package_info().version,
            program.display(),
            shown_args.join(" "),
            cwd.display()
        ));
        if let Some(probe) = &probe {
            self.log.line(&probe.log_line());
        }
        if let Some(sees) = vision {
            self.log.line(&format!("=== Bilder laut Server: {}", if sees { "ja (AAR_VISION=1)" } else { "nein (AAR_VISION=0)" }));
        }
        self.spawn(app, cmd, &program, generation)
    }

    /// Context size the last aar start got from an own OpenAI-compatible server
    /// (None = not asked: size set, profile, cloud, Ollama or another agent).
    pub fn server_context(&self) -> Option<ServerContext> {
        self.server_context.lock().unwrap().clone()
    }

    /// aar with the widget's flags and environment (provider, rules, extensions).
    fn aar_command(
        app: &AppHandle,
        settings: &Settings,
        program: &Path,
        prefix: &[String],
        profiles: &[String],
    ) -> std::process::Command {
        let bundled = prefix.first().map(String::as_str) == Some("-m");
        let mut cmd = crate::platform::command(program);
        cmd.args(prefix).args(settings.effective_args());
        // Bundled runtime: never pick up packages from the user's own Python. An own
        // aar may live in the user site (`pip install --user`) and needs it.
        if bundled {
            cmd.env("PYTHONNOUSERSITE", "1");
        }
        // Safe settings whatever ~/.aar/config.json says (aar >= 0.5.4): no OS sandbox
        // that relabels folders, approvals for writes/commands, built-in deny lists.
        // Experts can let the config's own safety settings apply (⚙ → Advanced).
        if !settings.config_safety {
            cmd.env("AAR_SAFETY_PROFILE", "desktop");
        }
        cmd.env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("AAR_LAUNCHED_BY", "aar-ui")
            // aar works in Documents\Aar; its file tools may still use the user's folders.
            .env("AAR_EXTRA_ALLOWED_PATHS", extra_allowed_paths(settings))
            // Extensions switched off in the settings (aar >= disabled_extensions).
            .env("AAR_DISABLED_EXTENSIONS", settings.disabled_extensions.join(","));

        // Cloud provider chosen in the settings: its API key (aar reads it from the environment).
        if let Some((var, key)) = settings.api_key_env(profiles) {
            cmd.env(var, key);
        }
        // Desktop rules (who Aar is for office users, the user's folders) instead of
        // the CLI's coding-agent rules in ~/.aar/rules.md.
        for (var, value) in crate::rules::agent_env(app) {
            cmd.env(var, value);
        }

        if let Some(dir) = crate::addons::ext_dir(app) {
            // Bundled runtime: aar_desktop.boot adds it. Own Python: via PYTHONPATH.
            if !bundled {
                let rest = std::env::var_os("PYTHONPATH");
                let mut parts = prefix_site_dirs(&dir);
                if let Some(r) = rest {
                    parts.extend(std::env::split_paths(&r));
                }
                if let Ok(p) = std::env::join_paths(parts) {
                    cmd.env("PYTHONPATH", p);
                }
            }
            cmd.env(crate::addons::EXT_DIR_ENV, dir);
        }
        cmd
    }

    fn spawn(&self, app: &AppHandle, mut cmd: std::process::Command, program: &Path, generation: u64) -> Result<u64, String> {
        let mut child = cmd.spawn().map_err(|e| {
            let msg = trf!(
                "Konnte '{}' nicht starten: {e}",
                "Could not start '{}': {e}",
                "无法启动“{}”：{e}",
                program.display()
            );
            self.log.line(&msg);
            msg
        })?;

        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let child = Arc::new(Mutex::new(child));

        *self.stdin.lock().unwrap() = Some(stdin);
        *self.child.lock().unwrap() = Some(child.clone());
        self.stderr_tail.lock().unwrap().clear();

        // stderr -> ring buffer (shown to the user when the agent dies).
        let tail = self.stderr_tail.clone();
        let total = self.stderr_total.clone();
        let log = self.log.clone();
        thread::spawn(move || {
            // Bytes, not lines(): tool servers share aar's stderr and may write in a
            // Windows code page; a strict UTF-8 reader would stop here, the pipe would
            // fill up and aar would hang at its next log line.
            for raw in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&raw).trim_end_matches('\r').to_string();
                log.line(&line);
                let mut t = tail.lock().unwrap();
                if t.len() >= STDERR_TAIL {
                    t.pop_front();
                }
                t.push_back(line);
                total.fetch_add(1, Ordering::SeqCst);
            }
        });

        // stdout -> webview, then report the exit.
        let app = app.clone();
        let tail = self.stderr_tail.clone();
        let log = self.log.clone();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim().to_string();
                if line.is_empty() {
                    continue;
                }
                let _ = app.emit("agent://message", MessagePayload { generation, line });
            }
            // Poll instead of a blocking wait() so stop() can still take the lock and kill.
            let code = loop {
                match child.lock().unwrap().try_wait() {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => {}
                    Err(_) => break None,
                }
                thread::sleep(std::time::Duration::from_millis(100));
            };
            let stderr = {
                let t = tail.lock().unwrap();
                t.iter().rev().take(20).rev().cloned().collect::<Vec<_>>().join("\n")
            };
            log.line(&format!("=== Agent beendet (Code {})", code.map_or("?".into(), |c| c.to_string())));
            let _ = app.emit("agent://exit", ExitPayload { generation, code, stderr });
        });

        Ok(generation)
    }

    pub fn send(&self, line: &str) -> Result<(), String> {
        let mut guard = self.stdin.lock().unwrap();
        let stdin = guard
            .as_mut()
            .ok_or_else(|| crate::i18n::tr("Agent läuft nicht", "The agent is not running", "代理未运行").to_string())?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| trf!("Senden fehlgeschlagen: {e}", "Sending failed: {e}", "发送失败：{e}"))
    }

    pub fn stop(&self) {
        // Closing stdin lets aar shut down cleanly (saves running sessions, stops
        // its tool servers); kill only if it is still running after a grace period.
        self.stdin.lock().unwrap().take();
        let Some(child) = self.child.lock().unwrap().take() else { return };
        let deadline = std::time::Instant::now() + STOP_GRACE;
        loop {
            match child.lock() {
                Ok(mut c) => match c.try_wait() {
                    Ok(None) => {}
                    _ => return,
                },
                Err(_) => return,
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
        if let Ok(mut c) = child.lock() {
            // With its children: an agent behind a `.cmd` shim or a launcher.
            crate::platform::kill_tree(&mut c);
        };
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Number of stderr lines read so far (a mark for `stderr_since`).
    pub fn stderr_mark(&self) -> u64 {
        let _tail = self.stderr_tail.lock().unwrap();
        self.stderr_total.load(Ordering::SeqCst)
    }

    /// stderr lines written after `mark` (as far as the rolling tail still has them).
    pub fn stderr_since(&self, mark: u64) -> String {
        let t = self.stderr_tail.lock().unwrap();
        lines_since(&t, self.stderr_total.load(Ordering::SeqCst), mark)
    }
}

fn lines_since(tail: &VecDeque<String>, total: u64, mark: u64) -> String {
    let n = (total.saturating_sub(mark) as usize).min(tail.len());
    tail.iter().skip(tail.len() - n).cloned().collect::<Vec<_>>().join("\n")
}

/// The user's folders aar's file tools may use besides its working folder
/// (`AAR_EXTRA_ALLOWED_PATHS`, separated like PATH): Desktop, Documents,
/// Downloads, Pictures and the photo folders.
fn extra_allowed_paths(settings: &Settings) -> std::ffi::OsString {
    let f = crate::rules::known_folders();
    let mut list = vec![f.desktop, f.documents, f.downloads, f.pictures];
    list.extend(settings.photo_folders.iter().filter(|p| !p.trim().is_empty()).map(PathBuf::from));
    list.dedup();
    std::env::join_paths(list).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_settings() -> Settings {
        Settings {
            provider: "openai".into(),
            base_url: "http://127.0.0.1:8085/v1".into(),
            model: "qwen4-35b-a3b".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn server_context_goes_on_the_command_line() {
        let asked = std::cell::RefCell::new(vec![]);
        let detect = |kind: &str, url: &str, _key: &str, model: &str| {
            asked.borrow_mut().push(format!("{kind} {url} {model}"));
            ServerFacts { context: 65536, vision: Some(true) }
        };
        let (s, probe, vision) = with_server_facts(&engine_settings(), &["qwen4-engine".into()], detect);
        assert_eq!(*asked.borrow(), ["openai http://127.0.0.1:8085/v1 qwen4-35b-a3b"]);
        let args = s.effective_args();
        let at = args.iter().position(|a| a == "--context-window").expect("--context-window");
        assert_eq!(args[at + 1], "65536");
        let probe = probe.unwrap();
        assert_eq!((probe.size, vision), (65536, Some(true)));
        assert!(probe.log_line().contains("65536"), "{}", probe.log_line());

        // The size typed in the settings wins; the server still says whether the model sees images.
        let typed = Settings { context_window: 32768, ..engine_settings() };
        let (s, probe, vision) = with_server_facts(&typed, &[], detect);
        assert!(probe.is_none());
        assert_eq!(vision, Some(true));
        assert!(s.effective_args().windows(2).any(|w| w == ["--context-window", "32768"]));
    }

    #[test]
    fn unknown_server_context_is_logged_and_kept_for_the_settings() {
        let (s, probe, vision) =
            with_server_facts(&engine_settings(), &[], |_: &str, _: &str, _: &str, _: &str| ServerFacts::default());
        assert_eq!(vision, None, "aar decides itself");
        assert!(!s.effective_args().iter().any(|a| a == "--context-window"));
        let probe = probe.expect("asked the server");
        assert_eq!(probe.size, 0);
        assert_eq!(probe.base_url, "http://127.0.0.1:8085/v1");
        let line = probe.log_line();
        assert!(line.contains("http://127.0.0.1:8085/v1") && line.contains("Kontextgröße eintragen"), "{line}");
        let json = serde_json::to_value(&probe).unwrap();
        assert_eq!(json["baseUrl"], "http://127.0.0.1:8085/v1");
        assert_eq!(json["size"], 0);
    }

    #[test]
    fn server_context_only_for_own_openai_compatible_servers() {
        let never = |_: &str, _: &str, _: &str, _: &str| -> ServerFacts { panic!("asked") };
        // A profile of the aar config brings its own size.
        let profile = Settings { provider: "qwen4-engine".into(), ..Settings::default() };
        assert!(with_server_facts(&profile, &["qwen4-engine".into()], never).1.is_none());
        // Ollama, OpenAI's own service, the config's default profile.
        let ollama = Settings { provider: "ollama".into(), base_url: "http://localhost:11434".into(), ..Settings::default() };
        assert!(with_server_facts(&ollama, &[], never).1.is_none());
        let cloud = Settings { provider: "openai".into(), ..Settings::default() };
        assert!(with_server_facts(&cloud, &[], never).1.is_none());
        assert!(with_server_facts(&Settings::default(), &[], never).1.is_none());
    }

    #[test]
    fn stderr_since_a_mark_even_with_a_full_tail() {
        let tail: VecDeque<String> = (5..10).map(|i| format!("l{i}")).collect(); // 10 lines read, 5 kept
        assert_eq!(lines_since(&tail, 10, 8), "l8\nl9");
        assert_eq!(lines_since(&tail, 10, 10), "");
        assert_eq!(lines_since(&tail, 10, 2), "l5\nl6\nl7\nl8\nl9", "older lines are gone");
        assert_eq!(lines_since(&tail, 10, 12), "", "mark from the future");
    }

    #[test]
    fn node_servers_start_their_bin_with_placeholders() {
        let base = std::env::temp_dir().join(format!("aar-ui-node-{}", std::process::id()));
        let dirs = McpDirs {
            root: base.join("mcp"),
            state: base.join("mcp-data"),
            node: base.join("node"),
            browsers: crate::addons::Browsers { edge: Some("C:/Edge/msedge.exe".into()), chrome: None },
        };
        let server_dir = dirs.root.join("browser");
        std::fs::create_dir_all(server_dir.join("pkg")).unwrap();
        std::fs::write(server_dir.join("pkg").join("cli.js"), "x").unwrap();
        std::fs::write(server_dir.join("launch.json"), r#"{"bin": "pkg/cli.js"}"#).unwrap();
        let node = dirs.node_exe();
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        std::fs::write(&node, "x").unwrap();

        let server = |id: &str| UserMcpServer {
            id: id.into(),
            kind: "node".into(),
            enabled: true,
            args: vec!["--executablePath".into(), "{edge}".into(), "--chrome={chrome}".into()],
            env: vec![crate::settings::KeyValue { name: "MEMORY_FILE_PATH".into(), value: "{state}/m.jsonl".into() }],
            ..Default::default()
        };
        // "missing" is not installed (no launch.json) -> left out.
        let out = user_mcp_servers(None, &dirs, &[server("browser"), server("missing")]);
        assert_eq!(out.len(), 1);
        let AcpMcpServer::Stdio(s) = &out[0] else { panic!("stdio expected") };
        assert_eq!(s.command, node.to_string_lossy());
        assert!(s.args[0].ends_with("cli.js"));
        assert_eq!(s.args[1..], ["--executablePath", "C:/Edge/msedge.exe", "--chrome={chrome}"]);
        assert!(s.env[0].value.starts_with(&dirs.state.join("browser").to_string_lossy().into_owned()));
        assert!(dirs.state.join("browser").is_dir(), "{{state}} dir is created");
        // Both separators after {state} become this system's separator (a file inside the dir).
        let want = dirs.state.join("memory").join("memory.jsonl").to_string_lossy().into_owned();
        assert_eq!(dirs.expand("memory", "{state}\\memory.jsonl"), want);
        assert_eq!(dirs.expand("memory", "{state}/memory.jsonl"), want);
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn reads_the_version_of_the_bundled_aar() {
        let base = std::env::temp_dir().join(format!("aar-ui-origin-{}", std::process::id()));
        let exe = base.join("python").join(if cfg!(windows) { "python.exe" } else { "bin/python3" });
        for site in ["Lib/site-packages", "lib/python3.13/site-packages"] {
            std::fs::remove_dir_all(&base).ok();
            let site = base.join("python").join(site);
            std::fs::create_dir_all(site.join("aar_agent-0.5.6.dist-info")).unwrap();
            std::fs::create_dir_all(site.join("anthropic-2.22.0.dist-info")).unwrap();
            assert_eq!(bundled_aar_version(&base), None, "no python, no runtime");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, b"x").unwrap();
            assert_eq!(bundled_aar_version(&base).as_deref(), Some("0.5.6"));
        }
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn resolves_programs() {
        let dir = std::env::temp_dir().join(format!("aar-ui-resolve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) { "fakeagent.exe" } else { "fakeagent" };
        let file = dir.join(name);
        std::fs::write(&file, b"x").unwrap();

        // Absolute path: used as-is when it exists.
        assert_eq!(resolve_program(file.to_str().unwrap()).unwrap(), file);
        assert!(resolve_program(dir.join("missing").to_str().unwrap()).is_err());

        // Bare name: found via PATH.
        let old = std::env::var_os("PATH");
        std::env::set_var("PATH", &dir);
        let found = resolve_program("fakeagent");
        let missing = resolve_program("definitely-not-here");
        if let Some(p) = old {
            std::env::set_var("PATH", p);
        }
        assert_eq!(found.unwrap(), file);
        assert!(missing.unwrap_err().contains("nicht gefunden"));
        std::fs::remove_dir_all(dir).ok();
    }
}
