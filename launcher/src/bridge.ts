import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  CommandResult,
  DirListing,
  LanguageInfo,
  LogEvent,
  PackageInfo,
  ProjectInfo,
  RootStatus,
  RunInstallArgs,
  RunOwArgs,
  RunShellArgs,
  SystemStatus,
  UpdateResult,
  UpdateStatus,
} from "./types";

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type LogHandler = (event: LogEvent) => void;
let logHandlers: LogHandler[] = [];

export async function initBridge(): Promise<void> {
  if (!isTauri) return;
  try {
    await listen<LogEvent>("ow-log", (event) => {
      for (const handler of logHandlers) handler(event.payload);
    });
  } catch {
    // The event channel is optional: the screens still work without it.
  }
}

export function onLog(handler: LogHandler): () => void {
  logHandlers.push(handler);
  return () => {
    logHandlers = logHandlers.filter((item) => item !== handler);
  };
}

export async function onDragDrop(handlers: {
  enter: () => void;
  leave: () => void;
  drop: (paths: string[]) => void;
}): Promise<() => void> {
  if (!isTauri) return () => {};
  return getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload;
    if (payload.type === "enter" || payload.type === "over") {
      handlers.enter();
    } else if (payload.type === "leave") {
      handlers.leave();
    } else if (payload.type === "drop") {
      if (payload.paths.length > 0) handlers.drop(payload.paths);
    }
  });
}

// --------------------------------------------------------------- mock mode ---
// The browser preview uses the same screens with a small in-memory backend.

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

// The browser preview shows Linux Mint commands, like a Mint desktop would.
const MOCK_LANGUAGES: Array<[string, string, boolean, string]> = [
  ["Python", "python3", true, ""],
  ["JavaScript", "node", true, ""],
  ["TypeScript", "tsc (node)", false, "sudo apt install nodejs npm && sudo npm install -g typescript"],
  ["Ruby", "ruby", false, "sudo apt install ruby"],
  ["Perl", "perl", true, ""],
  ["PHP", "php", false, "sudo apt install php-cli"],
  ["Java", "java (javac)", false, "sudo apt install default-jdk"],
  ["Kotlin", "kotlinc (kotlin)", false, "see https://kotlinlang.org/docs/command-line.html"],
  ["C#", "dotnet", false, "sudo apt install dotnet-sdk-8.0"],
  ["Swift", "swift", false, "see https://swift.org/install/"],
  ["Dart", "dart", false, "see https://dart.dev/get-dart"],
  ["Go", "go", true, ""],
  ["C", "cc", true, ""],
  ["C++", "c++", true, ""],
  ["Rust", "rustc (cargo)", true, ""],
  ["Lua", "lua", false, "sudo apt install lua5.4"],
  ["R", "Rscript", false, "sudo apt install r-base-core"],
  ["Elixir", "elixir", false, "sudo apt install elixir"],
  ["Shell", "bash", true, ""],
];

const mockDirs: Record<string, string[]> = {
  "/home/demo": ["Documents", "OpenWork", "Projects"],
  "/home/demo/Documents": [],
  "/home/demo/OpenWork": ["framework", "packages", "runner", "scripts"],
  "/home/demo/OpenWork/framework": ["src"],
  "/home/demo/OpenWork/packages": ["clock", "hello", "json", "tree"],
  "/home/demo/OpenWork/packages/clock": [],
  "/home/demo/OpenWork/packages/hello": [],
  "/home/demo/OpenWork/packages/json": [],
  "/home/demo/OpenWork/packages/tree": [],
  "/home/demo/OpenWork/runner": ["src"],
  "/home/demo/OpenWork/scripts": [],
  "/home/demo/Projects": ["broken-demo", "clock-demo", "hello-demo", "json-demo", "tree-demo"],
  "/home/demo/Projects/hello-demo": ["src"],
  "/home/demo/Projects/hello-demo/src": [],
  "/home/demo/Projects/clock-demo": [],
  "/home/demo/Projects/json-demo": [],
  "/home/demo/Projects/tree-demo": [],
  "/home/demo/Projects/broken-demo": [],
};

const mockInstalled = new Set<string>(["clock"]);

