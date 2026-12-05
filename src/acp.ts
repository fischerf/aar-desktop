// Minimal ACP (Agent Client Protocol, wire version 1) client.
// Transport: the Rust side pipes newline-delimited JSON-RPC to/from `aar acp`.

import { invoke } from "@tauri-apps/api/core";
import { pick } from "./i18n";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };

export interface ContentBlock {
  type: string;
  text?: string;
  [k: string]: unknown;
}

export interface ToolCallInfo {
  toolCallId: string;
  title?: string;
  kind?: string;
  status?: "pending" | "in_progress" | "completed" | "failed";
  rawInput?: unknown;
  rawOutput?: unknown;
  content?: Array<{ type: string; content?: ContentBlock; [k: string]: unknown }>;
}

export type SessionUpdate =
  | { sessionUpdate: "agent_message_chunk"; content: ContentBlock }
  | { sessionUpdate: "agent_thought_chunk"; content: ContentBlock }
  | { sessionUpdate: "user_message_chunk"; content: ContentBlock }
  | ({ sessionUpdate: "tool_call" } & ToolCallInfo)
  | ({ sessionUpdate: "tool_call_update" } & ToolCallInfo)
  | { sessionUpdate: "plan"; entries: Array<{ content: string; status: string; priority?: string }> }
  | { sessionUpdate: "session_info_update"; title?: string }
  | { sessionUpdate: "current_mode_update"; currentModeId: string }
  | { sessionUpdate: "config_option_update"; configOptions?: ConfigOption[] }
  | { sessionUpdate: string; [k: string]: unknown };

export interface PermissionOption {
  optionId: string;
  name: string;
  kind: "allow_once" | "allow_always" | "reject_once" | "reject_always" | string;
}

export interface PermissionRequest {
  sessionId: string;
  toolCall: ToolCallInfo;
  options: PermissionOption[];
}

export interface ConfigOption {
  id: string;
  name: string;
  category?: string;
  type: string;
  currentValue: string | boolean;
  options?: Array<{ value: string; name: string; description?: string }>;
}

/** ACP stdio MCP server description (passed to the agent per session). */
export interface McpServerStdio {
  name: string;
  command: string;
  args: string[];
  env: Array<{ name: string; value: string }>;
}

/** ACP HTTP MCP server (remote tool server). */
export interface McpServerHttp {
  type: "http";
  name: string;
  url: string;
  headers: Array<{ name: string; value: string }>;
}

export type McpServer = McpServerStdio | McpServerHttp;

export interface SessionInfo {
  sessionId: string;
  configOptions: ConfigOption[];
}

/** What the agent said it can do (ACP `initialize` → `agentCapabilities`). */
export interface AgentCapabilities {
  loadSession?: boolean;
  promptCapabilities?: { image?: boolean; embeddedContext?: boolean };
  mcpCapabilities?: { http?: boolean; sse?: boolean };
  sessionCapabilities?: { list?: object; delete?: object; close?: object; systemPrompt?: object; [k: string]: unknown };
  [k: string]: unknown;
}

/** One entry of ACP `session/list`. */
export interface AcpSessionInfo {
  sessionId: string;
  cwd?: string;
  title?: string | null;
  updatedAt?: string | null;
}

export type StopReason = "end_turn" | "max_tokens" | "max_turn_requests" | "refusal" | "cancelled" | string;

interface Pending {
  resolve: (v: any) => void;
  reject: (e: Error) => void;
  method: string;
}

export class RpcError extends Error {
  constructor(public code: number, message: string, public data?: unknown) {
    super(message);
  }
}

export interface AcpHandlers {
  onUpdate(sessionId: string, update: SessionUpdate): void;
  /** Return the chosen optionId, or null to cancel. */
  onPermission(req: PermissionRequest): Promise<string | null>;
  onExit(code: number | null, stderr: string): void;
}

export class AcpClient {
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private generation = 0;
  private unlisten: UnlistenFn[] = [];
  running = false;
  /** aar version from the initialize answer ("" if it did not say). */
  agentVersion = "";
  /** Agent name/title from the initialize answer (e.g. "aar", "Claude Agent"). */
  agentName = "";
  agentTitle = "";
  caps: AgentCapabilities = {};
  /** The settings name another agent than aar (preset or own program). */
  private foreign = false;

  constructor(private handlers: AcpHandlers) {}

