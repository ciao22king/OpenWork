import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  CommandResult,
  DirListing,
  LanguageInfo,
  LogEvent,
  OwsapInstance,
  OwsapList,
  OwsapLogs,
  OwtooResult,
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
  "/home/demo/OpenWork/packages": [
    "chiptune",
    "clock",
    "csv-insights",
    "flashcards",
    "fractal",
    "hello",
    "json",
    "maze",
    "pixel-board",
    "rust-gui",
    "snippet-vault",
    "textkit",
    "tree",
  ],
  "/home/demo/OpenWork/runner": ["src"],
  "/home/demo/OpenWork/scripts": [],
  "/home/demo/Projects": ["broken-demo", "clock-demo", "hello-demo", "maze-demo", "note-board"],
  "/home/demo/Projects/hello-demo": ["src"],
  "/home/demo/Projects/hello-demo/src": [],
  "/home/demo/Projects/clock-demo": [],
  "/home/demo/Projects/maze-demo": ["maze.py"],
  "/home/demo/Projects/note-board": ["src", "README.md"],
  "/home/demo/Projects/broken-demo": [],
};

const mockInstalled = new Set<string>(["clock", "hello"]);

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
    owVersion: "ow 0.1.1 (build 1)",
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
      version: "0.1.1",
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
    entries: entries.filter((name) => !name.includes(".")).map((name) => ({ name, path: `${start}/${name}` })),
  });
}

