//! Read-only helpers around the aar LLM configuration:
//! list the provider profiles from the aar config file and check whether a
//! model server is reachable. The widget never writes the aar config.

use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use crate::i18n::tr;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Key in `providers` (what `--provider` expects).
    pub key: String,
    /// Provider type (ollama, anthropic, openai, generic, …).
    pub kind: String,
    pub model: String,
    pub base_url: String,
    /// Context size in tokens (`context_window`, else Ollama's `extra.num_ctx`; 0 = unknown).
    pub context_window: u64,
    /// Key of the profile (for the photo search; never sent to the frontend).
    #[serde(skip)]
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AarConfigInfo {
    pub path: String,
    pub found: bool,
    pub error: Option<String>,
    /// Profile key used when no `--provider` is given (empty if inline/unknown).
    pub default_profile: String,
    /// Inline default provider (when `provider` is an object, not a key).
    pub default_inline: Option<Profile>,
    pub profiles: Vec<Profile>,
    /// Top-level `context_window` (used when a profile has none; 0 = unset).
    pub context_window: u64,
    /// Safety settings of the (CLI-shared) config that aar's desktop profile
    /// overrides for the widget: `sandbox:<mode>`, `approve-writes`,
    /// `approve-execute`, `deny-lists`.
    pub safety_overrides: Vec<String>,
}

/// Safety settings the widget's `AAR_SAFETY_PROFILE=desktop` does not apply
/// (mirrors aar `agent/safety/profile.py`).
pub fn safety_overrides(json: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(safety) = json.get("safety") else { return out };
    if let Some(mode) = safety.pointer("/sandbox/mode").and_then(Value::as_str) {
        if mode != "local" {
            out.push(format!("sandbox:{mode}"));
        }
    }
    if safety.get("require_approval_for_writes") == Some(&Value::Bool(false)) {
        out.push("approve-writes".into());
    }
    if safety.get("require_approval_for_execute") == Some(&Value::Bool(false)) {
        out.push("approve-execute".into());
    }
    let lists = ["denied_paths", "denied_commands", "denied_command_patterns", "denied_powershell_patterns"];
    if lists.iter().any(|k| safety.get(*k).is_some_and(Value::is_array))
        || safety.pointer("/sandbox/env_denylist_patterns").is_some_and(Value::is_array)
    {
        out.push("deny-lists".into());
    }
    out
}

fn profile_from(key: &str, v: &Value) -> Profile {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let context_window = v
        .get("context_window")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .or_else(|| v.get("extra").and_then(|e| e.get("num_ctx")).and_then(Value::as_u64))
        .unwrap_or(0);
    Profile { key: key.to_string(), kind: s("name"), model: s("model"), base_url: s("base_url"), context_window, api_key: s("api_key") }
}

pub fn read_aar_config(path: &Path) -> AarConfigInfo {
    let mut info = AarConfigInfo { path: path.to_string_lossy().into_owned(), ..Default::default() };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            info.error = Some(trf!(
                "Konfiguration nicht lesbar: {e}",
                "Cannot read the configuration: {e}",
                "无法读取配置：{e}"
            ));
            return info;
        }
    };
    info.found = true;
    let json: Value = match serde_json::from_str(&text) {
        Ok(j) => j,
        Err(e) => {
            info.error = Some(trf!(
                "Konfiguration ist kein gültiges JSON: {e}",
                "The configuration is not valid JSON: {e}",
                "配置不是有效的 JSON：{e}"
            ));
            return info;
        }
    };
    if let Some(map) = json.get("providers").and_then(Value::as_object) {
        info.profiles = map.iter().map(|(k, v)| profile_from(k, v)).collect();
    }
    info.context_window = json.get("context_window").and_then(Value::as_u64).unwrap_or(0);
    info.safety_overrides = safety_overrides(&json);
    match json.get("provider") {
        Some(Value::String(key)) => info.default_profile = key.clone(),
        Some(obj @ Value::Object(_)) => info.default_inline = Some(profile_from("", obj)),
        _ => {}
    }
    info
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EndpointCheck {
    pub reachable: bool,
    pub message: String,
    /// Models reported by an Ollama server (`/api/tags`), if available.
    pub models: Vec<String>,
    /// Context size the server reports for the model (tokens; 0 = unknown).
    pub context_window: u64,
}

/// Where a model server runs, as far as its address tells.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerPlace {
    /// This computer.
    Pc,
    /// Another computer in the user's own network.
    Network,
    Internet,
}

