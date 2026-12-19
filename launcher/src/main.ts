import "./styles.css";
import { api, initBridge, onDragDrop, onLog } from "./bridge";
import { LANGUAGES, languageLabel, setUiLang, t } from "./i18n";
import {
  brandMark,
  icon,
  illustrationDrop,
  illustrationPackages,
  illustrationRecents,
  illustrationRoot,
} from "./icons";
import type {
  DirListing,
  LauncherState,
  LogLine,
  PackageInfo,
  ProjectInfo,
  ResultBanner,
  StepState,
  SystemStatus,
  UiLang,
  UpdateResult,
  UpdateStatus,
  View,
} from "./types";

type LogSink = "compile" | "package" | "terminal" | "settings";
type CompileMode = "compile" | "run" | "check";

const DEFAULT_STATE: LauncherState = {
  theme: "light",
  language: "en",
  defaultLanguage: "python",
  owPath: "",
  projectsDir: "",
  coloredLogs: true,
  autoUpdate: true,
  recents: [],
};

let state: LauncherState = { ...DEFAULT_STATE };
let view: View = "compile";
let sidebarOpen = false;
let rendered = false;

let status: SystemStatus | null = null;
let packages: PackageInfo[] = [];
let packageFilter = "";
let packagesLoaded = false;

let selectedProject: ProjectInfo | null = null;
let compileLog: LogLine[] = [];
let compileBusy = false;
let compileProgress: { percent: number; steps: StepState[] } = { percent: 0, steps: [] };
let compileResult: ResultBanner | null = null;

let packageLog: LogLine[] = [];
let packageBusy: string | null = null;
let packageResult: ResultBanner | null = null;

let installLog: LogLine[] = [];
let installBusy: string | null = null;
let installResult: ResultBanner | null = null;

let updateStatus: UpdateStatus | null = null;
let updateBusy: "check" | "install" | null = null;
let updateResult: UpdateResult | null = null;
let updateError: string | null = null;
let autoUpdateStarted = false;

let terminalLog: LogLine[] = [];
let terminalCommand = "";
let terminalBusy = false;
let terminalRoot = false;

let picker: {
  open: boolean;
  mode: "compile" | "projects";
  listing: DirListing | null;
  error: string | null;
  loading: boolean;
  input: string;
} = { open: false, mode: "compile", listing: null, error: null, loading: false, input: "" };

let currentTaskId = "";
let logSink: LogSink = "compile";
let lastStderr: string[] = [];
let toastTimer: number | undefined;

