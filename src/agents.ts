// Other ACP agents instead of aar: Claude Code, Codex, Gemini CLI, … (found on
// this PC by `agents_detect`, see src-tauri/src/agents.rs). Used by the
// settings (⚙ → General → Agent) and the setup wizard.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { strings } from "./i18n";

const t = strings({
  de: {
    aar: "Aar (eingebaut, empfohlen)",
    aarOwn: "Aar (eigenes Programm)",
    aarOwnVersion: "Aar (eigenes Programm, {version})",
    custom: "Eigenes ACP-Programm …",
    needsSetup: "wird beim Speichern eingerichtet",
    notFound: "nicht gefunden",
    found: "Gefunden: {program}",
    customHint: "Das Programm muss ACP über stdio sprechen.",
    aarHint: "Aar mit dem unten eingestellten Sprachmodell.",
    aarOwnHint: "Es läuft {program}, nicht das mitgelieferte aar.",
    note: "☁ {name} schickt deine Nachrichten und alles, was es liest (Fenster, Dateien, Webseiten), an seinen Anbieter. Anmeldung, Modell und Kosten regelst du in {name} selbst. Sprachmodell-Einstellungen und Erweiterungen gelten nur für Aar; Werkzeuge, Desktop-Steuerung und Fotos bekommt {name} trotzdem.",
    noteCustom: "Sprachmodell-Einstellungen und Erweiterungen gelten nur für Aar; Werkzeuge, Desktop-Steuerung und Fotos bekommt das Programm über ACP.",
    installing: "Richte {name} ein …",
    installed: "{name} ist eingerichtet.",
    installFailed: "Einrichten von {name} fehlgeschlagen.",
    login: "Vielleicht musst du dich erst bei {name} anmelden: Eingabeaufforderung öffnen, „{cli}“ eingeben und den Anweisungen folgen (z. B. /login). Danach Aar neu verbinden.",
    loginOwn: "Prüfe, ob {name} im Terminal funktioniert (Anmeldung, Modell, API-Schlüssel). Danach Aar neu verbinden.",
    setupIntro: "Statt Aars eigenem Sprachmodell kannst du einen anderen KI-Agenten nutzen, der auf diesem PC installiert ist. Aar bleibt das Fenster; antworten tut der Agent.",
    setupNone: "Auf diesem PC wurde kein passender Agent gefunden (z. B. Claude Code, Codex, Gemini CLI).",
  },
  en: {
    aar: "Aar (built in, recommended)",
    aarOwn: "Aar (own program)",
    aarOwnVersion: "Aar (own program, {version})",
    custom: "Own ACP program …",
    needsSetup: "set up when saving",
    notFound: "not found",
    found: "Found: {program}",
    customHint: "The program must speak ACP over stdio.",
    aarHint: "Aar with the language model set below.",
    aarOwnHint: "{program} is running, not the included aar.",
    note: "☁ {name} sends your messages and everything it reads (windows, files, web pages) to its provider. You manage sign-in, model and costs in {name} itself. Language model settings and extensions only apply to Aar; {name} still gets the tools, desktop control and photos.",
    noteCustom: "Language model settings and extensions only apply to Aar; the program gets the tools, desktop control and photos via ACP.",
    installing: "Setting up {name} …",
    installed: "{name} is set up.",
    installFailed: "Setting up {name} failed.",
    login: "You may have to sign in to {name} first: open a command prompt, type “{cli}” and follow the instructions (e.g. /login). Then reconnect Aar.",
    loginOwn: "Check that {name} works in a terminal (sign-in, model, API key). Then reconnect Aar.",
    setupIntro: "Instead of Aar's own language model you can use another AI agent installed on this PC. Aar stays the window; the agent answers.",
    setupNone: "No suitable agent was found on this PC (e.g. Claude Code, Codex, Gemini CLI).",
  },
  zh: {
    aar: "Aar（内置，推荐）",
    aarOwn: "Aar（自己的程序）",
    aarOwnVersion: "Aar（自己的程序，{version}）",
    custom: "自定义 ACP 程序 …",
    needsSetup: "保存时设置",
    notFound: "未找到",
    found: "已找到：{program}",
    customHint: "该程序必须通过 stdio 使用 ACP。",
    aarHint: "Aar 使用下方设置的语言模型。",
    aarOwnHint: "正在运行的是 {program}，而不是随附的 aar。",
    note: "☁ {name} 会把你的消息以及它读取的所有内容（窗口、文件、网页）发送给其提供商。登录、模型和费用请在 {name} 中自行管理。语言模型设置和扩展只适用于 Aar；{name} 仍可使用工具、桌面控制和照片。",
    noteCustom: "语言模型设置和扩展只适用于 Aar；该程序通过 ACP 获得工具、桌面控制和照片。",
    installing: "正在设置 {name} …",
    installed: "{name} 已设置好。",
    installFailed: "设置 {name} 失败。",
    login: "你可能需要先登录 {name}：打开命令提示符，输入“{cli}”并按提示操作（例如 /login）。然后重新连接 Aar。",
    loginOwn: "请检查 {name} 在终端中是否可用（登录、模型、API 密钥）。然后重新连接 Aar。",
    setupIntro: "除了 Aar 自己的语言模型，你也可以使用此电脑上安装的其他 AI 代理。Aar 仍是窗口，由该代理回答。",
    setupNone: "此电脑上未找到合适的代理（例如 Claude Code、Codex、Gemini CLI）。",
  },
});