pub fn server_place(url: &str) -> ServerPlace {
    let Ok((_, host, _)) = parse_url(url) else { return ServerPlace::Internet };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let local = |yes: bool| if yes { ServerPlace::Network } else { ServerPlace::Internet };
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) if ip.is_loopback() || ip.is_unspecified() => ServerPlace::Pc,
        Ok(std::net::IpAddr::V4(ip)) => local(ip.is_private() || ip.is_link_local()),
        // fc00::/7 (own network) and fe80::/10 (this link)
        Ok(std::net::IpAddr::V6(ip)) => local(ip.segments()[0] & 0xfe00 == 0xfc00 || ip.segments()[0] & 0xffc0 == 0xfe80),
        Err(_) if host == "localhost" || host.ends_with(".localhost") => ServerPlace::Pc,
        Err(_) => local(!host.contains('.') || [".local", ".lan", ".home.arpa", ".fritz.box"].iter().any(|s| host.ends_with(s))),
    }
}

/// Do two addresses lead to the same computer (whatever the port)?
pub fn same_machine(a: &str, b: &str) -> bool {
    match (server_place(a), server_place(b)) {
        (ServerPlace::Pc, ServerPlace::Pc) => true,
        (x, y) => x == y && matches!((parse_url(a), parse_url(b)), (Ok(a), Ok(b)) if a.1.eq_ignore_ascii_case(&b.1)),
    }
}

/// Split `http://host:port/path` into (scheme, host, port).
fn parse_url(url: &str) -> Result<(String, String, u16), String> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("http".to_string(), url),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    if authority.is_empty() {
        return Err(tr("Keine Adresse angegeben", "No address given", "未填写地址").into());
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    // IPv6 literal: [::1]:11434
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let (h, after) = stripped
            .split_once(']')
            .ok_or(tr("Ungültige IPv6-Adresse", "Invalid IPv6 address", "无效的 IPv6 地址"))?;
        let port = after
            .strip_prefix(':')
            .map(str::parse)
            .transpose()
            .map_err(|_| tr("Ungültiger Port", "Invalid port", "无效的端口"))?;
        (h.to_string(), port.unwrap_or(default_port))
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (
            h.to_string(),
            p.parse().map_err(|_| trf!("Ungültiger Port '{p}'", "Invalid port '{p}'", "无效的端口“{p}”"))?,
        )
    } else {
        (authority.to_string(), default_port)
    };
    Ok((scheme, host, port))
}

pub fn check_endpoint(url: &str) -> EndpointCheck {
    let fail = |m: String| EndpointCheck { reachable: false, message: m, ..Default::default() };
    let (scheme, host, port) = match parse_url(url) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let addrs: Vec<_> = match (host.as_str(), port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(e) => {
            return fail(trf!(
                "Adresse {host} nicht auflösbar: {e}",
                "Cannot resolve the address {host}: {e}",
                "无法解析地址 {host}：{e}"
            ))
        }
    };
    let timeout = Duration::from_secs(3);
    let Some(mut stream) = addrs.iter().find_map(|a| TcpStream::connect_timeout(a, timeout).ok()) else {
        return fail(trf!(
            "{host}:{port} ist nicht erreichbar (läuft der Server?)",
            "{host}:{port} cannot be reached (is the server running?)",
            "无法连接 {host}:{port}（服务器在运行吗？）"
        ));
    };

    let mut result = EndpointCheck {
        reachable: true,
        message: trf!("{host}:{port} ist erreichbar", "{host}:{port} is reachable", "{host}:{port} 可以连接"),
        ..Default::default()
    };

    // Plain HTTP: ask an Ollama server which models it has.
    if scheme == "http" {
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let req = format!("GET /api/tags HTTP/1.0\r\nHost: {host}:{port}\r\nAccept: application/json\r\n\r\n");
        if stream.write_all(req.as_bytes()).is_ok() {
            let mut buf = Vec::new();
            let _ = stream.take(4 * 1024 * 1024).read_to_end(&mut buf);
            let text = String::from_utf8_lossy(&buf);
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                if head.starts_with("HTTP/1.") && head.split_whitespace().nth(1) == Some("200") {
                    if let Ok(json) = serde_json::from_str::<Value>(body) {
                        if let Some(models) = json.get("models").and_then(Value::as_array) {
                            result.models = models
                                .iter()
                                .filter_map(|m| m.get("name").and_then(Value::as_str).map(String::from))
                                .collect();
                            result.message = trf!(
                                "Ollama auf {host}:{port} erreichbar",
                                "Ollama reachable at {host}:{port}",
                                "已连接到 {host}:{port} 上的 Ollama"
                            );
                        }
                    }
                }
            }
        }
    }
    result
}

/// Provider types the settings offer besides the profiles of the aar config.
pub const CLOUD_KINDS: [&str; 4] = ["anthropic", "openai", "gemini", "generic"];

/// Environment variable aar (or its provider) reads the API key from.
pub fn api_key_env(kind: &str) -> Option<&'static str> {
    match kind {
        "anthropic" => Some("ANTHROPIC_API_KEY"),
        "openai" => Some("OPENAI_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        "generic" => Some("GENERIC_API_KEY"),
        _ => None,
    }
}