// ------------------------------------------------------------------ utils ---

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function escapeAttr(value: string): string {
  return escapeHtml(value).replace(/'/g, "&#39;");
}

function errorText(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  try {
    return JSON.stringify(error);
  } catch {
    return String(error);
  }
}

function dirOf(path: string): string {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return index > 0 ? path.slice(0, index) : path;
}

function quoteArg(value: string): string {
  return /[\s"']/.test(value) ? `"${value.replace(/"/g, '\\"')}"` : value;
}

function formatDate(timestamp: number): string {
  try {
    return new Intl.DateTimeFormat(state.language === "it" ? "it-IT" : "en-GB", {
      day: "2-digit",
      month: "short",
      year: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(timestamp));
  } catch {
    return new Date(timestamp).toLocaleString();
  }
}

function renderText(text: string): string {
  if (!state.coloredLogs) {
    return escapeHtml(text.replace(/\u001b\[[0-9;]*m/g, ""));
  }
  let out = "";
  let open = 0;
  let last = 0;
  const regex = /\u001b\[([0-9;]*)m/g;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(text)) !== null) {
    out += escapeHtml(text.slice(last, match.index));
    last = regex.lastIndex;
    while (open > 0) {
      out += "</span>";
      open -= 1;
    }
    const code = match[1];
    if (code === "0" || code === "") continue;
    let cls = "";
    if (code.includes("31") || code.includes("91")) cls = "ansi-red";
    else if (code.includes("32") || code.includes("92")) cls = "ansi-green";
    else if (code.includes("33") || code.includes("93")) cls = "ansi-yellow";
    else if (code.includes("1")) cls = "ansi-bold";
    if (cls) {
      out += `<span class="${cls}">`;
      open += 1;
    }
  }
  out += escapeHtml(text.slice(last));
  while (open > 0) {
    out += "</span>";
    open -= 1;
  }
  return out;
}

function logArray(sink: LogSink): LogLine[] {
  if (sink === "compile") return compileLog;
  if (sink === "package") return packageLog;
  if (sink === "terminal") return terminalLog;
  return installLog;
}

function rootStateMeta(current: SystemStatus | null): {
  label: string;
  dot: "ok" | "warn" | "missing";
  pill: string;
  detail: string;
} {
  const stateName = current?.rootState ?? (current?.root ? "granted" : "not-installed");
  switch (stateName) {
    case "not-needed":
      return {
        label: t("Not needed", "Non necessario"),
        dot: "ok",
        pill: "ok",
        detail: current?.rootDetail ?? t("Root is not needed on this system.", "Il root non serve su questo sistema."),
      };
    case "granted":
      return {
        label: t("Root granted", "Root concesso"),
        dot: "ok",
        pill: "ok",
        detail: current?.rootDetail ?? t("Root access granted.", "Accesso root concesso."),
      };
    case "available":
      return {
        label: t("Root available", "Root disponibile"),
        dot: "warn",
        pill: "warn",
        detail: current?.rootDetail ?? t("Root is available. Request access.", "Root disponibile. Chiedi l'accesso."),
      };
    case "denied":
      return {
        label: t("Root denied", "Root negato"),
        dot: "missing",
        pill: "missing",
        detail: current?.rootDetail ?? t("Root access was denied.", "Accesso root negato."),
      };
    default:
      return {
        label: t("Root not available", "Root non disponibile"),
        dot: "missing",
        pill: "missing",
        detail: current?.rootDetail ?? t("Root is not installed.", "Root non installato."),
      };
  }
}

function pushLog(sink: LogSink, kind: LogLine["kind"], text: string): void {
  const line: LogLine = { kind, text };
  logArray(sink).push(line);
  const body = document.getElementById(`log-${sink}`);
  if (!body) return;
  body.querySelector(".log-empty")?.remove();
  const row = document.createElement("div");
  row.className = `log-line ${kind}`;
  row.innerHTML = renderText(text);
  body.appendChild(row);
  body.scrollTop = body.scrollHeight;
}

function applyTheme(): void {
  document.documentElement.dataset.theme = state.theme;
  document.documentElement.lang = state.language === "it" ? "it" : "en";
}

function persist(): void {
  void api.saveState(JSON.stringify(state)).catch(() => {});
}

function showToast(message: string, kind: "ok" | "err" = "ok"): void {
  const root = document.getElementById("toast-root");
  if (!root) return;
  root.innerHTML = `<div class="toast ${kind}">${icon(kind === "ok" ? "check" : "alert")}<span>${escapeHtml(message)}</span></div>`;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    const current = document.getElementById("toast-root");
    if (current) current.innerHTML = "";
  }, 2600);
}

// ------------------------------------------------------------------- data ---

async function refreshStatus(shouldRender = true): Promise<void> {
  try {
    status = await api.systemStatus(state.owPath, state.defaultLanguage);
  } catch {
    status = null;
  }
  if (shouldRender && rendered) renderApp();
}

async function refreshPackages(shouldRender = true): Promise<void> {
  try {
    packages = await api.listPackages();
    packagesLoaded = true;
  } catch {
    packages = [];
    packagesLoaded = true;
  }
  if (shouldRender && rendered) renderApp();
}

// --------------------------------------------------------------- fragments ---

function statusDot(stateClass: "ok" | "warn" | "missing"): string {
  return `<span class="dot ${stateClass}"></span>`;
}

function sidebarStatusHtml(): string {
  if (!status) {
    return `<div class="system-card">
      <div class="system-head"><span>${t("System","Sistema")}</span></div>
      <div class="system-loading">${t("Checking the tools...","Controllo strumenti...")}</div>
    </div>`;
  }
  const cliOk = status.cliInstalled;
  const cliValue = cliOk
    ? (status.owVersion ?? "ow").replace(/^ow\s+/, "ow ")
    : t("Not installed","Non installato");
  const runtimeClass: "ok" | "warn" | "missing" =
    status.runtime.found === status.runtime.total
      ? "ok"
      : status.runtime.found > 0
        ? "warn"
        : "missing";
  const runtimeValue = `${status.runtime.found}/${status.runtime.total} ${t("tools","strumenti")}`;
  const frameworkOk = status.framework.installed;
  const frameworkValue = frameworkOk
    ? (status.framework.version ? `v${status.framework.version}` : t("Ready","Pronto"))
    : t("Not installed","Non installato");
  const row = (label: string, cls: "ok" | "warn" | "missing", value: string): string =>
    `<div class="system-row">
      ${statusDot(cls)}
      <span class="system-label">${label}</span>
      <span class="system-value" title="${escapeAttr(value)}">${escapeHtml(value)}</span>
    </div>`;
  const rootMeta = rootStateMeta(status);
  const rootRow = status.android
    ? row("Root", rootMeta.dot, `${rootMeta.label}${status.rootSuPath ? ` · ${status.rootSuPath}` : ""}`)
    : "";
  return `<div class="system-card">
    <div class="system-head">
      <span>${t("System","Sistema")}</span>
      <button class="link-btn" data-nav="settings">${t("Manage","Gestisci")} ${icon("arrowRight")}</button>
    </div>
    ${row("CLI", cliOk ? "ok" : "missing", cliValue)}
    ${row("Runtime", runtimeClass, runtimeValue)}
    ${row("Framework", frameworkOk ? "ok" : "missing", frameworkValue)}
    ${rootRow}
  </div>`;
}

function sidebarHtml(): string {
  const navItem = (id: View, iconName: string, label: string, badge = ""): string => `
    <button class="nav-item ${view === id ? "active" : ""}" data-nav="${id}">
      ${icon(iconName)}
      <span class="nav-label">${label}</span>
      ${badge ? `<span class="nav-badge">${badge}</span>` : ""}
    </button>`;
  const recentBadge = state.recents.length > 0 ? String(state.recents.length) : "";
  return `<aside class="sidebar ${sidebarOpen ? "open" : ""}">
    <div class="brand">
      <div class="brand-mark">${brandMark()}</div>
      <div class="brand-text">
        <div class="brand-name">OpenWork</div>
        <div class="brand-sub">${t("Launcher","Launcher")}</div>
      </div>
      <button class="icon-btn sidebar-close" data-action="close-sidebar" aria-label="${escapeAttr(t("Close menu","Chiudi menu"))}">${icon("x")}</button>
    </div>
    <nav class="nav" aria-label="${escapeAttr(t("Main menu","Menu principale"))}">
      ${navItem("compile", "bolt", t("Compile","Compila"))}
      ${navItem("packages", "box", t("Packages","Pacchetti"), packagesLoaded ? String(packages.length) : "")}
      ${navItem("recents", "history", t("Recents","Recenti"), recentBadge)}
      ${navItem("terminal", "terminal", t("Terminal","Terminale"))}
      ${navItem("settings", "sliders", t("Settings","Impostazioni"))}
    </nav>
    <div class="sidebar-foot">
      ${sidebarStatusHtml()}
      <div class="sidebar-credit">OpenWork Launcher <span>·</span> 0.0.3</div>
    </div>
  </aside>`;
}

function rootWarningHtml(): string {
  if (!status || !status.android || status.cliInstalled) return "";
  return `<div class="notice">
    <div class="notice-art">${illustrationRoot()}</div>
    <div class="notice-text">
      <strong>${t("OpenWork CLI missing", "CLI OpenWork assente")}</strong>
      <p>${escapeHtml(t(
        "The launcher is ready. Open Settings to download the Android CLI.",
        "La app è pronta. Apri Impostazioni per scaricare la CLI Android.",
      ))}</p>
    </div>
    <button class="btn secondary" data-nav="settings">${icon("sliders")} ${t("Open Settings", "Apri Impostazioni")}</button>
  </div>`;
}

function logPanel(
  sink: LogSink,
  lines: LogLine[],
  title: string,
  statusText = "",
  statusClass = "idle",
): string {
  const body = lines.length
    ? lines.map((line) => `<div class="log-line ${line.kind}">${renderText(line.text)}</div>`).join("")
    : `<div class="log-empty">${t("No output yet.","Nessun output per ora.")}</div>`;
  return `<div class="log-card">
    <div class="log-head">
      <div class="log-title">
        ${icon("terminal")}
        <span>${title}</span>
        ${statusText ? `<span class="log-pill ${statusClass}">${statusText}</span>` : ""}
      </div>
      <div class="log-tools">
        <button class="chip-btn" data-action="copy-log" data-sink="${sink}" title="${escapeAttr(t("Copy log","Copia log"))}" aria-label="${escapeAttr(t("Copy log","Copia log"))}">${icon("copy")}</button>
        <button class="chip-btn" data-action="clear-log" data-sink="${sink}" title="${escapeAttr(t("Clear log","Pulisci log"))}" aria-label="${escapeAttr(t("Clear log","Pulisci log"))}">${icon("trash")}</button>
      </div>
    </div>
    <div class="log-body" id="log-${sink}">${body}</div>
  </div>`;
}

function resultHtml(result: ResultBanner | null): string {
  if (!result) return "";
  return `<div class="result-banner ${result.ok ? "ok" : "bad"}">
    <div class="result-icon">${icon(result.ok ? "check" : "alert")}</div>
    <div class="result-copy">
      <strong>${escapeHtml(result.title)}</strong>
      <p>${escapeHtml(result.detail)}</p>
    </div>
  </div>`;
}

// ---------------------------------------------------------------- sidebar ---

function renderApp(): void {
  rendered = true;
  applyTheme();
  const root = document.getElementById("app");
  if (!root) return;
  root.innerHTML = `<div class="app-shell">
    <button class="backdrop ${sidebarOpen ? "show" : ""}" data-action="close-sidebar" aria-label="${escapeAttr(t("Close menu","Chiudi menu"))}" tabindex="-1"></button>
    ${sidebarHtml()}
    <div class="main-col">
      <header class="mobile-bar">
        <button class="icon-btn" data-action="open-sidebar" aria-label="${escapeAttr(t("Open menu","Apri menu"))}">${icon("menu")}</button>
        <div class="mobile-brand">
          <span class="mobile-brand-mark">${brandMark()}</span>
          <span class="mobile-title">OpenWork Launcher</span>
        </div>
        ${status ? statusDot(status.cliInstalled ? "ok" : "missing") : ""}
      </header>
      <main class="content">${viewHtml()}</main>
    </div>
    ${picker.open ? pickerHtml() : ""}
    <div id="toast-root"></div>
  </div>`;
}

// ----------------------------------------------------------------- compile ---

function dropzoneHtml(): string {
  return `<div class="dropzone" id="dropzone">
    <div class="drop-art">${illustrationDrop()}</div>
    <div class="drop-copy">
      <h2>${t("Drop a project folder","Trascina una cartella di progetto")}</h2>
      <p>${t("Works with a folder that holds an OpenWork app or supported source files. The launcher validates it with ow and shows every step.","Va bene una cartella con una applicazione OpenWork o file sorgente supportati. La app la valida con ow e mostra ogni passaggio.")}</p>
      <div class="drop-actions">
        <button class="btn primary" data-action="choose-folder">${icon("folder")} ${t("Choose folder","Scegli cartella")}</button>
      </div>
      <span class="drop-hint">${t("On a phone, the folder picker opens from the projects folder.","Su un telefono, il selettore parte con la cartella progetti.")}</span>
    </div>
  </div>`;
}

function stepsHtml(): string {
  if (compileProgress.steps.length === 0) return "";
  const stepIcon = (step: StepState): string => {
    if (step.state === "done") return `<span class="step-mark done">${icon("check")}</span>`;
    if (step.state === "failed") return `<span class="step-mark failed">${icon("x")}</span>`;
    if (step.state === "active") return `<span class="step-mark active"></span>`;
    return `<span class="step-mark pending"></span>`;
  };
  return `<div class="steps-card">
    <div class="steps-head">
      <div class="steps-title">${t("Progress","Avanzamento")}</div>
      <div class="steps-percent">${compileProgress.percent}%</div>
    </div>
    <div class="progress"><div class="progress-fill ${compileResult && !compileResult.ok ? "failed" : ""}" style="width:${compileProgress.percent}%"></div></div>
    <ol class="steps">
      ${compileProgress.steps
        .map(
          (step) =>
            `<li class="step ${step.state}">${stepIcon(step)}<span>${escapeHtml(step.label)}</span></li>`,
        )
        .join("")}
    </ol>
  </div>`;
}

function projectPanelHtml(project: ProjectInfo): string {
  const isApp = project.kind === "app";
  const primaryMode: CompileMode = isApp ? "check" : "compile";
  const primaryLabel = isApp ? t("Check","Controlla") : t("Compile","Compila");
  const fileCount = project.files.length;
  const language = project.language ?? "OpenWork";
  const output = isApp ? (project.entry ?? project.path) : project.outputPath;
  return `<div class="project-card">
    <div class="project-main">
      <div class="project-tile">${icon(isApp ? "bolt" : "layers")}</div>
      <div class="project-info">
        <div class="project-name-row">
          <h2>${escapeHtml(project.name)}</h2>
          <span class="pill neutral">${escapeHtml(language)}</span>
          <span class="pill neutral">${isApp ? t("OpenWork app","Applicazione OpenWork") : t("Project","Progetto")}</span>
        </div>
        <div class="project-path" title="${escapeAttr(project.path)}">${escapeHtml(project.path)}</div>
        <div class="project-meta">${fileCount} ${fileCount === 1 ? t("file","file") : t("files","file")} <span>·</span> ${t("Output","Output")}: <span class="mono-inline">${escapeHtml(output)}</span></div>
      </div>
      <button class="btn ghost" data-action="change-folder" ${compileBusy ? "disabled" : ""}>${icon("folder")} ${t("Change folder","Cambia cartella")}</button>
    </div>
    <div class="project-actions">
      <button class="btn primary" data-action="compile-action" data-mode="${primaryMode}" ${compileBusy ? "disabled" : ""}>
        ${icon(isApp ? "check" : "bolt")} ${primaryLabel}
      </button>
      <button class="btn secondary" data-action="compile-action" data-mode="run" ${compileBusy ? "disabled" : ""}>
        ${icon("bolt")} ${t("Run","Esegui")}
      </button>
      <div class="project-files">
        ${project.files
          .slice(0, 4)
          .map((file) => `<span class="file-chip">${escapeHtml(file)}</span>`)
          .join("")}
        ${fileCount > 4 ? `<span class="file-chip more">+${fileCount - 4}</span>` : ""}
      </div>
    </div>
  </div>`;
}

function compileViewHtml(): string {
  const logStatus = compileBusy
    ? { text: t("Working","In corso"), cls: "working" }
    : compileResult
      ? compileResult.ok
        ? { text: t("Success","Riuscita"), cls: "ok" }
        : { text: t("Failed","Non riuscita"), cls: "bad" }
      : { text: t("Idle","In attesa"), cls: "idle" };
  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("COMPILE","COMPILA")}</span>
      <h1>${t("Build a project","Prepara un progetto")}</h1>
      <p>${t("Drop an OpenWork project folder or choose one. The launcher validates, compiles and runs it with ow, with a live log and clear errors.","Trascina una cartella di progetto OpenWork o scegline una. La app la valida, la compila e la esegue con ow, con log in tempo reale e problemi leggibili.")}</p>
    </header>
    ${rootWarningHtml()}
    ${selectedProject ? projectPanelHtml(selectedProject) : dropzoneHtml()}
    ${stepsHtml()}
    ${resultHtml(compileResult)}
    ${logPanel("compile", compileLog, t("Live log","Log in tempo reale"), logStatus.text, logStatus.cls)}
  </section>`;
}

// ---------------------------------------------------------------- packages ---

function packageIcon(name: string): string {
  const map: Record<string, string> = {
    hello: "message",
    clock: "clock",
    json: "braces",
    tree: "tree",
  };
  return map[name] ?? "box";
}

function packagesViewHtml(): string {
  const filtered = packages.filter((item) => {
    const needle = packageFilter.trim().toLowerCase();
    if (!needle) return true;
    return (
      item.name.toLowerCase().includes(needle) ||
      item.description.toLowerCase().includes(needle) ||
      item.language.toLowerCase().includes(needle)
    );
  });
  const cards = filtered
    .map((item) => {
      const busy = packageBusy === item.name;
      return `<article class="package-card">
        <div class="package-top">
          <div class="package-icon">${icon(packageIcon(item.name))}</div>
          <div class="package-title">
            <div class="package-name-row">
              <h3>${escapeHtml(item.name)}</h3>
              <span class="version-tag">v${escapeHtml(item.version)}</span>
            </div>
            <p>${escapeHtml(item.description)}</p>
          </div>
        </div>
        <div class="package-meta">
          <span class="pill neutral">${escapeHtml(item.language)}</span>
          <span class="pill ${item.installed ? "ok" : "missing"}"><span class="dot"></span>${item.installed ? t("Installed","Installato") : t("Not installed","Non installato")}</span>
        </div>
        <div class="package-actions">
          <button class="btn secondary" data-action="open-package" data-name="${escapeAttr(item.name)}">${icon("folder")} ${t("Open","Apri")}</button>
          ${
            item.installed
              ? `<button class="btn installed" disabled>${icon("check")} ${t("Installed","Installato")}</button>`
              : `<button class="btn primary" data-action="install-package" data-name="${escapeAttr(item.name)}" ${packageBusy !== null ? "disabled" : ""}>${busy ? `<span class="spinner"></span> ${t("Installing...","Installazione...")}` : `${icon("install")} ${t("Install","Installa")}`}</button>`
          }
        </div>
      </article>`;
    })
    .join("");
  const empty = packagesLoaded && filtered.length === 0;
  const pkgLogStatus = packageBusy
    ? { text: t("Working","In corso"), cls: "working" }
    : packageResult
      ? packageResult.ok
        ? { text: t("Success","Riuscita"), cls: "ok" }
        : { text: t("Failed","Non riuscita"), cls: "bad" }
      : { text: t("Idle","In attesa"), cls: "idle" };
  return `<section class="view">
    <header class="view-head with-tools">
      <div>
        <span class="eyebrow">${t("PACKAGES","PACCHETTI")}</span>
        <h1>${t("Packages","Pacchetti")}</h1>
        <p>${t("Small ready-made projects from the OpenWork repository. Open one in Compile or install it with ow.","Piccoli progetti pronti dal repository OpenWork. Aprine uno in Compila o installalo con ow.")}</p>
      </div>
      <div class="head-tools">
        <input class="input search" type="search" id="package-filter" placeholder="${escapeAttr(t("Filter packages","Filtra pacchetti"))}" value="${escapeAttr(packageFilter)}" aria-label="${escapeAttr(t("Filter packages","Filtra pacchetti"))}">
        <button class="btn secondary" data-action="refresh-packages">${icon("refresh")} ${t("Refresh","Aggiorna")}</button>
      </div>
    </header>
    ${rootWarningHtml()}
    ${
      empty
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationPackages()}</div>
            <h2>${packages.length === 0 ? t("No packages found","Nessun pacchetto trovato") : t("No matches","Nessun risultato")}</h2>
            <p>${packages.length === 0 ? t("The packages folder is empty or not available in this checkout.","La cartella dei pacchetti non è disponibile qui.") : t("Try a different filter.","Prova un altro filtro.")}</p>
            <button class="btn secondary" data-action="refresh-packages">${icon("refresh")} ${t("Refresh","Aggiorna")}</button>
          </div>`
        : `<div class="package-grid">${cards}</div>`
    }
    ${packageBusy || packageLog.length > 0 || packageResult ? resultHtml(packageResult) : ""}
    ${packageBusy || packageLog.length > 0 || packageResult ? logPanel("package", packageLog, t("Package output","Output pacchetto"), pkgLogStatus.text, pkgLogStatus.cls) : ""}
  </section>`;
}

// ----------------------------------------------------------------- recents ---

function recentsViewHtml(): string {
  const clearBtn =
    state.recents.length > 0
      ? `<button class="btn ghost" data-action="clear-recents">${icon("trash")} ${t("Clear all","Svuota")}</button>`
      : "";
  if (state.recents.length === 0) {
    return `<section class="view">
      <header class="view-head with-tools">
        <div>
          <span class="eyebrow">${t("RECENTS","RECENTI")}</span>
          <h1>${t("Recent work","Lavori recenti")}</h1>
          <p>${t("Projects you compiled or ran, newest first.","Progetti compilati o eseguiti, dal nuovo al vecchio.")}</p>
        </div>
      </header>
      <div class="empty-state">
        <div class="empty-art">${illustrationRecents()}</div>
        <h2>${t("Nothing here yet","Nulla qui per ora")}</h2>
        <p>${t("Compile or run a project and it will appear in this list.","Compila o esegui un progetto e comparirà qui.")}</p>
        <button class="btn primary" data-action="go-compile">${icon("bolt")} ${t("Go to Compile","Vai a Compila")}</button>
      </div>
    </section>`;
  }
  const rows = state.recents
    .map((item) => {
      const ok = item.result === "success";
      const actionLabel =
        item.action === "run"
          ? t("Run","Esecuzione")
          : item.action === "check"
            ? t("Check","Controllo")
            : t("Compile","Compilazione");
      return `<div class="recent-row" role="button" tabindex="0" data-action="open-recent" data-id="${escapeAttr(item.id)}">
        <div class="recent-icon ${ok ? "ok" : "bad"}">${icon(ok ? "check" : "alert")}</div>
        <div class="recent-main">
          <div class="recent-title-row">
            <strong>${escapeHtml(item.name)}</strong>
            <span class="pill ${ok ? "ok" : "missing"}"><span class="dot"></span>${ok ? t("Success","Riuscita") : t("Failed","Non riuscita")}</span>
            <span class="pill neutral">${actionLabel}</span>
          </div>
          <div class="recent-path" title="${escapeAttr(item.path)}">${escapeHtml(item.path)}</div>
        </div>
        <div class="recent-date">${escapeHtml(formatDate(item.timestamp))}</div>
        <button class="icon-btn danger" data-action="remove-recent" data-id="${escapeAttr(item.id)}" title="${escapeAttr(t("Remove from recents","Togli dai recenti"))}" aria-label="${escapeAttr(t("Remove from recents","Togli dai recenti"))}">${icon("trash")}</button>
      </div>`;
    })
    .join("");
  return `<section class="view">
    <header class="view-head with-tools">
      <div>
        <span class="eyebrow">${t("RECENTS","RECENTI")}</span>
        <h1>${t("Recent work","Lavori recenti")}</h1>
        <p>${t("Projects you compiled or ran, newest first. Click one to open it in Compile.","Progetti compilati o eseguiti, dal nuovo al vecchio. Fai clic per riaprirli in Compila.")}</p>
      </div>
      <div class="head-tools">${clearBtn}</div>
    </header>
    <div class="recent-list">${rows}</div>
  </section>`;
}

// ---------------------------------------------------------------- settings ---

function updatePlatformNote(kind: string): string {
  switch (kind) {
    case "deb":
      return t(
        "Linux Mint / Ubuntu (.deb): the new package is downloaded and installed with dpkg. Linux Mint asks for your password if needed, then you reopen OpenWork Launcher.",
        "Linux Mint / Ubuntu (.deb): il nuovo pacchetto viene scaricato e installato con dpkg. Linux Mint chiede la password se serve, poi riapri OpenWork Launcher.",
      );
    case "appimage":
      return t(
        "Linux (.AppImage): the new AppImage replaces the running file. No password is needed when the file is in your home folder; reopen OpenWork Launcher after the update.",
        "Linux (.AppImage): il nuovo AppImage sostituisce il file in uso. Non serve la password se il file e' nella tua cartella personale; riapri OpenWork Launcher dopo l'aggiornamento.",
      );
    case "binary":
      return t(
        "Linux (ow binary): the new ow CLI and the bundled framework are installed in your OpenWork bin folder.",
        "Linux (binario ow): la nuova CLI ow e il framework incluso vengono installati nella cartella bin di OpenWork.",
      );
    case "windows":
      return t(
        "Windows (.exe): the new setup program runs and updates OpenWork Launcher. Follow the installer if it asks.",
        "Windows (.exe): il nuovo programma di installazione aggiorna OpenWork Launcher. Segui le indicazioni se chiede conferma.",
      );
    case "dmg":
      return t(
        "macOS (.dmg): the new disk image is downloaded and OpenWork Launcher is copied to Applications. macOS may ask for your password.",
        "macOS (.dmg): la nuova immagine disco viene scaricata e OpenWork Launcher viene copiato in Applicazioni. macOS puo' chiedere la password.",
      );
    case "apk":
      return t(
        "Android (APK): the new APK is downloaded and the Android installer opens. Tap Install; if Android asks, allow OpenWork Launcher to install unknown apps. The ow CLI is included in the new APK.",
        "Android (APK): il nuovo APK viene scaricato e si apre l'installatore Android. Tocca Installa; se Android chiede, consenti a OpenWork Launcher di installare app sconosciute. La CLI ow e' inclusa nel nuovo APK.",
      );
    case "flatpak":
      return t(
        "Flatpak: OpenWork Launcher updates come from Flathub. The ow CLI and the bundled framework are updated from here.",
        "Flatpak: gli aggiornamenti di OpenWork Launcher arrivano da Flathub. La CLI ow e il framework incluso si aggiornano da qui.",
      );
    case "fdroid":
      return t(
        "F-Droid: OpenWork Launcher updates come from F-Droid. The ow CLI and the framework are bundled in the app and update together with it.",
        "F-Droid: gli aggiornamenti di OpenWork Launcher arrivano da F-Droid. La CLI ow e il framework sono inclusi nella app e si aggiornano con lei.",
      );
    default:
      return t(
        "OpenWork downloads the matching release file for this system and installs it.",
        "OpenWork scarica il file della release adatto a questo sistema e lo installa.",
      );
  }
}

function updatesCardHtml(): string {
  const currentVersion = updateStatus?.currentVersion ?? "0.0.3";
  const latestVersion = updateStatus?.latestVersion;
  const checking = updateBusy === "check";
  const installing = updateBusy === "install";
  const statusState: "ok" | "warn" | "missing" | "neutral" = updateError
    ? "missing"
    : updateStatus?.available
      ? "warn"
      : updateStatus
        ? "ok"
        : "neutral";
  const statusLabel = checking
    ? t("Checking...", "Controllo...")
    : installing
      ? t("Updating...", "Aggiornamento...")
      : updateError
        ? t("Check failed", "Controllo non riuscito")
        : updateStatus?.available
          ? t("Update available", "Aggiornamento disponibile")
          : updateStatus
            ? t("Up to date", "Aggiornato")
            : t("Not checked", "Non controllato");
  const kind =
    updateStatus?.installKind ??
    (status?.android
      ? (status?.fdroid ? "fdroid" : "apk")
      : status?.flatpak
        ? "flatpak"
        : status?.platform === "windows"
          ? "windows"
          : status?.platform === "macos"
            ? "dmg"
            : "deb");
  const fromStore = kind === "fdroid";
  const updateLabel = updateStatus?.appUpdateAvailable
    ? t(`Update to v${latestVersion}`, `Aggiorna a v${latestVersion}`)
    : t("Update ow CLI", "Aggiorna CLI ow");
  const notes = updateStatus?.notes
    ? `<details class="update-notes"><summary>${t("Release notes", "Note della release")}</summary><pre>${escapeHtml(updateStatus.notes)}</pre></details>`
    : "";
  const result = updateResult
    ? `<div class="result-banner ${updateResult.success ? "ok" : "bad"}">
        <div class="result-icon">${icon(updateResult.success ? "check" : "alert")}</div>
        <div class="result-copy">
          <strong>${escapeHtml(updateResult.message)}</strong>
          <p>${escapeHtml(updateResult.detail)}</p>
          ${updateResult.needsConfirmation ? `<p class="update-steps">${escapeHtml(updatePlatformNote(kind))}</p>` : ""}
        </div>
      </div>`
    : "";
  const error = updateError && !updateResult
    ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(updateError)}</span></div>`
    : "";
  return `<section class="card settings-card wide update-card">
    <header class="card-head">
      <div class="card-icon">${icon("refresh")}</div>
      <div><h2>${t("Updates", "Aggiornamenti")}</h2><p>${t("Check for a new OpenWork release and update the launcher, the ow CLI and the framework.", "Controlla una nuova release di OpenWork e aggiorna la app, la CLI ow e il framework.")}</p></div>
    </header>
    <div class="update-grid">
      <div class="kv"><span>${t("Installed app", "App installata")}</span><code>v${escapeHtml(currentVersion)}</code></div>
      <div class="kv"><span>${t("Installed CLI", "CLI installata")}</span><code>${escapeHtml(updateStatus?.cliVersion ?? status?.owVersion ?? "ow")}</code></div>
      <div class="kv"><span>${t("Latest release", "Ultima release")}</span><code>${latestVersion ? `v${escapeHtml(latestVersion)}` : "—"}</code></div>
      <div class="kv"><span>${t("Status", "Stato")}</span><span class="pill ${statusState}"><span class="dot"></span>${statusLabel}</span></div>
    </div>
    <div class="update-actions">
      <button class="btn secondary" data-action="check-updates" ${updateBusy ? "disabled" : ""}>
        ${checking ? `<span class="spinner"></span> ${t("Checking...", "Controllo...")}` : `${icon("refresh")} ${t("Check for updates", "Controlla aggiornamenti")}`}
      </button>
      ${
        updateStatus?.available && !updateResult?.success
          ? `<button class="btn primary" data-action="install-update" ${updateBusy ? "disabled" : ""}>
              ${installing ? `<span class="spinner"></span> ${t("Updating...", "Aggiornamento...")}` : `${icon("install")} ${updateLabel}`}
            </button>`
          : ""
      }
      ${updateStatus?.releaseUrl ? `<a class="btn ghost" href="${escapeAttr(updateStatus.releaseUrl)}" target="_blank" rel="noreferrer">${icon("box")} GitHub</a>` : ""}
    </div>
    ${
      fromStore
        ? ""
        : `<div class="field-row">
      <div class="field-label">${t("Update automatically", "Aggiorna automaticamente")}<span class="field-hint">${t("Check on startup and install a new release on its own when one is found.", "Controlla all'avvio e installa da solo una nuova release quando la trova.")}</span></div>
      <label class="switch">
        <input type="checkbox" data-setting="autoUpdate" ${state.autoUpdate ? "checked" : ""} aria-label="${escapeAttr(t("Update automatically", "Aggiorna automaticamente"))}">
        <span class="switch-track"></span>
      </label>
    </div>`
    }
    <p class="update-hint">${escapeHtml(updatePlatformNote(kind))}</p>
    ${error}
    ${result}
    ${notes}
  </section>`;
}

function installCardHtml(options: {
  component: string;
  iconName: string;
  title: string;
  subtitle: string;
  ok: boolean;
  okLabel: string;
  missingLabel: string;
  buttonLabel: string;
  extra?: string;
}): string {
  const busy = installBusy === options.component;
  return `<div class="install-card">
    <div class="install-head">
      <div class="install-icon">${icon(options.iconName)}</div>
      <div class="install-title">
        <h3>${options.title}</h3>
        <span class="pill ${options.ok ? "ok" : "missing"}"><span class="dot"></span>${options.ok ? options.okLabel : options.missingLabel}</span>
      </div>
    </div>
    <div class="install-body">${options.subtitle}</div>
    ${options.extra ?? ""}
    <div class="install-action">
      <button class="btn ${options.ok ? "secondary" : "primary"}" data-action="install" data-component="${options.component}" ${installBusy !== null ? "disabled" : ""}>
        ${busy ? `<span class="spinner"></span> ${t("Installing...","Installazione...")}` : `${icon("install")} ${options.buttonLabel}`}
      </button>
    </div>
  </div>`;
}

function settingsViewHtml(): string {
  const cliOk = status?.cliInstalled ?? false;
  const runtimeOk = status?.runtime.defaultInstalled ?? false;
  const frameworkOk = status?.framework.installed ?? false;

  const cliSubtitle = cliOk
    ? `<div class="kv"><span>${t("Version","Versione")}</span><code>${escapeHtml(status?.owVersion ?? "ow")}</code></div>
       <div class="kv"><span>${t("Path","Percorso")}</span><code>${escapeHtml(status?.owPath ?? "")}</code></div>`
    : `<div class="kv"><span>${t("Status","Stato")}</span><span>${t("ow was not found.","ow non trovato.")}</span></div>
       <div class="kv"><span>${t("Installer","Installatore")}</span><span>${t("Direct download from GitHub","Download diretto da GitHub")}</span></div>`;

  const runtimeSubtitle = status
    ? `<div class="kv"><span>${t("Language tools","Strumenti lingua")}</span><code>${status.runtime.found} / ${status.runtime.total}</code></div>
       <div class="kv"><span>${t("Default language","Lingua predefinita")}</span><span>${escapeHtml(languageLabel(state.defaultLanguage))} ${status.runtime.defaultInstalled ? `<span class="pill ok small"><span class="dot"></span>${t("Ready","Pronto")}</span>` : `<span class="pill missing small"><span class="dot"></span>${t("Missing","Assente")}</span>`}</span></div>`
    : `<div class="kv"><span>${t("Status","Stato")}</span><span>${t("Checking the tools...","Controllo strumenti...")}</span></div>`;

  const langList =
    status && status.runtime.languages.length > 0
      ? `<div class="lang-list">${status.runtime.languages
          .map(
            (item) => `<div class="lang-row">
              ${statusDot(item.status === "found" ? "ok" : "missing")}
              <span class="lang-name">${escapeHtml(item.language)}</span>
              <span class="lang-tool">${escapeHtml(item.tool)}</span>
              <span class="lang-hint">${item.status === "found" ? t("Ready","Pronto") : escapeHtml(item.install)}</span>
            </div>`,
          )
          .join("")}</div>`
      : "";

  const frameworkSubtitle = frameworkOk
    ? `<div class="kv"><span>${t("Version","Versione")}</span><code>${escapeHtml(status?.framework.version ?? "0.0.3")}</code></div>
       <div class="kv"><span>${t("Source","Sorgente")}</span><code>${escapeHtml(status?.framework.sourcePath ?? "framework/")}</code></div>`
    : `<div class="kv"><span>${t("Status","Stato")}</span><span>${t("The framework is bundled with the ow CLI.","Il framework è incluso nella CLI ow.")}</span></div>`;

  const installStatus = installBusy
    ? { text: t("Working","In corso"), cls: "working" }
    : installResult
      ? installResult.ok
        ? { text: t("Success","Riuscita"), cls: "ok" }
        : { text: t("Failed","Non riuscita"), cls: "bad" }
      : { text: t("Idle","In attesa"), cls: "idle" };

  const rootMeta = rootStateMeta(status);
  const rootCard = status?.android
    ? `<section class="card settings-card wide root-card">
        <header class="card-head">
          <div class="card-icon">${icon("shield")}</div>
          <div><h2>${t("Root access","Accesso root")}</h2><p>${t("With Magisk root the launcher runs shell commands, compilers and Termux tools as on Linux. Without root everything else keeps working.","Con il root di Magisk la app esegue comandi shell, compilatori e strumenti Termux come su Linux. Senza root tutto il resto continua a funzionare.")}</p></div>
        </header>
        <div class="root-status-row">
          <span class="pill ${rootMeta.pill}"><span class="dot"></span>${rootMeta.label}</span>
          ${status?.rootSuPath ? `<code class="root-su">${escapeHtml(status.rootSuPath)}</code>` : ""}
          <button class="btn ${status?.root ? "secondary" : "primary"}" data-action="request-root">
            ${icon("shield")} ${status?.root ? t("Check root again","Controlla di nuovo") : t("Request root access","Chiedi accesso root")}
          </button>
          <button class="btn ghost" data-nav="terminal">${icon("terminal")} ${t("Open terminal","Apri terminale")}</button>
        </div>
        <p class="root-detail">${escapeHtml(rootMeta.detail)}</p>
        <div class="root-steps">
          <strong>${t("How to grant root in Magisk","Come concedere il root in Magisk")}</strong>
          <ol>
            <li>${t("Open Magisk and check that the device is rooted.","Apri Magisk e controlla che il dispositivo sia con root.")}</li>
            <li>${t("Tap Request root access here. Magisk shows its Superuser popup.","Tocca Chiedi accesso root qui. Magisk mostra il popup Superuser.")}</li>
            <li>${t("Tap Allow and keep the grant. OpenWork Launcher now runs commands as root.","Tocca Consenti e ricorda la scelta. La app ora esegue i comandi come root.")}</li>
          </ol>
        </div>
      </section>`
    : "";

  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("SETTINGS","IMPOSTAZIONI")}</span>
      <h1>${t("Preferences","Preferenze")}</h1>
      <p>${t("Tune the launcher, the tooling and the default project language. Every change is saved.","Regola la app, gli strumenti e la lingua predefinita dei progetti. Ogni modifica si salva.")}</p>
    </header>
    ${rootWarningHtml()}
    <div class="settings-grid">
      ${rootCard}
      ${updatesCardHtml()}
      <section class="card settings-card">
        <header class="card-head">
          <div class="card-icon">${icon("sun")}</div>
          <div><h2>${t("Appearance","Aspetto")}</h2><p>${t("Theme, interface language and terminal colors.","Tema, lingua interfaccia e colori del terminale.")}</p></div>
        </header>
        <div class="field-row">
          <div class="field-label">${t("Theme","Tema")}</div>
          <div class="segmented">
            <button class="seg ${state.theme === "light" ? "active" : ""}" data-action="set-theme" data-value="light">${icon("sun")} ${t("Warm paper","Carta calda")}</button>
            <button class="seg ${state.theme === "dark" ? "active" : ""}" data-action="set-theme" data-value="dark">${icon("moon")} ${t("Dark ink","Inchiostro scuro")}</button>
          </div>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Interface language","Lingua interfaccia")}</div>
          <select class="input select" data-setting="language" aria-label="${escapeAttr(t("Interface language","Lingua interfaccia"))}">
            <option value="en" ${state.language === "en" ? "selected" : ""}>English</option>
            <option value="it" ${state.language === "it" ? "selected" : ""}>Italiano</option>
          </select>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Colored logs","Log a colori")}<span class="field-hint">${t("Show the terminal colors of ow in the live log.","Mostra i colori del terminale ow nel log.")}</span></div>
          <label class="switch">
            <input type="checkbox" data-setting="coloredLogs" ${state.coloredLogs ? "checked" : ""} aria-label="${escapeAttr(t("Colored logs","Log a colori"))}">
            <span class="switch-track"></span>
          </label>
        </div>
      </section>

      <section class="card settings-card">
        <header class="card-head">
          <div class="card-icon">${icon("layers")}</div>
          <div><h2>${t("Project defaults","Impostazioni progetto")}</h2><p>${t("The language and the folder used for new work.","La lingua e la cartella usate per il lavoro.")}</p></div>
        </header>
        <div class="field-row">
          <div class="field-label">${t("Default language","Lingua predefinita")}<span class="field-hint">${t("Saved in the launcher and in ow config.","Salvata per la app e per ow.")}</span></div>
          <select class="input select" data-setting="defaultLanguage" aria-label="${escapeAttr(t("Default language","Lingua predefinita"))}">
            ${LANGUAGES.map((item) => `<option value="${item.id}" ${state.defaultLanguage === item.id ? "selected" : ""}>${item.label}</option>`).join("")}
          </select>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Projects folder","Cartella progetti")}<span class="field-hint">${t("The folder picker starts here.","Il selettore parte da qui.")}</span></div>
          <div class="inline-field">
            <input class="input" type="text" data-setting="projectsDir" value="${escapeAttr(state.projectsDir)}" placeholder="${escapeAttr(t("Home folder","Cartella personale"))}" aria-label="${escapeAttr(t("Projects folder","Cartella progetti"))}">
            <button class="btn secondary" data-action="browse-projects">${icon("folder")} ${t("Browse","Sfoglia")}</button>
          </div>
        </div>
      </section>

      <section class="card settings-card wide">
        <header class="card-head">
          <div class="card-icon">${icon("cpu")}</div>
          <div><h2>${t("OpenWork tooling","Strumenti OpenWork")}</h2><p>${t("Install the CLI, the runtime for the default language and the framework with one click.","Installa CLI, runtime per la lingua predefinita e framework con un clic.")}</p></div>
        </header>
        <div class="field-row">
          <div class="field-label">${t("ow path","Percorso di ow")}<span class="field-hint">${t("Leave empty to detect it automatically.","Lascia vuoto per la ricerca automatica.")}</span></div>
          <div class="inline-field">
            <input class="input mono" type="text" data-setting="owPath" value="${escapeAttr(state.owPath)}" placeholder="${escapeAttr(status?.owPath ?? t("Detected from PATH","Rilevato da PATH"))}" aria-label="${escapeAttr(t("ow path","Percorso di ow"))}">
            <button class="btn secondary" data-action="detect-ow">${icon("refresh")} ${t("Auto-detect","Rileva")}</button>
          </div>
        </div>
        <div class="install-grid">
          ${installCardHtml({
            component: "cli",
            iconName: "terminal",
            title: t("OpenWork CLI","CLI OpenWork"),
            subtitle: cliSubtitle,
            ok: cliOk,
            okLabel: t("Ready","Pronto"),
            missingLabel: t("Missing","Assente"),
            buttonLabel: cliOk ? t("Reinstall CLI","Reinstalla CLI") : t("Install CLI","Installa CLI"),
          })}
          ${installCardHtml({
            component: "runtime",
            iconName: "cpu",
            title: t("Runtime","Runtime"),
            subtitle: runtimeSubtitle,
            ok: runtimeOk,
            okLabel: t("Ready","Pronto"),
            missingLabel: t("Missing","Assente"),
            buttonLabel: t(`Install ${languageLabel(state.defaultLanguage)} runtime`, `Installa runtime ${languageLabel(state.defaultLanguage)}`),
            extra: langList,
          })}
          ${installCardHtml({
            component: "framework",
            iconName: "layers",
            title: t("Framework","Framework"),
            subtitle: frameworkSubtitle,
            ok: frameworkOk,
            okLabel: t("Ready","Pronto"),
            missingLabel: t("Missing","Assente"),
            buttonLabel: t("Install framework","Installa framework"),
          })}
        </div>
        ${resultHtml(installResult)}
        ${logPanel("settings", installLog, t("Installer output","Output installazione"), installStatus.text, installStatus.cls)}
      </section>
    </div>
  </section>`;
}

// ---------------------------------------------------------------- terminal ---

function terminalViewHtml(): string {
  const isAndroid = Boolean(status?.android);
  const rootMeta = rootStateMeta(status);
  const outputStatus = terminalBusy
    ? { text: t("Running","In corso"), cls: "working" }
    : terminalLog.length > 0
      ? { text: t("Ready","Pronto"), cls: "ok" }
      : { text: t("Idle","In attesa"), cls: "idle" };
  const rootStatus = isAndroid
    ? `<span class="pill ${rootMeta.pill}"><span class="dot"></span>${rootMeta.label}</span>
       <label class="terminal-root">
         <input type="checkbox" id="terminal-root" ${terminalRoot ? "checked" : ""} ${status?.root ? "" : ""}>
         <span>${t("Run as root (Magisk)","Esegui come root (Magisk)")}</span>
       </label>
       <span class="field-hint">${t("The Magisk popup appears the first time you run a root command.","Il popup di Magisk appare la prima volta che esegui un comando root.")}</span>`
    : `<span class="pill ok"><span class="dot"></span>${t("System shell","Shell di sistema")}</span>`;
  const placeholder = isAndroid
    ? "id; ls /data/data/com.termux/files/usr/bin | head"
    : "uname -a";
  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("TERMINAL","TERMINALE")}</span>
      <h1>${t("Command console","Console comandi")}</h1>
      <p>${t("Run shell commands like on Linux. On Android, grant root in Magisk to run commands as root with the Termux tools on PATH.","Esegui comandi shell come su Linux. Su Android, concedi il root in Magisk per eseguire comandi come root con gli strumenti Termux nel PATH.")}</p>
    </header>
    ${rootWarningHtml()}
    <div class="card terminal-card">
      <div class="terminal-status">${rootStatus}</div>
      <form class="terminal-form" id="terminal-form" autocomplete="off">
        <span class="terminal-prompt">${terminalRoot && isAndroid ? "#" : "$"}</span>
        <input id="terminal-input" class="input mono" type="text" value="${escapeAttr(terminalCommand)}" placeholder="${escapeAttr(placeholder)}" spellcheck="false" aria-label="${escapeAttr(t("Shell command","Comando shell"))}">
        <button class="btn primary" type="submit" ${terminalBusy ? "disabled" : ""}>
          ${terminalBusy ? `<span class="spinner"></span> ${t("Running...","In corso...")}` : `${icon("bolt")} ${t("Run","Esegui")}`}
        </button>
      </form>
    </div>
    ${logPanel("terminal", terminalLog, t("Terminal output","Output terminale"), outputStatus.text, outputStatus.cls)}
  </section>`;
}

// ------------------------------------------------------------------ picker ---

function pickerHtml(): string {
  const listing = picker.listing;
  const rows =
    listing && listing.entries.length > 0
      ? listing.entries
          .map(
            (entry) => `<button class="picker-row" data-action="picker-open" data-path="${escapeAttr(entry.path)}">
              <span class="picker-folder">${icon("folder")}</span>
              <span class="picker-name">${escapeHtml(entry.name)}</span>
              ${icon("chevronRight")}
            </button>`,
          )
          .join("")
      : "";
  const upRow =
    listing && listing.parent
      ? `<button class="picker-row up" data-action="picker-open" data-path="${escapeAttr(listing.parent)}">
          ${icon("chevronLeft")}
          <span class="picker-name">..</span>
        </button>`
      : "";
  const body = picker.loading
    ? `<div class="picker-loading"><span class="spinner dark"></span> ${t("Opening folder...","Apertura cartella...")}</div>`
    : rows || upRow
      ? `${upRow}${rows}`
      : `<div class="picker-empty">${icon("folder")}<span>${t("No folders here.","Nessuna cartella qui.")}</span></div>`;
  return `<div class="modal-layer">
    <button class="modal-scrim" data-action="modal-close" aria-label="${escapeAttr(t("Close","Chiudi"))}" tabindex="-1"></button>
    <div class="modal" role="dialog" aria-modal="true" aria-label="${escapeAttr(t("Choose a folder","Scegli una cartella"))}">
      <div class="modal-head">
        <div>
          <span class="eyebrow">${picker.mode === "compile" ? t("CHOOSE FOLDER","SCEGLI CARTELLA") : t("PROJECTS FOLDER","CARTELLA PROGETTI")}</span>
          <h2>${picker.mode === "compile" ? t("Where is the project?","Dove si trova il progetto?") : t("Pick the projects folder","Scegli la cartella progetti")}</h2>
        </div>
        <button class="icon-btn" data-action="modal-close" aria-label="${escapeAttr(t("Close","Chiudi"))}">${icon("x")}</button>
      </div>
      <form class="path-row" autocomplete="off">
        <input id="picker-input" class="input mono" type="text" value="${escapeAttr(picker.input)}" placeholder="/path/to/project" spellcheck="false" aria-label="${escapeAttr(t("Folder path","Percorso cartella"))}">
        <button class="btn secondary" type="submit">${t("Go","Apri")}</button>
      </form>
      ${picker.error ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(picker.error)}</span></div>` : ""}
      <div class="picker-list">${body}</div>
      <div class="modal-foot">
        <div class="picker-current">
          <span class="picker-current-label">${t("Selected","Selezionata")}</span>
          <span class="picker-current-path" title="${escapeAttr(listing?.path ?? picker.input)}">${escapeHtml(listing?.path ?? picker.input)}</span>
        </div>
        <button class="btn primary" data-action="picker-select" ${!listing || picker.loading ? "disabled" : ""}>
          ${picker.mode === "compile" ? `${icon("check")} ${t("Use this folder","Usa la cartella")}` : `${icon("check")} ${t("Use this folder","Usa la cartella")}`}
        </button>
      </div>
    </div>
  </div>`;
}

