import "./styles.css";
import { api, initBridge, isTauri, onDragDrop, onLog } from "./bridge";
import {
  buildArgTokens,
  extractInfoJson,
  initialValues,
  parseArgSpecs,
  validateValues,
  type ArgSpec,
} from "./argsForm";
import { LANGUAGES, languageLabel, setUiLang, t } from "./i18n";
import {
  accessibilityPrefs,
  CACHE_BUDGET_BYTES,
  diagnosticSummary,
  onboardingProgress,
} from "./diagnostics";
import {
  brandMark,
  icon,
  illustrationDrop,
  illustrationHelp,
  illustrationProjects,
  illustrationRecents,
  illustrationStore,
  illustrationWelcome,
} from "./icons";
import {
  fetchStoreIndex,
  filterStore,
  formatBytes,
  mergeCatalog,
  storeCategories,
  storeLanguages,
  type StoreItem,
  type StoreSort,
} from "./store";
import type {
  ActivityItem,
  DirListing,
  LauncherState,
  LogLine,
  OwsapInstance,
  OwsapList,
  OwsapLogs,
  OwtooResult,
  PackageInfo,
  ProjectInfo,
  RecentItem,
  ResultBanner,
  StepState,
  SystemStatus,
  UiLang,
  UpdateResult,
  UpdateStatus,
  View,
} from "./types";

type LogSink = "workspace" | "store" | "env" | "terminal" | "updates";
type ProjectAction = "compile" | "package" | "run" | "check" | "verify" | "info" | "fmt";
type IconName = string;
type OnboardingStep = 0 | 1 | 2;

const APP_VERSION = "0.1.1";

const DEFAULT_STATE: LauncherState = {
  theme: "light",
  language: "en",
  defaultLanguage: "python",
  owPath: "",
  projectsDir: "",
  coloredLogs: true,
  autoUpdate: true,
  recents: [],
  favorites: [],
  activity: [],
  onboardingDone: false,
};

let state: LauncherState = { ...DEFAULT_STATE };
let view: View = "home";
let sidebarOpen = false;
let rendered = false;

let status: SystemStatus | null = null;

// Store
let localPackages: PackageInfo[] = [];
let storeItems: StoreItem[] = [];
let storeLoaded = false;
let storeOnline = false;
let storeCategoriesList: string[] = [];
let storeQuery = { search: "", category: "all", language: "all", type: "all", sort: "name" as StoreSort };
let storeDetail: string | null = null;
let storeFilterOpen = false;

// Projects
let projects: ProjectInfo[] = [];
let projectsDirUsed = "";
let projectsLoading = false;
let projectsError: string | null = null;

// Workspace
let selectedProject: ProjectInfo | null = null;
let workspaceBusy: ProjectAction | null = null;
let workspaceSteps: { percent: number; steps: StepState[] } = { percent: 0, steps: [] };
let workspaceResult: ResultBanner | null = null;
// Declared-argument form shown before running an app that declares
// [[args]]; null when no form is waiting.
let argsForm: {
  projectPath: string;
  specs: ArgSpec[];
  values: Record<string, string>;
  errors: Record<string, string>;
} | null = null;

// Logs
const logs: Record<LogSink, LogLine[]> = {
  workspace: [],
  store: [],
  env: [],
  terminal: [],
  updates: [],
};
let activeTaskId = "";
let activeSink: LogSink = "workspace";
let lastStderr: string[] = [];

// Store actions
let storeBusy: string | null = null;
let storeResult: ResultBanner | null = null;

// Environment
let envBusy: string | null = null;
let envResult: ResultBanner | null = null;

// Updates
let updateStatus: UpdateStatus | null = null;
let updateBusy: "check" | "install" | null = null;
let updateResult: UpdateResult | null = null;
let updateError: string | null = null;
let autoUpdateStarted = false;

// OWSAP quarantine instances
let owsap: OwsapList | null = null;
let owsapLoading = false;
let owsapError: string | null = null;
let owsapBusy: string | null = null;
let owsapConfirmKill: string | null = null;
let owsapResult: ResultBanner | null = null;
let owsapLogs: OwsapLogs | null = null;
let owsapLogsError: string | null = null;

// Terminal
let terminalCommand = "";
let terminalHistory: string[] = [];
let terminalHistoryIndex = -1;
let terminalBusy = false;
let terminalRoot = false;

// Modals
let picker: {
  open: boolean;
  mode: "workspace" | "projects";
  listing: DirListing | null;
  error: string | null;
  loading: boolean;
  input: string;
} = { open: false, mode: "workspace", listing: null, error: null, loading: false, input: "" };

let newProject = {
  open: false,
  name: "",
  mode: "lang" as "lang" | "ow",
  language: "python",
  projectType: "cli" as "cli" | "gui" | "web" | "library",
  template: "hello",
  error: null as string | null,
  busy: false,
};

let paletteOpen = false;
let paletteQuery = "";
let onboardingStep: OnboardingStep = 0;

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

function joinPath(base: string, name: string): string {
  const trimmed = base.replace(/[\\/]+$/, "");
  if (!trimmed) return name;
  const sep = trimmed.includes("\\") && !trimmed.includes("/") ? "\\" : "/";
  return `${trimmed}${sep}${name}`;
}

