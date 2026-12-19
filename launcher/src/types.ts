export type View = "compile" | "packages" | "recents" | "terminal" | "settings";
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

export interface LauncherState {
  theme: Theme;
  language: UiLang;
  defaultLanguage: string;
  owPath: string;
  projectsDir: string;
  coloredLogs: boolean;
  autoUpdate: boolean;
  recents: RecentItem[];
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
