// Safety around aar for office users:
// - Windows folder permissions aar lowered (Low integrity label of its
//   `windows` sandbox; src-tauri/src/integrity.rs). An older aar did that to the
//   working folder – for the widget the home folder: programs started from there
//   run restricted, installers fail → card at start with "Repair". Workspaces
//   aar recorded on purpose → Settings → Troubleshooting with "Reset".
//   Aar only touches folders it can have changed itself.
// - Safety settings of ~/.aar/config.json (shared with the aar command line)
//   that the widget's AAR_SAFETY_PROFILE=desktop overrides: one warning card per
//   distinct set and a notice in Settings → Advanced. Experts can let the
//   config apply (setting `configSafety`).

import { invoke } from "@tauri-apps/api/core";
import { strings } from "./i18n";
import { button, Panel } from "./updates";

const t = strings({
  de: {
    lowHead: "Die Windows-Rechte deines Benutzerordners sind herabgesetzt",
    lowText:
      "Eine ältere Version von Aar hat diesen Ordnern die Windows-Markierung „niedrige Vertrauensstufe“ gegeben. Programme, die von dort starten – zum Beispiel heruntergeladene Installationsprogramme – laufen dadurch eingeschränkt, und Installieren schlägt fehl. Aar kann die Markierung entfernen; deine Dateien bleiben unverändert. Bei großen Ordnern dauert das einige Minuten.",
    repair: "Reparieren",
    later: "Später",
    laterDone: "Beim nächsten Start prüft Aar wieder. Du findest das auch unter ⚙ → Allgemein → Fehlersuche.",
    repairing: "Repariere… das kann einige Minuten dauern.",
    repaired: "Repariert. Programme aus diesen Ordnern laufen wieder normal.",
    repairLeft: "Nicht alles ließ sich reparieren. Hilfe: PowerShell öffnen und für jeden Ordner ausführen:",
    repairError: "{path}: {error}",
    folderHead: "Ordnerrechte (Windows)",
    folderHint:
      "Ordner, deren Windows-Rechte aar herabgesetzt hat: für seine Sandbox (nur mit eigenen Sicherheitseinstellungen) oder versehentlich durch eine ältere Version. Andere Ordner fasst Aar nicht an.",
    sourceHome: "Benutzerordner",
    sourceWorkdir: "Arbeitsordner",
    sourceSandbox: "Sandbox-Ordner von aar",
    stateLow: "Rechte herabgesetzt",
    stateNormal: "normal",
    stateInherited: "von einem übergeordneten Ordner geerbt – nicht von Aar gesetzt",
    reset: "Zurücksetzen",
    resetting: "Setze zurück…",
    cfgHead: "Einige Sicherheitseinstellungen aus der aar-Konfiguration gelten hier nicht",
    cfgText:
      "Aar Desktop teilt sich die Datei {path} mit dem aar-Befehl. Zu deinem Schutz ignoriert Aar Desktop daraus: {items}. Aar Desktop fragt immer, bevor es Dateien ändert oder Befehle ausführt. Im aar-Befehl gelten die Einstellungen weiter. Fachleute können sie unter ⚙ → Sprachmodell-Verbindung → Erweitert auch hier zulassen.",
    cfgOwnAar: "Das gilt mit dem mitgelieferten aar und mit aar ab Version 0.5.4 – ältere Versionen wenden die Einstellungen noch an.",
    understood: "Verstanden",
    cfgShared:
      "Diese Datei nutzt auch der aar-Befehl. Sicherheitseinstellungen daraus (Sandbox, Nachfragen, Sperrlisten) gelten in Aar Desktop nicht – hier fragt Aar immer, bevor es etwas ändert.",
    cfgSharedExpert:
      "Diese Datei nutzt auch der aar-Befehl. Ihre Sicherheitseinstellungen gelten auch hier (Sandbox, Nachfragen, Sperrlisten) – so, wie sie in der Datei stehen.",
    cfgIgnored: "Wird hier ignoriert: {items}.",
    configSafety: "Sicherheitseinstellungen der aar-Konfiguration verwenden (für Fachleute)",
    configSafetyHint:
      "Aus: Aar arbeitet ohne Sandbox, fragt vor Änderungen und nutzt die eingebauten Sperrlisten – egal, was in der Datei steht. An: Die Datei bestimmt das, auch eine Sandbox, die Ordnerrechte ändert.",
    sandbox: "Sandbox „{mode}“",
    approveWrites: "Schreiben ohne Nachfrage",
    approveExecute: "Befehle ohne Nachfrage",
    denyLists: "eigene Sperrlisten statt der eingebauten (die eingebauten gelten immer)",
  },
  en: {
    lowHead: "The Windows permissions of your user folder are lowered",
    lowText:
      "An older version of Aar gave these folders the Windows label “low integrity”. Programs started from there – downloaded installers, for example – run restricted, and installing fails. Aar can remove the label; your files stay as they are. For big folders this takes a few minutes.",
    repair: "Repair",
    later: "Later",
    laterDone: "Aar checks again at the next start. You also find this under ⚙ → General → Troubleshooting.",
    repairing: "Repairing… this can take a few minutes.",
    repaired: "Repaired. Programs from these folders run normally again.",
    repairLeft: "Not everything could be repaired. Help: open PowerShell and run for each folder:",
    repairError: "{path}: {error}",
    folderHead: "Folder permissions (Windows)",
    folderHint:
      "Folders whose Windows permissions aar lowered: for its sandbox (only with your own safety settings) or by mistake in an older version. Aar does not touch other folders.",
    sourceHome: "user folder",
    sourceWorkdir: "working folder",
    sourceSandbox: "aar sandbox folder",
    stateLow: "permissions lowered",
    stateNormal: "normal",
    stateInherited: "inherited from a folder above – not set by Aar",
    reset: "Reset",
    resetting: "Resetting…",
    cfgHead: "Some safety settings of the aar configuration do not apply here",
    cfgText:
      "Aar Desktop shares the file {path} with the aar command. To protect you, Aar Desktop ignores: {items}. Aar Desktop always asks before it changes files or runs commands. The aar command still uses these settings. Experts can allow them here too under ⚙ → Language model connection → Advanced.",
    cfgOwnAar: "This applies with the bundled aar and with aar 0.5.4 or newer – older versions still use these settings.",
    understood: "Got it",
    cfgShared:
      "The aar command uses this file too. Its safety settings (sandbox, questions, block lists) do not apply in Aar Desktop – here Aar always asks before it changes anything.",
    cfgSharedExpert:
      "The aar command uses this file too. Its safety settings apply here as well (sandbox, questions, block lists) – as they are in the file.",
    cfgIgnored: "Ignored here: {items}.",
    configSafety: "Use the safety settings of the aar configuration (for experts)",
    configSafetyHint:
      "Off: Aar works without a sandbox, asks before changes and uses the built-in block lists – whatever the file says. On: the file decides, including a sandbox that changes folder permissions.",
    sandbox: "sandbox “{mode}”",
    approveWrites: "writing without asking",
    approveExecute: "commands without asking",
    denyLists: "own block lists instead of the built-in ones (the built-in ones always apply)",
  },
  zh: {
    lowHead: "你的用户文件夹的 Windows 权限已被降低",
    lowText:
      "旧版本的 Aar 给这些文件夹加上了 Windows 的“低完整性”标记。从这里启动的程序（例如下载的安装程序）会受到限制，安装会失败。Aar 可以移除该标记，你的文件不会改变。文件夹很大时需要几分钟。",
    repair: "修复",
    later: "稍后",
    laterDone: "Aar 会在下次启动时再次检查。你也可以在 ⚙ → 常规 → 故障排除 中找到它。",
    repairing: "正在修复…可能需要几分钟。",
    repaired: "已修复。从这些文件夹启动的程序又能正常运行了。",
    repairLeft: "有些未能修复。办法：打开 PowerShell，对每个文件夹运行：",
    repairError: "{path}：{error}",
    folderHead: "文件夹权限（Windows）",
    folderHint: "aar 降低了 Windows 权限的文件夹：用于它的沙盒（仅在使用你自己的安全设置时），或旧版本误操作所致。Aar 不会改动其他文件夹。",
    sourceHome: "用户文件夹",
    sourceWorkdir: "工作文件夹",
    sourceSandbox: "aar 沙盒文件夹",
    stateLow: "权限已降低",
    stateNormal: "正常",
    stateInherited: "继承自上级文件夹——不是 Aar 设置的",
    reset: "重置",
    resetting: "正在重置…",
    cfgHead: "aar 配置中的部分安全设置在这里不生效",
    cfgText:
      "Aar Desktop 与 aar 命令共用文件 {path}。为了保护你，Aar Desktop 会忽略其中的：{items}。Aar Desktop 在修改文件或运行命令之前总会先询问。aar 命令仍然使用这些设置。专业人员可以在 ⚙ → 语言模型连接 → 高级 中让它们在这里也生效。",
    cfgOwnAar: "这适用于随附的 aar 以及 0.5.4 及以上版本的 aar——旧版本仍会使用这些设置。",
    understood: "知道了",
    cfgShared: "aar 命令也使用这个文件。其中的安全设置（沙盒、询问、禁止列表）在 Aar Desktop 中不生效——这里 Aar 在做任何修改之前总会先询问。",
    cfgSharedExpert: "aar 命令也使用这个文件。它的安全设置（沙盒、询问、禁止列表）在这里也按文件中的内容生效。",
    cfgIgnored: "在这里被忽略：{items}。",
    configSafety: "使用 aar 配置中的安全设置（适合专业人员）",
    configSafetyHint: "关闭：无论文件怎么写，Aar 都不使用沙盒、修改前先询问并使用内置禁止列表。开启：由文件决定，包括会更改文件夹权限的沙盒。",
    sandbox: "沙盒“{mode}”",
    approveWrites: "不询问就写入",
    approveExecute: "不询问就运行命令",
    denyLists: "用自己的禁止列表代替内置列表（内置列表始终生效）",
  },
});