function quoteArg(value: string): string {
  return /[\s"']/.test(value) ? `"${value.replace(/"/g, '\\"')}"` : value;
}

function formatDate(timestamp: number): string {
  try {
    return new Intl.DateTimeFormat(state.language === "it" ? "it-IT" : "en-GB", {
      day: "2-digit",
      month: "short",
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
  logs[sink].push({ kind, text });
  const body = document.getElementById(`log-${sink}`);
  if (!body) return;
  body.querySelector(".log-empty")?.remove();
  const row = document.createElement("div");
  row.className = `log-line ${kind}`;
  row.innerHTML = renderText(text);
  body.appendChild(row);
  body.scrollTop = body.scrollHeight;
}

function clearLog(sink: LogSink): void {
  logs[sink] = [];
  if (sink === "store") storeResult = null;
  if (sink === "env") envResult = null;
  renderApp();
}

async function copyLog(sink: LogSink): Promise<void> {
  const text = logs[sink]
    .map((line) => line.text.replace(/\u001b\[[0-9;]*m/g, ""))
    .join("\n");
  try {
    await navigator.clipboard.writeText(text);
    showToast(t("Output copied", "Output copiato"));
  } catch {
    showToast(t("Could not copy the output", "Copia non riuscita"), "err");
  }
}

function applyTheme(): void {
  document.documentElement.dataset.theme = state.theme;
  document.documentElement.lang = state.language === "it" ? "it" : "en";
  const prefs = accessibilityPrefs();
  document.documentElement.dataset.reducedMotion = String(prefs.reducedMotion);
  document.documentElement.dataset.contrastMore = String(prefs.contrastMore);
  document.documentElement.dataset.forcedColors = String(prefs.forcedColors);
}

function persist(): void {
  void api.saveState(JSON.stringify(state)).catch(() => {});
}

function showToast(message: string, kind: "ok" | "err" = "ok"): void {
  const root = document.getElementById("toast-root");
  if (!root) return;
  root.innerHTML = `<div class="toast ${kind}" role="status">${icon(kind === "ok" ? "check" : "alert")}<span>${escapeHtml(message)}</span></div>`;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    const current = document.getElementById("toast-root");
    if (current) current.innerHTML = "";
  }, 2800);
}

function addActivity(kind: ActivityItem["kind"], title: string, detail: string, ok: boolean): void {
  const entry: ActivityItem = {
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    timestamp: Date.now(),
    kind,
    title,
    detail,
    ok,
  };
  state.activity = [entry, ...state.activity].slice(0, 80);
  persist();
}

function addRecent(project: ProjectInfo, result: "success" | "failed", action: string): void {
  const entry: RecentItem = {
    id: project.path,
    name: project.name,
    path: project.path,
    timestamp: Date.now(),
    result,
    action,
  };
  state.recents = [entry, ...state.recents.filter((item) => item.id !== entry.id)].slice(0, 30);
  persist();
}

function isFavorite(id: string): boolean {
  return state.favorites.includes(id);
}

function toggleFavorite(id: string): void {
  if (isFavorite(id)) {
    state.favorites = state.favorites.filter((item) => item !== id);
    showToast(t("Removed from favorites", "Tolto dai preferiti"));
  } else {
    state.favorites = [...state.favorites, id];
    showToast(t("Added to favorites", "Aggiunto ai preferiti"));
  }
  persist();
  renderApp();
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
    localPackages = await api.listPackages();
  } catch {
    localPackages = [];
  }
  storeLoaded = true;
  storeItems = mergeCatalog(localPackages, []);
  storeCategoriesList = storeCategories(storeItems);
  if (!storeOnline) {
    const remote = await fetchStoreIndex();
    if (remote) {
      storeItems = mergeCatalog(localPackages, remote.packages);
      const remoteCategories = remote.categories.filter((name) => storeItems.some((item) => item.category === name));
      storeCategoriesList = remoteCategories.length > 0 ? remoteCategories : storeCategories(storeItems);
      storeOnline = true;
    }
  }
  if (shouldRender && rendered) renderApp();
}

async function refreshProjects(shouldRender = true): Promise<void> {
  projectsLoading = true;
  projectsError = null;
  try {
    projectsDirUsed = state.projectsDir;
    projects = await api.listProjects(state.projectsDir, state.projectsDir);
  } catch (error) {
    projects = [];
    projectsError = errorText(error);
  }
  projectsLoading = false;
  if (shouldRender && rendered) renderApp();
}

function installedItems(): StoreItem[] {
  return storeItems.filter((item) => item.installed);
}

function findStoreItem(name: string): StoreItem | undefined {
  return storeItems.find((item) => item.name === name);
}

// --------------------------------------------------------------- fragments ---

function statusDot(stateClass: "ok" | "warn" | "missing"): string {
  return `<span class="dot ${stateClass}"></span>`;
}

function resultHtml(result: ResultBanner | null): string {
  if (!result) return "";
  return `<div class="result-banner ${result.ok ? "ok" : "bad"}" role="status">
    <div class="result-icon">${icon(result.ok ? "check" : "alert")}</div>
    <div class="result-copy">
      <strong>${escapeHtml(result.title)}</strong>
      <p>${escapeHtml(result.detail)}</p>
    </div>
  </div>`;
}

function logPanel(options: {
  sink: LogSink;
  title: string;
  busy: boolean;
  result: ResultBanner | null;
  collapsed?: boolean;
}): string {
  const lines = logs[options.sink];
  const statusText = options.busy
    ? t("Working", "In corso")
    : options.result
      ? options.result.ok
        ? t("Done", "Fatto")
        : t("Failed", "Non riuscito")
      : t("Ready", "Pronto");
  const statusClass = options.busy ? "working" : options.result ? (options.result.ok ? "ok" : "bad") : "idle";
  const body = lines.length
    ? lines.map((line) => `<div class="log-line ${line.kind}">${renderText(line.text)}</div>`).join("")
    : `<div class="log-empty">${t("The command output appears here.", "L'output del comando appare qui.")}</div>`;
  const open = options.busy || (options.result ? !options.result.ok : lines.length > 0 && lines.length <= 4);
  const errorLine = lines.filter((line) => line.kind === "err").slice(-1)[0];
  const summary = options.result
    ? options.result.detail
    : errorLine
      ? errorLine.text
      : lines.length > 0
        ? `${lines.length} ${t("lines", "righe")}`
        : "";
  return `<div class="log-card">
    <div class="log-head">
      <div class="log-title">
        ${icon("terminal")}
        <span>${escapeHtml(options.title)}</span>
        <span class="log-pill ${statusClass}">${statusText}</span>
      </div>
      <div class="log-tools">
        <button class="chip-btn" data-action="copy-log" data-sink="${options.sink}" title="${escapeAttr(t("Copy output", "Copia output"))}" aria-label="${escapeAttr(t("Copy output", "Copia output"))}">${icon("copy")}</button>
        <button class="chip-btn" data-action="clear-log" data-sink="${options.sink}" title="${escapeAttr(t("Clear output", "Pulisci output"))}" aria-label="${escapeAttr(t("Clear output", "Pulisci output"))}">${icon("trash")}</button>
      </div>
    </div>
    <details class="log-details" ${open ? "open" : ""}>
      <summary>
        <span class="log-summary-label">${t("Command output", "Output comando")}</span>
        <span class="log-summary-text">${escapeHtml(summary)}</span>
        <span class="log-summary-chevron">${icon("chevronDown")}</span>
      </summary>
      <div class="log-body" id="log-${options.sink}">${body}</div>
    </details>
  </div>`;
}

function stepsHtml(): string {
  if (workspaceSteps.steps.length === 0) return "";
  const stepIcon = (step: StepState): string => {
    if (step.state === "done") return `<span class="step-mark done">${icon("check")}</span>`;
    if (step.state === "failed") return `<span class="step-mark failed">${icon("x")}</span>`;
    if (step.state === "active") return `<span class="step-mark active"></span>`;
    return `<span class="step-mark pending"></span>`;
  };
  return `<div class="steps-card">
    <div class="steps-head">
      <div class="steps-title">${t("Progress", "Avanzamento")}</div>
      <div class="steps-percent">${workspaceSteps.percent}%</div>
    </div>
    <div class="progress"><div class="progress-fill ${workspaceResult && !workspaceResult.ok ? "failed" : ""}" style="width:${workspaceSteps.percent}%"></div></div>
    <ol class="steps">
      ${workspaceSteps.steps
        .map((step) => `<li class="step ${step.state}">${stepIcon(step)}<span>${escapeHtml(step.label)}</span></li>`)
        .join("")}
    </ol>
  </div>`;
}

function sidebarStatusHtml(): string {
  if (!status) {
    return `<div class="system-card">
      <div class="system-head"><span>${t("Environment", "Ambiente")}</span></div>
      <div class="system-loading">${t("Checking the tools...", "Controllo strumenti...")}</div>
    </div>`;
  }
  const cliOk = status.cliInstalled;
  const runtimeClass: "ok" | "warn" | "missing" =
    status.runtime.found === status.runtime.total
      ? "ok"
      : status.runtime.found > 0
        ? "warn"
        : "missing";
  const row = (label: string, cls: "ok" | "warn" | "missing", value: string): string =>
    `<div class="system-row">
      ${statusDot(cls)}
      <span class="system-label">${label}</span>
      <span class="system-value" title="${escapeAttr(value)}">${escapeHtml(value)}</span>
    </div>`;
  return `<div class="system-card">
    <div class="system-head">
      <span>${t("Environment", "Ambiente")}</span>
      <button class="link-btn" data-nav="environment">${t("Details", "Dettagli")} ${icon("arrowRight")}</button>
    </div>
    ${row("ow CLI", cliOk ? "ok" : "missing", cliOk ? (status.owVersion ?? "ow").replace(/^ow\s+/, "v") : t("Missing", "Assente"))}
    ${row(t("Tools", "Strumenti"), runtimeClass, `${status.runtime.found}/${status.runtime.total}`)}
    ${row(t("Framework", "Framework"), status.framework.installed ? "ok" : "missing", status.framework.installed ? (status.framework.version ? `v${status.framework.version}` : t("Ready", "Pronto")) : t("Missing", "Assente"))}
  </div>`;
}

const NAV_ITEMS: Array<{ id: View; icon: IconName; en: string; it: string; group: string }> = [
  { id: "home", icon: "home", en: "Home", it: "Home", group: "work" },
  { id: "store", icon: "store", en: "Store", it: "Store", group: "work" },
  { id: "projects", icon: "folder", en: "My projects", it: "I miei progetti", group: "work" },
  { id: "workspace", icon: "bolt", en: "Build & run", it: "Compila ed esegui", group: "work" },
  { id: "installed", icon: "box", en: "Installed", it: "Installati", group: "library" },
  { id: "favorites", icon: "heart", en: "Favorites", it: "Preferiti", group: "library" },
  { id: "activity", icon: "activity", en: "Activity", it: "Attività", group: "library" },
  { id: "environment", icon: "cpu", en: "Environment", it: "Ambiente", group: "tools" },
  { id: "instances", icon: "shield", en: "Quarantine", it: "Quarantena", group: "tools" },
  { id: "owtoo", icon: "spark", en: "OWToO translate", it: "OWToO traduci", group: "tools" },
  { id: "updates", icon: "refresh", en: "Updates", it: "Aggiornamenti", group: "tools" },
  { id: "terminal", icon: "terminal", en: "Terminal", it: "Terminale", group: "tools" },
  { id: "settings", icon: "sliders", en: "Settings", it: "Impostazioni", group: "more" },
  { id: "help", icon: "book", en: "Help & docs", it: "Aiuto e guide", group: "more" },
];

function navBadge(id: View): string {
  if (id === "store") return storeLoaded ? String(storeItems.length) : "";
  if (id === "projects") return projects.length > 0 ? String(projects.length) : "";
  if (id === "installed") return installedItems().length > 0 ? String(installedItems().length) : "";
  if (id === "favorites") return state.favorites.length > 0 ? String(state.favorites.length) : "";
  if (id === "updates") return updateStatus?.available ? "!" : "";
  if (id === "instances") {
    const active = (owsap?.instances ?? []).filter((item) => owsapActive(item)).length;
    return active > 0 ? String(active) : "";
  }
  return "";
}

function sidebarHtml(): string {
  const navItem = (id: View, iconName: IconName, label: string, badge = ""): string => `
    <button class="nav-item ${view === id ? "active" : ""}" data-nav="${id}" ${view === id ? 'aria-current="page"' : ""}>
      ${icon(iconName)}
      <span class="nav-label">${escapeHtml(label)}</span>
      ${badge ? `<span class="nav-badge ${badge === "!" ? "alert" : ""}">${escapeHtml(badge)}</span>` : ""}
    </button>`;
  const group = (key: string, label: string): string =>
    `<div class="nav-group-label">${escapeHtml(label)}</div>${NAV_ITEMS.filter((item) => item.group === key)
      .map((item) => navItem(item.id, item.icon, t(item.en, item.it), navBadge(item.id)))
      .join("")}`;
  return `<aside class="sidebar ${sidebarOpen ? "open" : ""}">
    <div class="brand">
      <div class="brand-mark">${brandMark()}</div>
      <div class="brand-text">
        <div class="brand-name">OpenWork</div>
        <div class="brand-sub">${t("Launcher", "Launcher")}</div>
        ${!isTauri ? `<span class="preview-badge" title="${escapeAttr(t("Web preview: actions are simulated in the browser.", "Anteprima web: le azioni sono simulate nel browser."))}">${t("Web preview", "Anteprima web")} · ${t("simulated", "simulate")}</span>` : ""}
      </div>
      <button class="icon-btn sidebar-close" data-action="close-sidebar" aria-label="${escapeAttr(t("Close menu", "Chiudi menu"))}">${icon("x")}</button>
    </div>
    <nav class="nav" aria-label="${escapeAttr(t("Main menu", "Menu principale"))}">
      ${group("work", t("Work", "Lavoro"))}
      ${group("library", t("Library", "Libreria"))}
      ${group("tools", t("Tools", "Strumenti"))}
      ${group("more", t("More", "Altro"))}
    </nav>
    <div class="sidebar-foot">
      ${sidebarStatusHtml()}
      <div class="sidebar-credit">OpenWork Launcher <span>·</span> v${APP_VERSION}</div>
    </div>
  </aside>`;
}

function mobileBarHtml(): string {
  return `<header class="mobile-bar">
    <button class="icon-btn" data-action="open-sidebar" aria-label="${escapeAttr(t("Open menu", "Apri menu"))}">${icon("menu")}</button>
    <div class="mobile-brand">
      <span class="mobile-brand-mark">${brandMark()}</span>
      <span class="mobile-title">OpenWork Launcher</span>
      ${!isTauri ? `<span class="preview-badge small">${t("Preview", "Anteprima")}</span>` : ""}
    </div>
    <div class="mobile-actions">
      <button class="icon-btn" data-action="open-palette" aria-label="${escapeAttr(t("Search", "Cerca"))}">${icon("search")}</button>
      <button class="icon-btn" data-action="toggle-theme" aria-label="${escapeAttr(t("Change theme", "Cambia tema"))}">${icon(state.theme === "dark" ? "sun" : "moon")}</button>
    </div>
  </header>`;
}

function topBarHtml(titleKey: string, subtitleKey: string): string {
  return `<header class="view-head with-tools">
    <div>
      <span class="eyebrow">${escapeHtml(titleKey)}</span>
      <h1>${escapeHtml(subtitleKey)}</h1>
    </div>
    <div class="head-tools">
      <button class="search-btn" data-action="open-palette">${icon("search")}<span>${t("Search projects, store, actions", "Cerca progetti, store, azioni")}</span><kbd>Ctrl K</kbd></button>
      <button class="btn primary" data-action="open-new-project">${icon("plus")} ${t("New project", "Nuovo progetto")}</button>
    </div>
  </header>`;
}

function envSummaryLine(): { dot: "ok" | "warn" | "missing"; text: string } {
  if (!status) return { dot: "warn", text: t("Checking the tools...", "Controllo strumenti...") };
  const missing = status.runtime.languages.filter((item) => item.status === "missing");
  if (!status.cliInstalled) {
    return {
      dot: "missing",
      text: t("The ow CLI is missing. Open Environment to install it.", "La CLI ow manca. Apri Ambiente per installarla."),
    };
  }
  if (missing.length === 0) {
    return {
      dot: "ok",
      text: t(
        `Ready to build. All ${status.runtime.total} tools are available.`,
        `Pronto. Tutti i ${status.runtime.total} strumenti sono disponibili.`,
      ),
    };
  }
  const names = missing.slice(0, 3).map((item) => item.language).join(", ");
  const more = missing.length > 3 ? ` +${missing.length - 3}` : "";
  return {
    dot: "warn",
    text: t(
      `Ready to build. ${missing.length} optional tools are missing: ${names}${more}.`,
      `Pronto. Mancano ${missing.length} strumenti opzionali: ${names}${more}.`,
    ),
  };
}

function projectTileIcon(project: ProjectInfo): string {
  if (project.kind === "app") return "spark";
  const lang = (project.language ?? "").toLowerCase();
  if (lang === "rust") return "cpu";
  if (lang === "shell") return "terminal";
  if (lang === "javascript" || lang === "typescript") return "braces";
  if (lang === "python") return "bolt";
  return "layers";
}

function projectLineHtml(project: ProjectInfo, options: { compact?: boolean } = {}): string {
  const fav = isFavorite(project.path);
  const language = project.language ?? "OpenWork";
  const last = state.recents.find((item) => item.id === project.path);
  return `<div class="project-row ${options.compact ? "compact" : ""}">
    <div class="project-tile">${icon(projectTileIcon(project))}</div>
    <div class="project-row-main">
      <div class="project-row-title">
        <strong>${escapeHtml(project.name)}</strong>
        <span class="pill neutral">${escapeHtml(language)}</span>
        <span class="pill neutral soft">${project.kind === "app" ? t("OpenWork app", "App OpenWork") : t("Project", "Progetto")}</span>
        ${last ? `<span class="pill ${last.result === "success" ? "ok" : "missing"}"><span class="dot"></span>${last.result === "success" ? t("Last run ok", "Ultima prova ok") : t("Last run failed", "Ultima prova non riuscita")}</span>` : ""}
      </div>
      <div class="project-row-path" title="${escapeAttr(project.path)}">${escapeHtml(project.path)}</div>
    </div>
    <div class="project-row-actions">
      <button class="icon-btn ${fav ? "fav" : ""}" data-action="toggle-favorite" data-id="${escapeAttr(project.path)}" title="${escapeAttr(fav ? t("Remove from favorites", "Togli dai preferiti") : t("Add to favorites", "Aggiungi ai preferiti"))}" aria-label="${escapeAttr(t("Favorite", "Preferito"))}">${icon("heart")}</button>
      <button class="btn primary small" data-action="open-project" data-path="${escapeAttr(project.path)}">${icon("bolt")} ${t("Open", "Apri")}</button>
    </div>
  </div>`;
}

function recentRowHtml(item: RecentItem): string {
  const ok = item.result === "success";
  const actionLabel =
    item.action === "run"
      ? t("Run", "Esecuzione")
      : item.action === "check"
        ? t("Check", "Controllo")
        : item.action === "package"
          ? t("Package", "Pacchetto")
          : t("Build", "Compilazione");
  return `<div class="recent-row" role="button" tabindex="0" data-action="open-project" data-path="${escapeAttr(item.path)}">
    <div class="recent-icon ${ok ? "ok" : "bad"}">${icon(ok ? "check" : "alert")}</div>
    <div class="recent-main">
      <div class="recent-title-row">
        <strong>${escapeHtml(item.name)}</strong>
        <span class="pill ${ok ? "ok" : "missing"}"><span class="dot"></span>${ok ? t("Success", "Riuscita") : t("Failed", "Non riuscita")}</span>
        <span class="pill neutral">${actionLabel}</span>
      </div>
      <div class="recent-path" title="${escapeAttr(item.path)}">${escapeHtml(item.path)}</div>
    </div>
    <div class="recent-date">${escapeHtml(formatDate(item.timestamp))}</div>
    <button class="icon-btn danger" data-action="remove-recent" data-id="${escapeAttr(item.id)}" title="${escapeAttr(t("Remove from history", "Togli dallo storico"))}" aria-label="${escapeAttr(t("Remove from history", "Togli dallo storico"))}">${icon("trash")}</button>
  </div>`;
}

function packageCardHtml(item: StoreItem): string {
  const fav = isFavorite(`pkg:${item.name}`);
  const shot = item.screenshot ? `store/screenshots/${item.name}.svg` : "";
  return `<article class="store-card ${item.installed ? "installed" : ""}">
    <button class="store-preview" data-action="open-package" data-name="${escapeAttr(item.name)}" aria-label="${escapeAttr(t(`Open ${item.displayName}`, `Apri ${item.displayName}`))}">
      ${shot ? `<img src="${escapeAttr(shot)}" alt="" loading="lazy">` : `<div class="store-preview-fallback">${icon("box")}</div>`}
      <span class="store-cat-tag">${escapeHtml(item.category)}</span>
    </button>
    <div class="store-card-body">
      <div class="store-name-row">
        <button class="link-title" data-action="open-package" data-name="${escapeAttr(item.name)}">${escapeHtml(item.displayName)}</button>
        <span class="version-tag">v${escapeHtml(item.version)}</span>
        <button class="icon-btn small ${fav ? "fav" : ""}" data-action="toggle-favorite" data-id="${escapeAttr(`pkg:${item.name}`)}" title="${escapeAttr(t("Favorite", "Preferito"))}" aria-label="${escapeAttr(t("Favorite", "Preferito"))}">${icon("heart")}</button>
      </div>
      <p class="store-desc">${escapeHtml(item.description)}</p>
      <div class="store-meta">
        <span class="pill neutral">${escapeHtml(item.language || "OpenWork")}</span>
        <span class="pill neutral soft">${escapeHtml(item.packageType)}</span>
        ${item.installed ? `<span class="pill ok"><span class="dot"></span>${t("Installed", "Installato")}</span>` : ""}
        <span class="store-size">${formatBytes(item.size)}</span>
      </div>
      <div class="store-actions">
        ${
          item.installed
            ? `<button class="btn primary small" data-action="run-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("play")} ${t("Run", "Esegui")}</button>
               <button class="btn secondary small" data-action="uninstall-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("trash")} ${t("Remove", "Rimuovi")}</button>`
            : `<button class="btn primary small" data-action="install-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("install")} ${t("Install", "Installa")}</button>`
        }
        <button class="btn ghost small" data-action="open-package" data-name="${escapeAttr(item.name)}">${t("Details", "Dettagli")}</button>
      </div>
    </div>
  </article>`;
}

// ------------------------------------------------------------------- views ---

function welcomeBannerHtml(): string {
  if (state.recents.length > 0 || !status) return "";
  return `<section class="welcome-banner">
    <div class="welcome-copy">
      <span class="eyebrow">${t("WELCOME", "BENVENUTO")}</span>
      <h2>${t("Make something with OpenWork today.", "Crea qualcosa con OpenWork oggi.")}</h2>
      <p>${escapeHtml(
        t(
          "Start from a template, install an app from the Store, or open a folder you already have. The Launcher runs ow for you and explains every step.",
          "Parti da un modello, installa una app dallo Store o apri una cartella che hai già. La app avvia ow per te e spiega ogni passaggio.",
        ),
      )}</p>
      <div class="welcome-actions">
        <button class="btn primary" data-action="open-new-project">${icon("plus")} ${t("New project", "Nuovo progetto")}</button>
        <button class="btn secondary" data-action="choose-folder">${icon("folder")} ${t("Open folder", "Apri cartella")}</button>
        <button class="btn ghost" data-nav="store">${icon("store")} ${t("Browse the Store", "Sfoglia lo Store")}</button>
      </div>
    </div>
    <div class="welcome-art">${illustrationWelcome()}</div>
  </section>`;
}

function envStatusCardHtml(): string {
  const env = envSummaryLine();
  const missing = status ? status.runtime.languages.filter((item) => item.status === "missing").slice(0, 4) : [];
  return `<section class="card env-card">
    <div class="env-head">
      <div class="env-title">
        ${statusDot(env.dot)}
        <div>
          <h3>${t("Environment", "Ambiente")}</h3>
          <p>${escapeHtml(env.text)}</p>
        </div>
      </div>
      <button class="btn secondary small" data-nav="environment">${icon("wrench")} ${t("Manage tools", "Gestisci strumenti")}</button>
    </div>
    ${
      missing.length > 0
        ? `<div class="env-missing">
          ${missing
            .map(
              (item) => `<div class="env-missing-row">
                <span class="lang-name">${escapeHtml(item.language)}</span>
                <code>${escapeHtml(item.install)}</code>
                <button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(item.install)}" title="${escapeAttr(t("Copy command", "Copia comando"))}" aria-label="${escapeAttr(t("Copy command", "Copia comando"))}">${icon("copy")}</button>
              </div>`,
            )
            .join("")}
        </div>`
        : ""
    }
  </section>`;
}

function quickActionHtml(action: string, iconName: IconName, title: string, subtitle: string): string {
  return `<button class="quick-card" data-action="${action}">
    <span class="quick-icon">${icon(iconName)}</span>
    <span class="quick-copy">
      <strong>${escapeHtml(title)}</strong>
      <span>${escapeHtml(subtitle)}</span>
    </span>
    <span class="quick-arrow">${icon("arrowRight")}</span>
  </button>`;
}

function homeViewHtml(): string {
  const recent = state.recents.slice(0, 5);
  const featured = storeItems
    .filter((item) => ["rust-gui", "maze", "chiptune", "csv-insights"].includes(item.name))
    .slice(0, 4);
  const favorites = state.favorites.filter((id) => id.startsWith("pkg:")).slice(0, 3);
  return `<section class="view">
    ${welcomeBannerHtml()}
    <div class="home-grid">
      <div class="home-main">
        <div class="quick-grid">
          ${quickActionHtml("open-new-project", "plus", t("New project", "Nuovo progetto"), t("Pick a language or an .ow template", "Scegli lingua o modello .ow"))}
          ${quickActionHtml("choose-folder", "folder", t("Open a folder", "Apri una cartella"), t("Build, run and check with ow", "Compila, esegui e controlla con ow"))}
          ${quickActionHtml("nav-store", "store", t("Open the Store", "Apri lo Store"), t("Ready projects for every language", "Progetti pronti per ogni lingua"))}
          ${quickActionHtml("run-doctor", "wrench", t("Check my tools", "Controlla i miei strumenti"), t("Run ow doctor and see fixes", "Avvia ow doctor e vedi i rimedi"))}
        </div>
        ${envStatusCardHtml()}
        <section class="card">
          <div class="section-head">
            <div>
              <h2>${t("Recent projects", "Progetti recenti")}</h2>
              <p>${t("Pick up where you left off.", "Riprendi da dove eri rimasto.")}</p>
            </div>
            ${recent.length > 0 ? `<button class="link-btn" data-nav="activity">${t("All activity", "Tutta l'attività")} ${icon("arrowRight")}</button>` : ""}
          </div>
          ${
            recent.length > 0
              ? `<div class="recent-list">${recent.map(recentRowHtml).join("")}</div>`
              : `<div class="empty-inline">
                  <div class="empty-art small">${illustrationRecents()}</div>
                  <div>
                    <strong>${t("No projects yet", "Ancora nessun progetto")}</strong>
                    <p>${t("Open a folder or create a new project and it will appear here.", "Apri una cartella o crea un nuovo progetto e comparirà qui.")}</p>
                  </div>
                  <button class="btn primary small" data-action="choose-folder">${icon("folder")} ${t("Open folder", "Apri cartella")}</button>
                </div>`
          }
        </section>
      </div>
      <aside class="home-side">
        <section class="card">
          <div class="section-head">
            <div>
              <h2>${t("From the Store", "Dallo Store")}</h2>
              <p>${t("Hand-picked projects to try.", "Progetti scelti da provare.")}</p>
            </div>
          </div>
          <div class="mini-store">
            ${featured
              .map(
                (item) => `<button class="mini-store-row" data-action="open-package" data-name="${escapeAttr(item.name)}">
                  <span class="mini-store-thumb"><img src="${escapeAttr(item.screenshot ? `store/screenshots/${item.name}.svg` : "")}" alt="" loading="lazy"></span>
                  <span class="mini-store-copy">
                    <strong>${escapeHtml(item.displayName)}</strong>
                    <span>${escapeHtml(item.category)} · ${escapeHtml(item.language || "OpenWork")}</span>
                  </span>
                </button>`,
              )
              .join("")}
          </div>
          <button class="btn secondary full small" data-nav="store">${icon("store")} ${t("See all projects", "Vedi tutti i progetti")}</button>
        </section>
        ${
          favorites.length > 0
            ? `<section class="card">
                <div class="section-head"><div><h2>${t("Favorites", "Preferiti")}</h2></div></div>
                <div class="mini-store">
                  ${favorites
                    .map((id) => {
                      const item = findStoreItem(id.slice(4));
                      if (!item) return "";
                      return `<button class="mini-store-row" data-action="open-package" data-name="${escapeAttr(item.name)}">
                        <span class="mini-store-icon">${icon("heart")}</span>
                        <span class="mini-store-copy"><strong>${escapeHtml(item.displayName)}</strong><span>${escapeHtml(item.category)}</span></span>
                      </button>`;
                    })
                    .join("")}
                </div>
              </section>`
            : ""
        }
        <section class="tip-card">
          ${icon("spark")}
          <div>
            <strong>${t("Tip", "Suggerimento")}</strong>
            <p>${escapeHtml(t("Press Ctrl K to jump to any screen, project or app in the Store.", "Premi Ctrl K per andare a qualsiasi schermata, progetto o app nello Store."))}</p>
          </div>
        </section>
      </aside>
    </div>
  </section>`;
}

function storeFiltersHtml(items: StoreItem[]): string {
  const languages = storeLanguages(storeItems);
  const types = ["all", "gui", "cli", "web", "library", "demo"];
  const chips = ["all", ...storeCategoriesList]
    .map(
      (name) => `<button class="chip ${storeQuery.category === name ? "active" : ""}" data-action="store-category" data-value="${escapeAttr(name)}">${name === "all" ? t("All", "Tutte") : escapeHtml(name)}</button>`,
    )
    .join("");
  const activeFilters = [storeQuery.language !== "all", storeQuery.type !== "all"].filter(Boolean).length;
  return `<div class="store-toolbar">
    <div class="store-search-row">
      <div class="search-field">
        ${icon("search")}
        <input class="input search" type="search" id="store-search" placeholder="${escapeAttr(t("Search apps, tags, languages", "Cerca app, tag, linguaggi"))}" value="${escapeAttr(storeQuery.search)}" aria-label="${escapeAttr(t("Search the Store", "Cerca nello Store"))}">
        ${storeQuery.search ? `<button class="chip-btn" data-action="store-clear-search" aria-label="${escapeAttr(t("Clear search", "Pulisci ricerca"))}">${icon("x")}</button>` : ""}
      </div>
      <button class="btn secondary filter-toggle ${storeFilterOpen || activeFilters > 0 ? "has-filters" : ""}" data-action="toggle-store-filters">
        ${icon("sliders")} ${t("Filters", "Filtri")}${activeFilters > 0 ? ` <span class="count-badge">${activeFilters}</span>` : ""}
      </button>
      <select class="input select compact" id="store-sort" aria-label="${escapeAttr(t("Sort", "Ordina"))}">
        <option value="name" ${storeQuery.sort === "name" ? "selected" : ""}>${t("Name A-Z", "Nome A-Z")}</option>
        <option value="installed" ${storeQuery.sort === "installed" ? "selected" : ""}>${t("Installed first", "Installati prima")}</option>
        <option value="category" ${storeQuery.sort === "category" ? "selected" : ""}>${t("Category", "Categoria")}</option>
        <option value="language" ${storeQuery.sort === "language" ? "selected" : ""}>${t("Language", "Linguaggio")}</option>
        <option value="size" ${storeQuery.sort === "size" ? "selected" : ""}>${t("Size", "Dimensione")}</option>
      </select>
    </div>
    <div class="chip-row" role="tablist" aria-label="${escapeAttr(t("Categories", "Categorie"))}">${chips}</div>
    ${
      storeFilterOpen
        ? `<div class="store-filter-panel">
            <label class="filter-field">
              <span>${t("Language", "Linguaggio")}</span>
              <select class="input select" id="store-language">
                <option value="all">${t("All languages", "Tutti i linguaggi")}</option>
                ${languages.map((name) => `<option value="${escapeAttr(name)}" ${storeQuery.language === name ? "selected" : ""}>${escapeHtml(name)}</option>`).join("")}
              </select>
            </label>
            <label class="filter-field">
              <span>${t("Type", "Tipo")}</span>
              <select class="input select" id="store-type">
                ${types
                  .map(
                    (name) => `<option value="${name}" ${storeQuery.type === name ? "selected" : ""}>${
                      name === "all"
                        ? t("All types", "Tutti i tipi")
                        : name === "gui"
                          ? t("GUI app", "App GUI")
                          : name === "cli"
                            ? t("Command line", "Riga di comando")
                            : name === "web"
                              ? t("Web page", "Pagina web")
                              : name === "library"
                                ? t("Library", "Libreria")
                                : t("Demo", "Demo")
                    }</option>`,
                  )
                  .join("")}
              </select>
            </label>
            <button class="btn ghost small" data-action="store-reset-filters">${icon("refresh")} ${t("Reset filters", "Azzera filtri")}</button>
          </div>`
        : ""
    }
    <div class="store-count-row">
      <span>${items.length} ${items.length === 1 ? t("project", "progetto") : t("projects", "progetti")}</span>
      <span class="source-badge ${storeOnline ? "online" : "local"}">${storeOnline ? `${icon("external")} ${t("Online index", "Indice online")}` : `${icon("box")} ${t("Local catalog", "Catalogo locale")}`}</span>
    </div>
  </div>`;
}

function storeViewHtml(): string {
  const filtered = filterStore(storeItems, storeQuery);
  const cards = filtered.map(packageCardHtml).join("");
  const hasFilters =
    storeQuery.search.trim() !== "" ||
    storeQuery.category !== "all" ||
    storeQuery.language !== "all" ||
    storeQuery.type !== "all";
  return `<section class="view">
    ${topBarHtml(t("STORE", "STORE"), t("Discover projects", "Scopri progetti"))}
    <p class="view-lead">${t(
      "Complete, ready-to-run OpenWork projects. Install, run, open the folder or remove them without touching the terminal.",
      "Progetti OpenWork completi e pronti. Installali, eseguili, apri la cartella o rimuovili senza usare il terminale.",
    )}</p>
    ${storeLoaded ? storeFiltersHtml(filtered) : `<div class="loading-row"><span class="spinner dark"></span> ${t("Loading the Store...", "Caricamento dello Store...")}</div>`}
    ${
      storeLoaded && filtered.length === 0
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationStore()}</div>
            <h2>${hasFilters ? t("No projects match", "Nessun progetto corrisponde") : t("The Store is empty", "Lo Store è vuoto")}</h2>
            <p>${hasFilters ? t("Try a different search or clear the filters.", "Prova un'altra ricerca o azzera i filtri.") : t("Check that the packages folder is available in this checkout.", "Controlla che la cartella packages sia disponibile in questo checkout.")}</p>
            <button class="btn secondary" data-action="store-reset-filters">${icon("refresh")} ${t("Reset filters", "Azzera filtri")}</button>
          </div>`
        : `<div class="store-grid">${cards}</div>`
    }
    ${storeBusy || logs.store.length > 0 || storeResult ? resultHtml(storeResult) : ""}
    ${storeBusy || logs.store.length > 0 || storeResult ? logPanel({ sink: "store", title: t("Store output", "Output Store"), busy: storeBusy !== null, result: storeResult }) : ""}
  </section>`;
}

function projectsViewHtml(): string {
  const favorites = new Set(state.favorites);
  return `<section class="view">
    ${topBarHtml(t("MY PROJECTS", "I MIEI PROGETTI"), t("Your work", "I tuoi lavori"))}
    <div class="projects-toolbar card">
      <div class="projects-folder">
        ${icon("folder")}
        <div>
          <span class="field-label">${t("Projects folder", "Cartella progetti")}</span>
          <code class="projects-folder-path">${escapeHtml(projectsDirUsed || state.projectsDir || t("Not set", "Non impostata"))}</code>
        </div>
      </div>
      <div class="projects-tools">
        <button class="btn secondary small" data-action="browse-projects">${icon("folder")} ${t("Change folder", "Cambia cartella")}</button>
        <button class="btn secondary small" data-action="refresh-projects" ${projectsLoading ? "disabled" : ""}>${icon("refresh")} ${t("Refresh", "Aggiorna")}</button>
        <button class="btn primary small" data-action="open-new-project">${icon("plus")} ${t("New project", "Nuovo progetto")}</button>
      </div>
    </div>
    ${
      projectsError
        ? `<div class="notice warn">
            <div class="notice-text">
              <strong>${t("Could not read the projects folder", "Non riesco a leggere la cartella progetti")}</strong>
              <p>${escapeHtml(projectsError)}</p>
              <p class="muted">${escapeHtml(t("Choose an existing folder in Settings, or create your first project.", "Scegli una cartella esistente in Impostazioni o crea il tuo primo progetto."))}</p>
            </div>
            <button class="btn secondary" data-action="browse-projects">${icon("folder")} ${t("Choose folder", "Scegli cartella")}</button>
          </div>`
        : projectsLoading
          ? `<div class="loading-row"><span class="spinner dark"></span> ${t("Looking for projects...", "Ricerca progetti...")}</div>`
          : projects.length === 0
            ? `<div class="empty-state">
                <div class="empty-art">${illustrationProjects()}</div>
                <h2>${t("No projects here yet", "Ancora nessun progetto qui")}</h2>
                <p>${t("Create a project from a template or pick another folder. Supported projects and .ow apps appear in this list.", "Crea un progetto da un modello o scegli un'altra cartella. I progetti supportati e le app .ow compaiono in questa lista.")}</p>
                <div class="empty-actions">
                  <button class="btn primary" data-action="open-new-project">${icon("plus")} ${t("New project", "Nuovo progetto")}</button>
                  <button class="btn secondary" data-action="browse-projects">${icon("folder")} ${t("Choose folder", "Scegli cartella")}</button>
                </div>
              </div>`
            : `<div class="project-list">
                ${projects.map((project) => `${projectLineHtml(project)}${favorites.has(project.path) ? "" : ""}`).join("")}
              </div>`
    }
  </section>`;
}

function installedViewHtml(): string {
  const items = installedItems();
  return `<section class="view">
    ${topBarHtml(t("INSTALLED", "INSTALLATI"), t("Installed apps", "App installate"))}
    <p class="view-lead">${t(
      "Projects installed with ow. Run, open the folder or remove them here.",
      "Progetti installati con ow. Esegui, apri la cartella o rimuovili da qui.",
    )}</p>
    ${
      items.length === 0
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationStore()}</div>
            <h2>${t("Nothing installed yet", "Ancora nulla installato")}</h2>
            <p>${t("Open the Store and install a project. It will be ready to run from here.", "Apri lo Store e installa un progetto. Sarà pronto da eseguire da qui.")}</p>
            <button class="btn primary" data-nav="store">${icon("store")} ${t("Open the Store", "Apri lo Store")}</button>
          </div>`
        : `<div class="store-grid">${items.map(packageCardHtml).join("")}</div>`
    }
    ${storeBusy ? resultHtml(storeResult) : ""}
    ${storeBusy || logs.store.length > 0 ? logPanel({ sink: "store", title: t("Store output", "Output Store"), busy: storeBusy !== null, result: storeResult }) : ""}
  </section>`;
}

function environmentViewHtml(): string {
  const cliOk = status?.cliInstalled ?? false;
  const languages = status?.runtime.languages ?? [];
  const missing = languages.filter((item) => item.status === "missing");
  const found = languages.filter((item) => item.status === "found");
  const langRow = (item: (typeof languages)[number]): string => {
    const ok = item.status === "found";
    const busy = envBusy === `lang:${item.language}`;
    return `<div class="tool-row ${ok ? "ok" : "missing"}" data-lang="${escapeAttr(item.language.toLowerCase())}">
      <span class="tool-dot">${statusDot(ok ? "ok" : "missing")}</span>
      <div class="tool-main">
        <strong>${escapeHtml(item.language)}</strong>
        <span class="tool-binary">${escapeHtml(item.tool)}</span>
      </div>
      ${
        ok
          ? `<span class="pill ok small"><span class="dot"></span>${t("Ready", "Pronto")}</span>`
          : `<div class="tool-fix">
              <code>${escapeHtml(item.install)}</code>
              <button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(item.install)}" title="${escapeAttr(t("Copy command", "Copia comando"))}" aria-label="${escapeAttr(t("Copy command", "Copia comando"))}">${icon("copy")}</button>
              <button class="btn secondary small" data-action="install-language" data-lang="${escapeAttr(item.language)}" ${envBusy !== null ? "disabled" : ""}>${busy ? `<span class="spinner dark"></span>` : icon("install")} ${t("Install", "Installa")}</button>
            </div>`
      }
    </div>`;
  };
  return `<section class="view">
    ${topBarHtml(t("ENVIRONMENT", "AMBIENTE"), t("Tools and setup", "Strumenti e configurazione"))}
    <p class="view-lead">${t(
      "Check the ow CLI, the framework and every language tool. Missing tools show the exact command for your system, and you can copy it or install it here.",
      "Controlla la CLI ow, il framework e ogni strumento dei linguaggi. Gli strumenti mancanti mostrano il comando esatto per il tuo sistema; puoi copiarlo o installarlo qui.",
    )}</p>
    <div class="env-grid">
      <section class="card">
        <div class="card-head">
          <div class="card-icon">${icon("terminal")}</div>
          <div>
            <h2>${t("OpenWork core", "Nucleo OpenWork")}</h2>
            <p>${t("The ow CLI and the bundled framework.", "La CLI ow e il framework incluso.")}</p>
          </div>
        </div>
        <div class="kv-row">
          <div class="kv"><span>ow CLI</span><span class="pill ${cliOk ? "ok" : "missing"}"><span class="dot"></span>${cliOk ? escapeHtml(status?.owVersion ?? "ow") : t("Missing", "Assente")}</span></div>
          <div class="kv"><span>${t("Path", "Percorso")}</span><code>${escapeHtml(status?.owPath ?? "—")}</code></div>
          <div class="kv"><span>${t("Framework", "Framework")}</span><span class="pill ${status?.framework.installed ? "ok" : "missing"}"><span class="dot"></span>${status?.framework.installed ? `v${escapeHtml(status.framework.version ?? APP_VERSION)}` : t("Missing", "Assente")}</span></div>
        </div>
        <div class="card-actions">
          <button class="btn ${cliOk ? "secondary" : "primary"} small" data-action="install" data-component="cli" ${envBusy !== null ? "disabled" : ""}>${envBusy === "cli" ? `<span class="spinner"></span>` : icon("install")} ${cliOk ? t("Reinstall ow CLI", "Reinstalla CLI ow") : t("Install ow CLI", "Installa CLI ow")}</button>
          <button class="btn secondary small" data-action="install" data-component="framework" ${envBusy !== null ? "disabled" : ""}>${icon("layers")} ${t("Check framework", "Controlla framework")}</button>
          <button class="btn secondary small" data-action="run-doctor" ${envBusy !== null ? "disabled" : ""}>${icon("wrench")} ${t("Run ow doctor", "Avvia ow doctor")}</button>
          <button class="btn ghost small" data-action="register-ow">${icon("check")} ${t("Register .ow files", "Registra file .ow")}</button>
        </div>
        ${
          status?.android
            ? `<p class="field-hint">${escapeHtml(t("On Android, language tools install inside Termux with pkg install. .ow apps run with the bundled ow CLI.", "Su Android, gli strumenti dei linguaggi si installano in Termux con pkg install. Le app .ow funzionano con la CLI ow inclusa."))}</p>`
            : ""
        }
        <p class="field-hint">${escapeHtml(
          t(
            `Cache budget: ${formatBytes(CACHE_BUDGET_BYTES)}. ow doctor reports the current cache size; ow clean --dry-run lists what ow clean would remove. Nothing is deleted without you running it.`,
            `Budget cache: ${formatBytes(CACHE_BUDGET_BYTES)}. ow doctor riporta la dimensione attuale della cache; ow clean --dry-run elenca cosa rimuoverebbe ow clean. Niente viene cancellato senza che tu lo esegua.`,
          ),
        )}</p>
      </section>
      <section class="card">
        <div class="card-head">
          <div class="card-icon">${icon("cpu")}</div>
          <div>
            <h2>${t("Language tools", "Strumenti dei linguaggi")}</h2>
            <p>${escapeHtml(t(`${found.length} of ${languages.length} tools ready. ${missing.length} missing.`, `${found.length} di ${languages.length} strumenti pronti. ${missing.length} mancanti.`))}</p>
          </div>
        </div>
        <div class="tool-list">
          ${missing.length > 0 ? `<div class="tool-section-label">${t("Needs attention", "Da sistemare")}</div>${missing.map(langRow).join("")}` : ""}
          <div class="tool-section-label">${t("Ready to use", "Pronti all'uso")}</div>
          ${found.map(langRow).join("")}
        </div>
      </section>
    </div>
    ${resultHtml(envResult)}
    ${logPanel({ sink: "env", title: t("Tool output", "Output strumenti"), busy: envBusy !== null, result: envResult })}
  </section>`;
}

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

function updateKind(): string {
  return (
    updateStatus?.installKind ??
    (status?.android
      ? status?.fdroid
        ? "fdroid"
        : "apk"
      : status?.flatpak
        ? "flatpak"
        : status?.platform === "windows"
          ? "windows"
          : status?.platform === "macos"
            ? "dmg"
            : "deb")
  );
}

function updateStatusCardHtml(): string {
  const currentVersion = updateStatus?.currentVersion ?? APP_VERSION;
  const latestVersion = updateStatus?.latestVersion;
  const checking = updateBusy === "check";
  const installing = updateBusy === "install";
  const kind = updateKind();
  const updatesManaged = updateStatus?.updatesDisabled === true;
  const fromStore = kind === "fdroid" || updatesManaged;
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
        : updatesManaged
          ? t("Managed by package manager", "Gestiti dal package manager")
          : updateStatus?.available
            ? t("Update available", "Aggiornamento disponibile")
          : updateStatus
            ? t("Up to date", "Aggiornato")
            : t("Not checked", "Non controllato");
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
  return `<section class="card update-card">
    <div class="card-head">
      <div class="card-icon">${icon("refresh")}</div>
      <div>
        <h2>${t("Updates", "Aggiornamenti")}</h2>
        <p>${t("Check for a new OpenWork release. OpenWork Launcher, the ow CLI and the framework stay in sync.", "Controlla una nuova release di OpenWork. OpenWork Launcher, la CLI ow e il framework restano allineati.")}</p>
      </div>
    </div>
    <div class="update-grid">
      <div class="update-stat"><span>${t("Installed app", "App installata")}</span><code>v${escapeHtml(currentVersion)}</code></div>
      <div class="update-stat"><span>${t("Installed CLI", "CLI installata")}</span><code>${escapeHtml(updateStatus?.cliVersion ?? status?.owVersion ?? "ow")}</code></div>
      <div class="update-stat"><span>${t("Latest release", "Ultima release")}</span><code>${latestVersion ? `v${escapeHtml(latestVersion)}` : "—"}</code></div>
      <div class="update-stat"><span>${t("Status", "Stato")}</span><span class="pill ${statusState}"><span class="dot"></span>${statusLabel}</span></div>
    </div>
    <div class="update-actions">
      <button class="btn secondary" data-action="check-updates" ${updateBusy ? "disabled" : ""}>
        ${checking ? `<span class="spinner dark"></span> ${t("Checking...", "Controllo...")}` : `${icon("refresh")} ${t("Check for updates", "Controlla aggiornamenti")}`}
      </button>
      ${
        updateStatus?.available && !updateResult?.success
          ? `<button class="btn primary" data-action="install-update" ${updateBusy ? "disabled" : ""}>
              ${installing ? `<span class="spinner"></span> ${t("Updating...", "Aggiornamento...")}` : `${icon("install")} ${updateLabel}`}
            </button>`
          : ""
      }
      ${updateStatus?.releaseUrl ? `<a class="btn ghost" href="${escapeAttr(updateStatus.releaseUrl)}" target="_blank" rel="noreferrer">${icon("external")} GitHub</a>` : ""}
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
    <p class="update-hint">${escapeHtml(
      updatesManaged
        ? t(
            "Updates are managed by your package manager. OpenWork Launcher, the ow CLI and the framework update together with the package.",
            "Gli aggiornamenti sono gestiti dal tuo package manager. OpenWork Launcher, la CLI ow e il framework si aggiornano insieme al pacchetto.",
          )
        : updatePlatformNote(kind),
    )}</p>
    ${error}
    ${result}
    ${notes}
  </section>`;
}

function updatesViewHtml(): string {
  return `<section class="view">
    ${topBarHtml(t("UPDATES", "AGGIORNAMENTI"), t("Stay up to date", "Resta aggiornato"))}
    <p class="view-lead">${t(
      "One place for OpenWork Launcher, the ow CLI and the framework. The Launcher tells you what it will do before it downloads anything.",
      "Un solo posto per OpenWork Launcher, la CLI ow e il framework. La app dice cosa farà prima di scaricare qualsiasi cosa.",
    )}</p>
    ${updateStatusCardHtml()}
    ${logs.updates.length > 0 ? logPanel({ sink: "updates", title: t("Update output", "Output aggiornamento"), busy: updateBusy === "install", result: updateResult ? { ok: updateResult.success, title: updateResult.message, detail: updateResult.detail } : null }) : ""}
  </section>`;
}

function favoritesViewHtml(): string {
  const packages = state.favorites
    .filter((id) => id.startsWith("pkg:"))
    .map((id) => findStoreItem(id.slice(4)))
    .filter((item): item is StoreItem => Boolean(item));
  const projectFavorites = state.favorites.filter((id) => !id.startsWith("pkg:"));
  const projectRows = projectFavorites
    .map((path) => {
      const local = projects.find((item) => item.path === path);
      const saved = state.recents.find((item) => item.path === path);
      const name = local?.name ?? saved?.name ?? path.split(/[\\/]/).filter(Boolean).pop() ?? path;
      return `<div class="favorite-row">
        <span class="recent-icon ok">${icon("folder")}</span>
        <div class="recent-main">
          <strong>${escapeHtml(name)}</strong>
          <div class="recent-path">${escapeHtml(path)}</div>
        </div>
        <button class="btn primary small" data-action="open-project" data-path="${escapeAttr(path)}">${icon("bolt")} ${t("Open", "Apri")}</button>
        <button class="icon-btn danger" data-action="toggle-favorite" data-id="${escapeAttr(path)}" aria-label="${escapeAttr(t("Remove from favorites", "Togli dai preferiti"))}">${icon("trash")}</button>
      </div>`;
    })
    .join("");
  const empty = packages.length === 0 && projectFavorites.length === 0;
  return `<section class="view">
    ${topBarHtml(t("FAVORITES", "PREFERITI"), t("Your shortcuts", "Le tue scorciatoie"))}
    <p class="view-lead">${t(
      "Apps and projects you marked with the heart. They stay on this device in your Launcher settings.",
      "App e progetti che hai segnato con il cuore. Restano su questo dispositivo nelle impostazioni della app.",
    )}</p>
    ${
      empty
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationStore()}</div>
            <h2>${t("No favorites yet", "Ancora nessun preferito")}</h2>
            <p>${t("Tap the heart on any Store project or project card to pin it here.", "Tocca il cuore su un progetto dello Store o su una scheda progetto per aggiungerlo qui.")}</p>
            <button class="btn primary" data-nav="store">${icon("store")} ${t("Open the Store", "Apri lo Store")}</button>
          </div>`
        : `${packages.length > 0 ? `<div class="store-grid">${packages.map(packageCardHtml).join("")}</div>` : ""}
           ${projectFavorites.length > 0 ? `<section class="card"><div class="section-head"><div><h2>${t("Projects", "Progetti")}</h2></div></div><div class="favorite-list">${projectRows}</div></section>` : ""}`
    }
    ${storeBusy ? resultHtml(storeResult) : ""}
    ${storeBusy || logs.store.length > 0 ? logPanel({ sink: "store", title: t("Store output", "Output Store"), busy: storeBusy !== null, result: storeResult }) : ""}
  </section>`;
}

function activityViewHtml(): string {
  const kindIcon: Record<ActivityItem["kind"], IconName> = {
    build: "bolt",
    run: "play",
    package: "box",
    tool: "wrench",
    system: "sliders",
    update: "refresh",
    terminal: "terminal",
    project: "plus",
  };
  return `<section class="view">
    <header class="view-head with-tools">
      <div>
        <span class="eyebrow">${t("ACTIVITY", "ATTIVITÀ")}</span>
        <h1>${t("Recent activity", "Attività recente")}</h1>
        <p>${t("Every build, run, install and tool change, newest first.", "Ogni compilazione, esecuzione, installazione e modifica degli strumenti, dalla più recente.")}</p>
      </div>
      <div class="head-tools">
        ${state.activity.length > 0 ? `<button class="btn ghost" data-action="clear-activity">${icon("trash")} ${t("Clear history", "Svuota storico")}</button>` : ""}
      </div>
    </header>
    ${
      state.activity.length === 0
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationRecents()}</div>
            <h2>${t("No activity yet", "Ancora nessuna attività")}</h2>
            <p>${t("Build, run or install something and the log shows up here.", "Compila, esegui o installa qualcosa e il registro compare qui.")}</p>
            <button class="btn primary" data-nav="home">${icon("home")} ${t("Go to Home", "Vai alla Home")}</button>
          </div>`
        : `<div class="activity-list">
            ${state.activity
              .map(
                (item) => `<div class="activity-row">
                  <span class="activity-icon ${item.ok ? "ok" : "bad"}">${icon(item.ok ? kindIcon[item.kind] ?? "activity" : "alert")}</span>
                  <div class="activity-main">
                    <div class="activity-title"><strong>${escapeHtml(item.title)}</strong><span class="pill ${item.ok ? "ok" : "missing"}"><span class="dot"></span>${item.ok ? t("Done", "Fatto") : t("Failed", "Non riuscito")}</span></div>
                    <div class="activity-detail">${escapeHtml(item.detail)}</div>
                  </div>
                  <span class="recent-date">${escapeHtml(formatDate(item.timestamp))}</span>
                </div>`,
              )
              .join("")}
          </div>`
    }
  </section>`;
}

// ------------------------------------------------------- OWSAP instances ---

function owsapActive(item: OwsapInstance): boolean {
  return ["starting", "running", "suspended", "stopping"].includes(item.state);
}

function owsapStateLabel(item: OwsapInstance): string {
  switch (item.state) {
    case "starting":
      return t("Starting", "Avvio");
    case "running":
      return t("Running", "In esecuzione");
    case "suspended":
      return t("Suspended", "Sospesa");
    case "stopping":
      return t("Stopping", "Arresto");
    case "crashed":
      return t("Crashed", "Bloccata");
    case "killed-limit":
      return t("Killed (limit)", "Terminata (limite)");
    default:
      return t("Exited", "Terminata");
  }
}

function owsapStatePill(item: OwsapInstance): string {
  const cls =
    item.state === "running"
      ? "ok"
      : item.state === "crashed" || item.state === "killed-limit"
        ? "missing"
        : owsapActive(item)
          ? "warn"
          : "neutral";
  return `<span class="pill ${cls}"><span class="dot"></span>${escapeHtml(owsapStateLabel(item))}</span>`;
}

function owsapSandboxPill(item: OwsapInstance): string {
  if (item.sandbox === "strong") {
    return `<span class="pill ok" title="${escapeAttr(t("bubblewrap namespaces, no home, only instance data/cwd writable", "namespace bubblewrap, niente home, scrivibili solo data/cwd dell'istanza"))}">${icon("shield")} strong</span>`;
  }
  if (item.sandbox === "brokered") {
    return `<span class="pill warn" title="${escapeAttr(t("Brokered worker: process separation, not a kernel sandbox", "Worker brokered: separazione di processo, non è una sandbox del kernel"))}">${icon("shield")} brokered</span>`;
  }
  return `<span class="pill neutral">${icon("shield")} ${escapeHtml(item.sandbox)}</span>`;
}