/// Chat endpoint for aar's `generic` provider, which posts to the address as is:
/// an OpenAI-style base address (`…/v1`, as servers document it) gets
/// `/chat/completions`; anything else (full endpoint, company gateway) stays.
pub fn generic_chat_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let last = base.rsplit('/').next().unwrap_or_default();
    let version = last.len() > 1 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit());
    if version && base.contains("://") {
        format!("{base}/chat/completions")
    } else {
        base.to_string()
    }
}

/// Address handed to aar (`--base-url`): `generic` needs the chat endpoint, the
/// OpenAI SDK appends `/chat/completions` itself (so it must not be there twice).
pub fn agent_base_url(kind: &str, base_url: &str) -> String {
    match kind.trim() {
        "generic" => generic_chat_url(base_url),
        "openai" => {
            let base = base_url.trim().trim_end_matches('/');
            base.strip_suffix("/chat/completions").unwrap_or(base).to_string()
        }
        _ => base_url.trim().to_string(),
    }
}

/// Build the `:generateContent` URL for a custom Gemini HTTP gateway,
/// matching `aar/agent/providers/gemini.py`.
fn gemini_generate_url(base_url: &str) -> String {
    let mut base = base_url.trim().trim_end_matches('/');
    for suffix in [":generateContent", ":streamGenerateContent", ":streamGenerateContentSse"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped;
            break;
        }
    }
    format!("{base}:generateContent")
}

/// Request that lists the models of a cloud provider (checks the key as well).
fn models_request(kind: &str, base_url: &str, key: &str) -> Result<(String, Vec<(&'static str, String)>), String> {
    let base = base_url.trim().trim_end_matches('/');
    Ok(match kind {
        "anthropic" => {
            let root = if base.is_empty() {
                "https://api.anthropic.com"
            } else {
                base.strip_suffix("/v1").unwrap_or(base)
            };
            (
                format!("{root}/v1/models?limit=100"),
                vec![("x-api-key", key.to_string()), ("anthropic-version", "2023-06-01".into())],
            )
        }
        "openai" => {
            let root = base.strip_suffix("/chat/completions").unwrap_or(base);
            (
                format!("{}/models", if root.is_empty() { "https://api.openai.com/v1" } else { root }),
                vec![("authorization", format!("Bearer {key}"))],
            )
        }
        "generic" => {
            if base.is_empty() {
                return Err(tr("Bitte die Server-Adresse eintragen.", "Please enter the server address.", "请填写服务器地址。").into());
            }
            // aar's generic provider takes the full chat endpoint; some servers expose /models next to it.
            let root = base.strip_suffix("/chat/completions").unwrap_or(base);
            (
                format!("{root}/models"),
                vec![("authorization", format!("Bearer {key}")), ("api-key", key.to_string())],
            )
        }
        "gemini" => (
            "https://generativelanguage.googleapis.com/v1beta/models?pageSize=200".into(),
            vec![("x-goog-api-key", key.to_string())],
        ),
        _ => return Err(trf!("Unbekannter Anbieter {kind}", "Unknown provider {kind}", "未知的提供方 {kind}")),
    })
}

fn connected_ok(models: Vec<String>) -> EndpointCheck {
    let message = if models.is_empty() {
        tr(
            "Verbunden – der Schlüssel funktioniert.",
            "Connected – the key works.",
            "已连接 – 密钥有效。",
        )
        .into()
    } else {
        trf!(
            "Verbunden – der Schlüssel funktioniert ({} Modelle).",
            "Connected – the key works ({} models).",
            "已连接 – 密钥有效（{} 个模型）。",
            models.len()
        )
    };
    EndpointCheck { reachable: true, message, models, context_window: 0 }
}

fn map_provider_error(kind: &str, url: &str, err: ureq::Error) -> EndpointCheck {
    let fail = |m: String| EndpointCheck { reachable: false, message: m, ..Default::default() };
    match err {
        ureq::Error::Status(401 | 403, _) => fail(
            tr(
                "Der API-Schlüssel wurde abgelehnt. Bitte prüfe ihn.",
                "The API key was rejected. Please check it.",
                "API 密钥被拒绝，请检查。",
            )
            .into(),
        ),
        ureq::Error::Status(400, r) if kind == "gemini" => {
            // Gemini answers an invalid key with 400 API_KEY_INVALID.
            let body = r.into_string().unwrap_or_default();
            fail(if body.contains("API_KEY_INVALID") {
                tr("Der API-Schlüssel wurde abgelehnt. Bitte prüfe ihn.", "The API key was rejected. Please check it.", "API 密钥被拒绝，请检查。").into()
            } else {
                format!("HTTP 400: {}", body.chars().take(200).collect::<String>())
            })
        }
        ureq::Error::Status(code, _) => fail(trf!(
            "Der Server antwortet mit Fehler {code} ({url}).",
            "The server answered with error {code} ({url}).",
            "服务器返回错误 {code}（{url}）。"
        )),
        e => fail(trf!("Keine Verbindung: {e}", "No connection: {e}", "无法连接：{e}")),
    }
}

/// Probe a single-model custom Gemini HTTP gateway via `:generateContent`
/// (aar uses `api-key` header in HTTP mode and these gateways have no `/models`).
fn check_custom_gemini(agent: &ureq::Agent, base_url: &str, key: &str) -> EndpointCheck {
    let url = gemini_generate_url(base_url);
    let body = serde_json::json!({
        "contents": [{ "role": "user", "parts": [{ "text": "ping" }] }],
        "generationConfig": { "maxOutputTokens": 1 }
    });
    match agent.post(&url).set("api-key", key).send_json(body) {
        Ok(_) => connected_ok(vec![]),
        Err(e) => map_provider_error("gemini", &url, e),
    }
}

/// Probe the chat endpoint aar's `generic` provider will post to (a model list
/// alone does not prove the address: `…/v1/models` works while `…/v1` is a 404).
fn check_generic_post(agent: &ureq::Agent, base_url: &str, key: &str, model: &str) -> Result<(), EndpointCheck> {
    let url = generic_chat_url(base_url);
    let mut body = serde_json::json!({
        "messages": [{ "role": "user", "content": "ping" }],
        "max_completion_tokens": 1
    });
    if !model.trim().is_empty() {
        body["model"] = Value::String(model.trim().to_string());
    }
    match agent
        .post(&url)
        .set("api-key", key)
        .set("authorization", &format!("Bearer {key}"))
        .send_json(body)
    {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(404 | 405, _)) => Err(EndpointCheck {
            reachable: false,
            message: trf!(
                "Unter {url} gibt es keinen Chat-Endpunkt. Die Adresse endet meist auf /v1 oder /v1/chat/completions.",
                "There is no chat endpoint at {url}. The address usually ends in /v1 or /v1/chat/completions.",
                "{url} 下没有聊天接口。地址通常以 /v1 或 /v1/chat/completions 结尾。"
            ),
            ..Default::default()
        }),
        Err(e) => Err(map_provider_error("generic", &url, e)),
    }
}