export interface LabelFolder {
  path: string;
  source: "home" | "workdir" | "sandbox";
  low: boolean;
  explicit: boolean;
}
interface IntegrityReport {
  folders: LabelFolder[];
}
interface RepairRow {
  path: string;
  outcome: string;
}

export interface SafetyConfigInfo {
  path: string;
  safetyOverrides?: string[];
}

export interface SafetyHost {
  /** Put a card at the end of the conversation (without opening the bubble). */
  addCard(card: HTMLElement): void;
}

const SEEN_KEY = "aar-ui:safety-overrides-seen";
const $ = (id: string) => document.getElementById(id)!;

/** Plain-language list of the overridden settings. */
export function overrideItems(codes: string[]): string {
  return codes
    .map((c) => {
      if (c.startsWith("sandbox:")) return t("sandbox", { mode: c.slice(8) });
      if (c === "approve-writes") return t("approveWrites");
      if (c === "approve-execute") return t("approveExecute");
      if (c === "deny-lists") return t("denyLists");
      return c;
    })
    .join(", ");
}

/** Folders the start card offers to repair: Aar's own mistake, never a sandbox folder the user agreed to. */
export function mistakes(folders: LabelFolder[]): LabelFolder[] {
  return folders.filter((f) => f.explicit && f.source !== "sandbox");
}

