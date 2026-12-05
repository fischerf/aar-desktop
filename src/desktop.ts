// "Programme bedienen" – switched on by the user, per conversation.
//
// The Windows desktop server reads a small file before every tool call
// (src-tauri/src/desktop_gate.rs); this module owns the switch: the 🖱 button
// in the header, the bar that shows what is allowed, and the cards that ask.
// Every conversation starts off, and the user's own browser (real profile,
// real logins) needs a second yes.

import { invoke } from "@tauri-apps/api/core";
import type { McpServer } from "./acp";
import { strings } from "./i18n";

/** Marks in the desktop server's refusals (see desktop_gate.rs). */
const MARK_OFF = "[aar:desktop-off]";
const MARK_BROWSER = "[aar:browser-off]";
const GATE_ENV = "WINDOWS_MCP_GATE";

const t = strings({
  de: {
    tipOff: "Programme bedienen: aus (klicken zum Einschalten)",
    tipOn: "Programme bedienen: an (klicken zum Ausschalten)",
    barOn: "Aar darf in diesem Gespräch Programme bedienen.",
    barBrowser: "Aar darf in diesem Gespräch Programme und deinen Browser bedienen.",
    allowBrowser: "Browser erlauben",
    blockBrowser: "Browser sperren",
    switchOff: "Ausschalten",
    askDesktop: "Soll Aar Programme auf diesem PC bedienen?",
    wantsDesktop: "Aar möchte Programme auf diesem PC bedienen.",
    textDesktop:
      "Aar kann dann Fenster lesen, Programme starten, klicken und tippen – mit deiner Maus und Tastatur. Das gilt nur für dieses Gespräch; oben kannst du es jederzeit wieder ausschalten. Dein Browser bleibt gesperrt.",
    askBrowser: "Soll Aar auch deinen Browser bedienen?",
    wantsBrowser: "Aar möchte deinen Browser bedienen.",
    textBrowser:
      "Aar arbeitet dann in deinem Browser mit deinen Anmeldungen und kann dort alles sehen und tun, was du kannst (E-Mail, Konten, Einkäufe). Nur einschalten, wenn eine Seite anders nicht geht. Gilt nur für dieses Gespräch.",
    noteAar: "Aar fragt weiterhin vor jeder Änderung um Erlaubnis.",
    noteAgent:
      "☁ {name} schickt, was es in den Fenstern liest, an seinen Anbieter und entscheidet selbst, wann es vor einer Aktion nachfragt.",
    on: "Einschalten",
    onGo: "Einschalten und loslegen",
    onContinue: "Einschalten und weitermachen",
    allow: "Browser erlauben",
    allowContinue: "Erlauben und weitermachen",
    notNow: "Nicht jetzt",
    resultOn: "✓ Für dieses Gespräch eingeschaltet",
    resultBrowser: "✓ Browser für dieses Gespräch erlaubt",
    resultNo: "Nicht eingeschaltet",
    continueDesktop: "Programme bedienen ist jetzt eingeschaltet – bitte mach weiter.",
    continueBrowser: "Mein Browser ist jetzt erlaubt – bitte mach weiter.",
    failed: "Das Umschalten hat nicht geklappt: {error}",
  },
  en: {
    tipOff: "Operate programs: off (click to switch on)",
    tipOn: "Operate programs: on (click to switch off)",
    barOn: "Aar may operate programs in this conversation.",
    barBrowser: "Aar may operate programs and your browser in this conversation.",
    allowBrowser: "Allow browser",
    blockBrowser: "Block browser",
    switchOff: "Switch off",
    askDesktop: "Should Aar operate programs on this PC?",
    wantsDesktop: "Aar would like to operate programs on this PC.",
    textDesktop:
      "Aar can then read windows, start programs, click and type – with your mouse and keyboard. This only applies to this conversation; you can switch it off at the top at any time. Your browser stays blocked.",
    askBrowser: "Should Aar operate your browser too?",
    wantsBrowser: "Aar would like to operate your browser.",
    textBrowser:
      "Aar then works in your browser with your sign-ins and can see and do everything you can there (e-mail, accounts, shopping). Only switch it on when a page cannot be handled otherwise. Only applies to this conversation.",
    noteAar: "Aar still asks for permission before every change.",
    noteAgent: "☁ {name} sends what it reads in the windows to its provider and decides itself when to ask before an action.",
    on: "Switch on",
    onGo: "Switch on and start",
    onContinue: "Switch on and continue",
    allow: "Allow browser",
    allowContinue: "Allow and continue",
    notNow: "Not now",
    resultOn: "✓ Switched on for this conversation",
    resultBrowser: "✓ Browser allowed for this conversation",
    resultNo: "Not switched on",
    continueDesktop: "Operating programs is switched on now – please continue.",
    continueBrowser: "My browser is allowed now – please continue.",
    failed: "Switching did not work: {error}",
  },
  zh: {
    tipOff: "操作程序：已关闭（点击开启）",
    tipOn: "操作程序：已开启（点击关闭）",
    barOn: "在这次对话中，Aar 可以操作程序。",
    barBrowser: "在这次对话中，Aar 可以操作程序和你的浏览器。",
    allowBrowser: "允许浏览器",
    blockBrowser: "禁止浏览器",
    switchOff: "关闭",
    askDesktop: "要让 Aar 操作这台电脑上的程序吗？",
    wantsDesktop: "Aar 想操作这台电脑上的程序。",
    textDesktop:
      "开启后，Aar 可以读取窗口、启动程序、点击和输入 – 使用你的鼠标和键盘。仅对这次对话有效；你随时可以在顶部关闭。你的浏览器仍被禁止。",
    askBrowser: "也要让 Aar 操作你的浏览器吗？",
    wantsBrowser: "Aar 想操作你的浏览器。",
    textBrowser:
      "开启后，Aar 会在你的浏览器中使用你的登录状态，能看到并执行你在那里能做的一切（邮件、账户、购物）。只有在网页无法用其他方式处理时才开启。仅对这次对话有效。",
    noteAar: "每次更改前，Aar 仍会征求你的同意。",
    noteAgent: "☁ {name} 会把它在窗口中读到的内容发送给其提供商，并自行决定何时在操作前询问。",
    on: "开启",
    onGo: "开启并开始",
    onContinue: "开启并继续",
    allow: "允许浏览器",
    allowContinue: "允许并继续",
    notNow: "暂不",
    resultOn: "✓ 已为这次对话开启",
    resultBrowser: "✓ 已为这次对话允许浏览器",
    resultNo: "未开启",
    continueDesktop: "操作程序现已开启 – 请继续。",
    continueBrowser: "现在允许使用我的浏览器了 – 请继续。",
    failed: "切换失败：{error}",
  },
});