// ----------------------------------------------------------------- actions ---

async function openPicker(mode: "compile" | "projects"): Promise<void> {
  picker = {
    open: true,
    mode,
    listing: null,
    error: null,
    loading: true,
    input: mode === "projects" ? state.projectsDir : state.projectsDir,
  };
  renderApp();
  await loadPicker(picker.input);
}

async function loadPicker(path: string): Promise<void> {
  picker.loading = true;
  picker.error = null;
  if (picker.listing === null) renderApp();
  else updatePickerBody();
  try {
    const listing = await api.listDirs(path);
    picker.listing = listing;
    picker.input = listing.path;
  } catch (error) {
    picker.error = errorText(error);
  }
  picker.loading = false;
  renderApp();
}

function updatePickerBody(): void {
  const modal = document.querySelector<HTMLElement>(".modal-layer");
  if (modal) modal.outerHTML = pickerHtml();
}

async function selectPickerPath(): Promise<void> {
  const listing = picker.listing;
  if (!listing) return;
  if (picker.mode === "projects") {
    state.projectsDir = listing.path;
    persist();
    picker.open = false;
    renderApp();
    showToast(t("Projects folder saved","Cartella progetti salvata"));
    return;
  }
  picker.open = false;
  await acceptPath(listing.path);
}

function closePicker(): void {
  picker.open = false;
  picker.listing = null;
  picker.error = null;
  renderApp();
}