function owsapAppName(app: string): string {
  const name = app.split(/[\\/]/).filter(Boolean).pop();
  return name ?? (app || t("Unknown app", "App sconosciuta"));
}

function owsapInstanceHtml(item: OwsapInstance): string {
  const active = owsapActive(item);
  const busy = owsapBusy?.startsWith(`${item.id}:`) ?? false;
  const confirming = owsapConfirmKill === item.id;
  const meta: string[] = [];
  if (item.pid > 0) meta.push(`PID ${item.pid}`);
  if (item.startedUnix > 0) meta.push(formatDate(item.startedUnix * 1000));
  if (item.attempts > 1) meta.push(`${item.attempts} ${t("attempts", "tentativi")}`);
  if (item.exitCode !== null) meta.push(`${t("exit code", "codice di uscita")} ${item.exitCode}`);
  return `<article class="owsap-row ${active ? "active" : ""}">
    <span class="activity-icon ${active ? "ok" : item.state === "exited" ? "" : "bad"}">${icon("shield")}</span>
    <div class="activity-main">
      <div class="activity-title">
        <strong>${escapeHtml(owsapAppName(item.app))}</strong>
        ${owsapStatePill(item)}
        ${owsapSandboxPill(item)}
      </div>
      <div class="activity-detail" title="${escapeAttr(item.app)}">${escapeHtml(item.app)}</div>
      <div class="owsap-meta">
        <code>${escapeHtml(item.id)}</code>
        ${meta.map((part) => `<span>${escapeHtml(part)}</span>`).join("")}
        ${item.appHash ? `<span title="${escapeAttr(item.appHash)}">${escapeHtml(item.appHash)}</span>` : ""}
      </div>
      ${item.detail ? `<div class="owsap-detail">${escapeHtml(item.detail)}</div>` : ""}
      ${
        confirming
          ? `<div class="owsap-confirm" role="alert">
              <span>${t("Stop this quarantined app now?", "Fermare ora questa app in quarantena?")}</span>
              <button class="btn primary small" data-action="owsap-kill-confirm" data-id="${escapeAttr(item.id)}" ${busy ? "disabled" : ""}>${busy ? `<span class="spinner"></span>` : icon("x")} ${t("Stop it", "Fermala")}</button>
              <button class="btn ghost small" data-action="owsap-kill-cancel" ${busy ? "disabled" : ""}>${t("Keep running", "Lasciala attiva")}</button>
            </div>`
          : ""
      }
    </div>
    <div class="owsap-actions">
      <button class="btn secondary small" data-action="owsap-logs" data-id="${escapeAttr(item.id)}" ${busy ? "disabled" : ""}>
        ${owsapBusy === `${item.id}:logs` ? `<span class="spinner dark"></span>` : icon("terminal")} ${t("Logs", "Log")}
      </button>
      ${
        active && !confirming
          ? `<button class="btn ghost small" data-action="owsap-kill" data-id="${escapeAttr(item.id)}" ${busy || !owsap?.owAvailable ? "disabled" : ""} title="${escapeAttr(owsap?.owAvailable ? t("Stop with ow kill", "Ferma con ow kill") : t("Needs the ow CLI", "Serve la CLI ow"))}">${icon("x")} ${t("Stop", "Ferma")}</button>`
          : ""
      }
    </div>
  </article>`;
}