/** Tool servers of a session that is about to start, with its (off) switch. */
export interface SessionTools {
  servers: McpServer[];
  /** Token of the switch; null = this session has no desktop server. */
  gate: string | null;
  /** The session has the full desktop server, not just its stand-in that asks for it. */
  full: boolean;
}

interface Mode {
  gate: string;
  on: boolean;
  browser: boolean;
  /** The agent has the full desktop server (else only `windows_mcp.offer`). */
  full: boolean;
}

/** Module of the stand-in desktop server (aar's `windows_mcp/offer.py`). */
const OFFER_MODULE = "windows_mcp.offer";

type Kind = "desktop" | "browser";

export interface DesktopHost {
  /** The conversation on screen. */
  current(): string | null;
  /** Put a card at the end of the conversation. */
  addCard(card: HTMLElement): void;
  /** Name of another agent than aar ("" = aar). */
  agentName(): string;
  /** Send `text` as the user's message (after a running answer has ended). */
  ask(text: string): void;
  /** Something went wrong (shown as an error). */
  error(text: string): void;
}

const $ = (id: string) => document.getElementById(id)!;

export class DesktopControl {
  /** Switch per conversation; only conversations that got the desktop server have one. */
  private modes = new Map<string, Mode>();
  /** The open card that asks (one at a time). */
  private asking: { kind: Kind; dismiss: () => void } | null = null;