async function acceptPath(path: string): Promise<void> {
  if (compileBusy) return;
  try {
    const info = await api.inspectProject(path);
    selectedProject = info;
    compileLog = [];
    compileResult = null;
    compileProgress = { percent: 0, steps: [] };
    view = "compile";
    sidebarOpen = false;
    renderApp();
  } catch (error) {
    selectedProject = null;
    compileLog = [];
    compileProgress = { percent: 0, steps: [] };
    compileResult = {
      ok: false,
      title: t("Cannot open this folder","Impossibile aprire la cartella"),
      detail: errorText(error),
    };
    view = "compile";
    sidebarOpen = false;
    renderApp();
  }
}

function addRecent(project: ProjectInfo, result: "success" | "failed", mode: CompileMode): void {
  const entry = {
    id: project.path,
    name: project.name,
    path: project.path,
    timestamp: Date.now(),
    result,
    action: mode,
  };
  state.recents = [entry, ...state.recents.filter((item) => item.id !== entry.id)].slice(0, 30);
  persist();
}

function removeRecent(id: string): void {
  state.recents = state.recents.filter((item) => item.id !== id);
  persist();
  renderApp();
}

function openRecent(id: string): void {
  const item = state.recents.find((entry) => entry.id === id);
  if (item) void acceptPath(item.path);
}