/// Context size in a model entry of a model list: vLLM and similar servers
/// (`max_model_len`), OpenRouter (`context_length`), LM Studio, Groq, Mistral,
/// Anthropic, Gemini (`inputTokenLimit`).
fn entry_context(m: &Value) -> u64 {
    const KEYS: [&str; 7] = [
        "loaded_context_length",
        "max_model_len",
        "context_length",
        "context_window",
        "max_context_length",
        "max_input_tokens",
        "inputTokenLimit",
    ];
    KEYS.iter()
        .find_map(|k| m.get(*k).and_then(Value::as_u64).filter(|n| *n > 0))
        .or_else(|| m.pointer("/top_provider/context_length").and_then(Value::as_u64))
        .unwrap_or(0)
}

/// Whether a model entry of a model list says that the model sees images (None =
/// it does not say): llama.cpp and OpenRouter (`architecture.input_modalities`),
/// Mistral (`capabilities.vision`), LM Studio (`type`: `vlm` / `llm`).
fn entry_vision(m: &Value) -> Option<bool> {
    let has = |v: &Value, names: &[&str]| {
        v.as_array().map(|a| a.iter().filter_map(Value::as_str).any(|x| names.contains(&x)))
    };
    if let Some(sees) = m.pointer("/architecture/input_modalities").and_then(|v| has(v, &["image"])) {
        return Some(sees);
    }
    if let Some(caps) = m.get("capabilities") {
        if let Some(sees) = caps.get("vision").and_then(Value::as_bool) {
            return Some(sees);
        }
        // A list without it proves nothing: servers name different things there.
        if has(caps, &["vision", "multimodal"]) == Some(true) {
            return Some(true);
        }
    }
    match m.get("type").and_then(Value::as_str) {
        Some("vlm") => Some(true),
        Some("llm") => Some(false),
        _ => None,
    }
}

/// Entry of `model` in a model list (the only model when none is given).
fn list_entry<'a>(json: &'a Value, model: &str) -> Option<&'a Value> {
    let list = json.get("data").or_else(|| json.get("models")).and_then(Value::as_array)?;
    let id = |m: &Value| {
        m.get("id")
            .or_else(|| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim_start_matches("models/")
            .to_string()
    };
    let model = model.trim();
    if model.is_empty() {
        (list.len() == 1).then(|| &list[0])
    } else {
        list.iter().find(|m| id(m) == model)
    }
}

/// What an OpenAI-compatible server says about a model.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ServerFacts {
    /// Context size in tokens (0 = unknown).
    pub context: u64,
    /// Whether the model sees images (None = the server does not say).
    pub vision: Option<bool>,
}

impl ServerFacts {
    fn from_list(json: &Value, model: &str) -> Self {
        list_entry(json, model).map_or(Self::default(), |m| Self { context: entry_context(m), vision: entry_vision(m) })
    }

    fn complete(&self) -> bool {
        self.context > 0 && self.vision.is_some()
    }

