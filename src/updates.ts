// New versions: look for one when the widget starts (setting `updateCheck`),
// offer it in a card, install it when the user says so. Settings → General has
// the switch and "Check now", Troubleshooting the way back ("Install previous
// version"). Rust side: src-tauri/src/updates.rs (signed packages from the
// GitHub releases; the installed app and the AppImage replace themselves,
// other copies get the release page).

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { strings } from "./i18n";

const t = strings({
  de: {
    head: "Updates",
    checkLabel: "Beim Start nach neuen Versionen suchen",
    checkHint:
      "Fragt bei GitHub nach, ob es eine neue Version gibt (GitHub sieht dabei deine IP-Adresse). Installiert wird nur, wenn du es bestätigst.",
    checkNow: "Jetzt prüfen",
    checking: "Suche nach einer neuen Version…",
    upToDate: "Du hast die neueste Version ({current}).",
    rollback: "Vorherige Version installieren…",
    rollbackTip: "Falls nach einem Update etwas nicht mehr geht: die Version davor wieder installieren",
    rollbackLooking: "Suche die vorherige Version…",
    rollbackNone:
      "Es gibt keine ältere Version, die Aar selbst installieren kann. Ältere Versionen findest du auf der Download-Seite.",
    rollbackAsk:
      "Version {version} installieren? Aar wird dafür beendet und neu gestartet. Einstellungen, Gespräche und Erweiterungen bleiben erhalten.",
    rollbackGo: "Version {version} installieren",
    cancel: "Abbrechen",
    available: "Neue Version {version} ist da",
    availableText: "Du hast {current}. Einstellungen, Gespräche und Erweiterungen bleiben beim Aktualisieren erhalten.",
    availablePage: "Du hast {current}. Diese Installation aktualisiert sich nicht selbst – hol dir die neue Version von der Download-Seite.",
    install: "Jetzt aktualisieren",
    whatsNew: "Was ist neu?",
    openPage: "Download-Seite öffnen",
    later: "Später",
    skip: "Diese Version überspringen",
    laterDone: "Beim nächsten Start fragt Aar wieder.",
    skipDone: "Version {version} wird nicht mehr angeboten.",
    downloading: "Lade Version {version} herunter…",
    installing: "Aar wird beendet, aktualisiert und neu gestartet…",
    changed: "Inzwischen gibt es eine andere Version – bitte noch einmal prüfen.",
  },
  en: {
    head: "Updates",
    checkLabel: "Look for new versions at start",
    checkHint:
      "Asks GitHub whether there is a new version (GitHub sees your IP address). It is only installed when you confirm.",
    checkNow: "Check now",
    checking: "Looking for a new version…",
    upToDate: "You have the newest version ({current}).",
    rollback: "Install previous version…",
    rollbackTip: "If something stopped working after an update: install the version before again",
    rollbackLooking: "Looking for the previous version…",
    rollbackNone: "There is no older version Aar can install itself. Older versions are on the download page.",
    rollbackAsk:
      "Install version {version}? Aar quits and restarts for this. Settings, conversations and extensions are kept.",
    rollbackGo: "Install version {version}",
    cancel: "Cancel",
    available: "New version {version} is available",
    availableText: "You have {current}. Settings, conversations and extensions are kept when updating.",
    availablePage: "You have {current}. This installation does not update itself – get the new version from the download page.",
    install: "Update now",
    whatsNew: "What's new?",
    openPage: "Open download page",
    later: "Later",
    skip: "Skip this version",
    laterDone: "Aar asks again at the next start.",
    skipDone: "Version {version} will not be offered again.",
    downloading: "Downloading version {version}…",
    installing: "Aar quits, updates and restarts…",
    changed: "Another version is available by now – please check again.",
  },
  zh: {
    head: "更新",
    checkLabel: "启动时检查新版本",
    checkHint: "向 GitHub 查询是否有新版本（GitHub 会看到你的 IP 地址）。只有在你确认后才会安装。",
    checkNow: "立即检查",
    checking: "正在检查新版本…",
    upToDate: "你使用的是最新版本（{current}）。",
    rollback: "安装上一个版本…",
    rollbackTip: "如果更新后某些功能无法使用：重新安装之前的版本",
    rollbackLooking: "正在查找上一个版本…",
    rollbackNone: "没有 Aar 可以自行安装的旧版本。旧版本可以在下载页面找到。",
    rollbackAsk: "安装版本 {version}？Aar 会因此退出并重新启动。设置、对话和扩展都会保留。",
    rollbackGo: "安装版本 {version}",
    cancel: "取消",
    available: "新版本 {version} 已发布",
    availableText: "你当前的版本是 {current}。更新时设置、对话和扩展都会保留。",
    availablePage: "你当前的版本是 {current}。此安装不会自行更新 – 请从下载页面获取新版本。",
    install: "立即更新",
    whatsNew: "有哪些新内容？",
    openPage: "打开下载页面",
    later: "稍后",
    skip: "跳过此版本",
    laterDone: "下次启动时 Aar 会再次询问。",
    skipDone: "不会再提示版本 {version}。",
    downloading: "正在下载版本 {version}…",
    installing: "Aar 正在退出、更新并重新启动…",
    changed: "现在有另一个版本可用 – 请重新检查。",
  },
});