// OWToO: translate a declared subset of 19 languages into .ow.
const OWTOO_LANGUAGES: Array<[string, string, string]> = [
  ["Python", "py", "total = 0\nfor i in range(1, 6):\n    total = total + i\nprint(total)"],
  ["JavaScript", "js", "let total = 0;\nfor (let i = 1; i < 6; i++) { total = total + i; }\nconsole.log(total);"],
  ["Go", "go", "package main\nimport \"fmt\"\nfunc main() {\n total := 0\n for i := 1; i < 6; i++ { total = total + i }\n fmt.Println(total)\n}"],
  ["Ruby", "rb", "total = 0\nfor i in 1..5\n total = total + i\nend\nputs total"],
  ["Lua", "lua", "local total = 0\nfor i = 1, 5 do\n total = total + i\nend\nprint(total)"],
  ["PHP", "php", "<?php\n$total = 0;\nfor ($i = 1; $i < 6; $i++) { $total = $total + $i; }\necho $total;"],
  ["Java", "java", "class Main { public static void main(String[] args) { int total = 0; System.out.println(total); } }"],
  ["C#", "cs", "int total = 0;\nConsole.WriteLine(total);"],
  ["TypeScript", "ts", "let total: number = 0;\nconsole.log(total);"],
  ["Rust", "rs", "fn main() {\n let total = 0;\n println!(\"{}\", total);\n}"],
  ["Perl", "pl", "my $total = 0;\nsay $total;"],
  ["Kotlin", "kt", "fun main() {\n val total = 0\n println(total)\n}"],
  ["Swift", "swift", "let total = 0\nprint(total)"],
  ["Dart", "dart", "void main() {\n var total = 0;\n print(total);\n}"],
  ["C", "c", "#include <stdio.h>\nint main(void) {\n int total = 0;\n printf(\"%d\\n\", total);\n}"],
  ["C++", "cpp", "#include <iostream>\nint main() {\n int total = 0;\n std::cout << total << std::endl;\n}"],
  ["R", "r", "total <- 0\nprint(total)"],
  ["Elixir", "ex", "total = 0\nIO.puts(total)"],
  ["Shell", "sh", "total=0\necho $total"],
];
let owtooExt = "py";
let owtooSource = OWTOO_LANGUAGES[0][2];
let owtooAllowPartial = false;
let owtooBusy = false;
let owtooResult: OwtooResult | null = null;
let owtooError: string | null = null;
let owtooSavedPath = "";
let owtooRunOutput = "";

function owtooViewHtml(): string {
  const result = owtooResult;
  return `<section class="view">
    <header class="view-head"><div>
      <span class="eyebrow">OWToO</span>
      <h1>${t("Translate to .ow", "Traduci in .ow")}</h1>
      <p class="view-lead">${t("Pick one of the 19 languages OWToO translates, paste code or choose a file, and get readable .ow. Unsupported lines block the translation unless you allow partial output and review it.", "Scegli uno dei 19 linguaggi che OWToO traduce, incolla codice o scegli un file, e ottieni .ow leggibile. Le righe non supportate bloccano la traduzione, a meno che tu consenta l'output parziale e lo revisioni.")}</p>
    </div></header>
    <div class="owtoo-languages" role="listbox" aria-label="${escapeAttr(t("Source language", "Linguaggio sorgente"))}">
      ${OWTOO_LANGUAGES.map(([name, ext]) => `<button class="chip-btn ${owtooExt === ext ? "active" : ""}" data-action="owtoo-lang" data-value="${ext}" aria-selected="${owtooExt === ext}">${escapeHtml(name)} <small>.${ext}</small></button>`).join("")}
    </div>
    <section class="card">
      <div class="section-head"><div><h2>${t("Source code", "Codice sorgente")}</h2></div>
      <label class="btn secondary small">${icon("folder")} ${t("Choose file", "Scegli file")}<input id="owtoo-file" type="file" hidden accept=".py,.js,.mjs,.go,.rb,.lua,.php,.java,.cs,.ts,.mts,.rs,.pl,.kt,.swift,.dart,.c,.h,.cpp,.cc,.cxx,.hpp,.r,.ex,.exs,.sh"></label></div>
      <textarea id="owtoo-source" class="owtoo-code" rows="12" spellcheck="false">${escapeHtml(owtooSource)}</textarea>
      <label class="check-row"><input id="owtoo-partial" type="checkbox" ${owtooAllowPartial ? "checked" : ""}> ${t("Allow partial output (unsupported lines become comments; review before running)", "Consenti output parziale (le righe non supportate diventano commenti; revisiona prima di eseguire)")}</label>
      <button class="btn primary" data-action="owtoo-translate" ${owtooBusy ? "disabled" : ""}>${owtooBusy ? `<span class="spinner"></span>` : icon("spark")} ${t("Translate with OWToO", "Traduci con OWToO")}</button>
      ${owtooError ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(owtooError)}</span></div>` : ""}
    </section>
    ${result ? `<section class="card">
      <div class="section-head"><div><h2>${escapeHtml(result.language)} → .ow · ${result.coveragePercent.toFixed(1)}% ${t("coverage", "copertura")}</h2>
      <p>${result.translatedLines}/${result.totalLines} ${t("lines translated", "righe tradotte")}, ${result.scaffoldingLines} scaffolding, ${result.unsupported.length} unsupported${result.blocked ? ` · <strong>${t("blocked, no output written", "bloccata, nessun output scritto")}</strong>` : ""}</p></div></div>
      ${result.unsupported.length ? `<ul class="owtoo-unsupported">${result.unsupported.map((item) => `<li>${t("Line", "Riga")} ${item.line}: ${escapeHtml(item.what)}</li>`).join("")}</ul><p class="field-hint">${escapeHtml(result.fallback)}</p>` : ""}
      ${result.output ? `<textarea class="owtoo-code" rows="12" readonly spellcheck="false">${escapeHtml(result.output)}</textarea>
      <div class="owtoo-save-row">
        <input id="owtoo-save-path" class="input" type="text" value="${escapeAttr(owtooSavedPath || joinPath(state.projectsDir || ".", "translated.ow"))}" aria-label="${escapeAttr(t("Save .ow path", "Percorso salvataggio .ow"))}">
        <button class="btn secondary" data-action="owtoo-save">${icon("check")} ${t("Save .ow", "Salva .ow")}</button>
        <button class="btn primary" data-action="owtoo-run" ${owtooBusy ? "disabled" : ""}>${icon("shield")} ${t("Save and run in quarantine", "Salva ed esegui in quarantena")}</button>
      </div>` : ""}
      ${owtooRunOutput ? `<pre class="owsap-log-body">${escapeHtml(owtooRunOutput)}</pre>` : ""}
      ${result.mappings.length ? `<details><summary>${t("Source map", "Source map")} (${result.mappings.length})</summary><pre class="owsap-log-body">${escapeHtml(result.mappings.map((m) => `${m.source_line} -> ${m.output_line}  ${m.construct}`).join("\n"))}</pre></details>` : ""}
    </section>` : ""}
  </section>`;
}

async function runOwtoo(): Promise<void> {
  owtooBusy = true; owtooError = null; owtooRunOutput = ""; renderApp();
  try {
    owtooResult = await api.owtooTranslate(state.owPath, owtooExt, owtooSource, owtooAllowPartial);
  } catch (error) { owtooError = errorText(error); owtooResult = null; }
  owtooBusy = false; renderApp();
}
async function saveOwtoo(runAfter: boolean): Promise<void> {
  if (!owtooResult?.output) return;
  const input = document.getElementById("owtoo-save-path") as HTMLInputElement | null;
  const path = (input?.value || owtooSavedPath || "translated.ow").trim();
  owtooBusy = true; owtooError = null; renderApp();
  try {
    owtooSavedPath = await api.owtooSave(path, owtooResult.output);
    showToast(t("Saved .ow file", "File .ow salvato"));
    if (runAfter) owtooRunOutput = await api.owtooRunQuarantine(state.owPath, owtooSavedPath);
  } catch (error) { owtooError = errorText(error); }
  owtooBusy = false; renderApp();
}

function instancesViewHtml(): string {
  const items = owsap?.instances ?? [];
  const active = items.filter(owsapActive);
  const finished = items.filter((item) => !owsapActive(item));
  const sourceNote = !owsap
    ? ""
    : owsap.source === "ow"
      ? t("Live from ow ps + ow inspect --json. Dead workers are recovered (marked crashed) on refresh.", "In tempo reale da ow ps + ow inspect --json. I worker morti vengono recuperati (segnati come bloccati) all'aggiornamento.")
      : t(
          `ow ps is unavailable, so this reads the registry on disk: ${owsap.registryPath}. Stop and logs need the ow CLI.`,
          `ow ps non è disponibile, quindi leggo il registro su disco: ${owsap.registryPath}. Arresto e log richiedono la CLI ow.`,
        );
  return `<section class="view">
    <header class="view-head with-tools">
      <div>
        <span class="eyebrow">${t("QUARANTINE · OWSAP", "QUARANTENA · OWSAP")}</span>
        <h1>${t("Quarantined instances", "Istanze in quarantena")}</h1>
        <p>${t(
          "Apps run with ow run --quarantine, their state and sandbox level. Strong is bubblewrap isolation; brokered is process separation only, not a kernel sandbox.",
          "App eseguite con ow run --quarantine, il loro stato e il livello di sandbox. Strong è isolamento bubblewrap; brokered è solo separazione di processo, non una sandbox del kernel.",
        )}</p>
      </div>
      <div class="head-tools">
        <button class="btn secondary" data-action="refresh-instances" ${owsapLoading ? "disabled" : ""}>
          ${owsapLoading ? `<span class="spinner dark"></span>` : icon("refresh")} ${t("Refresh", "Aggiorna")}
        </button>
      </div>
    </header>
    ${sourceNote ? `<p class="view-lead owsap-source">${escapeHtml(sourceNote)}</p>` : ""}
    ${owsap?.message && owsap.source !== "ow" ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(owsap.message)}</span></div>` : ""}
    ${resultHtml(owsapResult)}
    ${
      owsapError
        ? `<div class="empty-state">
            <div class="empty-art">${illustrationRecents()}</div>
            <h2>${t("Could not list instances", "Impossibile elencare le istanze")}</h2>
            <p>${escapeHtml(owsapError)}</p>
            <button class="btn primary" data-action="refresh-instances">${icon("refresh")} ${t("Try again", "Riprova")}</button>
          </div>`
        : owsap === null || (owsapLoading && items.length === 0)
          ? `<div class="empty-state"><span class="spinner dark"></span><p>${t("Reading the OWSAP registry...", "Leggo il registro OWSAP...")}</p></div>`
          : items.length === 0
            ? `<div class="empty-state">
                <div class="empty-art">${illustrationRecents()}</div>
                <h2>${t("No quarantined instances", "Nessuna istanza in quarantena")}</h2>
                <p>${t("Run an untrusted app in isolation and it will show up here:", "Esegui un'app non fidata in isolamento e comparirà qui:")}</p>
                <code class="owsap-command">ow run --quarantine app.ow</code>
                <button class="btn secondary" data-action="refresh-instances">${icon("refresh")} ${t("Refresh", "Aggiorna")}</button>
              </div>`
            : `${active.length > 0 ? `<div class="tool-section-label">${t("Active", "Attive")} (${active.length})</div><div class="activity-list">${active.map(owsapInstanceHtml).join("")}</div>` : ""}
               ${finished.length > 0 ? `<div class="tool-section-label">${t("Finished", "Terminate")} (${finished.length})</div><div class="activity-list">${finished.map(owsapInstanceHtml).join("")}</div>` : ""}`
    }
    ${
      owsapLogsError
        ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(owsapLogsError)}</span></div>`
        : ""
    }
    ${
      owsapLogs
        ? `<section class="card owsap-logs">
            <div class="card-head">
              <div class="card-icon">${icon("terminal")}</div>
              <div>
                <h2>${t("Instance logs", "Log dell'istanza")}</h2>
                <p><code>${escapeHtml(owsapLogs.id)}</code>${owsapLogs.truncated ? ` · ${t("showing the last 64 KiB", "mostro gli ultimi 64 KiB")}` : ""}</p>
              </div>
              <div class="owsap-log-tools">
                <button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(owsapLogs.text)}" title="${escapeAttr(t("Copy logs", "Copia log"))}" aria-label="${escapeAttr(t("Copy logs", "Copia log"))}">${icon("copy")}</button>
                <button class="chip-btn" data-action="owsap-close-logs" title="${escapeAttr(t("Close logs", "Chiudi log"))}" aria-label="${escapeAttr(t("Close logs", "Chiudi log"))}">${icon("x")}</button>
              </div>
            </div>
            <pre class="owsap-log-body">${escapeHtml(owsapLogs.text || t("(no output recorded)", "(nessun output registrato)"))}</pre>
          </section>`
        : ""
    }
  </section>`;
}

async function refreshOwsap(): Promise<void> {
  owsapLoading = true;
  owsapError = null;
  if (rendered && view === "instances") renderApp();
  try {
    owsap = await api.owsapList(state.owPath);
  } catch (error) {
    owsapError = errorText(error);
  }
  owsapLoading = false;
  if (rendered) renderApp();
}

async function loadOwsapLogs(id: string): Promise<void> {
  owsapBusy = `${id}:logs`;
  owsapLogsError = null;
  renderApp();
  try {
    owsapLogs = await api.owsapLogs(state.owPath, id);
  } catch (error) {
    owsapLogs = null;
    owsapLogsError = errorText(error);
  }
  owsapBusy = null;
  renderApp();
}

async function killOwsap(id: string): Promise<void> {
  owsapBusy = `${id}:kill`;
  owsapResult = null;
  renderApp();
  try {
    const output = await api.owsapKill(state.owPath, id);
    owsapConfirmKill = null;
    owsapResult = {
      ok: true,
      title: t("Instance stopped", "Istanza fermata"),
      detail: output || id,
    };
    addActivity("tool", t(`Stopped OWSAP instance ${id}`, `Fermata istanza OWSAP ${id}`), output, true);
  } catch (error) {
    owsapResult = {
      ok: false,
      title: t("Could not stop the instance", "Impossibile fermare l'istanza"),
      detail: errorText(error),
    };
    addActivity("tool", t(`Stop OWSAP instance ${id} failed`, `Arresto istanza OWSAP ${id} non riuscito`), errorText(error), false);
  }
  owsapBusy = null;
  await refreshOwsap();
}

function workspaceHeaderHtml(project: ProjectInfo): string {
  const isApp = project.kind === "app";
  const language = project.language ?? "OpenWork";
  const fav = isFavorite(project.path);
  const output = isApp ? (project.entry ?? project.path) : project.outputPath;
  return `<div class="project-card">
    <div class="project-main">
      <div class="project-tile big">${icon(projectTileIcon(project))}</div>
      <div class="project-info">
        <div class="project-name-row">
          <h2>${escapeHtml(project.name)}</h2>
          <span class="pill neutral">${escapeHtml(language)}</span>
          <span class="pill neutral soft">${isApp ? t("OpenWork app", "App OpenWork") : t("Project", "Progetto")}</span>
        </div>
        <div class="project-path" title="${escapeAttr(project.path)}">${escapeHtml(project.path)}</div>
        <div class="project-meta">${project.files.length} ${project.files.length === 1 ? t("file", "file") : t("files", "file")} <span>·</span> ${t("Output", "Output")}: <span class="mono-inline">${escapeHtml(output)}</span></div>
      </div>
      <div class="project-head-actions">
        <button class="icon-btn ${fav ? "fav" : ""}" data-action="toggle-favorite" data-id="${escapeAttr(project.path)}" title="${escapeAttr(t("Favorite", "Preferito"))}" aria-label="${escapeAttr(t("Favorite", "Preferito"))}">${icon("heart")}</button>
        <button class="btn ghost" data-action="change-folder" ${workspaceBusy ? "disabled" : ""}>${icon("folder")} ${t("Change folder", "Cambia cartella")}</button>
      </div>
    </div>
    <div class="project-actions">
      <button class="btn primary" data-action="project-action" data-mode="${isApp ? "check" : "compile"}" ${workspaceBusy ? "disabled" : ""}>
        ${icon(isApp ? "check" : "bolt")} ${isApp ? t("Check app", "Controlla app") : t("Build project", "Compila progetto")}
      </button>
      <button class="btn secondary" data-action="project-action" data-mode="run" ${workspaceBusy ? "disabled" : ""}>${icon("play")} ${t("Run", "Esegui")}</button>
      <button class="btn secondary" data-action="project-action" data-mode="${isApp ? "verify" : "package"}" ${workspaceBusy ? "disabled" : ""}>${icon(isApp ? "shield" : "box")} ${isApp ? t("Verify", "Verifica") : t("Package .ow", "Crea pacchetto .ow")}</button>
      <button class="btn ghost" data-action="project-action" data-mode="info" ${workspaceBusy ? "disabled" : ""}>${icon("info")} ${t("Info", "Info")}</button>
      <button class="btn ghost" data-action="project-action" data-mode="check" ${workspaceBusy ? "disabled" : ""}>${icon("check")} ${t("Validate", "Valida")}</button>
      ${isApp ? `<button class="btn ghost" data-action="project-action" data-mode="fmt" ${workspaceBusy ? "disabled" : ""}>${icon("wand")} ${t("Format", "Formatta")}</button>` : ""}
      <div class="project-files">
        ${project.files.slice(0, 5).map((file) => `<span class="file-chip">${escapeHtml(file)}</span>`).join("")}
        ${project.files.length > 5 ? `<span class="file-chip more">+${project.files.length - 5}</span>` : ""}
      </div>
    </div>
  </div>`;
}

function argsFormHtml(): string {
  if (!argsForm) return "";
  const field = (spec: ArgSpec): string => {
    const value = argsForm?.values[spec.name] ?? "";
    const error = argsForm?.errors[spec.name];
    const errorText =
      error === "required"
        ? t("This argument is required.", "Questo argomento è obbligatorio.")
        : error === "number"
          ? t("Enter a number.", "Inserisci un numero.")
          : error === "choice"
            ? t("Choose one of the listed values.", "Scegli uno dei valori elencati.")
            : "";
    const control =
      spec.type === "bool"
        ? `<label class="switch"><input type="checkbox" data-arg-name="${escapeAttr(spec.name)}" ${value === "true" ? "checked" : ""}><span class="switch-track"></span></label>`
        : spec.type === "choice"
          ? `<select class="select" data-arg-name="${escapeAttr(spec.name)}">
               ${spec.required ? "" : `<option value=""></option>`}
               ${spec.choices.map((choice) => `<option value="${escapeAttr(choice)}" ${choice === value ? "selected" : ""}>${escapeHtml(choice)}</option>`).join("")}
             </select>`
          : `<input class="input" data-arg-name="${escapeAttr(spec.name)}" type="${spec.type === "number" ? "number" : "text"}" value="${escapeAttr(value)}" placeholder="${escapeAttr(spec.type === "file" ? t("Path to a file", "Percorso di un file") : spec.type === "dir" ? t("Path to a folder", "Percorso di una cartella") : "")}">`;
    return `<label class="form-field">
      <span>${escapeHtml(spec.label)}${spec.required ? " *" : ""} <span class="field-hint">--${escapeHtml(spec.name)}</span></span>
      ${control}
      ${spec.help ? `<span class="field-hint">${escapeHtml(spec.help)}</span>` : ""}
      ${errorText ? `<span class="field-error">${escapeHtml(errorText)}</span>` : ""}
    </label>`;
  };
  return `<section class="card args-form">
    <h3>${t("App arguments", "Argomenti dell'app")}</h3>
    <p class="field-hint">${t("This app declares typed arguments. Values are remembered for the next run.", "Questa app dichiara argomenti tipizzati. I valori vengono ricordati per la prossima esecuzione.")}</p>
    <div class="args-form-grid">${argsForm.specs.map(field).join("")}</div>
    <div class="args-form-actions">
      <button class="btn primary" data-action="args-form-run">${icon("play")} ${t("Run with these arguments", "Esegui con questi argomenti")}</button>
      <button class="btn ghost" data-action="args-form-cancel">${t("Cancel", "Annulla")}</button>
    </div>
  </section>`;
}

function workspaceViewHtml(): string {
  return `<section class="view">
    ${topBarHtml(t("BUILD & RUN", "COMPILA ED ESEGUI"), t("Workspace", "Area di lavoro"))}
    <p class="view-lead">${t(
      "Drop a folder or open one from My projects. Build, run, validate, format and package with one click; the exact ow command and its output are always visible.",
      "Trascina una cartella o aprine una da I miei progetti. Compila, esegui, valida, formatta e crea il pacchetto con un clic; il comando ow esatto e il suo output sono sempre visibili.",
    )}</p>
    ${
      selectedProject
        ? `${workspaceHeaderHtml(selectedProject)}
           ${argsFormHtml()}
           ${stepsHtml()}
           ${resultHtml(workspaceResult)}
           ${logPanel({ sink: "workspace", title: t("Build output", "Output compilazione"), busy: workspaceBusy !== null, result: workspaceResult })}`
        : `<div class="dropzone" id="dropzone">
            <div class="drop-art">${illustrationDrop()}</div>
            <div class="drop-copy">
              <h2>${t("Drop a project folder", "Trascina una cartella di progetto")}</h2>
              <p>${t("Works with a folder that holds an OpenWork app or supported source files. The Launcher validates it with ow and shows every step.", "Va bene una cartella con una app OpenWork o file sorgente supportati. La app la valida con ow e mostra ogni passaggio.")}</p>
              <div class="drop-actions">
                <button class="btn primary" data-action="choose-folder">${icon("folder")} ${t("Choose folder", "Scegli cartella")}</button>
                <button class="btn secondary" data-nav="projects">${icon("layers")} ${t("My projects", "I miei progetti")}</button>
              </div>
              <span class="drop-hint">${t("On a phone, the folder picker starts from the projects folder.", "Su un telefono, il selettore parte dalla cartella progetti.")}</span>
            </div>
          </div>
          ${logPanel({ sink: "workspace", title: t("Build output", "Output compilazione"), busy: workspaceBusy !== null, result: workspaceResult })}`
    }
  </section>`;
}

function terminalViewHtml(): string {
  const isAndroid = Boolean(status?.android);
  const rootMeta = rootStateMeta(status);
  const rootStatus = isAndroid
    ? `<span class="pill ${rootMeta.pill}"><span class="dot"></span>${rootMeta.label}</span>
       <label class="terminal-root">
         <input type="checkbox" id="terminal-root" ${terminalRoot ? "checked" : ""}>
         <span>${t("Run as root (Magisk)", "Esegui come root (Magisk)")}</span>
       </label>
       <span class="field-hint">${t("The Magisk popup appears the first time you run a root command.", "Il popup di Magisk appare la prima volta che esegui un comando root.")}</span>`
    : `<span class="pill ok"><span class="dot"></span>${t("System shell", "Shell di sistema")}</span>`;
  const placeholder = isAndroid ? "id; ls /data/data/com.termux/files/usr/bin | head" : "uname -a";
  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("TERMINAL", "TERMINALE")}</span>
      <h1>${t("Command console", "Console comandi")}</h1>
      <p>${t("Run shell commands like on Linux. Every command you run from the other screens is shown here too.", "Esegui comandi shell come su Linux. Ogni comando eseguito dalle altre schermate è visibile anche qui.")}</p>
    </header>
    <div class="card terminal-card">
      <div class="terminal-status">${rootStatus}</div>
      <form class="terminal-form" id="terminal-form" autocomplete="off">
        <span class="terminal-prompt">${terminalRoot && isAndroid ? "#" : "$"}</span>
        <input id="terminal-input" class="input mono" type="text" value="${escapeAttr(terminalCommand)}" placeholder="${escapeAttr(placeholder)}" spellcheck="false" aria-label="${escapeAttr(t("Shell command", "Comando shell"))}">
        <button class="btn primary" type="submit" ${terminalBusy ? "disabled" : ""}>
          ${terminalBusy ? `<span class="spinner"></span> ${t("Running...", "In corso...")}` : `${icon("bolt")} ${t("Run", "Esegui")}`}
        </button>
      </form>
    </div>
    ${logPanel({ sink: "terminal", title: t("Terminal output", "Output terminale"), busy: terminalBusy, result: null })}
  </section>`;
}