function openPackage(name: string): void {
  const pkg = packages.find((item) => item.name === name);
  const path = pkg?.sourcePath ?? pkg?.installedPath;
  if (!path) {
    packageResult = {
      ok: false,
      title: t("Package not available","Pacchetto non disponibile"),
      detail: t("Install the package first.","Installa prima il pacchetto."),
    };
    renderApp();
    return;
  }
  void acceptPath(path);
}

async function runCompile(mode: CompileMode): Promise<void> {
  if (!selectedProject || compileBusy) return;
  const project = selectedProject;
  const tRun = t("Run","Esegui");
  const tCheck = t("Check","Controlla");
  const tCompile = t("Compile","Compila");
  const tVerify = t("Verify","Verifica");
  const labels =
    project.kind === "app"
      ? mode === "run"
        ? [tCheck, tRun]
        : [tCheck]
      : mode === "run"
        ? [tCompile, tCheck, tVerify, tRun]
        : [tCompile, tCheck, tVerify];
  const steps: StepState[] = labels.map((label) => ({ label, state: "pending" }));
  const taskId = `compile-${Date.now()}`;
  compileBusy = true;
  compileLog = [];
  compileResult = null;
  compileProgress = { percent: 0, steps };
  lastStderr = [];
  currentTaskId = taskId;
  logSink = "compile";
  renderApp();
  let index = 0;

  const executeStep = async (command: string, args: string[], cwd: string | null): Promise<void> => {
    steps[index].state = "active";
    compileProgress.steps = [...steps];
    renderApp();
    lastStderr = [];
    pushLog("compile", "cmd", `$ ow ${command} ${args.map(quoteArg).join(" ")}`);
    const result = await api.runOw({
      taskId,
      owPath: state.owPath,
      command,
      args,
      cwd,
      colors: state.coloredLogs,
      useRoot: Boolean(status?.android && status.root),
    });
    if (!result.success) {
      steps[index].state = "failed";
      compileProgress.steps = [...steps];
      const detail = lastStderr.length
        ? lastStderr.slice(-3).join("\n")
        : `${t("ow exited with code","ow ha restituito codice")} ${result.code}`;
      throw new Error(detail);
    }
    steps[index].state = "done";
    index += 1;
    compileProgress.steps = [...steps];
    compileProgress.percent = Math.round((index / steps.length) * 100);
    renderApp();
  };

  try {
    if (!status?.cliInstalled) {
      throw new Error(
        t(
          "ow was not found. Install the CLI from Settings, or set the ow path in Settings.",
          "ow non trovato. Installa la CLI da Impostazioni o indica il percorso di ow.",
        ),
      );
    }
    if (project.kind === "app") {
      const entry = project.entry ?? project.path;
      const cwd = dirOf(entry);
      await executeStep("check", [entry], cwd);
      if (mode === "run") await executeStep("run", [entry], cwd);
    } else {
      const out = project.outputPath;
      await executeStep("compile", [project.path, "-o", out, "--force"], null);
      await executeStep("check", [out], null);
      await executeStep("verify", [out], null);
      if (mode === "run") await executeStep("run", [out], null);
    }
    compileResult = {
      ok: true,
      title:
        mode === "run"
          ? t("Run finished","Esecuzione completata")
          : project.kind === "app"
            ? t("App checked","Applicazione verificata")
            : t("Project built","Progetto compilato"),
      detail:
        project.kind === "app"
          ? (project.entry ?? project.path)
          : project.outputPath,
    };
    addRecent(project, "success", mode);
  } catch (error) {
    const message = errorText(error);
    pushLog("compile", "err", message);
    compileResult = {
      ok: false,
      title: t("Build failed","Compilazione non riuscita"),
      detail: message,
    };
    addRecent(project, "failed", mode);
  } finally {
    compileBusy = false;
    if (compileResult?.ok) compileProgress.percent = 100;
    renderApp();
  }
}