    /// Keep what is known, take the rest from `other`.
    fn or(self, other: Self) -> Self {
        Self { context: if self.context > 0 { self.context } else { other.context }, vision: self.vision.or(other.vision) }
    }
}

/// `scheme://host:port` of an address.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().filter(|a| !a.is_empty())?;
    Some(format!("{scheme}://{authority}"))
}

/// Local servers whose OpenAI model list leaves something out: llama.cpp and
/// Tokenkessel (`/props`: size per slot, `modalities.vision`), LM Studio
/// (`/api/v0/models`).
fn ask_further(agent: &ureq::Agent, base_url: &str, model: &str, known: ServerFacts) -> ServerFacts {
    let mut facts = known;
    if facts.complete() {
        return facts;
    }
    let Some(origin) = origin(base_url) else { return facts };
    let get = |path: &str| -> Option<Value> { agent.get(&format!("{origin}{path}")).call().ok()?.into_json().ok() };
    if let Some(props) = get("/props") {
        facts = facts.or(ServerFacts {
            context: props
                .pointer("/default_generation_settings/n_ctx")
                .or_else(|| props.get("n_ctx"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            vision: props.pointer("/modalities/vision").and_then(Value::as_bool),
        });
    }
    if !facts.complete() {
        if let Some(list) = get("/api/v0/models") {
            facts = facts.or(ServerFacts::from_list(&list, model));
        }
    }
    facts
}

enum ModelsError {
    /// Nothing to ask (no address, unknown provider): message for the user.
    Input(String),
    /// The request failed (URL, error).
    Http(String, ureq::Error),
}

/// GET the model list of a provider.
fn fetch_models(agent: &ureq::Agent, kind: &str, base_url: &str, key: &str) -> Result<Value, ModelsError> {
    let (url, headers) = models_request(kind, base_url, key).map_err(ModelsError::Input)?;
    let mut req = agent.get(&url);
    for (name, value) in &headers {
        req = req.set(name, value);
    }
    match req.call() {
        Ok(resp) => Ok(resp.into_json().unwrap_or(Value::Null)),
        Err(e) => Err(ModelsError::Http(url, e)),
    }
}

/// aar's `openai` provider talks to an own server without a key (aar >= 469b509
/// sends a placeholder); OpenAI itself and the other providers need one.
pub fn key_optional(kind: &str, base_url: &str) -> bool {
    kind.trim() == "openai" && !base_url.trim().is_empty()
}

/// Connections the widget asks the server about (context size, images): an own
/// OpenAI-compatible server (aar knows cloud models and asks Ollama itself).
pub fn asks_server(kind: &str, base_url: &str) -> bool {
    matches!(kind.trim(), "openai" | "generic") && !base_url.trim().is_empty()
}

/// What an OpenAI-compatible server (own address) reports about `model`. For
/// aar's start; short timeouts.
pub fn detect_server(kind: &str, base_url: &str, key: &str, model: &str) -> ServerFacts {
    if !asks_server(kind, base_url) {
        return ServerFacts::default();
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(4)).build();
    let Ok(json) = fetch_models(&agent, kind.trim(), base_url, key.trim()) else { return ServerFacts::default() };
    ask_further(&agent, base_url, model, ServerFacts::from_list(&json, model))
}

/// Model ids from a provider's model list (OpenAI/Anthropic `data[].id`,
/// Gemini `models[].name` without `models/`, only those that can chat).
fn model_ids(json: &Value) -> Vec<String> {
    let mut ids: Vec<String> = if let Some(data) = json.get("data").and_then(Value::as_array) {
        data.iter().filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from)).collect()
    } else if let Some(models) = json.get("models").and_then(Value::as_array) {
        models
            .iter()
            .filter(|m| {
                m.get("supportedGenerationMethods")
                    .and_then(Value::as_array)
                    .map_or(true, |a| a.iter().any(|x| x == "generateContent"))
            })
            .filter_map(|m| m.get("name").and_then(Value::as_str))
            .map(|n| n.trim_start_matches("models/").to_string())
            .collect()
    } else {
        vec![]
    };
    ids.dedup();
    ids
}