function installCardHtml(options: {
  component: string;
  iconName: IconName;
  title: string;
  subtitle: string;
  ok: boolean;
  okLabel: string;
  missingLabel: string;
  buttonLabel: string;
}): string {
  const busy = envBusy === options.component;
  return `<div class="install-card">
    <div class="install-head">
      <div class="install-icon">${icon(options.iconName)}</div>
      <div class="install-title">
        <h3>${escapeHtml(options.title)}</h3>
        <span class="pill ${options.ok ? "ok" : "missing"}"><span class="dot"></span>${options.ok ? options.okLabel : options.missingLabel}</span>
      </div>
    </div>
    <div class="install-body">${options.subtitle}</div>
    <div class="install-action">
      <button class="btn ${options.ok ? "secondary" : "primary"} small" data-action="install" data-component="${options.component}" ${envBusy !== null ? "disabled" : ""}>
        ${busy ? `<span class="spinner dark"></span> ${t("Working...", "In corso...")}` : `${icon("install")} ${escapeHtml(options.buttonLabel)}`}
      </button>
    </div>
  </div>`;
}

function settingsViewHtml(): string {
  const cliOk = status?.cliInstalled ?? false;
  const runtimeOk = status?.runtime.defaultInstalled ?? false;
  const frameworkOk = status?.framework.installed ?? false;
  const rootMeta = rootStateMeta(status);
  const rootCard = status?.android
    ? `<section class="card settings-card wide root-card">
        <div class="card-head">
          <div class="card-icon">${icon("shield")}</div>
          <div><h2>${t("Root access", "Accesso root")}</h2><p>${t("With Magisk root the Launcher runs shell commands, compilers and Termux tools as on Linux. Without root everything else keeps working.", "Con il root di Magisk la app esegue comandi shell, compilatori e strumenti Termux come su Linux. Senza root tutto il resto continua a funzionare.")}</p></div>
        </div>
        <div class="root-status-row">
          <span class="pill ${rootMeta.pill}"><span class="dot"></span>${rootMeta.label}</span>
          ${status?.rootSuPath ? `<code class="root-su">${escapeHtml(status.rootSuPath)}</code>` : ""}
          <button class="btn ${status?.root ? "secondary" : "primary"}" data-action="request-root">${icon("shield")} ${status?.root ? t("Check root again", "Controlla di nuovo") : t("Request root access", "Chiedi accesso root")}</button>
          <button class="btn ghost" data-nav="terminal">${icon("terminal")} ${t("Open terminal", "Apri terminale")}</button>
        </div>
        <p class="root-detail">${escapeHtml(rootMeta.detail)}</p>
        <div class="root-steps">
          <strong>${t("How to grant root in Magisk", "Come concedere il root in Magisk")}</strong>
          <ol>
            <li>${t("Open Magisk and check that the device is rooted.", "Apri Magisk e controlla che il dispositivo sia con root.")}</li>
            <li>${t("Tap Request root access here. Magisk shows its Superuser popup.", "Tocca Chiedi accesso root qui. Magisk mostra il popup Superuser.")}</li>
            <li>${t("Tap Allow and keep the grant. OpenWork Launcher now runs commands as root.", "Tocca Consenti e ricorda la scelta. La app ora esegue i comandi come root.")}</li>
          </ol>
        </div>
      </section>`
    : "";
  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("SETTINGS", "IMPOSTAZIONI")}</span>
      <h1>${t("Preferences", "Preferenze")}</h1>
      <p>${t("Theme, language, folders and the ow CLI. Every change is saved on this device.", "Tema, lingua, cartelle e CLI ow. Ogni modifica viene salvata su questo dispositivo.")}</p>
    </header>
    <div class="settings-grid">
      ${rootCard}
      <section class="card settings-card">
        <div class="card-head">
          <div class="card-icon">${icon("sun")}</div>
          <div><h2>${t("Appearance", "Aspetto")}</h2><p>${t("Theme, interface language and terminal colors.", "Tema, lingua interfaccia e colori del terminale.")}</p></div>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Theme", "Tema")}</div>
          <div class="segmented">
            <button class="seg ${state.theme === "light" ? "active" : ""}" data-action="set-theme" data-value="light">${icon("sun")} ${t("Warm paper", "Carta calda")}</button>
            <button class="seg ${state.theme === "dark" ? "active" : ""}" data-action="set-theme" data-value="dark">${icon("moon")} ${t("Dark ink", "Inchiostro scuro")}</button>
          </div>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Interface language", "Lingua interfaccia")}</div>
          <select class="input select" data-setting="language" aria-label="${escapeAttr(t("Interface language", "Lingua interfaccia"))}">
            <option value="en" ${state.language === "en" ? "selected" : ""}>English</option>
            <option value="it" ${state.language === "it" ? "selected" : ""}>Italiano</option>
          </select>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Colored logs", "Log a colori")}<span class="field-hint">${t("Show the terminal colors of ow in the output panels.", "Mostra i colori del terminale ow nei pannelli di output.")}</span></div>
          <label class="switch">
            <input type="checkbox" data-setting="coloredLogs" ${state.coloredLogs ? "checked" : ""} aria-label="${escapeAttr(t("Colored logs", "Log a colori"))}">
            <span class="switch-track"></span>
          </label>
        </div>
      </section>

      <section class="card settings-card">
        <div class="card-head">
          <div class="card-icon">${icon("layers")}</div>
          <div><h2>${t("Projects", "Progetti")}</h2><p>${t("Where new work goes and the language used by default.", "Dove vanno i nuovi lavori e la lingua usata di default.")}</p></div>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Default language", "Lingua predefinita")}<span class="field-hint">${t("Saved in the Launcher and in ow config.", "Salvata nella app e nella configurazione di ow.")}</span></div>
          <select class="input select" data-setting="defaultLanguage" aria-label="${escapeAttr(t("Default language", "Lingua predefinita"))}">
            ${LANGUAGES.map((item) => `<option value="${item.id}" ${state.defaultLanguage === item.id ? "selected" : ""}>${item.label}</option>`).join("")}
          </select>
        </div>
        <div class="field-row">
          <div class="field-label">${t("Projects folder", "Cartella progetti")}<span class="field-hint">${t("New projects are created here and My projects lists this folder.", "I nuovi progetti vengono creati qui e I miei progetti mostra questa cartella.")}</span></div>
          <div class="inline-field">
            <input class="input" type="text" data-setting="projectsDir" value="${escapeAttr(state.projectsDir)}" placeholder="${escapeAttr(t("Home folder", "Cartella personale"))}" aria-label="${escapeAttr(t("Projects folder", "Cartella progetti"))}">
            <button class="btn secondary" data-action="browse-projects">${icon("folder")} ${t("Browse", "Sfoglia")}</button>
          </div>
        </div>
        <div class="field-row">
          <div class="field-label">${t("ow path", "Percorso di ow")}<span class="field-hint">${t("Leave empty to detect it automatically.", "Lascia vuoto per la ricerca automatica.")}</span></div>
          <div class="inline-field">
            <input class="input mono" type="text" data-setting="owPath" value="${escapeAttr(state.owPath)}" placeholder="${escapeAttr(status?.owPath ?? t("Detected from PATH", "Rilevato da PATH"))}" aria-label="${escapeAttr(t("ow path", "Percorso di ow"))}">
            <button class="btn secondary" data-action="detect-ow">${icon("refresh")} ${t("Auto-detect", "Rileva")}</button>
          </div>
        </div>
      </section>

      <section class="card settings-card wide">
        <div class="card-head">
          <div class="card-icon">${icon("cpu")}</div>
          <div><h2>${t("OpenWork tooling", "Strumenti OpenWork")}</h2><p>${t("Install the CLI, the runtime for the default language and the framework with one click.", "Installa CLI, runtime per la lingua predefinita e framework con un clic.")}</p></div>
        </div>
        <div class="install-grid">
          ${installCardHtml({
            component: "cli",
            iconName: "terminal",
            title: t("OpenWork CLI", "CLI OpenWork"),
            subtitle: cliOk
              ? `<div class="kv"><span>${t("Version", "Versione")}</span><code>${escapeHtml(status?.owVersion ?? "ow")}</code></div><div class="kv"><span>${t("Path", "Percorso")}</span><code>${escapeHtml(status?.owPath ?? "")}</code></div>`
              : `<div class="kv"><span>${t("Status", "Stato")}</span><span>${t("ow was not found.", "ow non trovato.")}</span></div>`,
            ok: cliOk,
            okLabel: t("Ready", "Pronto"),
            missingLabel: t("Missing", "Assente"),
            buttonLabel: cliOk ? t("Reinstall CLI", "Reinstalla CLI") : t("Install CLI", "Installa CLI"),
          })}
          ${installCardHtml({
            component: "runtime",
            iconName: "cpu",
            title: t("Runtime", "Runtime"),
            subtitle: status
              ? `<div class="kv"><span>${t("Language tools", "Strumenti lingua")}</span><code>${status.runtime.found} / ${status.runtime.total}</code></div><div class="kv"><span>${t("Default language", "Lingua predefinita")}</span><span>${escapeHtml(languageLabel(state.defaultLanguage))} ${status.runtime.defaultInstalled ? `<span class="pill ok small"><span class="dot"></span>${t("Ready", "Pronto")}</span>` : `<span class="pill missing small"><span class="dot"></span>${t("Missing", "Assente")}</span>`}</span></div>`
              : `<div class="kv"><span>${t("Status", "Stato")}</span><span>${t("Checking the tools...", "Controllo strumenti...")}</span></div>`,
            ok: runtimeOk,
            okLabel: t("Ready", "Pronto"),
            missingLabel: t("Missing", "Assente"),
            buttonLabel: t(`Install ${languageLabel(state.defaultLanguage)} runtime`, `Installa runtime ${languageLabel(state.defaultLanguage)}`),
          })}
          ${installCardHtml({
            component: "framework",
            iconName: "layers",
            title: t("Framework", "Framework"),
            subtitle: frameworkOk
              ? `<div class="kv"><span>${t("Version", "Versione")}</span><code>${escapeHtml(status?.framework.version ?? APP_VERSION)}</code></div><div class="kv"><span>${t("Source", "Sorgente")}</span><code>${escapeHtml(status?.framework.sourcePath ?? "framework/")}</code></div>`
              : `<div class="kv"><span>${t("Status", "Stato")}</span><span>${t("The framework is bundled with the ow CLI.", "Il framework è incluso nella CLI ow.")}</span></div>`,
            ok: frameworkOk,
            okLabel: t("Ready", "Pronto"),
            missingLabel: t("Missing", "Assente"),
            buttonLabel: t("Install framework", "Installa framework"),
          })}
        </div>
        <div class="card-actions">
          <button class="btn ghost small" data-nav="environment">${icon("wrench")} ${t("Open Environment for every language tool", "Apri Ambiente per tutti gli strumenti dei linguaggi")}</button>
          <button class="btn ghost small" data-action="replay-onboarding">${icon("spark")} ${t("Show the welcome tour again", "Mostra di nuovo il tour di benvenuto")}</button>
        </div>
        ${resultHtml(envResult)}
        ${logPanel({ sink: "env", title: t("Installer output", "Output installazione"), busy: envBusy !== null, result: envResult })}
      </section>

      <section class="card settings-card wide">
        <div class="card-head">
          <div class="card-icon">${icon("terminal")}</div>
          <div><h2>${t("Background service", "Servizio in background")}</h2><p>${t("The ow daemon opens .ow apps without the Launcher. Install it once and it restarts on its own.", "Il daemon ow apre le app .ow senza la app. Installalo una volta e si riavvia da solo.")}</p></div>
        </div>
        <div class="card-actions">
          <button class="btn primary small" data-action="service-status">${icon("check")} ${t("Service status", "Stato del servizio")}</button>
          <button class="btn secondary small" data-action="service-install">${icon("install")} ${t("Install service", "Installa servizio")}</button>
          <button class="btn ghost small" data-action="service-uninstall">${icon("trash")} ${t("Uninstall service", "Disinstalla servizio")}</button>
        </div>
        <div class="card-actions">
          <button class="btn ghost small" data-action="service-start">${icon("play")} ${t("Start service", "Avvia servizio")}</button>
          <button class="btn ghost small" data-action="service-stop">${icon("x")} ${t("Stop service", "Ferma servizio")}</button>
          <button class="btn ghost small" data-action="service-restart">${icon("refresh")} ${t("Restart service", "Riavvia servizio")}</button>
          <button class="btn ghost small" data-action="service-run">${icon("terminal")} ${t("Run in foreground", "Esegui in primo piano")}</button>
        </div>
      </section>
    </div>
  </section>`;
}

function helpViewHtml(): string {
  const shortcut = (keys: string, label: string): string =>
    `<div class="shortcut-row"><span>${escapeHtml(label)}</span><span class="keys">${keys
      .split("+")
      .map((key) => `<kbd>${escapeHtml(key.trim())}</kbd>`)
      .join("+")}</span></div>`;
  const action = (name: string, command: string, label: string, note: string): string =>
    `<div class="command-row">
      <div><strong>${escapeHtml(label)}</strong><span class="command-note">${escapeHtml(note)}</span></div>
      <code>ow ${escapeHtml(command)}</code>
      <button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(`ow ${name}`)}" aria-label="${escapeAttr(t("Copy command", "Copia comando"))}">${icon("copy")}</button>
    </div>`;
  return `<section class="view">
    <header class="view-head">
      <span class="eyebrow">${t("HELP & DOCS", "AIUTO E GUIDE")}</span>
      <h1>${t("How can we help?", "Come possiamo aiutarti?")}</h1>
      <p>${t("A quick tour of the Launcher, the ow commands behind each button and the keyboard shortcuts.", "Un giro rapido della app, i comandi ow dietro ogni pulsante e le scorciatoie da tastiera.")}</p>
    </header>
    <div class="help-hero card">
      <div class="help-hero-art">${illustrationHelp()}</div>
      <div>
        <h2>${t("OpenWork in three steps", "OpenWork in tre passi")}</h2>
        <ol class="help-steps">
          <li><strong>${t("Check the environment", "Controlla l'ambiente")}</strong> — ${t("Open Environment. Missing tools show the exact install command for your system.", "Apri Ambiente. Gli strumenti mancanti mostrano il comando esatto per il tuo sistema.")}</li>
          <li><strong>${t("Start a project", "Inizia un progetto")}</strong> — ${t("Create one from a template, install an app from the Store or open an existing folder.", "Creane uno da un modello, installa una app dallo Store o apri una cartella esistente.")}</li>
          <li><strong>${t("Build, run and share", "Compila, esegui e condividi")}</strong> — ${t("Press Build, then Run. Package turns the project into a signed .ow app you can share.", "Premi Compila, poi Esegui. Crea pacchetto trasforma il progetto in una app .ow firmata da condividere.")}</li>
        </ol>
      </div>
    </div>
    <div class="help-grid">
      <section class="card">
        <div class="section-head"><div><h2>${t("Buttons and commands", "Pulsanti e comandi")}</h2><p>${t("Every button runs a real ow command and shows its output.", "Ogni pulsante esegue un vero comando ow e mostra il suo output.")}</p></div></div>
        <div class="command-list">
          ${action("new", "new <name> --lang <language>", t("New project", "Nuovo progetto"), t("Create a project from a template or in one language.", "Crea un progetto da un modello o in una lingua."))}
          ${action("compile", "compile <folder> -o <file.ow> --force", t("Build / Package", "Compila / Crea pacchetto"), t("Validate and wrap a project into an .ow app with its certificate.", "Valida un progetto e lo racchiude in una app .ow con certificato."))}
          ${action("check", "check <file.ow>", t("Check / Validate", "Controlla / Valida"), t("Check an .ow app or a project before running it.", "Controlla una app .ow o un progetto prima di eseguirlo."))}
          ${action("verify", "verify <file.ow>", t("Verify", "Verifica"), t("Compare an .ow app with its certificate.json.", "Confronta una app .ow con il suo certificate.json."))}
          ${action("run", "run <file.ow>", t("Run", "Esegui"), t("Run the app and stream its output in the Launcher.", "Esegui la app e mostra l'output nella app."))}
          ${action("info", "info <file.ow>", t("Info", "Info"), t("Show name, language, source files and hash.", "Mostra nome, lingua, file sorgente e hash."))}
          ${action("fmt", "fmt <file.ow> -w", t("Format", "Formatta"), t("Format an .ow app in place.", "Formatta una app .ow nel file."))}
          ${action("install", "install <name>", t("Install from Store", "Installa dallo Store"), t("Download and install a Store project.", "Scarica e installa un progetto dello Store."))}
          ${action("launch", "launch <name>", t("Run installed app", "Esegui app installata"), t("Run an installed Store project.", "Esegui un progetto installato."))}
          ${action("uninstall", "uninstall <name>", t("Remove", "Rimuovi"), t("Remove an installed Store project and its icon.", "Rimuove un progetto installato e la sua icona."))}
          ${action("doctor", "doctor", t("Run ow doctor", "Avvia ow doctor"), t("Check every tool, version and install hint.", "Controlla ogni strumento, versione e suggerimento."))}
          ${action("register", "register", t("Register .ow files", "Registra file .ow"), t("Associate .ow files with ow for your user.", "Associa i file .ow a ow per il tuo utente."))}
          ${action("service-install", "service install", t("Install background service", "Installa servizio in background"), t("Install the ow daemon that opens .ow files without the Launcher.", "Installa il daemon ow che apre i file .ow senza la app."))}
          ${action("service-status", "service status", t("Service status", "Stato del servizio"), t("Show whether the ow daemon is installed and running.", "Mostra se il daemon ow è installato e in esecuzione."))}
          ${action("service-start", "service start", t("Start service", "Avvia servizio"), t("Start the ow daemon.", "Avvia il daemon ow."))}
          ${action("service-stop", "service stop", t("Stop service", "Ferma servizio"), t("Stop the ow daemon.", "Ferma il daemon ow."))}
          ${action("service-restart", "service restart", t("Restart service", "Riavvia servizio"), t("Restart the ow daemon.", "Riavvia il daemon ow."))}
          ${action("service-run", "service run", t("Run in foreground", "Esegui in primo piano"), t("Run the ow daemon in the foreground for debugging.", "Esegui il daemon ow in primo piano per il debug."))}
          ${action("update-check", "update-check", t("Check ow updates", "Controlla aggiornamenti ow"), t("Ask GitHub for a newer ow release.", "Chiedi a GitHub una release più recente di ow."))}
        </div>
      </section>
      <aside class="help-side">
        <section class="card">
          <div class="section-head"><div><h2>${t("Keyboard shortcuts", "Scorciatoie da tastiera")}</h2></div></div>
          <div class="shortcut-list">
            ${shortcut("Ctrl + K", t("Search everything", "Cerca in tutto"))}
            ${shortcut("Ctrl + N", t("New project", "Nuovo progetto"))}
            ${shortcut("Ctrl + ,", t("Open settings", "Apri impostazioni"))}
            ${shortcut("Ctrl + Enter", t("Run the terminal command", "Esegui il comando del terminale"))}
            ${shortcut("Esc", t("Close a dialog or the menu", "Chiudi una finestra o il menu"))}
          </div>
        </section>
        <section class="card">
          <div class="section-head"><div><h2>${t("Guides and links", "Guide e link")}</h2></div></div>
          <div class="link-list">
            <a href="https://github.com/ciao22king/OpenWork/blob/main/docs/launcher.md" target="_blank" rel="noreferrer">${icon("book")} ${t("Launcher guide", "Guida della app")} ${icon("external")}</a>
            <a href="https://github.com/ciao22king/OpenWork/blob/main/docs/language.md" target="_blank" rel="noreferrer">${icon("braces")} ${t("Language guide", "Guida ai linguaggi")} ${icon("external")}</a>
            <a href="https://github.com/ciao22king/OpenWork/blob/main/docs/gui.md" target="_blank" rel="noreferrer">${icon("grid")} ${t("GUI apps", "App con finestra")} ${icon("external")}</a>
            <a href="https://github.com/ciao22king/OpenWork/blob/main/docs/termux.md" target="_blank" rel="noreferrer">${icon("terminal")} ${t("Android and Termux", "Android e Termux")} ${icon("external")}</a>
            <a href="https://github.com/ciao22king/OpenWork/issues" target="_blank" rel="noreferrer">${icon("message")} ${t("Report a problem", "Segnala un problema")} ${icon("external")}</a>
          </div>
        </section>
        <section class="card about-card">
          <div class="about-mark">${brandMark()}</div>
          <div>
            <strong>OpenWork Launcher v${APP_VERSION}</strong>
            <p>${t("Free software under the Apache-2.0 license. Made with the warm OpenWork palette.", "Software libero con licenza Apache-2.0. Fatto con la palette calda OpenWork.")}</p>
          </div>
        </section>
      </aside>
    </div>
  </section>`;
}

function viewHtml(): string {
  switch (view) {
    case "store":
      return storeViewHtml();
    case "projects":
      return projectsViewHtml();
    case "workspace":
      return workspaceViewHtml();
    case "installed":
      return installedViewHtml();
    case "environment":
      return environmentViewHtml();
    case "favorites":
      return favoritesViewHtml();
    case "activity":
      return activityViewHtml();
    case "instances":
      return instancesViewHtml();
    case "owtoo":
      return owtooViewHtml();
    case "updates":
      return updatesViewHtml();
    case "terminal":
      return terminalViewHtml();
    case "settings":
      return settingsViewHtml();
    case "help":
      return helpViewHtml();
    default:
      return homeViewHtml();
  }
}

// ----------------------------------------------------------------- modals ---

function storeDetailHtml(): string {
  if (!storeDetail) return "";
  const item = findStoreItem(storeDetail);
  if (!item) return "";
  const fav = isFavorite(`pkg:${item.name}`);
  const shot = item.screenshot ? `store/screenshots/${item.name}.svg` : "";
  const meta = [
    [t("Category", "Categoria"), item.category],
    [t("Language", "Linguaggio"), item.language || "OpenWork"],
    [t("Type", "Tipo"), item.packageType],
    [t("Version", "Versione"), `v${item.version}`],
    [t("Author", "Autore"), item.author || "OpenWork"],
    [t("License", "Licenza"), item.license || "Apache-2.0"],
    [t("Size", "Dimensione"), formatBytes(item.size)],
    [t("Entry", "Ingresso"), item.entry || "—"],
  ];
  const commands = item.packageType === "cli" || item.packageType === "demo"
    ? `ow install ${item.name} && ow launch ${item.name}`
    : `ow install ${item.name}`;
  return `<div class="modal-layer" role="presentation">
    <button class="modal-scrim" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}" tabindex="-1"></button>
    <div class="modal store-modal" role="dialog" aria-modal="true" aria-label="${escapeAttr(item.displayName)}">
      <div class="store-modal-hero">
        ${shot ? `<img src="${escapeAttr(shot)}" alt="${escapeAttr(t(`Preview of ${item.displayName}`, `Anteprima di ${item.displayName}`))}">` : `<div class="store-preview-fallback large">${icon("box")}</div>`}
        <button class="icon-btn modal-close-float" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}">${icon("x")}</button>
      </div>
      <div class="store-modal-body">
        <div class="store-modal-title">
          <div>
            <span class="eyebrow">${escapeHtml(item.category)} · ${escapeHtml(item.packageType)}</span>
            <h2>${escapeHtml(item.displayName)}</h2>
          </div>
          <button class="icon-btn ${fav ? "fav" : ""}" data-action="toggle-favorite" data-id="${escapeAttr(`pkg:${item.name}`)}" aria-label="${escapeAttr(t("Favorite", "Preferito"))}">${icon("heart")}</button>
        </div>
        <p class="store-modal-desc">${escapeHtml(item.description)}</p>
        <div class="tag-row">${item.tags.map((tag) => `<span class="pill neutral soft">#${escapeHtml(tag)}</span>`).join("")}</div>
        <div class="detail-grid">
          ${meta.map(([label, value]) => `<div class="kv"><span>${escapeHtml(label)}</span><code>${escapeHtml(value)}</code></div>`).join("")}
        </div>
        <div class="detail-section">
          <h3>${t("Contents", "Contenuto")}</h3>
          <div class="file-chips">${item.files.map((file) => `<span class="file-chip">${escapeHtml(file)}</span>`).join("")}</div>
        </div>
        <div class="detail-section">
          <h3>${t("Command", "Comando")}</h3>
          <div class="command-copy"><code>${escapeHtml(commands)}</code><button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(commands)}" aria-label="${escapeAttr(t("Copy command", "Copia comando"))}">${icon("copy")}</button></div>
        </div>
        ${
          item.installed
            ? `<div class="detail-section"><h3>${t("Installed at", "Installato in")}</h3><code class="path-code">${escapeHtml(item.installedPath ?? "")}</code></div>`
            : ""
        }
        <div class="store-modal-actions">
          ${
            item.installed
              ? `<button class="btn primary" data-action="run-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("play")} ${t("Run", "Esegui")}</button>
                 <button class="btn secondary" data-action="install-package" data-name="${escapeAttr(item.name)}" data-upgrade="1" ${storeBusy ? "disabled" : ""}>${icon("refresh")} ${t("Update / reinstall", "Aggiorna / reinstalla")}</button>
                 <button class="btn secondary" data-action="open-package-folder" data-name="${escapeAttr(item.name)}">${icon("folder")} ${t("Open folder", "Apri cartella")}</button>
                 <button class="btn ghost danger" data-action="uninstall-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("trash")} ${t("Remove", "Rimuovi")}</button>`
              : `<button class="btn primary" data-action="install-package" data-name="${escapeAttr(item.name)}" ${storeBusy ? "disabled" : ""}>${icon("install")} ${t("Install", "Installa")}</button>
                 <button class="btn secondary" data-action="install-package" data-name="${escapeAttr(item.name)}" data-then-run="1" ${storeBusy ? "disabled" : ""}>${icon("play")} ${t("Install and run", "Installa ed esegui")}</button>
                 <button class="btn ghost" data-action="open-package-source" data-name="${escapeAttr(item.name)}">${icon("folder")} ${t("Open source folder", "Apri cartella sorgente")}</button>`
          }
        </div>
        ${item.homepage ? `<a class="store-home-link" href="${escapeAttr(item.homepage)}" target="_blank" rel="noreferrer">${icon("external")} ${t("Project home page", "Pagina del progetto")}</a>` : ""}
      </div>
    </div>
  </div>`;
}

function newProjectHtml(): string {
  if (!newProject.open) return "";
  const typeOptions: Array<{ id: typeof newProject.projectType; en: string; it: string; hintEn: string; hintIt: string }> = [
    { id: "cli", en: "Command line", it: "Riga di comando", hintEn: "A standard project with a starter file and data.txt.", hintIt: "Un progetto standard con un file iniziale e data.txt." },
    { id: "gui", en: "GUI window", it: "Finestra GUI", hintEn: "Python, JavaScript or Rust: opens a window.", hintIt: "Python, JavaScript o Rust: apre una finestra." },
    { id: "web", en: "Web page", it: "Pagina web", hintEn: "JavaScript local web page served by Node.", hintIt: "Pagina web locale JavaScript servita da Node." },
    { id: "library", en: "Library", it: "Libreria", hintEn: "A reusable module with a small demo.", hintIt: "Un modulo riutilizzabile con una piccola demo." },
  ];
  const templates: Array<[string, string, string]> = [
    ["hello", "Hello world", "Hello world"],
    ["loop", "Loop and list", "Ciclo e lista"],
    ["function", "Function and input", "Funzione e input"],
    ["input", "Input and output", "Input e output"],
  ];
  const guiLanguages = ["python", "javascript", "rust"];
  const chosenType = newProject.projectType;
  const languageDisabled = newProject.mode === "ow" || chosenType === "web";
  const effectiveLanguage = chosenType === "web" ? "javascript" : newProject.language;
  return `<div class="modal-layer" role="presentation">
    <button class="modal-scrim" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}" tabindex="-1"></button>
    <div class="modal new-modal" role="dialog" aria-modal="true" aria-label="${escapeAttr(t("New project", "Nuovo progetto"))}">
      <div class="modal-head">
        <div>
          <span class="eyebrow">${t("NEW PROJECT", "NUOVO PROGETTO")}</span>
          <h2>${t("What do you want to make?", "Cosa vuoi creare?")}</h2>
        </div>
        <button class="icon-btn" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}">${icon("x")}</button>
      </div>
      <div class="new-body">
        <div class="segmented wide">
          <button class="seg ${newProject.mode === "lang" ? "active" : ""}" data-action="new-mode" data-value="lang">${icon("braces")} ${t("Language project", "Progetto in un linguaggio")}</button>
          <button class="seg ${newProject.mode === "ow" ? "active" : ""}" data-action="new-mode" data-value="ow">${icon("spark")} ${t("OpenWork app (.ow)", "App OpenWork (.ow)")}</button>
        </div>
        <label class="form-field">
          <span>${t("Project name", "Nome progetto")}</span>
          <input class="input" id="new-name" type="text" value="${escapeAttr(newProject.name)}" placeholder="${newProject.mode === "ow" ? "my-app.ow" : "my-project"}" autocomplete="off" spellcheck="false">
          <span class="field-hint">${t("Letters, digits, dash and underscore. No spaces.", "Lettere, numeri, trattino e underscore. Senza spazi.")}</span>
        </label>
        ${
          newProject.mode === "lang"
            ? `<label class="form-field">
                <span>${t("Kind of project", "Tipo di progetto")}</span>
                <div class="type-grid">
                  ${typeOptions
                    .map(
                      (item) => `<button class="type-card ${chosenType === item.id ? "active" : ""}" data-action="new-type" data-value="${item.id}">
                        <strong>${t(item.en, item.it)}</strong>
                        <span>${t(item.hintEn, item.hintIt)}</span>
                      </button>`,
                    )
                    .join("")}
                </div>
              </label>
              <label class="form-field">
                <span>${t("Language", "Linguaggio")}</span>
                <select class="input select" id="new-language" ${languageDisabled ? "disabled" : ""}>
                  ${LANGUAGES.map((item) => `<option value="${item.id}" ${effectiveLanguage === item.id ? "selected" : ""}>${item.label}${(chosenType === "gui" || chosenType === "web") && guiLanguages.includes(item.id) ? " ★" : ""}</option>`).join("")}
                </select>
                <span class="field-hint">${
                  chosenType === "gui"
                    ? t("GUI templates exist for Python, JavaScript and Rust (★).", "I modelli GUI esistono per Python, JavaScript e Rust (★).")
                    : chosenType === "web"
                      ? t("Web projects use JavaScript and are served by Node.", "I progetti web usano JavaScript e sono serviti da Node.")
                      : chosenType === "library"
                        ? t("Start with a small module and demo file in the language you pick.", "Parti da un piccolo modulo e un file demo nella lingua che scegli.")
                        : t("ow new creates a small starter project with a data file.", "ow new crea un piccolo progetto iniziale con un file di dati.")
                }                </span>
              </label>`
            : `<label class="form-field">
                <span>${t("Starter template", "Modello iniziale")}</span>
                <div class="type-grid two">
                  ${templates
                    .map(
                      ([id, en, it]) => `<button class="type-card ${newProject.template === id ? "active" : ""}" data-action="new-template" data-value="${id}">
                        <strong>${t(en, it)}</strong>
                      </button>`,
                    )
                    .join("")}
                </div>
                <span class="field-hint">${t("ow new writes an .ow app with a live log and clear output.", "ow new crea una app .ow con log in tempo reale e output chiaro.")}</span>
              </label>`
        }
        <div class="new-folder-row">
          ${icon("folder")}
          <div>
            <span class="field-label">${t("Where", "Dove")}</span>
            <code>${escapeHtml(state.projectsDir || t("Choose a projects folder first", "Scegli prima una cartella progetti"))}</code>
          </div>
          <button class="btn secondary small" data-action="pick-new-folder">${icon("folder")} ${t("Change", "Cambia")}</button>
        </div>
        ${newProject.error ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(newProject.error)}</span></div>` : ""}
      </div>
      <div class="modal-foot">
        <span class="field-hint">${t("The command runs with ow and the output is shown in Build & run.", "Il comando viene eseguito con ow e l'output appare in Compila ed esegui.")}</span>
        <div class="modal-foot-actions">
          <button class="btn ghost" data-action="modal-close">${t("Cancel", "Annulla")}</button>
          <button class="btn primary" data-action="create-project" ${newProject.busy ? "disabled" : ""}>
            ${newProject.busy ? `<span class="spinner"></span> ${t("Creating...", "Creazione...")}` : `${icon("plus")} ${t("Create project", "Crea progetto")}`}
          </button>
        </div>
      </div>
    </div>
  </div>`;
}