export interface UpdateInfo {
  available: boolean;
  version: string;
  current: string;
  /** This copy replaces itself (installed app, AppImage); else: release page. */
  selfInstall: boolean;
  /** Automatic checks are off (debug build, AAR_DESKTOP_NO_UPDATE). */
  disabled: boolean;
}

export interface UpdateHost {
  /** Put a card at the end of the conversation (without opening the bubble). */
  addCard(card: HTMLElement): void;
  /** End a running answer and aar (it saves the conversation) before the files are replaced. */
  beforeInstall(): Promise<void>;
  /** The installation failed after aar was stopped: connect again. */
  afterFailure(): void;
  updateCheck(): Promise<boolean>;
  skipped(): Promise<string>;
}

type Kind = "update" | "rollback";

/** Wait this long after the start: the update check must not slow down connecting. */
const AUTO_DELAY_MS = (globalThis as { __aarUpdateDelay?: number }).__aarUpdateDelay ?? 8000; // UI test: shorter

const $ = (id: string) => document.getElementById(id)!;

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export function button(label: string, primary: boolean, run: () => void, id?: string): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = primary ? "primary" : "secondary";
  b.textContent = label;
  if (id) b.id = id;
  b.addEventListener("click", run);
  return b;
}

/** Text, buttons and a progress bar – used in the chat card and in the settings. */
export class Panel {
  readonly text = document.createElement("p");
  readonly actions = document.createElement("div");
  private row: HTMLElement | null = null;
  private bar: HTMLProgressElement | null = null;

  constructor(readonly root: HTMLElement) {
    this.text.className = "ask-text";
    this.actions.className = "actions";
    root.append(this.text, this.actions);
  }

  say(text: string) {
    this.text.textContent = text;
  }

  buttons(...list: HTMLButtonElement[]) {
    this.actions.replaceChildren(...list);
    this.actions.hidden = !list.length;
  }

  lock(on: boolean) {
    for (const b of this.actions.querySelectorAll("button")) b.disabled = on;
  }

  progress(label: string, fraction: number | null) {
    if (!this.row) {
      this.row = document.createElement("div");
      this.row.className = "progress-row";
      this.row.append(document.createElement("span"));
      this.bar = document.createElement("progress");
      this.bar.max = 1;
      this.row.append(this.bar);
      this.root.append(this.row);
    }
    this.row.querySelector("span")!.textContent = label;
    if (fraction === null) this.bar!.removeAttribute("value");
    else this.bar!.value = fraction;
  }

  done() {
    this.row?.remove();
    this.row = this.bar = null;
  }
}

const mb = (n: number) => `${(n / 1048576).toFixed(1)} MB`;

export class Updates {
  /** The open offer in the chat (one at a time). */
  private card: HTMLElement | null = null;
  private installing = false;

  constructor(private host: UpdateHost) {
    $("btn-update-now").addEventListener("click", () => void this.checkNow());
    $("btn-rollback").addEventListener("click", () => void this.rollback());
  }

  /** Static texts of the settings part (also after a language change). */
  applyStatic() {
    $("update-head").textContent = t("head");
    $("update-check-label").textContent = t("checkLabel");
    $("update-check-hint").textContent = t("checkHint");
    $("btn-update-now").textContent = t("checkNow");
    $("btn-rollback").textContent = t("rollback");
    $("btn-rollback").dataset.tip = t("rollbackTip");
  }

  /** Settings opened: fresh texts, no old results. */
  open() {
    this.applyStatic();
    if (this.installing) return;
    for (const id of ["update-box", "rollback-box"]) {
      $(id).hidden = true;
      $(id).replaceChildren();
    }
  }

  /** Once after the start, unless switched off or skipped. */
  autoCheck() {
    setTimeout(async () => {
      if (!(await this.host.updateCheck().catch(() => true))) return;
      let info: UpdateInfo;
      try {
        info = await invoke<UpdateInfo>("update_check", { manual: false });
      } catch (e) {
        console.warn("update check failed", e); // offline, no manifest yet: not the user's problem
        return;
      }
      if (!info.available || info.disabled) return;
      if (info.version === (await this.host.skipped().catch(() => ""))) return;
      this.offer(info);
    }, AUTO_DELAY_MS);
  }