function mockInspectProject(path: string): Promise<ProjectInfo> {
  const trimmed = path.trim();
  if (trimmed.includes("broken")) {
    return Promise.reject(
      "No OpenWork app or supported source files were found in this folder. Add main.py, main.c or another supported file, or pick another folder.",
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
      : name.includes("maze")
        ? "Python"
        : name.includes("note-board")
          ? "TypeScript"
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

function mockListProjects(dir: string, projectsDir: string): Promise<ProjectInfo[]> {
  const root = (dir || projectsDir || "/home/demo/Projects").replace(/\/$/, "");
  const names = mockDirs[root] ?? [];
  return Promise.all(
    names.map((name) =>
      mockInspectProject(`${root}/${name}`).catch(() => null),
    ),
  ).then((items) => items.filter((item): item is ProjectInfo => item !== null));
}

interface MockPackageSeed {
  name: string;
  displayName: string;
  version: string;
  description: string;
  language: string;
  category: string;
  type: string;
  kind: string;
  tags: string[];
  entry: string;
  files: string[];
  size: number;
  author?: string;
}

const MOCK_CATALOG: MockPackageSeed[] = [
  {
    name: "hello",
    displayName: "Hello OpenWork",
    version: "1.1.0",
    description: "Print a greeting from an OpenWork package.",
    language: "OpenWork",
    category: "Demo",
    type: "demo",
    kind: "cli",
    tags: ["starter", "openwork", "demo"],
    entry: "hello.ow",
    files: ["hello.ow"],
    size: 37,
  },
  {
    name: "clock",
    displayName: "Clock",
    version: "1.0.0",
    description: "Print the current date and time.",
    language: "Shell",
    category: "Utilities",
    type: "cli",
    kind: "cli",
    tags: ["time", "date", "shell"],
    entry: "clock.sh",
    files: ["clock.sh"],
    size: 49,
  },
  {
    name: "json",
    displayName: "JSON Pretty",
    version: "1.0.0",
    description: "Pretty-print a JSON file or stdin.",
    language: "Shell",
    category: "Development",
    type: "cli",
    kind: "cli",
    tags: ["json", "format", "shell"],
    entry: "json.sh",
    files: ["json.sh"],
    size: 577,
  },
  {
    name: "tree",
    displayName: "Folder Tree",
    version: "1.0.0",
    description: "Print the folder tree, skipping hidden folders.",
    language: "Shell",
    category: "Utilities",
    type: "cli",
    kind: "cli",
    tags: ["files", "folders", "shell"],
    entry: "tree.sh",
    files: ["tree.sh"],
    size: 74,
  },
  {
    name: "rust-gui",
    displayName: "OpenWork Atelier",
    version: "1.0.0",
    description: "OpenWork Atelier: a native Rust paint window with the OpenWork palette.",
    language: "Rust",
    category: "Graphics",
    type: "gui",
    kind: "gui",
    tags: ["paint", "gui", "rust", "atelier"],
    entry: "src/main.rs",
    files: ["Cargo.toml", "Cargo.lock", "README.md", "src/main.rs"],
    size: 48015,
  },
  {
    name: "maze",
    displayName: "Maze Runner",
    version: "1.0.0",
    description: "Generate a random maze with a depth-first carver, then solve it with breadth-first search.",
    language: "Python",
    category: "Games",
    type: "cli",
    kind: "cli",
    tags: ["game", "puzzle", "maze", "algorithm"],
    entry: "run.sh",
    files: ["run.sh", "maze.py", "README.md"],
    size: 3504,
  },
  {
    name: "csv-insights",
    displayName: "CSV Insights",
    version: "1.0.0",
    description: "Profile a CSV file: column types, ranges, averages, top values and a clean summary report.",
    language: "Python",
    category: "Utilities",
    type: "cli",
    kind: "cli",
    tags: ["csv", "data", "report", "table"],
    entry: "run.sh",
    files: ["run.sh", "csv_insights.py", "sample.csv", "README.md"],
    size: 3094,
  },
  {
    name: "chiptune",
    displayName: "Chiptune Forge",
    version: "1.0.0",
    description: "Synthesize a looping 8-bit melody into a WAV file with square waves and envelopes.",
    language: "Python",
    category: "Music",
    type: "cli",
    kind: "cli",
    tags: ["music", "wav", "synth", "8-bit"],
    entry: "run.sh",
    files: ["run.sh", "chiptune.py", "README.md"],
    size: 3140,
  },
  {
    name: "flashcards",
    displayName: "Flashcards",
    version: "1.0.0",
    description: "Study a deck of programming flashcards with shuffle mode, scoring and a final report.",
    language: "Python",
    category: "Education",
    type: "cli",
    kind: "cli",
    tags: ["study", "quiz", "learn", "cards"],
    entry: "run.sh",
    files: ["run.sh", "flashcards.py", "cards.json", "README.md"],
    size: 3018,
  },
  {
    name: "snippet-vault",
    displayName: "Snippet Vault",
    version: "1.0.0",
    description: "Save, search and print reusable code snippets in a local JSON vault.",
    language: "Python",
    category: "Development",
    type: "cli",
    kind: "cli",
    tags: ["snippets", "developer", "notes", "search"],
    entry: "run.sh",
    files: ["run.sh", "snippet_vault.py", "README.md"],
    size: 5587,
  },
  {
    name: "fractal",
    displayName: "Fractal Sketch",
    version: "1.0.0",
    description: "Render the Mandelbrot set as ASCII art in the terminal with zoom and palette options.",
    language: "Python",
    category: "Graphics",
    type: "cli",
    kind: "cli",
    tags: ["fractal", "art", "math", "ascii"],
    entry: "run.sh",
    files: ["run.sh", "fractal.py", "README.md"],
    size: 2583,
  },
  {
    name: "textkit",
    displayName: "TextKit Library",
    version: "1.0.0",
    description: "A small reusable Python text-analysis library with word counts, slugs, reading time and a demo.",
    language: "Python",
    category: "Development",
    type: "library",
    kind: "cli",
    tags: ["library", "python", "text", "words"],
    entry: "run.sh",
    files: ["run.sh", "textkit.py", "demo.py", "README.md"],
    size: 2617,
  },
  {
    name: "pixel-board",
    displayName: "Pixel Board",
    version: "1.0.0",
    description: "A local web canvas served by Node: draw with the OpenWork palette, undo and save a PNG.",
    language: "JavaScript",
    category: "Graphics",
    type: "web",
    kind: "cli",
    tags: ["web", "canvas", "draw", "node"],
    entry: "run.sh",
    files: ["run.sh", "server.js", "README.md"],
    size: 5388,
  },
];

function mockListPackages(): Promise<PackageInfo[]> {
  const base = "/home/demo/OpenWork/packages";
  return Promise.resolve(
    MOCK_CATALOG.map((item) => ({
      ...item,
      packageType: item.type,
      author: item.author ?? "OpenWork",
      license: "Apache-2.0",
      homepage: "https://github.com/ciao22king/OpenWork",
      screenshot: `store/screenshots/${item.name}.svg`,
      sourcePath: `${base}/${item.name}`,
      installed: mockInstalled.has(item.name),
      installedPath: mockInstalled.has(item.name) ? `/home/demo/.openwork/packages/${item.name}` : null,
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
  if (args.command === "new") {
    const target = args.args[0] ?? "project";
    await mockStreamLines(args.taskId, [
      [140, "stdout", `Creating ${target}...`],
      [160, "stdout", "Project files written."],
      [140, "stdout", `Next: open ${target} and press Build.`],
    ]);
    return { code: 0, success: true };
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
  if (args.command === "info") {
    await mockStreamLines(args.taskId, [
      [140, "stdout", `name: ${args.args[0] ?? "demo.ow"}`],
      [140, "stdout", "language: Python"],
      [140, "stdout", "sha256: 9f3a...c1d2"],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "fmt") {
    await mockStreamLines(args.taskId, [[120, "stdout", "Formatted."]]);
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
    const upgrade = args.args[0] === "--upgrade";
    const name = upgrade ? args.args[1] ?? "package" : args.args[0] ?? "package";
    await mockStreamLines(args.taskId, [
      [160, "stdout", `fetching manifest for \`${name}\`...`],
      [200, "stdout", `downloading \`${name}\`...`],
      [200, "stdout", `installed \`${name}\` to /home/demo/.openwork/packages/${name}`],
      [160, "stdout", "Done."],
    ]);
    mockInstalled.add(name);
    return { code: 0, success: true };
  }
  if (args.command === "uninstall") {
    const name = args.args[0] ?? "package";
    mockInstalled.delete(name);
    await mockStreamLines(args.taskId, [
      [160, "stdout", `removing \`${name}\`...`],
      [160, "stdout", `removed \`${name}\`.`],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "launch") {
    const name = args.args[0] ?? "package";
    await mockStreamLines(args.taskId, [
      [160, "stdout", `running \`${name}\`...`],
      [200, "stdout", "Done."],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "doctor") {
    await mockStreamLines(args.taskId, [
      [140, "stdout", "OpenWork doctor"],
      [160, "stdout", "OK   Python    python3"],
      [160, "stdout", "OK   JavaScript node"],
      [160, "stdout", "MISS Ruby     sudo apt install ruby"],
      [160, "stdout", "17 tools found, 2 missing."],
    ]);
    return { code: 0, success: true };
  }
  if (args.command === "register") {
    await mockStreamLines(args.taskId, [[160, "stdout", "Registered .ow file association."]]);
    return { code: 0, success: true };
  }
  if (args.command === "update-check") {
    await mockStreamLines(args.taskId, [[160, "stdout", "OpenWork is up to date (0.1.1)."]]);
    return { code: 0, success: true };
  }
  if (args.command === "clean") {
    await mockStreamLines(args.taskId, [[160, "stdout", "No stale build folders."]]);
    return { code: 0, success: true };
  }
  await mockStreamLines(args.taskId, [[120, "stdout", "ok"]]);
  return { code: 0, success: true };
}

async function mockRunInstall(args: RunInstallArgs): Promise<CommandResult> {
  if (args.component === "cli") {
    await mockStreamLines(args.taskId, [
      [200, "stdout", "Building the release runner..."],
      [400, "stdout", "Compiling openwork-framework v0.1.1"],
      [400, "stdout", "Compiling openwork-runner v0.1.1"],
      [300, "stdout", "Installed /home/demo/.local/bin/ow"],
    ]);
    return { code: 0, success: true };
  }
  const language = args.language ?? args.defaultLanguage;
  if (args.component === "runtime") {
    await mockStreamLines(args.taskId, [
      [200, "stdout", `Preparing the runtime for ${language}...`],
      [400, "stdout", "Reading package lists... Done"],
      [300, "stdout", "Tool installed."],
    ]);
    return { code: 0, success: true };
  }
  await mockStreamLines(args.taskId, [
    [200, "stdout", "Compiling openwork-framework v0.1.1"],
    [400, "stdout", "Finished release profile"],
  ]);
  return { code: 0, success: true };
}

function mockCheckUpdates(): Promise<UpdateStatus> {
  return Promise.resolve({
    currentVersion: "0.1.1",
    cliVersion: "0.1.1",
    latestVersion: "0.1.1",
    available: false,
    appUpdateAvailable: false,
    cliUpdateAvailable: false,
    releaseUrl: "https://github.com/ciao22king/OpenWork/releases/tag/v0.1.1",
    publishedAt: "2026-12-19T10:00:00Z",
    notes: "Automatic updates and exact package install hints.",
    assetName: null,
    assetUrl: null,
    assetSize: null,
    cliAssetName: "ow-linux-x64",
    cliAssetUrl: null,
    installKind: "deb",
    updatesDisabled: false,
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
    installedVersion: "0.1.1",
    appUpdated: false,
    cliUpdated: false,
    frameworkUpdated: false,
    needsConfirmation: false,
    message: "OpenWork is up to date.",
    detail: "Version 0.1.1 is the latest release.",
  };
}


// ------------------------------------------------------------- OWSAP mock ---
// Web-preview instances so the quarantine screen is explorable without
// Tauri. Kill/logs mutate this in-memory list only.

const mockOwsap: OwsapInstance[] = [
  {
    id: "ow-4211-902104337",
    app: "/home/demo/Projects/hello-demo/hello.ow",
    appHash: "fnv1a:9f3ac1d200000001:37",
    pid: 4211,
    state: "running",
    startedUnix: Math.floor(Date.now() / 1000) - 184,
    exitCode: null,
    sandbox: "strong",
    attempts: 1,
    detail: "bubblewrap probe passed",
  },
  {
    id: "ow-3980-551209812",
    app: "/home/demo/Downloads/untrusted.ow",
    appHash: "fnv1a:51be77aa00000002:512",
    pid: 0,
    state: "exited",
    startedUnix: Math.floor(Date.now() / 1000) - 5400,
    exitCode: 0,
    sandbox: "brokered",
    attempts: 2,
    detail: "bwrap not found; brokered fallback",
  },
];

const OWSAP_ID = /^ow-[A-Za-z0-9_-]{1,124}$/;

function mockOwsapList(): Promise<OwsapList> {
  return Promise.resolve({
    instances: mockOwsap.map((item) => ({ ...item })),
    source: "ow",
    owAvailable: true,
    registryPath: "/home/demo/.openwork/instances",
    message: null,
  });
}

function mockOwsapKill(id: string): Promise<string> {
  if (!OWSAP_ID.test(id)) return Promise.reject("Invalid OWSAP instance id.");
  const item = mockOwsap.find((entry) => entry.id === id);
  if (!item) return Promise.reject(`No OWSAP instance \`${id}\`; try \`ow ps\`.`);
  item.state = "exited";
  item.pid = 0;
  item.exitCode = null;
  return Promise.resolve(`stopped instance ${id}`);
}

function mockOwsapLogs(id: string): Promise<OwsapLogs> {
  if (!OWSAP_ID.test(id)) return Promise.reject("Invalid OWSAP instance id.");
  const item = mockOwsap.find((entry) => entry.id === id);
  if (!item) return Promise.reject(`No logs for instance \`${id}\`; try \`ow ps\`.`);
  return Promise.resolve({
    id,
    text:
      item.sandbox === "strong"
        ? "owsap: strong sandbox ready (bubblewrap)\nhello from quarantine\n"
        : "owsap: brokered worker (not a kernel sandbox)\ndone\n",
    truncated: false,
  });
}


function mockOwtoo(extension: string, source: string): Promise<OwtooResult> {
  const lines = source.split("\n").filter((line) => line.trim());
  const output = lines.map((line) => line.replace(/^print\((.*)\)$/, "print $1").replace(/^console\.log\((.*)\);?$/, "print $1")).join("\n") + "\n";
  return sleep(250).then(() => ({
    language: extension, coveragePercent: 100, totalLines: lines.length,
    translatedLines: lines.length, scaffoldingLines: 0, unsupported: [],
    mappings: lines.map((_, i) => ({ source_line: i + 1, output_line: i + 1, construct: "statement" })),
    fallback: "Web preview is simulated; the desktop app runs ow translate.",
    output, blocked: false,
  }));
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
  listProjects(dir: string, projectsDir: string): Promise<ProjectInfo[]> {
    return isTauri
      ? invoke<ProjectInfo[]>("list_projects", { dir, projectsDir })
      : mockListProjects(dir, projectsDir);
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
      language: args.language ?? null,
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
  // OWSAP: dedicated Tauri commands with validated ids; the frontend
  // never builds shell lines for ps/inspect/kill/logs.
  owsapList(owPath: string): Promise<OwsapList> {
    return isTauri ? invoke<OwsapList>("owsap_list", { owPath }) : mockOwsapList();
  },
  owsapKill(owPath: string, id: string): Promise<string> {
    return isTauri ? invoke<string>("owsap_kill", { owPath, id }) : mockOwsapKill(id);
  },
  owsapLogs(owPath: string, id: string): Promise<OwsapLogs> {
    return isTauri ? invoke<OwsapLogs>("owsap_logs", { owPath, id }) : mockOwsapLogs(id);
  },
  owtooTranslate(owPath: string, extension: string, source: string, allowPartial: boolean): Promise<OwtooResult> {
    return isTauri
      ? invoke<OwtooResult>("owtoo_translate", { owPath, extension, source, allowPartial })
      : mockOwtoo(extension, source);
  },
  owtooSave(path: string, content: string): Promise<string> {
    if (!isTauri) {
      const url = URL.createObjectURL(new Blob([content], { type: "text/plain" }));
      const a = document.createElement("a"); a.href = url; a.download = path.split(/[\/]/).pop() || "translated.ow"; a.click();
      URL.revokeObjectURL(url); return Promise.resolve(path);
    }
    return invoke<string>("owtoo_save", { path, content });
  },
  owtooRunQuarantine(owPath: string, path: string): Promise<string> {
    return isTauri
      ? invoke<string>("owtoo_run_quarantine", { owPath, path })
      : sleep(250).then(() => "hello from quarantine (simulated preview)\n");
  },
};