function pickerHtml(): string {
  if (!picker.open) return "";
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
    ? `<div class="picker-loading"><span class="spinner dark"></span> ${t("Opening folder...", "Apertura cartella...")}</div>`
    : rows || upRow
      ? `${upRow}${rows}`
      : `<div class="picker-empty">${icon("folder")}<span>${t("No folders here.", "Nessuna cartella qui.")}</span></div>`;
  const title =
    picker.mode === "projects"
      ? t("Pick the projects folder", "Scegli la cartella progetti")
      : t("Where is the project?", "Dove si trova il progetto?");
  return `<div class="modal-layer">
    <button class="modal-scrim" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}" tabindex="-1"></button>
    <div class="modal" role="dialog" aria-modal="true" aria-label="${escapeAttr(t("Choose a folder", "Scegli una cartella"))}">
      <div class="modal-head">
        <div>
          <span class="eyebrow">${t("CHOOSE FOLDER", "SCEGLI CARTELLA")}</span>
          <h2>${escapeHtml(title)}</h2>
        </div>
        <button class="icon-btn" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}">${icon("x")}</button>
      </div>
      <form class="path-row" autocomplete="off">
        <input id="picker-input" class="input mono" type="text" value="${escapeAttr(picker.input)}" placeholder="/path/to/project" spellcheck="false" aria-label="${escapeAttr(t("Folder path", "Percorso cartella"))}">
        <button class="btn secondary" type="submit">${t("Go", "Apri")}</button>
      </form>
      ${picker.error ? `<div class="inline-error">${icon("alert")}<span>${escapeHtml(picker.error)}</span></div>` : ""}
      <div class="picker-list">${body}</div>
      <div class="modal-foot">
        <div class="picker-current">
          <span class="picker-current-label">${t("Selected", "Selezionata")}</span>
          <span class="picker-current-path" title="${escapeAttr(listing?.path ?? picker.input)}">${escapeHtml(listing?.path ?? picker.input)}</span>
        </div>
        <button class="btn primary" data-action="picker-select" ${!listing || picker.loading ? "disabled" : ""}>${icon("check")} ${t("Use this folder", "Usa la cartella")}</button>
      </div>
    </div>
  </div>`;
}

function paletteResults(): Array<{ icon: IconName; title: string; subtitle: string; action: string; value: string }> {
  const q = paletteQuery.trim();
  const results: Array<{ icon: IconName; title: string; subtitle: string; action: string; value: string }> = [];
  const views: Array<[View, IconName, string, string]> = [
    ["home", "home", "Home", "Home"],
    ["store", "store", "Store", "Store"],
    ["projects", "folder", "My projects", "I miei progetti"],
    ["workspace", "bolt", "Build & run", "Compila ed esegui"],
    ["installed", "box", "Installed", "Installati"],
    ["environment", "cpu", "Environment", "Ambiente"],
    ["favorites", "heart", "Favorites", "Preferiti"],
    ["activity", "activity", "Activity", "Attività"],
    ["instances", "shield", "Quarantine (OWSAP)", "Quarantena (OWSAP)"],
    ["owtoo", "spark", "OWToO translate (19 languages)", "OWToO traduci (19 linguaggi)"],
    ["updates", "refresh", "Updates", "Aggiornamenti"],
    ["terminal", "terminal", "Terminal", "Terminale"],
    ["settings", "sliders", "Settings", "Impostazioni"],
    ["help", "book", "Help & docs", "Aiuto e guide"],
  ];
  for (const [id, iconName, en, it] of views) {
    const title = t(en, it);
    if (!q || title.toLowerCase().includes(q.toLowerCase())) {
      results.push({ icon: iconName, title, subtitle: t("Go to screen", "Vai alla schermata"), action: "nav", value: id });
    }
  }
  const actions: Array<[string, IconName, string, string]> = [
    ["open-new-project", "plus", "New project", "Nuovo progetto"],
    ["choose-folder", "folder", "Open a folder", "Apri una cartella"],
    ["run-doctor", "wrench", "Run ow doctor", "Avvia ow doctor"],
    ["toggle-theme", "moon", "Change theme", "Cambia tema"],
  ];
  for (const [action, iconName, en, it] of actions) {
    const title = t(en, it);
    if (!q || title.toLowerCase().includes(q.toLowerCase())) {
      results.push({ icon: iconName, title, subtitle: t("Action", "Azione"), action: "do", value: action });
    }
  }
  for (const item of storeItems) {
    if (results.length >= 12) break;
    const text = `${item.displayName} ${item.name} ${item.description} ${item.category} ${item.language} ${item.tags.join(" ")}`;
    if (!q || q.toLowerCase().split(/\s+/).every((word) => text.toLowerCase().includes(word))) {
      results.push({ icon: "box", title: item.displayName, subtitle: `${item.category} · ${item.language || "OpenWork"}`, action: "open-package", value: item.name });
    }
  }
  for (const item of state.recents) {
    if (results.length >= 18) break;
    if (!q || item.name.toLowerCase().includes(q.toLowerCase()) || item.path.toLowerCase().includes(q.toLowerCase())) {
      results.push({ icon: "folder", title: item.name, subtitle: item.path, action: "open-project", value: item.path });
    }
  }
  return results.slice(0, 16);
}

function paletteHtml(): string {
  if (!paletteOpen) return "";
  const results = paletteResults();
  return `<div class="modal-layer" role="presentation">
    <button class="modal-scrim" data-action="modal-close" aria-label="${escapeAttr(t("Close", "Chiudi"))}" tabindex="-1"></button>
    <div class="modal palette-modal" role="dialog" aria-modal="true" aria-label="${escapeAttr(t("Search", "Cerca"))}">
      <div class="palette-input-row">
        ${icon("search")}
        <input id="palette-input" type="text" value="${escapeAttr(paletteQuery)}" placeholder="${escapeAttr(t("Search screens, apps, projects...", "Cerca schermate, app, progetti..."))}" autocomplete="off" spellcheck="false" aria-label="${escapeAttr(t("Search everything", "Cerca in tutto"))}">
        <kbd>Esc</kbd>
      </div>
      <div class="palette-list">
        ${
          results.length === 0
            ? `<div class="picker-empty">${icon("search")}<span>${t("No results. Try fewer words.", "Nessun risultato. Prova meno parole.")}</span></div>`
            : results
                .map(
                  (item) => `<button class="palette-row" data-action="palette-go" data-kind="${escapeAttr(item.action)}" data-value="${escapeAttr(item.value)}">
                    <span class="palette-icon">${icon(item.icon)}</span>
                    <span class="palette-copy"><strong>${escapeHtml(item.title)}</strong><span>${escapeHtml(item.subtitle)}</span></span>
                    ${icon("arrowRight")}
                  </button>`,
                )
                .join("")
        }
      </div>
      <div class="palette-foot">
        <span><kbd>↑</kbd><kbd>↓</kbd> ${t("browse", "scorri")}</span>
        <span><kbd>Enter</kbd> ${t("open", "apri")}</span>
        <span><kbd>Ctrl K</kbd> ${t("search anywhere", "cerca ovunque")}</span>
      </div>
    </div>
  </div>`;
}