function icaclsLine(path: string): string {
  return `icacls "${path.replace(/\\+$/, "")}" /setintegritylevel "(OI)(CI)M"`;
}

async function check(): Promise<LabelFolder[]> {
  try {
    return (await invoke<IntegrityReport | null>("integrity_check"))?.folders ?? [];
  } catch (e) {
    console.warn("integrity check failed", e);
    return [];
  }
}

/** Repair `paths`; returns the error lines (empty = all fine). */
async function repair(paths: string[]): Promise<string[]> {
  try {
    const rows = await invoke<RepairRow[]>("integrity_repair", { paths });
    const after = await check();
    const errors = rows
      .filter((r) => r.outcome.startsWith("error"))
      .map((r) => t("repairError", { path: r.path, error: r.outcome.replace(/^error:\s*/, "") }));
    const left = after.filter((f) => f.explicit && paths.includes(f.path)).map((f) => f.path);
    return left.length || errors.length ? [...errors, ...(errors.length ? [""] : []), ...(left.length ? left : paths).map(icaclsLine)] : [];
  } catch (e) {
    return [e instanceof Error ? e.message : String(e), "", ...paths.map(icaclsLine)];
  }
}

function card(head: string): { card: HTMLElement; panel: Panel; close: (text: string) => void } {
  const el = document.createElement("div");
  el.className = "permission safety-card";
  const q = document.createElement("div");
  q.className = "q";
  q.textContent = `⚠ ${head}`;
  el.append(q);
  const panel = new Panel(el);
  const close = (text: string) => {
    panel.say(text);
    panel.buttons();
    el.classList.add("resolved");
  };
  return { card: el, panel, close };
}