async function installPackage(name: string): Promise<void> {
  if (packageBusy) return;
  if (!status?.cliInstalled) {
    packageLog = [];
    packageResult = {
      ok: false,
      title: t("ow is not installed","ow non installato"),
      detail: t(
        "Install the CLI from Settings, then try again.",
        "Installa la CLI da Impostazioni e riprova.",
      ),
    };
    view = "packages";
    renderApp();
    return;
  }
  const taskId = `package-${Date.now()}`;
  packageBusy = name;
  packageLog = [];
  packageResult = null;
  lastStderr = [];
  currentTaskId = taskId;
  logSink = "package";
  renderApp();
  pushLog("package", "cmd", `$ ow install ${name}`);
  try {
    const result = await api.runOw({
      taskId,
      owPath: state.owPath,
      command: "install",
      args: [name],
      cwd: null,
      colors: state.coloredLogs,
      useRoot: Boolean(status?.android && status.root),
    });
    if (!result.success) {
      throw new Error(
        lastStderr.length
          ? lastStderr.slice(-3).join("\n")
          : `${t("ow exited with code","ow ha restituito codice")} ${result.code}`,
      );
    }
    packageResult = {
      ok: true,
      title: t(`Installed ${name}`,`${name} installato`),
      detail: t(
        "The package is installed. Open it in Compile to build it.",
        "Il pacchetto è installato. Aprilo in Compila per prepararlo.",
      ),
    };
  } catch (error) {
    const message = errorText(error);
    pushLog("package", "err", message);
    packageResult = {
      ok: false,
      title: t("Install failed","Installazione non riuscita"),
      detail: message,
    };
  } finally {
    packageBusy = null;
    await refreshPackages(false);
    renderApp();
  }
}