  /** `foreign`: the settings start another agent than aar. */
  async start(foreign = false): Promise<void> {
    // Until the new generation is known, nothing (e.g. the exit of a process
    // this start replaces) may count as an event of the running agent.
    this.generation = -1;
    // Nothing of the replaced agent may describe the new one (a start that
    // fails never gets to `initialize`).
    this.foreign = foreign;
    this.agentVersion = this.agentName = this.agentTitle = "";
    this.caps = {};
    await this.dispose();
    // Requests to the replaced process never get an answer.
    this.failAll(new Error(pick("Agent neu gestartet", "Agent restarted", "代理已重新启动")));
    this.unlisten.push(
      await listen<{ generation: number; line: string }>("agent://message", (e) => {
        if (e.payload.generation === this.generation) this.handleLine(e.payload.line);
      }),
      await listen<{ generation: number; code: number | null; stderr: string }>("agent://exit", (e) => {
        if (e.payload.generation !== this.generation) return;
        this.running = false;
        this.failAll(new Error(pick("Agent beendet", "Agent stopped", "代理已停止")));
        this.handlers.onExit(e.payload.code, e.payload.stderr);
      }),
    );
    this.generation = await invoke<number>("agent_start");
    this.running = true;

    const init = await this.request<{
      protocolVersion: number;
      agentInfo?: { name?: string; title?: string; version?: string };
      agentCapabilities?: AgentCapabilities;
    }>(
      "initialize",
      {
        protocolVersion: 1,
        clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
        clientInfo: { name: "aar-ui", title: "Aar Desktop", version: await invoke<string>("app_version").catch(() => "0") },
      },
      60_000,
    );
    this.agentVersion = init.agentInfo?.version ?? "";
    this.agentName = init.agentInfo?.name ?? "";
    this.agentTitle = init.agentInfo?.title ?? "";
    this.caps = init.agentCapabilities ?? {};
    if (init.protocolVersion !== 1) {
      throw new Error(
        pick("Nicht unterstützte ACP-Version {v}", "Unsupported ACP version {v}", "不支持的 ACP 版本 {v}", {
          v: init.protocolVersion,
        }),
      );
    }
  }

  async stop(): Promise<void> {
    this.running = false;
    this.generation = -1; // ignore the exit event of a deliberate stop
    await this.dispose();
    this.failAll(new Error(pick("Agent gestoppt", "Agent stopped", "代理已停止")));
    await invoke("agent_stop").catch(() => {});
  }

  private async dispose() {
    for (const u of this.unlisten) u();
    this.unlisten = [];
  }

  // -- sessions -------------------------------------------------------------

  /** aar: what the settings start unless they name another agent – or an own
   * program that introduces itself as aar. Not what the agent leaves out:
   * `agentInfo` is optional, and a silent agent is not aar. */
  get isAar(): boolean {
    return !this.foreign || this.agentName === "aar";
  }

  /** The agent takes a system prompt from the client (ACP `sessionCapabilities.systemPrompt`). */
  get takesSystemPrompt(): boolean {
    return !!this.caps.sessionCapabilities?.systemPrompt;
  }

  /** Parameters shared by session/new and session/load: tool servers the agent
   * can run (HTTP only when it says so) and the widget's rules, if it takes them. */
  private sessionParams(cwd: string, mcpServers: McpServer[], systemPrompt: string) {
    // aar runs HTTP tool servers even without saying so.
    const http = this.isAar || !!this.caps.mcpCapabilities?.http;
    const params: Record<string, unknown> = { cwd, mcpServers: mcpServers.filter((m) => http || !("type" in m)) };
    if (systemPrompt.trim() && this.takesSystemPrompt) {
      params.systemPrompt = { mode: "append", content: [{ type: "text", text: systemPrompt }] };
    }
    return params;
  }

  async newSession(cwd: string, mcpServers: McpServer[] = [], systemPrompt = ""): Promise<SessionInfo> {
    const r = await this.request<{ sessionId: string; configOptions?: ConfigOption[] }>(
      "session/new",
      this.sessionParams(cwd, mcpServers, systemPrompt),
    );
    return { sessionId: r.sessionId, configOptions: r.configOptions ?? [] };
  }

  /** Resume a saved session; history is replayed via session/update. Null if unknown. */
  async loadSession(sessionId: string, cwd: string, mcpServers: McpServer[] = [], systemPrompt = ""): Promise<SessionInfo | null> {
    const r = await this.request<{ configOptions?: ConfigOption[]; modes?: unknown } | null>("session/load", {
      sessionId,
      ...this.sessionParams(cwd, mcpServers, systemPrompt),
    });
    // aar answers an unknown session with `{}` or null; a real load always
    // carries the session's modes/config options. Other agents report an
    // unknown session as an error, and null is a plain "loaded" there.
    if (this.isAar && (r === null || (r.configOptions === undefined && r.modes === undefined))) return null;
    return { sessionId, configOptions: r?.configOptions ?? [] };
  }

  /** Reattach an open session with other tool servers, without replaying its
   * history (ACP `session/resume`; aar answers it, see `sessionCapabilities.resume`). */
  async resumeSession(sessionId: string, cwd: string, mcpServers: McpServer[] = [], systemPrompt = ""): Promise<void> {
    await this.request("session/resume", { sessionId, ...this.sessionParams(cwd, mcpServers, systemPrompt) });
  }