export const agentText = t;

export interface FoundAgent {
  id: string;
  name: string;
  program: string;
  ready: boolean;
  needsAdapter: boolean;
  login: "terminal" | "own";
  cli: string;
}

export interface HelperResult {
  ok: boolean;
  log: string;
}

/** Another agent than aar ("" and "aar" = aar). */
export const isForeignAgent = (id: string | undefined) => !!id && id !== "aar";

/** The user's own aar that runs instead of the bundled one (null = bundled). */
let ownAar: { program: string; version: string } | null = null;

export function setOwnAar(own: typeof ownAar) {
  ownAar = own;
}

function aarLabel(): string {
  if (!ownAar) return t("aar");
  return ownAar.version ? t("aarOwnVersion", { version: ownAar.version }) : t("aarOwn");
}

let cache: Promise<FoundAgent[]> | null = null;

/** Agents on this PC (cached; `fresh` looks again, e.g. after installing one). */
export function detectAgents(fresh = false): Promise<FoundAgent[]> {
  if (fresh || !cache) cache = invoke<FoundAgent[]>("agents_detect").catch(() => []);
  return cache;
}

/** Install the ACP adapter of `agent` (npm, portable Node.js); `onLine` gets npm's output. */
export async function installAgent(agent: FoundAgent, onLine: (line: string) => void): Promise<void> {
  const unlisten = await listen<{ line: string }>("addons://progress", (e) => onLine(e.payload.line));
  try {
    const r = await invoke<HelperResult>("agent_install", { id: agent.id });
    if (!r.ok) throw new Error(`${t("installFailed", { name: agent.name })}\n${r.log}`);
  } finally {
    unlisten();
  }
  await detectAgents(true);
}

/** Install the adapter if the agent needs one (and is not ready yet). True =
 * something was installed (an agent that could not start before can now). */
export async function ensureAgentReady(id: string, onLine: (line: string) => void): Promise<boolean> {
  if (!isForeignAgent(id) || id === "custom") return false;
  const a = (await detectAgents()).find((x) => x.id === id);
  if (!a || a.ready || !a.needsAdapter) return false;
  await installAgent(a, onLine);
  return true;
}

/** Hint for an agent that would not start a session (often: not signed in). */
export async function loginHint(id: string): Promise<string> {
  const a = (await detectAgents()).find((x) => x.id === id);
  if (!a) return "";
  return a.login === "terminal" ? t("login", { name: a.name, cli: a.cli }) : t("loginOwn", { name: a.name });
}

export async function agentName(id: string): Promise<string> {
  if (id === "custom") return t("custom").replace(/ …$/, "");
  return (await detectAgents()).find((x) => x.id === id)?.name ?? id;
}

/** Options of the agent picker: aar, the agents found, the current choice
 * (even if it is gone), own program. `searching`: the look for agents still
 * runs, so a choice that is not in `found` is not "not found" yet. */
export function fillAgentSelect(sel: HTMLSelectElement, found: FoundAgent[], current: string, searching = false) {
  sel.innerHTML = "";
  const add = (value: string, text: string) => {
    const o = document.createElement("option");
    o.value = value;
    o.textContent = text;
    sel.appendChild(o);
  };
  add("", aarLabel());
  for (const a of found) add(a.id, a.needsAdapter ? `${a.name} (${t("needsSetup")})` : a.name);
  if (isForeignAgent(current) && current !== "custom" && !found.some((a) => a.id === current)) {
    add(current, searching ? `${current} …` : `${current} (${t("notFound")})`);
  }
  add("custom", t("custom"));
  sel.value = current === "aar" ? "" : current;
}

/** Hint + privacy note for the chosen agent. */
export function describeAgent(id: string, found: FoundAgent[], searching = false): { hint: string; note: string } {
  if (!isForeignAgent(id)) {
    return { hint: ownAar?.program ? `${t("aarHint")} ${t("aarOwnHint", { program: ownAar.program })}` : t("aarHint"), note: "" };
  }
  if (id === "custom") return { hint: t("customHint"), note: t("noteCustom") };
  const a = found.find((x) => x.id === id);
  if (!a) return { hint: searching ? "" : t("notFound"), note: "" };
  return { hint: t("found", { program: a.program }), note: t("note", { name: a.name }) };
}