async function runInstall(component: string): Promise<void> {
  if (installBusy) return;
  const taskId = `install-${Date.now()}`;
  installBusy = component;
  installLog = [];
  installResult = null;
  lastStderr = [];
  currentTaskId = taskId;
  logSink = "settings";
  renderApp();
  pushLog("settings", "cmd", `$ install ${component}`);
  try {
    const result = await api.runInstall({
      taskId,
      component,
      defaultLanguage: state.defaultLanguage,
      colors: state.coloredLogs,
    });
    if (!result.success) {
      throw new Error(
        lastStderr.length
          ? lastStderr.slice(-3).join("\n")
          : `${t("Installer exited with code","L'installatore ha restituito codice")} ${result.code}`,
      );
    }
    const titles: Record<string, [string, string]> = {
      cli: ["CLI installed", "CLI installata"],
      runtime: ["Runtime installed", "Runtime installato"],
      framework: ["Framework ready", "Framework pronto"],
    };
    const chosen = titles[component] ?? ["Done", "Fatto"];
    installResult = {
      ok: true,
      title: t(chosen[0], chosen[1]),
      detail: t(
        "The system status on the left is updated.",
        "Lo stato del sistema a sinistra è aggiornato.",
      ),
    };
  } catch (error) {
    const message = errorText(error);
    pushLog("settings", "err", message);
    installResult = {
      ok: false,
      title: t("Install failed","Installazione non riuscita"),
      detail: message,
    };
  } finally {
    installBusy = null;
    await refreshStatus(false);
    await refreshPackages(false);
    renderApp();
  }
}


async function checkUpdates(auto = false): Promise<void> {
  if (updateBusy) return;
  updateBusy = "check";
  updateError = null;
  if (!auto) updateResult = null;
  renderApp();
  try {
    const result = await api.checkUpdates();
    updateStatus = result;
    if (result.error) updateError = result.error;
  } catch (error) {
    updateError = errorText(error);
  }
  updateBusy = null;
  renderApp();
  if (auto && state.autoUpdate && updateStatus?.available && updateStatus?.installKind !== "fdroid") {
    await installUpdate(true);
  }
}

async function installUpdate(auto = false): Promise<void> {
  if (updateBusy) return;
  const taskId = `update-${Date.now()}`;
  updateBusy = "install";
  updateError = null;
  updateResult = null;
  renderApp();
  try {
    const result = await api.installUpdate(taskId);
    updateResult = result;
    if (!result.success) updateError = result.detail;
    else if (!auto) showToast(result.message);
    await refreshStatus(false);
    if (result.success && !result.needsConfirmation) {
      updateStatus = await api.checkUpdates();
      if (updateStatus?.error) updateError = updateStatus.error;
    }
  } catch (error) {
    const message = errorText(error);
    updateError = message;
    updateResult = {
      success: false,
      installedVersion: null,
      appUpdated: false,
      cliUpdated: false,
      frameworkUpdated: false,
      needsConfirmation: false,
      message: t("Update failed", "Aggiornamento non riuscito"),
      detail: message,
    };
  }
  updateBusy = null;
  renderApp();
}