  /** The card in the chat. */
  offer(info: UpdateInfo) {
    this.card?.remove();
    const card = document.createElement("div");
    card.className = "permission update-offer";
    const q = document.createElement("div");
    q.className = "q";
    q.textContent = `⬆ ${t("available", { version: info.version })}`;
    card.append(q);
    const panel = new Panel(card);
    const close = (text: string) => {
      panel.say(text);
      panel.buttons();
      card.classList.add("resolved");
      if (this.card === card) this.card = null;
    };
    const whatsNew = button(t("whatsNew"), false, () => void this.openPage(info.version));
    const later = button(t("later"), false, () => close(t("laterDone")), "btn-update-later");
    const skip = button(
      t("skip"),
      false,
      async () => {
        await invoke("set_update_skip", { version: info.version }).catch(() => undefined);
        close(t("skipDone", { version: info.version }));
      },
      "btn-update-skip",
    );
    if (info.selfInstall) {
      panel.say(t("availableText", { current: info.current }));
      panel.buttons(button(t("install"), true, () => void this.install("update", info, panel), "btn-update-install"), whatsNew, later, skip);
    } else {
      panel.say(t("availablePage", { current: info.current }));
      panel.buttons(button(t("openPage"), true, () => void this.openPage(info.version), "btn-update-page"), later, skip);
    }
    this.card = card;
    this.host.addCard(card);
  }

  private async checkNow() {
    const box = this.box("update-box");
    const panel = new Panel(box);
    panel.say(t("checking"));
    panel.buttons();
    let info: UpdateInfo;
    try {
      info = await invoke<UpdateInfo>("update_check", { manual: true });
    } catch (e) {
      panel.say(errText(e));
      return;
    }
    if (!info.available) {
      panel.say(t("upToDate", { current: info.current }));
      return;
    }
    panel.say(`${t("available", { version: info.version })}. ${t(info.selfInstall ? "availableText" : "availablePage", { current: info.current })}`);
    panel.buttons(
      info.selfInstall
        ? button(t("install"), true, () => void this.install("update", info, panel))
        : button(t("openPage"), true, () => void this.openPage(info.version)),
      button(t("whatsNew"), false, () => void this.openPage(info.version)),
    );
  }

  private async rollback() {
    const box = this.box("rollback-box");
    const panel = new Panel(box);
    panel.say(t("rollbackLooking"));
    panel.buttons();
    let info: UpdateInfo;
    try {
      info = await invoke<UpdateInfo>("update_rollback_find");
    } catch (e) {
      panel.say(errText(e));
      return;
    }
    const cancel = button(t("cancel"), false, () => {
      box.hidden = true;
      box.replaceChildren();
    });
    if (!info.available) {
      panel.say(t("rollbackNone"));
      panel.buttons(button(t("openPage"), false, () => void this.openPage(null)));
    } else if (!info.selfInstall) {
      panel.say(t("availablePage", { current: info.current }));
      panel.buttons(button(t("openPage"), true, () => void this.openPage(info.version)), cancel);
    } else {
      panel.say(t("rollbackAsk", { version: info.version }));
      panel.buttons(
        button(t("rollbackGo", { version: info.version }), true, () => void this.install("rollback", info, panel), "btn-rollback-go"),
        cancel,
      );
    }
  }

  /** A fresh box in the settings for one result. */
  private box(id: string): HTMLElement {
    const box = $(id);
    box.replaceChildren();
    box.hidden = false;
    return box;
  }

  private async openPage(version: string | null) {
    await invoke("update_open_page", { version }).catch((e) => console.warn("open page", e));
  }

  /** Download, then end aar and let Rust install (Windows: the setup takes over). */
  private async install(kind: Kind, info: UpdateInfo, panel: Panel) {
    if (this.installing) return;
    this.installing = true;
    panel.lock(true);
    try {
      // Look again right before: the release found earlier is what Rust holds
      // now only if nothing else (rollback ↔ update) was looked up meanwhile.
      const now = await invoke<UpdateInfo>(kind === "update" ? "update_check" : "update_rollback_find", kind === "update" ? { manual: true } : {});
      if (!now.available || now.version !== info.version) throw new Error(t("changed"));
      const label = t("downloading", { version: info.version });
      panel.progress(label, null);
      const unlisten = await listen<{ done: number; total: number }>("update://progress", (e) => {
        const { done, total } = e.payload;
        panel.progress(total ? `${label} ${mb(done)} / ${mb(total)}` : label, total ? done / total : null);
      });
      try {
        await invoke("update_download", { version: info.version });
      } finally {
        unlisten();
      }
      panel.progress(t("installing"), null);
      await this.host.beforeInstall();
      try {
        await invoke("update_apply", { version: info.version });
      } catch (e) {
        this.host.afterFailure();
        throw e;
      }
    } catch (e) {
      panel.done();
      panel.say(errText(e));
      panel.lock(false);
      this.installing = false;
    }
  }
}
