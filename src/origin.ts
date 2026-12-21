// Which aar runs: the bundled one or the user's own (settings "Agent program",
// or `aar` from the PATH when this copy has no runtime next to it). Updates of
// Aar Desktop only renew the bundled one, so an old own aar gets one card per
// version pair; the agent picker names what really runs (agents.ts).

import { invoke } from "@tauri-apps/api/core";
import { strings } from "./i18n";
import { button, Panel } from "./updates";

const t = strings({
  de: {
    olderHead: "Es läuft dein eigenes aar {own} – mitgeliefert ist {bundled}",
    olderText: "Aar Desktop startet {program}. Updates von Aar Desktop erneuern nur das mitgelieferte aar, nicht dieses Programm.",
    missingHead: "Es läuft ein altes aar ({own})",
    missingText:
      "Aar Desktop startet {program}. Bei dieser Kopie von Aar Desktop liegt kein eigenes aar; das Installationsprogramm bringt die passende Version mit.",
    unsafe: "Dieser alten Version fehlen Schutzfunktionen, die Aar Desktop braucht (ab aar 0.5.4).",
    use: "Mitgeliefertes nehmen",
    keep: "Eigenes behalten",
    kept: "Dein eigenes aar bleibt. Ändern kannst du das unter ⚙ → Allgemein → Erweitert → Agent-Programm (leer = mitgeliefert).",
    switching: "Stelle um …",
    switched: "Aar Desktop nutzt jetzt das mitgelieferte aar {version}.",
    download: "Zum Download",
    understood: "Verstanden",
  },
  en: {
    olderHead: "Your own aar {own} is running – {bundled} is included",
    olderText: "Aar Desktop starts {program}. Updates of Aar Desktop only renew the included aar, not this program.",
    missingHead: "An old aar is running ({own})",
    missingText: "Aar Desktop starts {program}. This copy of Aar Desktop comes without its own aar; the installer brings the matching version.",
    unsafe: "This old version lacks protection Aar Desktop relies on (aar 0.5.4 and later).",
    use: "Use the included one",
    keep: "Keep my own",
    kept: "Your own aar stays. You can change this under ⚙ → General → Advanced → Agent program (empty = included).",
    switching: "Switching …",
    switched: "Aar Desktop now uses the included aar {version}.",
    download: "Go to download",
    understood: "Got it",
  },
  zh: {
    olderHead: "正在运行你自己的 aar {own}——随附版本是 {bundled}",
    olderText: "Aar Desktop 启动的是 {program}。Aar Desktop 的更新只会更新随附的 aar，不会更新这个程序。",
    missingHead: "正在运行旧版本的 aar（{own}）",
    missingText: "Aar Desktop 启动的是 {program}。这份 Aar Desktop 没有随附 aar；安装程序会带来匹配的版本。",
    unsafe: "这个旧版本缺少 Aar Desktop 所依赖的保护功能（aar 0.5.4 及以上版本才有）。",
    use: "使用随附版本",
    keep: "保留我自己的",
    kept: "将继续使用你自己的 aar。可以在 ⚙ → 常规 → 高级 → 代理程序 中更改（留空 = 随附版本）。",
    switching: "正在切换…",
    switched: "Aar Desktop 现在使用随附的 aar {version}。",
    download: "前往下载",
    understood: "知道了",
  },
});

/** Rust `agent_origin`. */
export interface AgentOrigin {
  /** The bundled runtime is what gets started. */
  bundled: boolean;
  /** Version of the bundled aar ("" = this copy has none). */
  bundledVersion: string;
  /** Program that gets started ("" = none found). */
  program: string;
}

export interface OriginHost {
  addCard(card: HTMLElement): void;
  /** Clear the agent program, restart; returns the version that runs now. */
  useBundled(): Promise<string>;
}

/** First aar that knows AAR_SAFETY_PROFILE (see agent_process.rs). */
const SAFE_VERSION = "0.5.4";
const SEEN_KEY = "aar-ui:own-aar-seen";

export function readOrigin(): Promise<AgentOrigin | null> {
  return invoke<AgentOrigin | null>("agent_origin").catch(() => null);
}

/** Is release `a` older than `b`? Development versions count as their release; unreadable = no. */
export function olderThan(a: string, b: string): boolean {
  const parse = (v: string) => /^(\d+)\.(\d+)\.(\d+)/.exec(v)?.slice(1).map(Number);
  const [x, y] = [parse(a), parse(b)];
  if (!x || !y) return false;
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] < y[i];
}

/** After the start: `own` (version the running aar reports) is outdated → card, once per version pair. */
export function warnOldAar(host: OriginHost, origin: AgentOrigin, own: string) {
  const { bundled, bundledVersion, program } = origin;
  if (bundled || !olderThan(own, bundledVersion || SAFE_VERSION)) return;
  const key = `${program}|${own}|${bundledVersion}`;
  if (localStorage.getItem(SEEN_KEY) === key) return;

  const el = document.createElement("div");
  el.className = "permission origin-card";
  const q = document.createElement("div");
  q.className = "q";
  q.textContent = `⚠ ${bundledVersion ? t("olderHead", { own, bundled: bundledVersion }) : t("missingHead", { own })}`;
  el.append(q);
  const panel = new Panel(el);
  const text = t(bundledVersion ? "olderText" : "missingText", { program });
  panel.say(olderThan(own, SAFE_VERSION) ? `${text} ${t("unsafe")}` : text);
  const close = (msg?: string) => {
    if (msg) panel.say(msg);
    panel.buttons();
    el.classList.add("resolved");
  };
  const dismiss = (msg?: string) => {
    localStorage.setItem(SEEN_KEY, key);
    close(msg);
  };
  if (bundledVersion) {
    const use = async () => {
      panel.lock(true);
      panel.progress(t("switching"), null);
      try {
        const version = await host.useBundled();
        panel.done();
        close(t("switched", { version: version || bundledVersion }));
      } catch (e) {
        panel.done();
        panel.lock(false);
        panel.say(e instanceof Error ? e.message : String(e));
      }
      // The restart loads the conversation again, which clears the chat.
      if (!el.isConnected) host.addCard(el);
    };
    panel.buttons(
      button(t("use"), true, () => void use(), "btn-origin-use"),
      button(t("keep"), false, () => dismiss(t("kept")), "btn-origin-keep"),
    );
  } else {
    panel.buttons(
      button(t("download"), true, () => void invoke("update_open_page", { version: null }).catch((e) => panel.say(String(e))), "btn-origin-download"),
      button(t("understood"), false, () => dismiss(), "btn-origin-keep"),
    );
  }
  host.addCard(el);
}