function what(lines: string[]): HTMLElement {
  const box = document.createElement("div");
  box.className = "what";
  box.textContent = lines.join("\n");
  return box;
}

export class Safety {
  private integrityShown = false;

  constructor(private host: SafetyHost) {}

  /** Once per start: a Low label an older aar set on the home/working folder → card with "Repair". */
  async checkIntegrity() {
    if (this.integrityShown) return;
    const bad = mistakes(await check());
    if (!bad.length) return;
    this.integrityShown = true;
    const paths = bad.map((f) => f.path);
    const { card: el, panel, close } = card(t("lowHead"));
    const list = what(paths);
    el.insertBefore(list, panel.text.nextSibling);
    panel.say(t("lowText"));
    const run = async () => {
      panel.lock(true);
      panel.progress(t("repairing"), null);
      const left = await repair(paths);
      panel.done();
      if (!left.length) {
        list.remove();
        close(t("repaired"));
        return;
      }
      list.textContent = left.join("\n");
      close(t("repairLeft"));
      el.append(list);
    };
    panel.buttons(button(t("repair"), true, () => void run(), "btn-integrity-repair"), button(t("later"), false, () => close(t("laterDone"))));
    this.host.addCard(el);
  }

  /** Settings → Troubleshooting: Aar's folders with their state, "Reset" where it lowered them. */
  async fillSettings(box: HTMLElement) {
    const folders = (await check()).filter((f) => f.source === "sandbox" || f.low);
    box.replaceChildren();
    box.hidden = !folders.length;
    if (!folders.length) return;
    const head = document.createElement("h4");
    head.textContent = t("folderHead");
    const hint = document.createElement("p");
    hint.className = "hint";
    hint.textContent = t("folderHint");
    box.append(head, hint);
    const source = { home: t("sourceHome"), workdir: t("sourceWorkdir"), sandbox: t("sourceSandbox") };
    for (const f of folders) {
      const row = document.createElement("div");
      row.className = "integrity-row";
      const text = document.createElement("span");
      const state = f.explicit ? t("stateLow") : f.low ? t("stateInherited") : t("stateNormal");
      text.textContent = `${f.path} · ${source[f.source]} · ${state}`;
      row.append(text);
      if (f.explicit) {
        const b = button(t("reset"), false, async () => {
          b.disabled = true;
          b.textContent = t("resetting");
          const left = await repair([f.path]);
          if (left.length) {
            const err = document.createElement("div");
            err.className = "what";
            err.textContent = left.join("\n");
            box.append(err);
            return;
          }
          void this.fillSettings(box);
        });
        b.classList.add("integrity-reset");
        row.append(b);
      }
      box.append(row);
    }
  }

  /** At start (aar only, config's safety not chosen): warn once per distinct set of ignored settings. */
  warnConfig(info: SafetyConfigInfo, bundled: boolean) {
    const codes = info.safetyOverrides ?? [];
    if (!codes.length) return;
    const key = `${info.path}|${codes.join(",")}`;
    if (localStorage.getItem(SEEN_KEY) === key) return;
    const { card: el, panel } = card(t("cfgHead"));
    const text = t("cfgText", { path: info.path, items: overrideItems(codes) });
    panel.say(bundled ? text : `${text} ${t("cfgOwnAar")}`);
    panel.buttons(
      button(
        t("understood"),
        true,
        () => {
          localStorage.setItem(SEEN_KEY, key);
          el.classList.add("resolved"); // the text stays readable
        },
        "btn-safety-understood",
      ),
    );
    this.host.addCard(el);
  }

  /** Settings → Advanced: switch texts, the shared-file hint and what is ignored. */
  settingsNotice(info: SafetyConfigInfo | null, expert: boolean) {
    $("config-safety-label").textContent = t("configSafety");
    $("config-safety-hint").textContent = t("configSafetyHint");
    $("config-shared").textContent = expert ? t("cfgSharedExpert") : t("cfgShared");
    const codes = expert ? [] : (info?.safetyOverrides ?? []);
    const warn = $("config-safety");
    warn.hidden = !codes.length;
    warn.textContent = codes.length ? t("cfgIgnored", { items: overrideItems(codes) }) : "";
  }
}