function onboardingHtml(): string {
  if (state.onboardingDone) return "";
  const env = envSummaryLine();
  const missing = status ? status.runtime.languages.filter((item) => item.status === "missing").slice(0, 4) : [];
  const steps = [t("Welcome", "Benvenuto"), t("Environment", "Ambiente"), t("Projects folder", "Cartella progetti")];
  const progress = onboardingProgress(onboardingStep, steps.length);
  const diagnostic = diagnosticSummary({
    checked: status !== null,
    cliInstalled: status?.cliInstalled ?? false,
    missingTools: status ? status.runtime.languages.filter((item) => item.status === "missing").length : 0,
    projectsDir: state.projectsDir,
  });
  const diagnosticText =
    diagnostic.code === "checking"
      ? t("Diagnostics: checking your setup...", "Diagnostica: controllo della configurazione...")
      : diagnostic.code === "cli-missing"
        ? t("Diagnostics: install the ow CLI to continue; everything else can wait.", "Diagnostica: installa la CLI ow per continuare; il resto può aspettare.")
        : diagnostic.code === "tools-missing"
          ? t(
              `Diagnostics: ready to start, ${diagnostic.missingTools} optional tool(s) missing. You can install them later in Environment.`,
              `Diagnostica: pronto per iniziare, ${diagnostic.missingTools} strumento/i opzionale/i mancante/i. Puoi installarli dopo in Ambiente.`,
            )
          : diagnostic.code === "no-projects-folder"
            ? t("Diagnostics: tools ready; choose a projects folder in the last step.", "Diagnostica: strumenti pronti; scegli una cartella progetti nell'ultimo passaggio.")
            : t("Diagnostics: everything is ready.", "Diagnostica: tutto pronto.");
  const body =
    onboardingStep === 0
      ? `<div class="onboard-art">${illustrationWelcome()}</div>
         <h2>${t("Welcome to OpenWork Launcher", "Benvenuto in OpenWork Launcher")}</h2>
         <p>${t(
           "OpenWork builds and runs small apps in 19 languages and wraps them in portable .ow files. The Launcher does the command line work for you: create a project, press Build, then Run.",
           "OpenWork compila ed esegue piccole app in 19 linguaggi e le racchiude in file .ow portabili. La app fa il lavoro da riga di comando per te: crea un progetto, premi Compila, poi Esegui.",
         )}</p>
         <div class="onboard-points">
           <div class="onboard-point">${icon("plus")}<span><strong>${t("Start from a template", "Parti da un modello")}</strong>${t("Pick a language and a kind of project.", "Scegli un linguaggio e un tipo di progetto.")}</span></div>
           <div class="onboard-point">${icon("store")}<span><strong>${t("Grab an app from the Store", "Prendi una app dallo Store")}</strong>${t("Complete projects ready to install and run.", "Progetti completi pronti da installare ed eseguire.")}</span></div>
           <div class="onboard-point">${icon("bolt")}<span><strong>${t("One click to build and run", "Un clic per compilare ed eseguire")}</strong>${t("The exact ow command and output are always visible.", "Il comando ow esatto e l'output sono sempre visibili.")}</span></div>
         </div>`
      : onboardingStep === 1
        ? `<div class="onboard-art small">${illustrationHelp()}</div>
           <h2>${t("Let's check your tools", "Controlliamo i tuoi strumenti")}</h2>
           <p>${escapeHtml(env.text)}</p>
           <p class="field-hint" role="status">${escapeHtml(diagnosticText)}</p>
           ${!status?.cliInstalled ? `<div class="notice warn"><div class="notice-text"><strong>${t("The ow CLI is missing", "La CLI ow manca")}</strong><p>${t("Install it now and the Launcher will use it right away.", "Installala ora e la app la userà subito.")}</p></div><button class="btn primary small" data-action="install" data-component="cli">${icon("install")} ${t("Install ow CLI", "Installa CLI ow")}</button></div>` : ""}
           ${
             missing.length > 0
               ? `<div class="onboard-missing">
                   <strong>${t("Optional tools that are missing", "Strumenti opzionali mancanti")}</strong>
                   ${missing
                     .map(
                       (item) => `<div class="onboard-missing-row">
                         <span class="lang-name">${escapeHtml(item.language)}</span>
                         <code>${escapeHtml(item.install)}</code>
                         <button class="chip-btn" data-action="copy-text" data-text="${escapeAttr(item.install)}" aria-label="${escapeAttr(t("Copy command", "Copia comando"))}">${icon("copy")}</button>
                         <button class="btn ghost small" data-action="install-language" data-lang="${escapeAttr(item.language)}">${t("Install", "Installa")}</button>
                       </div>`,
                     )
                     .join("")}
                   <p class="field-hint">${t("You can skip this now. Environment shows every tool and fix at any time.", "Puoi saltarlo ora. Ambiente mostra ogni strumento e rimedio in qualsiasi momento.")}</p>
                 </div>`
               : ""
           }
           ${status?.cliInstalled ? `<div class="result-banner ok"><div class="result-icon">${icon("check")}</div><div class="result-copy"><strong>${t("ow CLI is ready", "La CLI ow è pronta")}</strong><p>${escapeHtml(status.owVersion ?? "ow")}</p></div></div>` : ""}`
        : `<div class="onboard-art small">${illustrationProjects()}</div>
           <h2>${t("Where will your projects live?", "Dove vivranno i tuoi progetti")}</h2>
           <p>${t("New projects go in this folder, and My projects lists it. You can change it later in Settings.", "I nuovi progetti vanno in questa cartella e I miei progetti la mostra. Puoi cambiarla dopo in Impostazioni.")}</p>
           <div class="onboard-folder">
             ${icon("folder")}
             <code>${escapeHtml(state.projectsDir || t("No folder chosen yet", "Ancora nessuna cartella scelta"))}</code>
             <button class="btn secondary small" data-action="browse-projects">${icon("folder")} ${t("Choose folder", "Scegli cartella")}</button>
           </div>
           <p class="field-hint">${t("Tip: the Store works even without a projects folder.", "Suggerimento: lo Store funziona anche senza una cartella progetti.")}</p>`;
  return `<div class="onboard-layer" role="dialog" aria-modal="true" aria-label="${escapeAttr(t("Welcome to OpenWork Launcher", "Benvenuto in OpenWork Launcher"))}">
    <div class="onboard-card">
      <div class="onboard-top">
        <div class="brand">
          <div class="brand-mark">${brandMark()}</div>
          <div class="brand-text"><div class="brand-name">OpenWork</div><div class="brand-sub">${t("Launcher", "Launcher")}</div></div>
        </div>
        <button class="link-btn" data-action="onboarding-skip">${t("Skip tour", "Salta il tour")}</button>
      </div>
      <div class="onboard-steps" role="progressbar" aria-valuemin="1" aria-valuemax="${progress.total}" aria-valuenow="${progress.current}" aria-label="${escapeAttr(t(`Step ${progress.current} of ${progress.total}`, `Passaggio ${progress.current} di ${progress.total}`))}">
        ${steps.map((label, index) => `<span class="onboard-step ${index === onboardingStep ? "active" : index < onboardingStep ? "done" : ""}"${index === onboardingStep ? ' aria-current="step"' : ""}>${index < onboardingStep ? icon("check") : index + 1} ${escapeHtml(label)}</span>`).join("")}
      </div>
      <div class="onboard-body">${body}</div>
      <div class="onboard-foot">
        <button class="btn ghost" data-action="onboarding-back" ${onboardingStep === 0 ? "disabled" : ""}>${icon("chevronLeft")} ${t("Back", "Indietro")}</button>
        ${
          onboardingStep < 2
            ? `<button class="btn primary" data-action="onboarding-next">${t("Next", "Avanti")} ${icon("chevronRight")}</button>`
            : `<button class="btn primary" data-action="onboarding-finish">${icon("check")} ${t("Start using OpenWork", "Inizia a usare OpenWork")}</button>`
        }
      </div>
    </div>
  </div>`;
}

function renderApp(): void {
  rendered = true;
  applyTheme();
  const root = document.getElementById("app");
  if (!root) return;
  root.innerHTML = `<div class="app-shell">
    <button class="backdrop ${sidebarOpen ? "show" : ""}" data-action="close-sidebar" aria-label="${escapeAttr(t("Close menu", "Chiudi menu"))}" tabindex="-1"></button>
    ${sidebarHtml()}
    <div class="main-col">
      ${mobileBarHtml()}
      <main class="content">${viewHtml()}</main>
    </div>
    ${picker.open ? pickerHtml() : ""}
    ${newProject.open ? newProjectHtml() : ""}
    ${storeDetail ? storeDetailHtml() : ""}
    ${paletteOpen ? paletteHtml() : ""}
    ${onboardingHtml()}
    <div id="toast-root"></div>
  </div>`;
}

// ----------------------------------------------------------------- actions ---

async function navigate(next: View): Promise<void> {
  view = next;
  sidebarOpen = false;
  renderApp();
  if (next === "store") {
    if (!storeLoaded) await refreshPackages();
  }
  if (next === "projects") await refreshProjects();
  if (next === "instances") await refreshOwsap();
  if (next === "settings" || next === "terminal" || next === "environment") await refreshStatus();
  window.scrollTo({ top: 0 });
}

async function openPicker(mode: "workspace" | "projects"): Promise<void> {
  picker = {
    open: true,
    mode,
    listing: null,
    error: null,
    loading: true,
    input: state.projectsDir,
  };
  renderApp();
  await loadPicker(picker.input);
}