async function requestRootAccess(): Promise<void> {
  try {
    const result = await api.requestRoot();
    if (status) {
      status.root = result.root;
      status.rootState = result.state;
      status.rootSuPath = result.suPath;
      status.rootDetail = result.detail;
    }
    if (result.root && result.android) terminalRoot = true;
    showToast(result.detail, result.root ? "ok" : "err");
  } catch (error) {
    showToast(errorText(error), "err");
  }
  await refreshStatus(false);
  renderApp();
}

async function runTerminal(): Promise<void> {
  if (terminalBusy) return;
  const command = terminalCommand.trim();
  if (!command) return;
  const taskId = `shell-${Date.now()}`;
  const useRoot = terminalRoot && Boolean(status?.android);
  terminalBusy = true;
  terminalLog = terminalLog.length > 0 ? terminalLog : [];
  lastStderr = [];
  currentTaskId = taskId;
  logSink = "terminal";
  terminalCommand = "";
  pushLog("terminal", "cmd", `${useRoot ? "#" : "$"} ${command}`);
  renderApp();
  try {
    const result = await api.runShell({
      taskId,
      command,
      cwd: null,
      useRoot,
    });
    if (!result.success) {
      throw new Error(
        lastStderr.length
          ? lastStderr.slice(-3).join("\n")
          : `${t("Command exited with code","Comando uscito con codice")} ${result.code}`,
      );
    }
  } catch (error) {
    pushLog("terminal", "err", errorText(error));
  } finally {
    terminalBusy = false;
    await refreshStatus(false);
    renderApp();
  }
}

function clearLog(sink: LogSink): void {
  if (sink === "compile") compileLog = [];
  else if (sink === "package") {
    packageLog = [];
    packageResult = null;
  } else if (sink === "terminal") {
    terminalLog = [];
  } else {
    installLog = [];
    installResult = null;
  }
  renderApp();
}

async function copyLog(sink: LogSink): Promise<void> {
  const text = logArray(sink)
    .map((line) => line.text.replace(/\u001b\[[0-9;]*m/g, ""))
    .join("\n");
  try {
    await navigator.clipboard.writeText(text);
    showToast(t("Log copied","Log copiato"));
  } catch {
    showToast(t("Could not copy the log","Copia non riuscita"), "err");
  }
}

function navigate(next: View): void {
  view = next;
  sidebarOpen = false;
  renderApp();
  if (next === "packages") void refreshPackages();
  if (next === "settings" || next === "terminal") void refreshStatus();
}

function viewHtml(): string {
  if (view === "packages") return packagesViewHtml();
  if (view === "recents") return recentsViewHtml();
  if (view === "terminal") return terminalViewHtml();
  if (view === "settings") return settingsViewHtml();
  return compileViewHtml();
}

// ------------------------------------------------------------------ events ---

function handleClick(event: MouseEvent): void {
  const target = (event.target as HTMLElement | null)?.closest<HTMLElement>(
    "[data-action],[data-nav]",
  );
  if (!target) return;
  const nav = target.dataset.nav;
  if (nav) {
    navigate(nav as View);
    return;
  }
  const action = target.dataset.action;
  switch (action) {
    case "open-sidebar":
      sidebarOpen = true;
      renderApp();
      break;
    case "close-sidebar":
      sidebarOpen = false;
      renderApp();
      break;
    case "go-compile":
      navigate("compile");
      break;
    case "choose-folder":
    case "change-folder":
      void openPicker("compile");
      break;
    case "browse-projects":
      void openPicker("projects");
      break;
    case "modal-close":
      closePicker();
      break;
    case "picker-open": {
      const path = target.dataset.path;
      if (path) void loadPicker(path);
      break;
    }
    case "picker-select":
      void selectPickerPath();
      break;
    case "compile-action": {
      const mode = target.dataset.mode as CompileMode | undefined;
      if (mode) void runCompile(mode);
      break;
    }
    case "clear-log": {
      const sink = target.dataset.sink as LogSink | undefined;
      if (sink) clearLog(sink);
      break;
    }
    case "copy-log": {
      const sink = target.dataset.sink as LogSink | undefined;
      if (sink) void copyLog(sink);
      break;
    }
    case "set-theme":
      state.theme = target.dataset.value === "dark" ? "dark" : "light";
      persist();
      renderApp();
      break;
    case "detect-ow":
      state.owPath = "";
      persist();
      void refreshStatus();
      renderApp();
      break;
    case "refresh-status":
      void refreshStatus();
      break;
    case "check-updates":
      void checkUpdates(false);
      break;
    case "install-update":
      void installUpdate(false);
      break;
    case "request-root":
      void requestRootAccess();
      break;
    case "install": {
      const component = target.dataset.component;
      if (component) void runInstall(component);
      break;
    }
    case "refresh-packages":
      void refreshPackages();
      break;
    case "install-package": {
      const name = target.dataset.name;
      if (name) void installPackage(name);
      break;
    }
    case "open-package": {
      const name = target.dataset.name;
      if (name) openPackage(name);
      break;
    }
    case "open-recent": {
      const id = target.dataset.id;
      if (id) openRecent(id);
      break;
    }
    case "remove-recent": {
      const id = target.dataset.id;
      if (id) removeRecent(id);
      break;
    }
    case "clear-recents":
      state.recents = [];
      persist();
      renderApp();
      break;
    default:
      break;
  }
}

function handleChange(event: Event): void {
  const el = event.target as HTMLInputElement | HTMLSelectElement | null;
  if (el?.id === "terminal-root") {
    terminalRoot = (el as HTMLInputElement).checked;
    renderApp();
    return;
  }
  const setting = el?.dataset?.setting;
  if (!el || !setting) return;
  if (setting === "language") {
    state.language = el.value === "it" ? "it" : "en";
    setUiLang(state.language as UiLang);
    persist();
    renderApp();
  } else if (setting === "defaultLanguage") {
    state.defaultLanguage = el.value;
    persist();
    void refreshStatus();
  } else if (setting === "owPath") {
    state.owPath = el.value.trim();
    persist();
    void refreshStatus();
  } else if (setting === "projectsDir") {
    state.projectsDir = el.value.trim();
    persist();
    showToast(t("Projects folder saved","Cartella progetti salvata"));
  } else if (setting === "coloredLogs") {
    state.coloredLogs = (el as HTMLInputElement).checked;
    persist();
  } else if (setting === "autoUpdate") {
    state.autoUpdate = (el as HTMLInputElement).checked;
    persist();
    if (state.autoUpdate) void checkUpdates(true);
    else renderApp();
  }
}

function handleInput(event: Event): void {
  const el = event.target as HTMLInputElement | null;
  if (el?.id === "picker-input") picker.input = el.value;
  if (el?.id === "terminal-input") terminalCommand = el.value;
  if (el?.id === "package-filter") {
    packageFilter = el.value;
    renderApp();
    const input = document.getElementById("package-filter") as HTMLInputElement | null;
    if (input) {
      input.focus();
      input.setSelectionRange(input.value.length, input.value.length);
    }
  }
}

function handleSubmit(event: Event): void {
  const form = event.target as HTMLFormElement | null;
  if (form?.classList.contains("path-row")) {
    event.preventDefault();
    void loadPicker(picker.input);
  }
  if (form?.id === "terminal-form") {
    event.preventDefault();
    void runTerminal();
  }
}

function handleKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    if (picker.open) closePicker();
    else if (sidebarOpen) {
      sidebarOpen = false;
      renderApp();
    }
  }
}

// -------------------------------------------------------------------- init ---

async function init(): Promise<void> {
  await initBridge();
  try {
    const raw = await api.loadState();
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<LauncherState>;
      state = {
        ...DEFAULT_STATE,
        ...parsed,
        recents: Array.isArray(parsed.recents) ? parsed.recents : [],
        theme: parsed.theme === "dark" ? "dark" : "light",
        language: parsed.language === "it" ? "it" : "en",
        autoUpdate: parsed.autoUpdate !== false,
      };
    }
  } catch {
    state = { ...DEFAULT_STATE };
  }
  setUiLang(state.language);
  applyTheme();

  onLog((event) => {
    if (event.taskId !== currentTaskId) return;
    const kind = event.stream === "stderr" ? "stderr" : "stdout";
    pushLog(logSink, kind, event.line);
    if (event.stream === "stderr" && event.line.trim()) lastStderr.push(event.line.trim());
  });

  document.addEventListener("click", handleClick);
  document.addEventListener("change", handleChange);
  document.addEventListener("input", handleInput);
  document.addEventListener("submit", handleSubmit);
  document.addEventListener("keydown", handleKeydown);

  await refreshStatus(false);
  await refreshPackages(false);
  renderApp();

  if (state.autoUpdate && !autoUpdateStarted) {
    autoUpdateStarted = true;
    void checkUpdates(true);
  }

  void onDragDrop({
    enter: () => {
      document.getElementById("dropzone")?.classList.add("dragging");
    },
    leave: () => {
      document.getElementById("dropzone")?.classList.remove("dragging");
    },
    drop: (paths) => {
      document.getElementById("dropzone")?.classList.remove("dragging");
      if (paths[0]) void acceptPath(paths[0]);
    },
  }).catch(() => {});
}

void init();