  /** Saved conversations via ACP `session/list` (agents other than aar), all pages. */
  async listSessions(cwd: string): Promise<AcpSessionInfo[]> {
    const out: AcpSessionInfo[] = [];
    let cursor: string | undefined;
    for (let page = 0; page < 20; page++) {
      const r = await this.request<{ sessions?: AcpSessionInfo[]; nextCursor?: string | null }>("session/list", {
        cwd,
        ...(cursor ? { cursor } : {}),
      });
      out.push(...(r?.sessions ?? []));
      if (!r?.nextCursor) break;
      cursor = r.nextCursor;
    }
    return out;
  }

  async deleteSession(sessionId: string): Promise<void> {
    await this.request("session/delete", { sessionId });
  }

  /** Send a prompt; `images` (base64, e.g. attached photos) go along as ACP image blocks. */
  async prompt(sessionId: string, text: string, images: Array<{ mimeType: string; data: string }> = []): Promise<StopReason> {
    const prompt = [{ type: "text", text }, ...images.map((i) => ({ type: "image", mimeType: i.mimeType, data: i.data }))];
    const r = await this.request<{ stopReason: StopReason }>("session/prompt", { sessionId, prompt }, 0);
    return r.stopReason;
  }

  cancel(sessionId: string) {
    this.notify("session/cancel", { sessionId });
  }

  /** Free a session we leave (aar stops its tool servers, a running prompt is
   * cancelled and saved). Best effort: older agents may not know the method. */
  closeSession(sessionId: string) {
    if (!this.running || !(this.isAar || this.caps.sessionCapabilities?.close)) return;
    void this.request("session/close", { sessionId }, 30_000).catch((e) => console.warn("session/close failed", e));
  }

  async setConfigOption(sessionId: string, configId: string, value: string | boolean): Promise<ConfigOption[]> {
    const r = await this.request<{ configOptions?: ConfigOption[] }>("session/set_config_option", {
      sessionId,
      configId,
      value,
    });
    return r?.configOptions ?? [];
  }

  // -- JSON-RPC plumbing ------------------------------------------------------

  request<T = any>(method: string, params: unknown, timeoutMs = 120_000): Promise<T> {
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      let timer: number | undefined;
      const done = (fn: () => void) => {
        if (timer !== undefined) clearTimeout(timer);
        this.pending.delete(id);
        fn();
      };
      this.pending.set(id, {
        method,
        resolve: (v) => done(() => resolve(v)),
        reject: (e) => done(() => reject(e)),
      });
      if (timeoutMs > 0) {
        timer = window.setTimeout(
          () => this.pending.get(id)?.reject(new Error(pick("Zeitüberschreitung bei {m}", "Timed out: {m}", "超时：{m}", { m: method }))),
          timeoutMs,
        );
      }
      this.write({ jsonrpc: "2.0", id, method, params }).catch((e) => this.pending.get(id)?.reject(e));
    });
  }

  notify(method: string, params: unknown) {
    void this.write({ jsonrpc: "2.0", method, params }).catch(() => {});
  }

  private write(msg: unknown): Promise<void> {
    return invoke("agent_send", { line: JSON.stringify(msg) });
  }

  private failAll(err: Error) {
    for (const p of [...this.pending.values()]) p.reject(err);
  }

  private handleLine(line: string) {
    let msg: any;
    try {
      msg = JSON.parse(line);
    } catch {
      console.warn("non-JSON line from agent:", line);
      return;
    }
    if (msg === null || typeof msg !== "object") return;

    // Response to one of our requests.
    if (msg.id !== undefined && msg.method === undefined) {
      const p = this.pending.get(msg.id);
      if (!p) return;
      if (msg.error) p.reject(new RpcError(msg.error.code, msg.error.message, msg.error.data));
      else p.resolve(msg.result ?? null);
      return;
    }

    // Notification from the agent.
    if (msg.id === undefined) {
      const p = msg.params;
      if (msg.method === "session/update" && p && typeof p.sessionId === "string" && p.update) {
        this.handlers.onUpdate(p.sessionId, p.update);
      }
      return;
    }

    // Request from the agent -> must answer.
    void this.handleAgentRequest(msg.id, msg.method, msg.params);
  }

  private async handleAgentRequest(id: number | string, method: string, params: any) {
    const reply = (body: { result?: unknown; error?: { code: number; message: string } }) =>
      this.write({ jsonrpc: "2.0", id, ...body }).catch(() => {});

    if (method === "session/request_permission") {
      try {
        const optionId = await this.handlers.onPermission(params as PermissionRequest);
        await reply({
          result: { outcome: optionId ? { outcome: "selected", optionId } : { outcome: "cancelled" } },
        });
      } catch {
        await reply({ result: { outcome: { outcome: "cancelled" } } });
      }
      return;
    }
    await reply({ error: { code: -32601, message: `Method not supported by aar-ui: ${method}` } });
  }
}
