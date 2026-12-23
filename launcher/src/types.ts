export type View =
  | "home"
  | "store"
  | "projects"
  | "workspace"
  | "installed"
  | "environment"
  | "favorites"
  | "activity"
  | "instances"
  | "owtoo"
  | "updates"
  | "terminal"
  | "settings"
  | "help";

export type Theme = "light" | "dark";
export type UiLang = "en" | "it";

export interface RecentItem {
  id: string;
  name: string;
  path: string;
  timestamp: number;
  result: "success" | "failed";
  action: string;
}

export interface ActivityItem {
  id: string;
  timestamp: number;
  kind: "build" | "run" | "package" | "tool" | "system" | "update" | "terminal" | "project";
  title: string;
  detail: string;
  ok: boolean;
}

export interface LauncherState {
  theme: Theme;
  language: UiLang;
  defaultLanguage: string;
  owPath: string;
  projectsDir: string;
  coloredLogs: boolean;
  autoUpdate: boolean;
  recents: RecentItem[];
  favorites: string[];
  activity: ActivityItem[];
  onboardingDone: boolean;
  /** Remembered declared-argument values, by project path then name. */
  argValues?: Record<string, Record<string, string>>;
}

export interface LanguageInfo {
  language: string;
  tool: string;
  status: "found" | "missing";
  install: string;
}

export interface SystemStatus {
  platform: string;
  android: boolean;
  flatpak: boolean;
  fdroid: boolean;
  root: boolean;
  rootState: string;
  rootSuPath: string | null;
  rootDetail: string;
  owPath: string | null;
  owVersion: string | null;
  cliInstalled: boolean;
  runtime: {
    found: number;
    total: number;
    defaultLanguage: string;
    defaultInstalled: boolean;
    languages: LanguageInfo[];
  };
  framework: {
    installed: boolean;
    sourcePath: string | null;
    version: string | null;
  };
  repoPath: string | null;
}

export interface RootStatus {
  android: boolean;
  root: boolean;
  state: string;
  suPath: string | null;
  detail: string;
}

export interface DirEntry {
  name: string;
  path: string;
}

export interface DirListing {
  path: string;
  parent: string | null;
  entries: DirEntry[];
}

export interface ProjectInfo {
  path: string;
  name: string;
  kind: "app" | "project";
  language: string | null;
  entry: string | null;
  outputPath: string;
  files: string[];
  message: string | null;
}

export interface PackageInfo {
  name: string;
  version: string;
  description: string;
  language: string;
  sourcePath: string | null;
  installed: boolean;
  installedPath: string | null;
  author: string;
  kind: string;
  category: string;
  tags: string[];
  license: string;
  homepage: string;
  displayName: string;
  entry: string;
  files: string[];
  size: number;
  packageType: string;
  screenshot: string;
}

export interface StoreIndexPackage {
  name: string;
  displayName: string;
  version: string;
  description: string;
  author: string;
  language: string;
  kind: string;
  type: string;
  category: string;
  tags: string[];
  license: string;
  homepage: string;
  entry: string;
  files: string[];
  size: number;
  screenshot: string;
  sourcePath: string;
}

export interface StoreIndex {
  schema: number;
  updated: string;
  categories: string[];
  packages: StoreIndexPackage[];
}

export interface CommandResult {
  code: number;
  success: boolean;
}

export interface LogEvent {
  taskId: string;
  stream: "stdout" | "stderr";
  line: string;
}

export interface RunOwArgs {
  taskId: string;
  owPath: string;
  command: string;
  args: string[];
  cwd: string | null;
  colors: boolean;
  useRoot?: boolean;
}

export interface RunShellArgs {
  taskId: string;
  command: string;
  cwd: string | null;
  useRoot: boolean;
}

export interface RunInstallArgs {
  taskId: string;
  component: string;
  defaultLanguage: string;
  colors: boolean;
  language?: string;
}

export interface LogLine {
  kind: "cmd" | "stdout" | "stderr" | "info" | "ok" | "err";
  text: string;
}

export interface StepState {
  label: string;
  state: "pending" | "active" | "done" | "failed";
}

export interface ResultBanner {
  ok: boolean;
  title: string;
  detail: string;
}

export interface UpdateStatus {
  currentVersion: string;
  cliVersion: string | null;
  latestVersion: string | null;
  available: boolean;
  appUpdateAvailable: boolean;
  cliUpdateAvailable: boolean;
  releaseUrl: string | null;
  publishedAt: string | null;
  notes: string | null;
  assetName: string | null;
  assetUrl: string | null;
  assetSize: number | null;
  cliAssetName: string | null;
  cliAssetUrl: string | null;
  installKind: string;
  updatesDisabled: boolean;
  actionHint: string;
  message: string;
  error: string | null;
}

export interface UpdateResult {
  success: boolean;
  installedVersion: string | null;
  appUpdated: boolean;
  cliUpdated: boolean;
  frameworkUpdated: boolean;
  needsConfirmation: boolean;
  message: string;
  detail: string;
}

// OWSAP quarantine instances (registry: $OW_HOME/instances/*.json,
// default ~/.openwork/instances; listed via `ow ps` + `ow inspect --json`
// when the CLI is available, since `ow ps` has no --json mode).
export type OwsapState =
  | "starting"
  | "running"
  | "suspended"
  | "stopping"
  | "crashed"
  | "killed-limit"
  | "exited";

export interface OwsapInstance {
  id: string;
  app: string;
  appHash: string;
  pid: number;
  state: OwsapState;
  /** Unix seconds; 0 when unknown (row parsed from `ow ps` only). */
  startedUnix: number;
  exitCode: number | null;
  /** "strong" (bubblewrap) or "brokered" (not a kernel sandbox). */
  sandbox: string;
  attempts: number;
  detail: string;
}

export interface OwsapList {
  instances: OwsapInstance[];
  /** "ow" = ow ps + ow inspect --json, "registry" = read from disk. */
  source: string;
  owAvailable: boolean;
  registryPath: string;
  message: string | null;
}

export interface OwsapLogs {
  id: string;
  text: string;
  truncated: boolean;
}

export interface OwtooUnsupported { line: number; what: string }
export interface OwtooMapping { source_line: number; output_line: number; construct: string }
export interface OwtooResult {
  language: string;
  coveragePercent: number;
  totalLines: number;
  translatedLines: number;
  scaffoldingLines: number;
  unsupported: OwtooUnsupported[];
  mappings: OwtooMapping[];
  fallback: string;
  output: string;
  blocked: boolean;
}