  constructor(private host: DesktopHost) {
    $("btn-desktop").addEventListener("click", () => {
      const m = this.mode();
      if (!m) return;
      if (m.on) void this.set(false, false);
      else this.request("desktop");
    });
    $("btn-desktop-browser").addEventListener("click", () => {
      const m = this.mode();
      if (!m?.on) return;
      if (m.browser) void this.set(true, false);
      else this.request("browser");
    });
    $("btn-desktop-off").addEventListener("click", () => void this.set(false, false));
  }

  /** Tool servers for a session that is about to be created or loaded. Its
   * switch is new and off: what was allowed before does not carry over. */
  async tools(): Promise<SessionTools> {
    const token = await invoke<string>("desktop_gate_new").catch(() => null);
    const servers = await invoke<McpServer[]>("agent_mcp_servers", { gate: token }).catch(() => []);
    const desktop = servers.find((s) => "env" in s && s.env.some((e) => e.name === GATE_ENV));
    const full = !!desktop && !("args" in desktop && desktop.args.includes(OFFER_MODULE));
    return { servers, gate: desktop ? token : null, full };
  }

  /** The session that was started with `tools`. */
  bind(sessionId: string, tools: SessionTools) {
    this.dismiss();
    if (tools.gate) this.modes.set(sessionId, { gate: tools.gate, on: false, browser: false, full: tools.full });
    else this.modes.delete(sessionId);
    this.refresh();
  }

  /** Before a message is sent: desktop control was switched on, but the session
   * only has the stand-in that asks for it. Returns the tool servers to
   * reattach the session with (full desktop server, same switch), else null. */
  async upgrade(sessionId: string): Promise<McpServer[] | null> {
    const m = this.modes.get(sessionId);
    if (!m || !m.on || m.full) return null;
    return invoke<McpServer[]>("agent_mcp_servers", { gate: m.gate, full: true }).catch(() => null);
  }

  /** The session got the servers from `upgrade`. */
  upgraded(sessionId: string) {
    const m = this.modes.get(sessionId);
    if (m) m.full = true;
  }

  /** The conversation is left (new chat, another one, restart): its agent side
   * may live on for a moment, so the switch goes off with it. */
  leave(sessionId: string | null) {
    this.dismiss();
    const m = sessionId ? this.modes.get(sessionId) : undefined;
    if (sessionId && m) {
      this.modes.delete(sessionId);
      if (m.on) void invoke("desktop_gate_set", { token: m.gate, enabled: false, browser: false }).catch(() => undefined);
    }
    this.refresh();
  }

  private mode(): Mode | undefined {
    const sid = this.host.current();
    return sid ? this.modes.get(sid) : undefined;
  }

  /** This conversation has the desktop server (so there is something to switch). */
  get available(): boolean {
    return !!this.mode();
  }

  get on(): boolean {
    return !!this.mode()?.on;
  }

  /** Header button and bar for the conversation on screen (also after a language change). */
  refresh() {
    const m = this.mode();
    const btn = $("btn-desktop");
    btn.hidden = !m;
    btn.classList.toggle("active", !!m?.on);
    btn.setAttribute("aria-pressed", String(!!m?.on));
    const tip = t(m?.on ? "tipOn" : "tipOff");
    btn.dataset.tip = tip;
    btn.setAttribute("aria-label", tip);
    const bar = $("desktop-bar");
    bar.hidden = !m?.on;
    bar.classList.toggle("browser", !!m?.browser);
    $("desktop-bar-text").textContent = t(m?.browser ? "barBrowser" : "barOn");
    $("btn-desktop-browser").textContent = t(m?.browser ? "blockBrowser" : "allowBrowser");
    $("btn-desktop-off").textContent = t("switchOff");
  }