function emitMock(taskId: string, stream: "stdout" | "stderr", line: string): void {
  for (const handler of logHandlers) {
    handler({ taskId, stream, line });
  }
}

async function mockStreamLines(
  taskId: string,
  lines: Array<[number, "stdout" | "stderr", string]>,
): Promise<void> {
  for (const [delay, stream, line] of lines) {
    await sleep(delay);
    emitMock(taskId, stream, line);
  }
}

function mockLoadState(): Promise<string> {
  return Promise.resolve(localStorage.getItem("openwork-launcher-state") ?? "");
}

function mockSaveState(state: string): Promise<void> {
  localStorage.setItem("openwork-launcher-state", state);
  return Promise.resolve();
}

function mockSystemStatus(defaultLanguage: string): Promise<SystemStatus> {
  const languages: LanguageInfo[] = MOCK_LANGUAGES.map(([language, tool, found, install]) => ({
    language,
    tool,
    status: found ? "found" : "missing",
    install,
  }));
  const found = languages.filter((item) => item.status === "found").length;
  const wanted = defaultLanguage === "csharp" ? "c#" : defaultLanguage === "cpp" ? "c++" : defaultLanguage;
  const defaultInstalled = languages.some(
    (item) => item.language.toLowerCase() === wanted && item.status === "found",
  );
  return Promise.resolve({
    platform: "linux",
    android: false,
    flatpak: false,
    fdroid: false,
    root: true,
    rootState: "not-needed",
    rootSuPath: null,
    rootDetail: "Root is not needed on this system.",
    owPath: "/home/demo/.local/bin/ow",
    owVersion: "ow 0.0.3 (build 1)",
    cliInstalled: true,
    runtime: {
      found,
      total: languages.length,
      defaultLanguage,
      defaultInstalled,
      languages,
    },
    framework: {
      installed: true,
      sourcePath: "/home/demo/OpenWork/framework",
      version: "0.0.3",
    },
    repoPath: "/home/demo/OpenWork",
  });
}

function mockListDirs(path: string): Promise<DirListing> {
  const start = path.trim() || "/home/demo";
  const entries = mockDirs[start];
  if (!entries) {
    return Promise.reject(`Not a folder: ${start}`);
  }
  const parent = start === "/" ? null : start.slice(0, start.lastIndexOf("/")) || "/";
  return Promise.resolve({
    path: start,
    parent,
    entries: entries.map((name) => ({ name, path: `${start}/${name}` })),
  });
}

function mockInspectProject(path: string): Promise<ProjectInfo> {
  const trimmed = path.trim();
  if (trimmed.includes("broken")) {
    return Promise.reject(
      "No OpenWork app or supported source files were found in this folder.",
    );
  }
  if (trimmed.endsWith(".ow")) {
    return Promise.resolve({
      path: trimmed,
      name: trimmed.split("/").pop() ?? "app.ow",
      kind: "app",
      language: "OpenWork",
      entry: trimmed,
      outputPath: trimmed,
      files: [trimmed.split("/").pop() ?? "app.ow"],
      message: null,
    });
  }
  const name = trimmed.split("/").filter(Boolean).pop() ?? "project";
  const isPackageHello = trimmed.endsWith("/packages/hello");
  const language = isPackageHello
    ? "OpenWork"
    : name.includes("clock") || name.includes("json") || name.includes("tree")
      ? "Shell"
      : "Python";
  if (language === "OpenWork") {
    const entry = `${trimmed}/hello.ow`;
    return Promise.resolve({
      path: trimmed,
      name,
      kind: "app",
      language: "OpenWork",
      entry,
      outputPath: entry,
      files: ["hello.ow", "package.toml"],
      message: null,
    });
  }
  return Promise.resolve({
    path: trimmed,
    name,
    kind: "project",
    language,
    entry: null,
    outputPath: `/home/demo/.local/share/openwork-launcher/builds/${name}/${name}.ow`,
    files: language === "Shell" ? ["clock.sh", "package.toml"] : ["main.py", "data.txt"],
    message: null,
  });
}