pub fn check_provider(kind: &str, base_url: &str, key: &str, model: &str) -> EndpointCheck {
    let fail = |m: String| EndpointCheck { reachable: false, message: m, ..Default::default() };
    let key = key.trim();
    if key.is_empty() && !key_optional(kind, base_url) {
        return fail(tr("Bitte den API-Schlüssel eintragen.", "Please enter the API key.", "请填写 API 密钥。").into());
    }
    if kind == "generic" && base_url.trim().is_empty() {
        return fail(tr("Bitte die Server-Adresse eintragen.", "Please enter the server address.", "请填写服务器地址。").into());
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).build();
    // Custom Gemini HTTP gateway (base_url set): aar uses HTTP mode with :generateContent.
    if kind == "gemini" && !base_url.trim().is_empty() {
        return check_custom_gemini(&agent, base_url, key);
    }
    let json = match fetch_models(&agent, kind, base_url, key) {
        Ok(json) => Some(json),
        // Single-model gateways (e.g. company API gateways) have no model list.
        Err(ModelsError::Http(_, ureq::Error::Status(404 | 405, _))) if kind == "generic" => None,
        Err(ModelsError::Input(message)) => return fail(message),
        Err(ModelsError::Http(url, e)) => return map_provider_error(kind, &url, e),
    };
    if kind == "generic" {
        if let Err(problem) = check_generic_post(&agent, base_url, key, model) {
            return problem;
        }
    }
    let Some(json) = json else { return connected_ok(vec![]) };
    let mut result = connected_ok(model_ids(&json));
    if key.is_empty() {
        result.message = trf!(
            "Verbunden – ohne API-Schlüssel ({} Modelle).",
            "Connected – without an API key ({} models).",
            "已连接 – 无需 API 密钥（{} 个模型）。",
            result.models.len()
        );
    }
    let facts = ServerFacts::from_list(&json, model);
    result.context_window = facts.context;
    if result.context_window == 0 && !base_url.trim().is_empty() && matches!(kind, "openai" | "generic") {
        let quick = ureq::AgentBuilder::new().timeout(Duration::from_secs(4)).build();
        result.context_window = ask_further(&quick, base_url, model, facts).context;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safety_overrides_of_cli_config() {
        let none = serde_json::json!({ "provider": "x" });
        assert!(safety_overrides(&none).is_empty());
        let safe = serde_json::json!({ "safety": { "sandbox": { "mode": "local" }, "require_approval_for_writes": true } });
        assert!(safety_overrides(&safe).is_empty());
        let loose = serde_json::json!({ "safety": {
            "sandbox": { "mode": "windows", "env_denylist_patterns": [] },
            "require_approval_for_writes": false,
            "require_approval_for_execute": false,
        } });
        assert_eq!(safety_overrides(&loose), ["sandbox:windows", "approve-writes", "approve-execute", "deny-lists"]);
        let lists = serde_json::json!({ "safety": { "denied_commands": ["x"] } });
        assert_eq!(safety_overrides(&lists), ["deny-lists"]);
    }

    #[test]
    fn server_places() {
        use ServerPlace::*;
        for (url, place) in [
            ("http://localhost:11434", Pc),
            ("http://127.0.0.1:8085/v1", Pc),
            ("http://[::1]:8080", Pc),
            ("http://192.168.1.20:8000/v1", Network),
            ("http://172.19.80.1:11434", Network),
            ("http://[fd00::5]:80", Network),
            ("http://gpu-box:8000/v1", Network),
            ("http://nas.fritz.box/v1", Network),
            ("https://api.openai.com/v1", Internet),
            ("https://8.8.8.8/v1", Internet),
            ("https://127.0.0.1.example.com/v1", Internet),
            ("https://[2001:db8::1]/v1", Internet),
            ("", Internet),
        ] {
            assert_eq!(server_place(url), place, "{url}");
        }
        assert!(same_machine("http://localhost:11434", "http://127.0.0.1:8085/v1"));
        assert!(same_machine("http://gpu-box:8000/v1", "http://GPU-box:11434"));
        assert!(!same_machine("http://gpu-box:8000/v1", "http://127.0.0.1:11434"));
    }

    #[test]
    fn parses_urls() {
        assert_eq!(parse_url("http://localhost:11434").unwrap(), ("http".into(), "localhost".into(), 11434));
        assert_eq!(parse_url("http://127.0.0.1:11435/v1").unwrap(), ("http".into(), "127.0.0.1".into(), 11435));
        assert_eq!(parse_url("https://api.example.com").unwrap(), ("https".into(), "api.example.com".into(), 443));
        assert_eq!(parse_url("localhost:8080").unwrap(), ("http".into(), "localhost".into(), 8080));
        assert_eq!(parse_url("http://[::1]:11434/").unwrap(), ("http".into(), "::1".into(), 11434));
        assert!(parse_url("http://").is_err());
        assert!(parse_url("http://host:abc").is_err());
    }

    #[test]
    fn reads_config_profiles() {
        let dir = std::env::temp_dir().join(format!("aar-ui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(
            &p,
            r#"{"provider":"b","context_window":8192,"providers":{"a":{"name":"ollama","model":"m1","base_url":"http://x:1","extra":{"num_ctx":16384}},
                "b":{"name":"anthropic","model":"claude","base_url":"","context_window":200000}}}"#,
        )
        .unwrap();
        let info = read_aar_config(&p);
        assert!(info.found && info.error.is_none());
        assert_eq!(info.default_profile, "b");
        assert_eq!(info.profiles.len(), 2);
        assert_eq!(info.profiles.iter().find(|x| x.key == "a").unwrap().base_url, "http://x:1");
        assert_eq!(info.profiles.iter().find(|x| x.key == "a").unwrap().context_window, 16384);
        assert_eq!(info.profiles.iter().find(|x| x.key == "b").unwrap().context_window, 200000);
        assert_eq!(info.context_window, 8192);
        let missing = read_aar_config(&dir.join("nope.json"));
        assert!(!missing.found && missing.error.is_some());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn provider_model_lists() {
        let (url, h) = models_request("anthropic", "", "k").unwrap();
        assert_eq!(url, "https://api.anthropic.com/v1/models?limit=100");
        assert!(h.iter().any(|(n, v)| *n == "x-api-key" && v == "k"));
        assert_eq!(models_request("openai", "", "k").unwrap().0, "https://api.openai.com/v1/models");
        assert_eq!(
            models_request("generic", "https://x.example/v1/chat/completions", "k").unwrap().0,
            "https://x.example/v1/models"
        );
        assert!(models_request("generic", "", "k").is_err());
        let openai: Value = serde_json::from_str(r#"{"data":[{"id":"a"},{"id":"b"}]}"#).unwrap();
        assert_eq!(model_ids(&openai), ["a", "b"]);
        let gemini: Value = serde_json::from_str(
            r#"{"models":[{"name":"models/g1","supportedGenerationMethods":["generateContent"]},
                {"name":"models/emb","supportedGenerationMethods":["embedContent"]}]}"#,
        )
        .unwrap();
        assert_eq!(model_ids(&gemini), ["g1"]);
        assert_eq!(
            models_request("anthropic", "https://proxy.example/v1", "k").unwrap().0,
            "https://proxy.example/v1/models?limit=100"
        );
        assert_eq!(
            gemini_generate_url("https://api.example/gemini/flash/"),
            "https://api.example/gemini/flash:generateContent"
        );
        assert_eq!(
            gemini_generate_url("https://api.example/gemini/flash:streamGenerateContentSse"),
            "https://api.example/gemini/flash:generateContent"
        );
        assert!(!check_provider("anthropic", "", " ", "").reachable);
        assert_eq!(api_key_env("gemini"), Some("GEMINI_API_KEY"));
        assert_eq!(api_key_env("ollama"), None);
    }

    #[test]
    fn generic_gets_the_chat_endpoint() {
        assert_eq!(generic_chat_url("http://127.0.0.1:8085/v1/"), "http://127.0.0.1:8085/v1/chat/completions");
        assert_eq!(generic_chat_url("https://api.groq.com/openai/v1"), "https://api.groq.com/openai/v1/chat/completions");
        assert_eq!(generic_chat_url("https://x.example/v1/chat/completions/"), "https://x.example/v1/chat/completions");
        // Company gateways take their own full address.
        assert_eq!(generic_chat_url("https://api.provider.com/gpt/gpt-5.1"), "https://api.provider.com/gpt/gpt-5.1");
        assert_eq!(generic_chat_url("http://host:8080"), "http://host:8080");
        assert_eq!(generic_chat_url(""), "");
        assert_eq!(agent_base_url("generic", " http://h/v1 "), "http://h/v1/chat/completions");
        assert_eq!(agent_base_url("openai", "http://h/v1/chat/completions"), "http://h/v1");
        assert_eq!(agent_base_url("ollama", " http://localhost:11434 "), "http://localhost:11434");
        assert!(!check_provider("generic", "", "k", "").reachable);
    }

    #[test]
    fn context_from_model_lists() {
        let vllm: Value = serde_json::from_str(
            r#"{"data":[{"id":"qwen4-35b-a3b","max_model_len":65536,"object":"model"}],"object":"list"}"#,
        )
        .unwrap();
        assert_eq!(ServerFacts::from_list(&vllm, "qwen4-35b-a3b").context, 65536);
        assert_eq!(ServerFacts::from_list(&vllm, "").context, 65536, "only model");
        assert_eq!(ServerFacts::from_list(&vllm, "other").context, 0);
        let router: Value = serde_json::from_str(
            r#"{"data":[{"id":"a","context_length":131072},{"id":"b","top_provider":{"context_length":32768}}]}"#,
        )
        .unwrap();
        assert_eq!(ServerFacts::from_list(&router, "a").context, 131072);
        assert_eq!(ServerFacts::from_list(&router, "b").context, 32768);
        assert_eq!(ServerFacts::from_list(&router, "").context, 0, "several models, none chosen");
        let gemini: Value =
            serde_json::from_str(r#"{"models":[{"name":"models/g1","inputTokenLimit":1048576}]}"#).unwrap();
        assert_eq!(ServerFacts::from_list(&gemini, "g1").context, 1048576);
        let lmstudio: Value = serde_json::from_str(
            r#"{"data":[{"id":"m","max_context_length":32768,"loaded_context_length":8192}]}"#,
        )
        .unwrap();
        assert_eq!(ServerFacts::from_list(&lmstudio, "m").context, 8192, "the loaded size counts");
        assert_eq!(origin("http://127.0.0.1:8085/v1/").as_deref(), Some("http://127.0.0.1:8085"));
        assert_eq!(origin("no-scheme"), None);
        assert_eq!(detect_server("ollama", "http://localhost:11434", "", "m").context, 0);
        assert_eq!(detect_server("generic", "", "k", "m").context, 0);
    }

    #[test]
    fn detects_whether_the_model_sees_images() {
        let vision = |routes, model: &str| detect_server("generic", &format!("{}/v1", fake_server(routes)), "", model).vision;
        // llama.cpp says it in the list, Tokenkessel's Qwen4 backend only in /props.
        assert_eq!(
            vision(&[("/v1/models", r#"{"data":[{"id":"muse","architecture":{"input_modalities":["text","image"]}}]}"#)], "muse"),
            Some(true)
        );
        const ENGINE: &str = r#"{"data":[{"id":"qwen4","max_model_len":131072}]}"#;
        assert_eq!(vision(&[("/v1/models", ENGINE), ("/props", r#"{"modalities":{"vision":true}}"#)], "qwen4"), Some(true));
        assert_eq!(vision(&[("/v1/models", ENGINE), ("/props", r#"{"modalities":{"vision":false}}"#)], "qwen4"), Some(false));
        assert_eq!(vision(&[("/v1/models", ENGINE)], "qwen4"), None, "the server does not say");
        assert_eq!(
            vision(&[("/v1/models", r#"{"data":[{"id":"m"}]}"#), ("/api/v0/models", r#"{"data":[{"id":"m","type":"vlm"}]}"#)], "m"),
            Some(true)
        );
        let entry = |s: &str| entry_vision(&serde_json::from_str(s).unwrap());
        assert_eq!(entry(r#"{"capabilities":{"vision":false}}"#), Some(false));
        assert_eq!(entry(r#"{"capabilities":["completion","multimodal"]}"#), Some(true));
        assert_eq!(entry(r#"{"capabilities":["completion"]}"#), None);
        assert_eq!(entry(r#"{"architecture":{"input_modalities":["text"]}}"#), Some(false));
        assert_eq!(entry(r#"{"type":"model"}"#), None);
    }

    /// Local HTTP server answering GET `path` with the JSON of `routes` (404
    /// otherwise). Returns its address `http://127.0.0.1:<port>`.
    fn fake_server(routes: &'static [(&'static str, &'static str)]) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&req);
                let path = text.split_whitespace().nth(1).unwrap_or_default().to_string();
                let (status, body) = match routes.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => ("200 OK", *body),
                    None => ("404 Not Found", "{}"),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        addr
    }

    #[test]
    fn detects_context_from_the_server() {
        // vLLM-like engine: the size is in the model list.
        let engine = fake_server(&[(
            "/v1/models",
            r#"{"object":"list","data":[{"id":"qwen4-35b-a3b","object":"model","max_model_len":65536}]}"#,
        )]);
        assert_eq!(detect_server("openai", &format!("{engine}/v1"), "", "qwen4-35b-a3b").context, 65536);
        assert_eq!(detect_server("generic", &format!("{engine}/v1/chat/completions"), "", "qwen4-35b-a3b").context, 65536);
        // An own server needs no key with `openai` (aar sends a placeholder).
        let r = check_provider("openai", &format!("{engine}/v1"), "", "qwen4-35b-a3b");
        assert!(r.reachable, "{}", r.message);
        assert_eq!((r.models.as_slice(), r.context_window), (&["qwen4-35b-a3b".to_string()][..], 65536));
        assert!(!check_provider("openai", "", "", "gpt").reachable, "OpenAI itself needs the key");
        assert!(!check_provider("generic", &format!("{engine}/v1"), "", "m").reachable, "generic keeps the key");
        assert!(key_optional("openai", "http://127.0.0.1:8085/v1") && !key_optional("openai", "") && !key_optional("anthropic", "http://x"));
        // llama.cpp: no size in the list, but /props has the slot size.
        let llama = fake_server(&[
            ("/v1/models", r#"{"data":[{"id":"m","object":"model"}]}"#),
            ("/props", r#"{"default_generation_settings":{"n_ctx":65536}}"#),
        ]);
        assert_eq!(detect_server("openai", &format!("{llama}/v1"), "", "m").context, 65536);
        // A server that reports nothing, and one that is not there: 0.
        let silent = fake_server(&[("/v1/models", r#"{"data":[{"id":"m"}]}"#)]);
        assert_eq!(detect_server("openai", &format!("{silent}/v1"), "", "m").context, 0);
        assert_eq!(detect_server("openai", "http://127.0.0.1:1/v1", "", "m").context, 0);
        assert!(asks_server("openai", "http://h/v1"));
        assert!(!asks_server("openai", " "), "OpenAI's own service: aar knows its models");
        assert!(!asks_server("ollama", "http://localhost:11434"));
    }

    #[test]
    fn unreachable_endpoint() {
        // Port 1 on localhost is practically never open.
        let r = check_endpoint("http://127.0.0.1:1");
        assert!(!r.reachable);
    }
}