async function loadPicker(path: string): Promise<void> {
  picker.loading = true;
  picker.error = null;
  if (picker.listing === null) renderApp();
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

async function selectPickerPath(): Promise<void> {
  const listing = picker.listing;
  if (!listing) return;
  if (picker.mode === "projects") {
    state.projectsDir = listing.path;
    persist();
    picker.open = false;
    renderApp();
    showToast(t("Projects folder saved", "Cartella progetti salvata"));
    await refreshProjects();
    return;
  }
  picker.open = false;
  await acceptPath(listing.path);
}

function closeModal(): void {
  picker.open = false;
  picker.listing = null;
  picker.error = null;
  newProject.open = false;
  newProject.error = null;
  newProject.busy = false;
  storeDetail = null;
  paletteOpen = false;
  renderApp();
}

async function acceptPath(path: string): Promise<void> {
  if (workspaceBusy) return;
  try {
    const info = await api.inspectProject(path);
    selectedProject = info;
    logs.workspace = [];
    workspaceResult = null;
    workspaceSteps = { percent: 0, steps: [] };
    view = "workspace";
    sidebarOpen = false;
    renderApp();
  } catch (error) {
    selectedProject = null;
    logs.workspace = [];
    workspaceSteps = { percent: 0, steps: [] };
    workspaceResult = {
      ok: false,
      title: t("Cannot open this folder", "Impossibile aprire la cartella"),
      detail: `${errorText(error)} ${t("Pick a folder with supported source files or an .ow file.", "Scegli una cartella con file sorgente supportati o un file .ow.")}`,
    };
    view = "workspace";
    sidebarOpen = false;
    renderApp();
  }
}

function makeTask(sink: LogSink): string {
  const taskId = `${sink}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
  activeTaskId = taskId;
  activeSink = sink;
  lastStderr = [];
  return taskId;
}

async function owStep(taskId: string, sink: LogSink, command: string, args: string[], cwd: string | null): Promise<void> {
  pushLog(sink, "cmd", `$ ow ${command} ${args.map(quoteArg).join(" ")}`.trim());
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
    throw new Error(
      lastStderr.length
        ? lastStderr.slice(-3).join("\n")
        : `${t("ow exited with code", "ow ha restituito codice")} ${result.code}`,
    );
  }
}

async function runWorkspaceAction(mode: ProjectAction, argTokens?: string[]): Promise<void> {
  if (!selectedProject || workspaceBusy) return;
  const project = selectedProject;
  const isApp = project.kind === "app";
  const labelsByMode: Record<ProjectAction, string[]> = isApp
    ? {
        check: [t("Check the app", "Controlla l'app")],
        verify: [t("Verify the certificate", "Verifica il certificato")],
        info: [t("Read app info", "Leggi info app")],
        fmt: [t("Format the app", "Formatta l'app")],
        run: [t("Check the app", "Controlla l'app"), t("Run the app", "Esegui l'app")],
        compile: [t("Check the app", "Controlla l'app")],
        package: [t("Check the app", "Controlla l'app")],
      }
    : {
        compile: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Check the wrapper", "Controlla il wrapper"), t("Verify the certificate", "Verifica il certificato")],
        package: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Check the wrapper", "Controlla il wrapper"), t("Verify the certificate", "Verifica il certificato")],
        run: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Check the wrapper", "Controlla il wrapper"), t("Verify the certificate", "Verifica il certificato"), t("Run the app", "Esegui l'app")],
        check: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Check the wrapper", "Controlla il wrapper")],
        verify: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Verify the certificate", "Verifica il certificato")],
        info: [t("Build the .ow wrapper", "Crea il wrapper .ow"), t("Read app info", "Leggi info app")],
        fmt: [t("Format the wrapper", "Formatta il wrapper")],
      };
  const labels = labelsByMode[mode];
  const steps: StepState[] = labels.map((label) => ({ label, state: "pending" }));
  const taskId = makeTask("workspace");
  workspaceBusy = mode;
  logs.workspace = [];
  workspaceResult = null;
  workspaceSteps = { percent: 0, steps };
  renderApp();
  let index = 0;
  let formShown = false;
  // Before the run step, ask ow for the declared arguments. When the
  // app declares some and no values were supplied yet, show the form
  // instead of running; submitting reruns with the chosen tokens.
  const maybeShowArgsForm = async (target: string, cwd: string | null): Promise<boolean> => {
    if (argTokens !== undefined) return false;
    try {
      await owStep(taskId, "workspace", "info", ["--json", target], cwd);
    } catch {
      return false;
    }
    const infoJson = extractInfoJson(
      logs.workspace.filter((line) => line.kind === "stdout").map((line) => line.text),
    );
    const specs = infoJson ? parseArgSpecs(infoJson) : [];
    if (specs.length === 0) return false;
    argsForm = {
      projectPath: project.path,
      specs,
      values: initialValues(specs, state.argValues?.[project.path]),
      errors: {},
    };
    formShown = true;
    workspaceResult = {
      ok: true,
      title: t("Fill in the app arguments", "Compila gli argomenti dell'app"),
      detail: t("The app declares typed arguments; check the values, then run.", "L'app dichiara argomenti tipizzati; controlla i valori, poi esegui."),
    };
    return true;
  };
  try {
    if (!status?.cliInstalled) {
      throw new Error(
        t(
          "ow was not found. Open Environment and install the ow CLI, then try again.",
          "ow non trovato. Apri Ambiente e installa la CLI ow, poi riprova.",
        ),
      );
    }
    const executeStep = async (command: string, args: string[], cwd: string | null, label?: string): Promise<void> => {
      if (label) {
        steps[index] = { label, state: "active" };
        workspaceSteps.steps = [...steps];
      } else {
        steps[index].state = "active";
        workspaceSteps.steps = [...steps];
      }
      renderApp();
      await owStep(taskId, "workspace", command, args, cwd);
      steps[index].state = "done";
      index += 1;
      workspaceSteps.steps = [...steps];
      workspaceSteps.percent = Math.round((index / steps.length) * 100);
      renderApp();
    };
    if (isApp) {
      const entry = project.entry ?? project.path;
      const cwd = dirOf(entry);
      if (mode === "info") {
        await executeStep("info", [entry], cwd);
      } else if (mode === "fmt") {
        await executeStep("fmt", [entry, "-w"], cwd);
      } else {
        await executeStep("check", [entry], cwd);
        if (mode === "verify") await executeStep("verify", [entry], cwd);
        if (mode === "run" && !(await maybeShowArgsForm(entry, cwd))) {
          await executeStep("run", [entry, ...(argTokens?.length ? ["--", ...argTokens] : [])], cwd);
        }
      }
    } else {
      const out = project.outputPath;
      if (mode === "info") {
        await executeStep("compile", [project.path, "-o", out, "--force"], null);
        await executeStep("info", [out], null);
      } else if (mode === "verify") {
        await executeStep("compile", [project.path, "-o", out, "--force"], null);
        await executeStep("verify", [out], null);
      } else {
        await executeStep("compile", [project.path, "-o", out, "--force"], null);
        await executeStep("check", [out], null);
        if (mode !== "check") await executeStep("verify", [out], null);
        if (mode === "run" && !(await maybeShowArgsForm(out, null))) {
          await executeStep("run", [out, ...(argTokens?.length ? ["--", ...argTokens] : [])], null);
        }
      }
    }
    if (formShown) return;
    const titles: Record<ProjectAction, [string, string]> = {
      compile: ["Project built", "Progetto compilato"],
      package: ["Package ready", "Pacchetto pronto"],
      run: ["Run finished", "Esecuzione completata"],
      check: ["Check passed", "Controllo superato"],
      verify: ["Certificate verified", "Certificato verificato"],
      info: ["App info read", "Info app lette"],
      fmt: ["App formatted", "App formattata"],
    };
    const chosen = titles[mode];
    workspaceResult = {
      ok: true,
      title: t(chosen[0], chosen[1]),
      detail: isApp ? (project.entry ?? project.path) : project.outputPath,
    };
    addRecent(project, "success", mode === "package" || mode === "compile" ? "compile" : mode);
    addActivity(mode === "run" ? "run" : "build", `${project.name}: ${t(chosen[0], chosen[1])}`, workspaceResult.detail, true);
  } catch (error) {
    const message = errorText(error);
    pushLog("workspace", "err", message);
    workspaceResult = {
      ok: false,
      title: t("Action failed", "Azione non riuscita"),
      detail: message,
    };
    addRecent(project, "failed", mode);
    addActivity(mode === "run" ? "run" : "build", `${project.name}: ${t("action failed", "azione non riuscita")}`, message, false);
  } finally {
    workspaceBusy = null;
    if (workspaceResult?.ok) workspaceSteps.percent = 100;
    renderApp();
  }
}

async function createProject(): Promise<void> {
  if (newProject.busy) return;
  const rawName = newProject.name.trim();
  const safe = rawName.replace(/[^A-Za-z0-9._-]/g, "-");
  if (!rawName) {
    newProject.error = t("Give the project a name.", "Dai un nome al progetto.");
    renderApp();
    return;
  }
  if (!state.projectsDir) {
    newProject.error = t("Choose a projects folder first.", "Scegli prima una cartella progetti.");
    renderApp();
    return;
  }
  if (!status?.cliInstalled) {
    newProject.error = t("The ow CLI is missing. Install it in Environment first.", "La CLI ow manca. Installala prima in Ambiente.");
    renderApp();
    return;
  }
  const taskId = makeTask("workspace");
  newProject.busy = true;
  newProject.error = null;
  logs.workspace = [];
  workspaceResult = null;
  workspaceSteps = { percent: 0, steps: [] };
  workspaceBusy = null;
  view = "workspace";
  renderApp();
  let targetName = safe;
  let targetPath = joinPath(state.projectsDir, safe);
  try {
    if (newProject.mode === "ow") {
      targetName = safe.endsWith(".ow") ? safe : `${safe}.ow`;
      targetPath = joinPath(state.projectsDir, targetName);
      await owStep(taskId, "workspace", "new", [targetName, "--template", newProject.template], state.projectsDir);
    } else {
      const args = [safe, "--lang", newProject.language];
      if (newProject.projectType === "gui" && ["python", "javascript", "rust"].includes(newProject.language)) {
        args.push("--kind", "gui");
      } else if (newProject.projectType === "web") {
        args[2] = "javascript";
        args.push("--kind", "gui");
      }
      await owStep(taskId, "workspace", "new", args, state.projectsDir);
    }
    workspaceResult = {
      ok: true,
      title: t("Project created", "Progetto creato"),
      detail: targetPath,
    };
    addActivity("project", t(`New project: ${targetName}`, `Nuovo progetto: ${targetName}`), targetPath, true);
    newProject.open = false;
    newProject.busy = false;
    newProject.name = "";
    await refreshProjects(false);
    await acceptPath(newProject.mode === "ow" ? targetPath : targetPath);
  } catch (error) {
    const message = errorText(error);
    pushLog("workspace", "err", message);
    workspaceBusy = null;
    workspaceResult = {
      ok: false,
      title: t("Could not create the project", "Impossibile creare il progetto"),
      detail: message,
    };
    newProject.busy = false;
    newProject.error = message;
    addActivity("project", t(`Create ${targetName} failed`, `Creazione ${targetName} non riuscita`), message, false);
  } finally {
    newProject.busy = false;
    renderApp();
  }
}

async function storeAction(
  name: string,
  action: "install" | "upgrade" | "uninstall" | "launch",
): Promise<void> {
  if (storeBusy) return;
  const item = findStoreItem(name);
  const label = item?.displayName ?? name;
  if (!status?.cliInstalled) {
    storeResult = {
      ok: false,
      title: t("ow is not installed", "ow non installato"),
      detail: t("Open Environment and install the ow CLI, then try again.", "Apri Ambiente e installa la CLI ow, poi riprova."),
    };
    renderApp();
    return;
  }
  const taskId = makeTask("store");
  storeBusy = `${action}:${name}`;
  logs.store = [];
  storeResult = null;
  renderApp();
  try {
    let command = "install";
    let args = [name];
    if (action === "upgrade") {
      command = "install";
      args = ["--upgrade", name];
    } else if (action === "uninstall") {
      command = "uninstall";
    } else if (action === "launch") {
      command = "launch";
    }
    await owStep(taskId, "store", command, args, null);
    const titles: Record<typeof action, [string, string]> = {
      install: ["Installed", "Installato"],
      upgrade: ["Updated", "Aggiornato"],
      uninstall: ["Removed", "Rimosso"],
      launch: ["Ran successfully", "Eseguito"],
    };
    const chosen = titles[action];
    storeResult = {
      ok: true,
      title: `${label}: ${t(chosen[0], chosen[1])}`,
      detail:
        action === "launch"
          ? t("The app output is shown above.", "L'output della app è mostrato sopra.")
          : action === "uninstall"
            ? t("The project and its desktop icon were removed.", "Il progetto e la sua icona sono stati rimossi.")
            : t("The project is ready in Installed.", "Il progetto è pronto in Installati."),
    };
    if (item) {
      addActivity("package", `${label}: ${t(chosen[0], chosen[1])}`, item.installedPath ?? name, true);
    }
  } catch (error) {
    const message = errorText(error);
    pushLog("store", "err", message);
    storeResult = {
      ok: false,
      title: `${label}: ${t("action failed", "azione non riuscita")}`,
      detail: message,
    };
    addActivity("package", `${label}: ${t("action failed", "azione non riuscita")}`, message, false);
  } finally {
    storeBusy = null;
    await refreshPackages(false);
    renderApp();
  }
}

async function installPackageFlow(name: string, options: { upgrade?: boolean; thenRun?: boolean } = {}): Promise<void> {
  await storeAction(name, options.upgrade ? "upgrade" : "install");
  if (options.thenRun && storeResult?.ok) {
    await storeAction(name, "launch");
  }
}

async function runEnvTask(component: string, language?: string): Promise<void> {
  if (envBusy) return;
  const busyKey = language ? `lang:${language}` : component;
  const taskId = makeTask("env");
  envBusy = busyKey;
  logs.env = [];
  envResult = null;
  renderApp();
  pushLog("env", "cmd", `$ install ${component}${language ? ` ${language}` : ""}`);
  try {
    const result = await api.runInstall({
      taskId,
      component,
      defaultLanguage: state.defaultLanguage,
      colors: state.coloredLogs,
      language,
    });
    if (!result.success) {
      throw new Error(
        lastStderr.length
          ? lastStderr.slice(-3).join("\n")
          : `${t("Installer exited with code", "L'installatore ha restituito codice")} ${result.code}`,
      );
    }
    if (language) {
      envResult = {
        ok: true,
        title: t(`${language} tool installed`, `Strumento ${language} installato`),
        detail: t("The tool list is refreshed.", "La lista degli strumenti è aggiornata."),
      };
      addActivity("tool", t(`${language} tool installed`, `Strumento ${language} installato`), "", true);
    } else {
      const titles: Record<string, [string, string]> = {
        cli: ["ow CLI installed", "CLI ow installata"],
        runtime: ["Runtime installed", "Runtime installato"],
        framework: ["Framework ready", "Framework pronto"],
      };
      const chosen = titles[component] ?? ["Done", "Fatto"];
      envResult = { ok: true, title: t(chosen[0], chosen[1]), detail: t("The environment status is updated.", "Lo stato dell'ambiente è aggiornato.") };
      addActivity("tool", t(chosen[0], chosen[1]), "", true);
    }
  } catch (error) {
    const message = errorText(error);
    pushLog("env", "err", message);
    envResult = { ok: false, title: t("Install failed", "Installazione non riuscita"), detail: message };
    addActivity("tool", t("Install failed", "Installazione non riuscita"), message, false);
  } finally {
    envBusy = null;
    await refreshStatus(false);
    await refreshPackages(false);
    renderApp();
  }
}

async function runDoctor(): Promise<void> {
  if (envBusy) return;
  if (!status?.cliInstalled) {
    envResult = {
      ok: false,
      title: t("ow is not installed", "ow non installato"),
      detail: t("Install the ow CLI first, then run ow doctor.", "Installa prima la CLI ow, poi avvia ow doctor."),
    };
    view = "environment";
    renderApp();
    return;
  }
  const taskId = makeTask("env");
  envBusy = "doctor";
  logs.env = [];
  envResult = null;
  view = "environment";
  renderApp();
  try {
    await owStep(taskId, "env", "doctor", [], null);
    envResult = {
      ok: true,
      title: t("ow doctor finished", "ow doctor ha finito"),
      detail: t("Read the full report above. Missing tools show their install command.", "Leggi il report completo sopra. Gli strumenti mancanti mostrano il comando di installazione."),
    };
    addActivity("tool", t("Ran ow doctor", "Avviato ow doctor"), "", true);
  } catch (error) {
    const message = errorText(error);
    pushLog("env", "err", message);
    envResult = { ok: false, title: t("ow doctor failed", "ow doctor non riuscito"), detail: message };
    addActivity("tool", t("ow doctor failed", "ow doctor non riuscito"), message, false);
  } finally {
    envBusy = null;
    renderApp();
  }
}

async function runSimpleOwCommand(command: string, args: string[], label: string): Promise<void> {
  if (envBusy) return;
  if (!status?.cliInstalled) {
    showToast(t("Install the ow CLI first", "Installa prima la CLI ow"), "err");
    return;
  }
  const taskId = makeTask("env");
  envBusy = "simple";
  logs.env = [];
  envResult = null;
  renderApp();
  try {
    await owStep(taskId, "env", command, args, null);
    envResult = {
      ok: true,
      title: t(`${label} done`, `${label} completato`),
      detail: t("The output is shown above.", "L'output è mostrato sopra."),
    };
    addActivity("tool", t(`${label} done`, `${label} completato`), "", true);
  } catch (error) {
    const message = errorText(error);
    pushLog("env", "err", message);
    envResult = { ok: false, title: t(`${label} failed`, `${label} non riuscito`), detail: message };
    addActivity("tool", t(`${label} failed`, `${label} non riuscito`), message, false);
  } finally {
    envBusy = null;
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
  if (auto && state.autoUpdate && updateStatus?.available && !updateStatus?.updatesDisabled && updateStatus?.installKind !== "fdroid") {
    await installUpdate(true);
  }
}

async function installUpdate(auto = false): Promise<void> {
  if (updateBusy) return;
  const taskId = makeTask("updates");
  updateBusy = "install";
  updateError = null;
  updateResult = null;
  logs.updates = [];
  renderApp();
  try {
    pushLog("updates", "cmd", updateStatus?.appUpdateAvailable ? `$ update launcher ${updateStatus.latestVersion}` : "$ update ow CLI");
    const result = await api.installUpdate(taskId);
    updateResult = result;
    if (result.success) {
      addActivity("update", result.message, result.detail, true);
      if (!auto) showToast(result.message);
    }
    if (!result.success) updateError = result.detail;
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
    addActivity("update", t("Update failed", "Aggiornamento non riuscito"), message, false);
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
  if (terminalHistory[terminalHistory.length - 1] !== command) terminalHistory.push(command);
  terminalHistoryIndex = terminalHistory.length;
  const taskId = makeTask("terminal");
  const useRoot = terminalRoot && Boolean(status?.android);
  terminalBusy = true;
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
          : `${t("Command exited with code", "Comando uscito con codice")} ${result.code}`,
      );
    }
    addActivity("terminal", t("Terminal command", "Comando terminale"), command, true);
  } catch (error) {
    pushLog("terminal", "err", errorText(error));
    addActivity("terminal", t("Terminal command failed", "Comando terminale non riuscito"), command, false);
  } finally {
    terminalBusy = false;
    await refreshStatus(false);
    renderApp();
  }
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    showToast(t("Copied to clipboard", "Copiato negli appunti"));
  } catch {
    showToast(t("Could not copy the text", "Copia non riuscita"), "err");
  }
}

function openPalette(): void {
  paletteOpen = true;
  paletteQuery = "";
  renderApp();
  window.setTimeout(() => document.getElementById("palette-input")?.focus(), 30);
}

function toggleTheme(): void {
  state.theme = state.theme === "dark" ? "light" : "dark";
  persist();
  renderApp();
}

// ------------------------------------------------------------------ events ---

function handleClick(event: MouseEvent): void {
  const target = (event.target as HTMLElement | null)?.closest<HTMLElement>(
    "[data-action],[data-nav]",
  );
  if (!target) return;
  const nav = target.dataset.nav;
  if (nav) {
    void navigate(nav as View);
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
    case "toggle-theme":
      toggleTheme();
      break;
    case "open-palette":
      openPalette();
      break;
    case "open-new-project":
      newProject = { ...newProject, open: true, error: null, busy: false };
      renderApp();
      window.setTimeout(() => document.getElementById("new-name")?.focus(), 30);
      break;
    case "new-mode":
      newProject.mode = target.dataset.value === "ow" ? "ow" : "lang";
      newProject.error = null;
      renderApp();
      break;
    case "new-type":
      newProject.projectType = (target.dataset.value as typeof newProject.projectType) ?? "cli";
      if (newProject.projectType === "web") newProject.language = "javascript";
      if (newProject.projectType === "gui" && !["python", "javascript", "rust"].includes(newProject.language)) {
        newProject.language = "python";
      }
      newProject.error = null;
      renderApp();
      break;
    case "new-template":
      newProject.template = target.dataset.value ?? "hello";
      renderApp();
      break;
    case "pick-new-folder":
      void openPicker("projects");
      break;
    case "create-project":
      void createProject();
      break;
    case "onboarding-next":
      onboardingStep = Math.min(2, onboardingStep + 1) as OnboardingStep;
      renderApp();
      break;
    case "onboarding-back":
      onboardingStep = Math.max(0, onboardingStep - 1) as OnboardingStep;
      renderApp();
      break;
    case "onboarding-skip":
      state.onboardingDone = true;
      persist();
      renderApp();
      break;
    case "onboarding-finish":
      state.onboardingDone = true;
      persist();
      renderApp();
      showToast(t("Welcome to OpenWork", "Benvenuto in OpenWork"));
      break;
    case "replay-onboarding":
      onboardingStep = 0;
      state.onboardingDone = false;
      persist();
      renderApp();
      break;
    case "choose-folder":
    case "change-folder":
      void openPicker("workspace");
      break;
    case "browse-projects":
      void openPicker("projects");
      break;
    case "modal-close":
      closeModal();
      break;
    case "picker-open": {
      const path = target.dataset.path;
      if (path) void loadPicker(path);
      break;
    }
    case "picker-select":
      void selectPickerPath();
      break;
    case "args-form-run": {
      if (!argsForm) break;
      const errors = validateValues(argsForm.specs, argsForm.values);
      if (Object.keys(errors).length > 0) {
        argsForm = { ...argsForm, errors };
        renderApp();
        break;
      }
      const tokens = buildArgTokens(argsForm.specs, argsForm.values);
      state.argValues = {
        ...(state.argValues ?? {}),
        [argsForm.projectPath]: { ...argsForm.values },
      };
      persist();
      argsForm = null;
      void runWorkspaceAction("run", tokens);
      break;
    }
    case "args-form-cancel":
      argsForm = null;
      renderApp();
      break;
    case "project-action": {
      const mode = target.dataset.mode as ProjectAction | undefined;
      if (mode) void runWorkspaceAction(mode);
      break;
    }
    case "open-project": {
      const path = target.dataset.path;
      if (path) {
        storeDetail = null;
        paletteOpen = false;
        void acceptPath(path);
      }
      break;
    }
    case "refresh-projects":
      void refreshProjects();
      break;
    case "toggle-favorite": {
      const id = target.dataset.id;
      if (id) toggleFavorite(id);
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
    case "copy-text": {
      const text = target.dataset.text;
      if (text) void copyText(text);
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
      if (component) void runEnvTask(component);
      break;
    }
    case "install-language": {
      const lang = target.dataset.lang;
      if (lang) void runEnvTask("runtime", lang);
      break;
    }
    case "run-doctor":
      void runDoctor();
      break;
    case "register-ow":
      void runSimpleOwCommand("register", [], t("Register .ow files", "Registra file .ow"));
      break;
    case "service-status":
      void runSimpleOwCommand("service", ["status"], t("Service status", "Stato del servizio"));
      break;
    case "service-install":
      void runSimpleOwCommand("service", ["install"], t("Install service", "Installa servizio"));
      break;
    case "service-uninstall":
      void runSimpleOwCommand("service", ["uninstall"], t("Uninstall service", "Disinstalla servizio"));
      break;
    case "service-start":
      void runSimpleOwCommand("service", ["start"], t("Start service", "Avvia servizio"));
      break;
    case "service-stop":
      void runSimpleOwCommand("service", ["stop"], t("Stop service", "Ferma servizio"));
      break;
    case "service-restart":
      void runSimpleOwCommand("service", ["restart"], t("Restart service", "Riavvia servizio"));
      break;
    case "service-run":
      void runSimpleOwCommand("service", ["run"], t("Run in foreground", "Esegui in primo piano"));
      break;
    case "store-category":
      storeQuery.category = target.dataset.value ?? "all";
      renderApp();
      break;
    case "store-clear-search":
      storeQuery.search = "";
      renderApp();
      break;
    case "toggle-store-filters":
      storeFilterOpen = !storeFilterOpen;
      renderApp();
      break;
    case "store-reset-filters":
      storeQuery = { search: "", category: "all", language: "all", type: "all", sort: storeQuery.sort };
      storeFilterOpen = false;
      renderApp();
      break;
    case "open-package": {
      const name = target.dataset.name;
      if (name) {
        storeDetail = name;
        paletteOpen = false;
        renderApp();
      }
      break;
    }
    case "install-package": {
      const name = target.dataset.name;
      if (!name) break;
      storeDetail = null;
      void installPackageFlow(name, {
        upgrade: target.dataset.upgrade === "1",
        thenRun: target.dataset.thenRun === "1",
      });
      break;
    }
    case "uninstall-package": {
      const name = target.dataset.name;
      if (!name) break;
      storeDetail = null;
      void storeAction(name, "uninstall");
      break;
    }
    case "run-package": {
      const name = target.dataset.name;
      if (!name) break;
      storeDetail = null;
      void storeAction(name, "launch");
      break;
    }
    case "open-package-source":
    case "open-package-folder": {
      const name = target.dataset.name;
      const item = name ? findStoreItem(name) : undefined;
      const path = action === "open-package-source" ? item?.sourcePath : item?.installedPath ?? item?.sourcePath;
      storeDetail = null;
      if (path) {
        void acceptPath(path);
      } else {
        showToast(t("This project has no local folder. Install it from the Store first.", "Questo progetto non ha una cartella locale. Installalo prima dallo Store."), "err");
      }
      break;
    }
    case "open-recent": {
      const id = target.dataset.id;
      if (id) {
        storeDetail = null;
        void acceptPath(id);
      }
      break;
    }
    case "remove-recent": {
      const id = target.dataset.id;
      if (id) {
        state.recents = state.recents.filter((item) => item.id !== id);
        persist();
        renderApp();
      }
      break;
    }
    case "owtoo-lang": {
      owtooExt = target.dataset.value ?? "py";
      const lang = OWTOO_LANGUAGES.find((item) => item[1] === owtooExt);
      if (lang) owtooSource = lang[2];
      owtooResult = null; renderApp(); break;
    }
    case "owtoo-translate": void runOwtoo(); break;
    case "owtoo-save": void saveOwtoo(false); break;
    case "owtoo-run": void saveOwtoo(true); break;
    case "refresh-instances":
      void refreshOwsap();
      break;
    case "owsap-logs": {
      const id = target.dataset.id;
      if (id) void loadOwsapLogs(id);
      break;
    }
    case "owsap-close-logs":
      owsapLogs = null;
      owsapLogsError = null;
      renderApp();
      break;
    case "owsap-kill":
      owsapConfirmKill = target.dataset.id ?? null;
      renderApp();
      break;
    case "owsap-kill-cancel":
      owsapConfirmKill = null;
      renderApp();
      break;
    case "owsap-kill-confirm": {
      const id = target.dataset.id;
      if (id) void killOwsap(id);
      break;
    }
    case "clear-activity":
      state.activity = [];
      persist();
      renderApp();
      break;
    case "palette-go": {
      const kind = target.dataset.kind;
      const value = target.dataset.value ?? "";
      paletteOpen = false;
      if (kind === "nav") void navigate(value as View);
      else if (kind === "open-package") {
        storeDetail = value;
        renderApp();
      } else if (kind === "open-project") {
        void acceptPath(value);
      } else if (kind === "do") {
        if (value === "open-new-project") {
          newProject = { ...newProject, open: true, error: null, busy: false };
          renderApp();
        } else if (value === "choose-folder") void openPicker("workspace");
        else if (value === "run-doctor") void runDoctor();
        else if (value === "toggle-theme") toggleTheme();
      }
      break;
    }
    default:
      break;
  }
}

function handleChange(event: Event): void {
  const el = event.target as HTMLInputElement | HTMLSelectElement | null;
  if (!el) return;
  if (argsForm && el.dataset.argName) {
    argsForm.values[el.dataset.argName] =
      el instanceof HTMLInputElement && el.type === "checkbox"
        ? String(el.checked)
        : el.value;
    return;
  }
  if (el.id === "owtoo-partial") { owtooAllowPartial = (el as HTMLInputElement).checked; return; }
  if (el.id === "owtoo-file") {
    const file = (el as HTMLInputElement).files?.[0];
    if (file) {
      const ext = file.name.split(".").pop()?.toLowerCase() ?? "";
      if (OWTOO_LANGUAGES.some((item) => item[1] === ext)) owtooExt = ext;
      void file.text().then((text) => { owtooSource = text; owtooResult = null; renderApp(); });
    }
    return;
  }
  if (el.id === "terminal-root") {
    terminalRoot = (el as HTMLInputElement).checked;
    renderApp();
    return;
  }
  if (el.id === "store-sort") {
    storeQuery.sort = el.value as StoreSort;
    renderApp();
    return;
  }
  if (el.id === "store-language") {
    storeQuery.language = el.value;
    renderApp();
    return;
  }
  if (el.id === "store-type") {
    storeQuery.type = el.value;
    renderApp();
    return;
  }
  if (el.id === "new-language") {
    newProject.language = el.value;
    return;
  }
  const setting = el.dataset?.setting;
  if (!setting) return;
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
    showToast(t("Projects folder saved", "Cartella progetti salvata"));
    void refreshProjects(false);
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
  if (!el) return;
  if (argsForm && el.dataset.argName) {
    argsForm.values[el.dataset.argName] =
      el.type === "checkbox" ? String(el.checked) : el.value;
    return;
  }
  if (el.id === "owtoo-source") owtooSource = el.value;
  if (el.id === "picker-input") picker.input = el.value;
  if (el.id === "terminal-input") terminalCommand = el.value;
  if (el.id === "new-name") {
    newProject.name = el.value;
    newProject.error = null;
  }
  if (el.id === "palette-input") {
    paletteQuery = el.value;
    const list = document.querySelector(".palette-list");
    if (list) {
      const results = paletteResults();
      list.innerHTML =
        results.length === 0
          ? `<div class="picker-empty">${icon("search")}<span>${escapeHtml(t("No results. Try fewer words.", "Nessun risultato. Prova meno parole."))}</span></div>`
          : results
              .map(
                (item) => `<button class="palette-row" data-action="palette-go" data-kind="${escapeAttr(item.action)}" data-value="${escapeAttr(item.value)}">
                  <span class="palette-icon">${icon(item.icon)}</span>
                  <span class="palette-copy"><strong>${escapeHtml(item.title)}</strong><span>${escapeHtml(item.subtitle)}</span></span>
                  ${icon("arrowRight")}
                </button>`,
              )
              .join("");
    }
  }
  if (el.id === "store-search") {
    storeQuery.search = el.value;
    const focused = document.activeElement === el;
    const pos = el.selectionStart;
    renderApp();
    if (focused) {
      const input = document.getElementById("store-search") as HTMLInputElement | null;
      if (input) {
        input.focus();
        if (pos !== null) input.setSelectionRange(pos, pos);
      }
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
  const key = event.key.toLowerCase();
  const mod = event.ctrlKey || event.metaKey;
  if (key === "escape") {
    if (paletteOpen || storeDetail || newProject.open || picker.open) {
      closeModal();
    } else if (sidebarOpen) {
      sidebarOpen = false;
      renderApp();
    }
    return;
  }
  if (mod && key === "k") {
    event.preventDefault();
    if (paletteOpen) closeModal();
    else openPalette();
    return;
  }
  if (mod && key === "n" && !state.onboardingDone) return;
  if (mod && key === "n") {
    event.preventDefault();
    newProject = { ...newProject, open: true, error: null, busy: false };
    renderApp();
    window.setTimeout(() => document.getElementById("new-name")?.focus(), 30);
    return;
  }
  if (mod && key === ",") {
    event.preventDefault();
    void navigate("settings");
    return;
  }
  if (document.activeElement?.id === "terminal-input" && key === "ArrowUp") {
    event.preventDefault();
    if (terminalHistory.length === 0) return;
    if (terminalHistoryIndex > 0) terminalHistoryIndex -= 1;
    terminalCommand = terminalHistory[terminalHistoryIndex] ?? "";
    renderApp();
    window.setTimeout(() => {
      const input = document.getElementById("terminal-input") as HTMLInputElement | null;
      if (input) { input.value = terminalCommand; input.setSelectionRange(input.value.length, input.value.length); }
    }, 0);
    return;
  }
  if (document.activeElement?.id === "terminal-input" && key === "ArrowDown") {
    event.preventDefault();
    if (terminalHistoryIndex < terminalHistory.length - 1) {
      terminalHistoryIndex += 1;
      terminalCommand = terminalHistory[terminalHistoryIndex] ?? "";
    } else {
      terminalHistoryIndex = terminalHistory.length;
      terminalCommand = "";
    }
    renderApp();
    window.setTimeout(() => {
      const input = document.getElementById("terminal-input") as HTMLInputElement | null;
      if (input) { input.value = terminalCommand; input.setSelectionRange(input.value.length, input.value.length); }
    }, 0);
    return;
  }
  if (mod && key === "enter" && document.activeElement?.id === "terminal-input") {
    event.preventDefault();
    void runTerminal();
    return;
  }
  if (paletteOpen && key === "enter") {
    const first = document.querySelector<HTMLElement>(".palette-row");
    if (first) {
      event.preventDefault();
      first.click();
    }
  }
  if (key === "enter" && (document.activeElement as HTMLElement | null)?.classList.contains("recent-row")) {
    (document.activeElement as HTMLElement).click();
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
        favorites: Array.isArray(parsed.favorites) ? parsed.favorites : [],
        activity: Array.isArray(parsed.activity) ? parsed.activity : [],
        theme: parsed.theme === "dark" ? "dark" : "light",
        language: parsed.language === "it" ? "it" : "en",
        autoUpdate: parsed.autoUpdate !== false,
        onboardingDone: parsed.onboardingDone === true,
      };
    }
  } catch {
    state = { ...DEFAULT_STATE };
  }
  setUiLang(state.language);
  applyTheme();

  onLog((event) => {
    if (event.taskId !== activeTaskId) return;
    const kind = event.stream === "stderr" ? "stderr" : "stdout";
    pushLog(activeSink, kind, event.line);
    if (event.stream === "stderr" && event.line.trim()) lastStderr.push(event.line.trim());
  });

  document.addEventListener("click", handleClick);
  document.addEventListener("change", handleChange);
  document.addEventListener("input", handleInput);
  document.addEventListener("submit", handleSubmit);
  document.addEventListener("keydown", handleKeydown);

  await refreshStatus(false);
  await refreshPackages(false);
  if (state.projectsDir) await refreshProjects(false);
  renderApp();

  if (state.autoUpdate && !state.onboardingDone && !autoUpdateStarted) {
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