function mockListPackages(): Promise<PackageInfo[]> {
  const base = "/home/demo/OpenWork/packages";
  const catalog: Array<[string, string, string, string]> = [
    ["hello", "1.0.0", "Print a greeting from an OpenWork package.", "OpenWork"],
    ["clock", "1.0.0", "Print the current date and time.", "Shell"],
    ["json", "1.0.0", "Pretty-print a JSON file or stdin.", "Shell"],
    ["tree", "1.0.0", "Print the folder tree, skipping hidden folders.", "Shell"],
  ];
  return Promise.resolve(
    catalog.map(([name, version, description, language]) => ({
      name,
      version,
      description,
      language,
      sourcePath: `${base}/${name}`,
      installed: mockInstalled.has(name),
      installedPath: mockInstalled.has(name)
        ? `/home/demo/.openwork/packages/${name}`
        : null,
    })),
  );
}

async function mockRunOw(args: RunOwArgs): Promise<CommandResult> {
  const failed =
    args.args.some((value) => value.includes("broken")) ||
    (args.cwd ?? "").includes("broken");
  if (failed) {
    await mockStreamLines(args.taskId, [
      [120, "stdout", "Scanning project..."],
      [160, "stderr", "ow: compile: this folder has no supported sources"],
      [140, "stderr", "ow: compile: expected main.py, main.c or another supported file"],
    ]);
    return { code: 1, success: false };
  }
  if (args.command === "compile") {
    await mockStreamLines(args.taskId, [
      [140, "stdout", "Scanning project files..."],
      [180, "stdout", "Language: Python"],
      [160, "stdout", "Created demo.ow"],
      [140, "stdout", "Created certificate.json"],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "check") {
    await mockStreamLines(args.taskId, [
      [120, "stdout", "Checking syntax and names..."],
      [160, "stdout", args.colors ? "\u001b[32mOK\u001b[0m " + args.args[0] : "OK " + args.args[0]],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "verify") {
    await mockStreamLines(args.taskId, [
      [140, "stdout", "Reading certificate.json..."],
      [160, "stdout", "OK matches its certificate (sha256 9f3a...c1d2)"],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "run") {
    await mockStreamLines(args.taskId, [
      [160, "stdout", "Hello from OpenWork!"],
      [120, "stdout", "hello from data.txt"],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "install") {
    const name = args.args[0] ?? "package";
    await mockStreamLines(args.taskId, [
      [160, "stdout", `fetching manifest for \`${name}\`...`],
      [200, "stdout", `downloading \`${name}\`...`],
      [200, "stdout", `installed \`${name}\` 1.0.0 to /home/demo/.openwork/packages/${name}`],
      [200, "stdout", `running \`${name}\`...`],
      [160, "stdout", "Done."],
    ]);
    mockInstalled.add(name);
    return { code: 0, success: true };
  }
  await mockStreamLines(args.taskId, [[120, "stdout", "ok"]]);
  return { code: 0, success: true };
}

async function mockRunInstall(args: RunInstallArgs): Promise<CommandResult> {
  if (args.component === "cli") {
    await mockStreamLines(args.taskId, [
      [200, "stdout", "Building the release runner..."],
      [400, "stdout", "Compiling openwork-framework v0.0.3"],
      [400, "stdout", "Compiling openwork-runner v0.0.3"],
      [300, "stdout", "Installed /home/demo/.local/bin/ow"],
    ]);
    return { code: 0, success: true };
  }
  if (args.component === "runtime") {
    await mockStreamLines(args.taskId, [
      [200, "stdout", `Preparing the runtime for ${args.defaultLanguage}...`],
      [400, "stdout", "Reading package lists... Done"],
      [300, "stdout", "Tool installed."],
    ]);
    return { code: 0, success: true };
  }
  await mockStreamLines(args.taskId, [
    [200, "stdout", "Compiling openwork-framework v0.0.3"],
    [400, "stdout", "Finished release profile"],
  ]);
  return { code: 0, success: true };
}


function mockCheckUpdates(): Promise<UpdateStatus> {
  return Promise.resolve({
    currentVersion: "0.0.3",
    cliVersion: "0.0.3",
    latestVersion: "0.0.3",
    available: false,
    appUpdateAvailable: false,
    cliUpdateAvailable: false,
    releaseUrl: "https://github.com/ciao22king/OpenWork/releases/tag/v0.0.3",
    publishedAt: "2026-12-19T10:00:00Z",
    notes: "Automatic updates and exact package install hints.",
    assetName: null,
    assetUrl: null,
    assetSize: null,
    cliAssetName: "ow-linux-x64",
    cliAssetUrl: null,
    installKind: "deb",
    actionHint: "The new .deb package is downloaded and installed. Linux Mint may ask for your password.",
    message: "OpenWork is up to date.",
    error: null,
  });
}

async function mockInstallUpdate(taskId: string): Promise<UpdateResult> {
  await mockStreamLines(taskId, [
    [120, "stdout", "Checking the latest release..."],
    [180, "stdout", "Downloading OpenWork Launcher update..."],
    [200, "stdout", "OpenWork is already up to date."],
  ]);
  return {
    success: true,
    installedVersion: "0.0.3",
    appUpdated: false,
    cliUpdated: false,
    frameworkUpdated: false,
    needsConfirmation: false,
    message: "OpenWork is up to date.",
    detail: "Version 0.0.3 is the latest release.",
  };
}
export const api = {
  loadState(): Promise<string> {
    return isTauri ? invoke<string>("load_state") : mockLoadState();
  },
  saveState(state: string): Promise<void> {
    return isTauri ? invoke<void>("save_state", { state }) : mockSaveState(state);
  },
  checkRoot(): Promise<RootStatus> {
    return isTauri
      ? invoke<RootStatus>("check_root")
      : Promise.resolve({
          android: false,
          root: true,
          state: "not-needed",
          suPath: null,
          detail: "Root is not needed on this system.",
        });
  },
  requestRoot(): Promise<RootStatus> {
    return isTauri
      ? invoke<RootStatus>("request_root")
      : Promise.resolve({
          android: false,
          root: true,
          state: "not-needed",
          suPath: null,
          detail: "Root is not needed on this system.",
        });
  },
  systemStatus(owPath: string, defaultLanguage: string): Promise<SystemStatus> {
    return isTauri
      ? invoke<SystemStatus>("system_status", { owPath, defaultLanguage })
      : mockSystemStatus(defaultLanguage);
  },
  listDirs(path: string): Promise<DirListing> {
    return isTauri ? invoke<DirListing>("list_dirs", { path }) : mockListDirs(path);
  },
  inspectProject(path: string): Promise<ProjectInfo> {
    return isTauri
      ? invoke<ProjectInfo>("inspect_project", { path })
      : mockInspectProject(path);
  },
  listPackages(): Promise<PackageInfo[]> {
    return isTauri ? invoke<PackageInfo[]>("list_packages") : mockListPackages();
  },
  runOw(args: RunOwArgs): Promise<CommandResult> {
    if (!isTauri) return mockRunOw(args);
    return invoke<CommandResult>("run_ow", {
      taskId: args.taskId,
      owPath: args.owPath,
      command: args.command,
      args: args.args,
      cwd: args.cwd,
      colors: args.colors,
      useRoot: Boolean(args.useRoot),
    });
  },
  runShell(args: RunShellArgs): Promise<CommandResult> {
    if (!isTauri) {
      return mockStreamLines(args.taskId, [
        [120, "stdout", `$ ${args.command}`],
        [160, "stdout", "OpenWork demo shell: command finished."],
      ]).then(() => ({ code: 0, success: true }));
    }
    return invoke<CommandResult>("run_shell", {
      taskId: args.taskId,
      command: args.command,
      cwd: args.cwd,
      useRoot: args.useRoot,
    });
  },
  runInstall(args: RunInstallArgs): Promise<CommandResult> {
    if (!isTauri) return mockRunInstall(args);
    return invoke<CommandResult>("run_install", {
      taskId: args.taskId,
      component: args.component,
      defaultLanguage: args.defaultLanguage,
      colors: args.colors,
    });
  },
  checkUpdates(): Promise<UpdateStatus> {
    return isTauri ? invoke<UpdateStatus>("check_updates") : mockCheckUpdates();
  },
  installUpdate(taskId: string): Promise<UpdateResult> {
    return isTauri
      ? invoke<UpdateResult>("install_update", { taskId })
      : mockInstallUpdate(taskId);
  },
};