  /** Write the user's choice; takes effect at the agent's next tool call. */
  private async set(on: boolean, browser: boolean): Promise<boolean> {
    const m = this.mode();
    if (!m) return false;
    try {
      await invoke("desktop_gate_set", { token: m.gate, enabled: on, browser: on && browser });
    } catch (e) {
      this.host.error(t("failed", { error: String(e) }));
      return false;
    }
    m.on = on;
    m.browser = on && browser;
    if (!on) this.dismiss();
    this.refresh();
    return true;
  }

  private dismiss() {
    this.asking?.dismiss();
    this.asking = null;
  }

  /** A desktop tool refused (its answer carries a mark): offer the switch
   * right here, and go on with the task once the user said yes. */
  noticed(toolOutput: string) {
    const m = this.mode();
    if (!m) return;
    if (toolOutput.includes(MARK_OFF) && !m.on) this.request("desktop", { wanted: true });
    else if (toolOutput.includes(MARK_BROWSER) && m.on && !m.browser) this.request("browser", { wanted: true });
  }

  /** Ask the user with a card. `then`: a message to send after a yes (a start
   * suggestion that needs desktop control); `wanted`: the agent ran into the
   * switch, so a yes also tells it to continue. */
  request(kind: Kind, opts: { then?: string; wanted?: boolean } = {}) {
    const m = this.mode();
    if (!m || (kind === "desktop" ? m.on : m.browser || !m.on)) return;
    if (this.asking?.kind === kind) return;
    this.dismiss();

    const card = document.createElement("div");
    card.className = "permission desktop-ask";
    const q = document.createElement("div");
    q.className = "q";
    const icon = kind === "desktop" ? "🖱" : "🌐";
    q.textContent = `${icon} ${t(kind === "desktop" ? (opts.wanted ? "wantsDesktop" : "askDesktop") : opts.wanted ? "wantsBrowser" : "askBrowser")}`;
    const text = document.createElement("p");
    text.className = "ask-text";
    text.textContent = t(kind === "desktop" ? "textDesktop" : "textBrowser");
    const note = document.createElement("p");
    note.className = "note";
    const agent = this.host.agentName();
    note.textContent = agent ? t("noteAgent", { name: agent }) : t("noteAar");
    const actions = document.createElement("div");
    actions.className = "actions";
    const result = document.createElement("div");
    result.className = "result";
    result.hidden = true;
    card.append(q, text, note, actions, result);

    const finish = (label: string) => {
      if (this.asking?.dismiss === dismiss) this.asking = null;
      card.classList.add("resolved");
      actions.remove(); // also takes the buttons' ids along (one card at a time has them)
      result.hidden = false;
      result.textContent = label;
    };
    const dismiss = () => finish(t("resultNo"));

    const yes = document.createElement("button");
    yes.className = "primary";
    yes.id = kind === "desktop" ? "btn-desktop-on" : "btn-browser-on";
    const follow = opts.then ?? (opts.wanted ? t(kind === "desktop" ? "continueDesktop" : "continueBrowser") : "");
    yes.textContent =
      kind === "desktop" ? t(opts.then ? "onGo" : opts.wanted ? "onContinue" : "on") : t(opts.wanted ? "allowContinue" : "allow");
    yes.addEventListener("click", async () => {
      yes.disabled = true;
      if (!(await this.set(true, kind === "browser"))) {
        yes.disabled = false;
        return;
      }
      finish(t(kind === "desktop" ? "resultOn" : "resultBrowser"));
      if (follow) this.host.ask(follow);
    });
    const no = document.createElement("button");
    no.className = "secondary";
    no.id = "btn-desktop-no";
    no.textContent = t("notNow");
    no.addEventListener("click", dismiss);
    actions.append(yes, no);

    this.asking = { kind, dismiss };
    this.host.addCard(card);
    yes.focus();
  }
}
