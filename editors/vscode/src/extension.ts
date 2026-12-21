import * as vscode from "vscode";
import { execFile } from "child_process";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import { BUILTINS, KEYWORDS, builtinByName, signatureParams } from "./builtins";
import { hasUnplacedError, parseOwCheckOutput } from "./errors";
import { LspClient } from "./lspClient";
import {
  ExampleFile,
  NEW_FILE_TEMPLATE,
  OwStatus,
  SidebarItem,
  buildActionItems,
  buildExampleItems,
  buildProjectItems,
  parseVersion,
} from "./sidebar";

const LANGUAGE = "openwork";
const INSTALL_URL = "https://github.com/ciao22king/OpenWork/blob/main/docs/install.md";

let diagnostics: vscode.DiagnosticCollection;
let output: vscode.OutputChannel;
let terminal: vscode.Terminal | undefined;
let warnedMissingOw = false;
/** Files each checked entry last reported problems in, so they can clear. */
const reportedByEntry = new Map<string, Set<string>>();

/** The `ow lsp` client, when the language server is enabled and up.
 * Providers ask it first and fall back to the built-in tables and
 * `ow check` when it is absent (missing or old ow). */
let lsp: LspClient | undefined;
let lspStarting: Promise<void> | undefined;
const lspVersions = new Map<string, number>();
const lspChangeTimers = new Map<string, ReturnType<typeof setTimeout>>();

function lspReady(): boolean {
  return lsp !== undefined && lsp.ready;
}

interface LspRange {
  start: { line: number; character: number };
  end: { line: number; character: number };
}

function toVsRange(range: LspRange): vscode.Range {
  return new vscode.Range(
    range.start.line,
    range.start.character,
    range.end.line,
    range.end.character,
  );
}

function lspParams(document: vscode.TextDocument, position?: vscode.Position): unknown {
  return {
    textDocument: { uri: document.uri.toString() },
    ...(position
      ? { position: { line: position.line, character: position.character } }
      : {}),
  };
}

async function lspRequest(
  method: string,
  document: vscode.TextDocument,
  position?: vscode.Position,
): Promise<unknown> {
  if (!lspReady() || !lsp) {
    return undefined;
  }
  try {
    return await lsp.request(method, lspParams(document, position));
  } catch {
    return undefined;
  }
}

function lspDidOpen(document: vscode.TextDocument): void {
  if (!lspReady() || !lsp || !isOwDocument(document)) {
    return;
  }
  const uri = document.uri.toString();
  const version = (lspVersions.get(uri) ?? 0) + 1;
  lspVersions.set(uri, version);
  lsp.notify("textDocument/didOpen", {
    textDocument: {
      uri,
      languageId: LANGUAGE,
      version,
      text: document.getText(),
    },
  });
}

function lspDidChange(document: vscode.TextDocument): void {
  if (!lspReady() || !lsp || !isOwDocument(document)) {
    return;
  }
  const uri = document.uri.toString();
  const existing = lspChangeTimers.get(uri);
  if (existing) {
    clearTimeout(existing);
  }
  lspChangeTimers.set(
    uri,
    setTimeout(() => {
      lspChangeTimers.delete(uri);
      if (!lspReady() || !lsp) {
        return;
      }
      const version = (lspVersions.get(uri) ?? 0) + 1;
      lspVersions.set(uri, version);
      lsp.notify("textDocument/didChange", {
        textDocument: { uri, version },
        contentChanges: [{ text: document.getText() }],
      });
    }, 300),
  );
}

async function startLsp(): Promise<void> {
  if (!config().get<boolean>("useLanguageServer", true) || lspStarting) {
    return lspStarting;
  }
  const client = new LspClient(owPath(), workspaceCwd(), (line) =>
    output.appendLine(line),
  );
  lsp = client;
  client.onNotification((method, params) => {
    if (method !== "textDocument/publishDiagnostics") {
      return;
    }
    const published = params as {
      uri: string;
      diagnostics: { range: LspRange; severity?: number; source?: string; message: string }[];
    };
    const list = published.diagnostics.map((entry) => {
      const diagnostic = new vscode.Diagnostic(
        toVsRange(entry.range),
        entry.message,
        entry.severity === 2
          ? vscode.DiagnosticSeverity.Warning
          : vscode.DiagnosticSeverity.Error,
      );
      diagnostic.source = entry.source ?? "ow";
      return diagnostic;
    });
    diagnostics.set(vscode.Uri.parse(published.uri), list);
  });
  client.onExit(() => {
    if (lsp === client) {
      lsp = undefined;
    }
  });
  const root = vscode.workspace.workspaceFolders?.[0]?.uri.toString();
  lspStarting = client
    .start(root)
    .then(() => {
      for (const document of vscode.workspace.textDocuments) {
        lspDidOpen(document);
      }
    })
    .catch((error: Error) => {
      output.appendLine(
        `OpenWork: language server unavailable (${error.message}); using built-in providers.`,
      );
      if (lsp === client) {
        lsp = undefined;
      }
    })
    .finally(() => {
      lspStarting = undefined;
    });
  return lspStarting;
}

async function stopLsp(): Promise<void> {
  const client = lsp;
  lsp = undefined;
  await client?.dispose();
}

function config(): vscode.WorkspaceConfiguration {
  return vscode.workspace.getConfiguration("openwork");
}

function owPath(): string {
  const value = config().get<string>("owPath", "ow").trim();
  return value.length > 0 ? value : "ow";
}

function isOwDocument(document: vscode.TextDocument): boolean {
  return document.languageId === LANGUAGE && document.uri.scheme === "file";
}

function workspaceCwd(uri?: vscode.Uri): string | undefined {
  if (uri) {
    const folder = vscode.workspace.getWorkspaceFolder(uri);
    if (folder) {
      return folder.uri.fsPath;
    }
    return path.dirname(uri.fsPath);
  }
  return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
}

function quoteForShell(value: string): string {
  if (process.platform === "win32") {
    return `"${value.replace(/"/g, '\\"')}"`;
  }
  return `'${value.replace(/'/g, `'\\''`)}'`;
}

function runInTerminal(args: string[], cwd: string | undefined): void {
  if (!terminal || terminal.exitStatus !== undefined) {
    terminal = vscode.window.createTerminal({ name: "OpenWork", cwd });
  }
  terminal.show(true);
  const command = [owPath(), ...args].map(quoteForShell).join(" ");
  terminal.sendText(command);
}

interface OwResult {
  exitCode: number;
  stdout: string;
  stderr: string;
  missing: boolean;
}

function runOw(args: string[], cwd: string | undefined): Promise<OwResult> {
  return new Promise((resolve) => {
    execFile(
      owPath(),
      args,
      { cwd, timeout: 30000, maxBuffer: 4 * 1024 * 1024 },
      (error, stdout, stderr) => {
        const err = error as NodeJS.ErrnoException | null;
        resolve({
          exitCode: err && typeof err.code === "number" ? err.code : err ? 1 : 0,
          stdout: stdout ?? "",
          stderr: stderr ?? "",
          missing: err?.code === "ENOENT",
        });
      },
    );
  });
}

async function warnMissingOw(): Promise<void> {
  if (warnedMissingOw) {
    return;
  }
  warnedMissingOw = true;
  const choice = await vscode.window.showWarningMessage(
    "OpenWork: the `ow` command was not found. Install OpenWork or set `openwork.owPath`.",
    "Install instructions",
    "Open settings",
  );
  if (choice === "Install instructions") {
    void vscode.env.openExternal(vscode.Uri.parse(INSTALL_URL));
  } else if (choice === "Open settings") {
    void vscode.commands.executeCommand("workbench.action.openSettings", "openwork.owPath");
  }
}

/** Run `ow check` on one file and publish its problems as diagnostics. */
async function checkDocument(document: vscode.TextDocument, announce: boolean): Promise<void> {
  if (!isOwDocument(document)) {
    return;
  }
  if (!announce && lspReady()) {
    return; // The language server publishes diagnostics as you type.
  }
  const file = document.uri.fsPath;
  const result = await runOw(["check", file], workspaceCwd(document.uri));
  if (result.missing) {
    await warnMissingOw();
    return;
  }
  const combined = `${result.stdout}\n${result.stderr}`;
  const problems = parseOwCheckOutput(combined);

  // Clear files this entry reported in last time, then publish fresh ones.
  const previous = reportedByEntry.get(file) ?? new Set<string>();
  const byFile = new Map<string, vscode.Diagnostic[]>();
  for (const problem of problems) {
    const target = path.isAbsolute(problem.file)
      ? problem.file
      : path.resolve(path.dirname(file), problem.file);
    const line = Math.max(0, problem.line - 1);
    const column = Math.max(0, problem.column - 1);
    const range = new vscode.Range(line, column, line, column + 1);
    const diagnostic = new vscode.Diagnostic(
      range,
      problem.message,
      vscode.DiagnosticSeverity.Error,
    );
    diagnostic.source = "ow check";
    const list = byFile.get(target) ?? [];
    list.push(diagnostic);
    byFile.set(target, list);
  }
  for (const old of previous) {
    if (!byFile.has(old)) {
      diagnostics.delete(vscode.Uri.file(old));
    }
  }
  for (const [target, list] of byFile) {
    diagnostics.set(vscode.Uri.file(target), list);
  }
  reportedByEntry.set(file, new Set(byFile.keys()));

  if (announce) {
    output.clear();
    output.append(combined.trim() ? combined : "ow check: no output\n");
    if (problems.length === 0 && !hasUnplacedError(combined, result.exitCode)) {
      void vscode.window.showInformationMessage(`OpenWork: ${path.basename(file)} is OK.`);
    } else {
      output.show(true);
    }
  }
}

async function activeOwFile(
  uri: vscode.Uri | SidebarItem | string | undefined,
  saveFirst: boolean,
): Promise<vscode.Uri | undefined> {
  // Sidebar context menus pass the tree item; example items carry the path.
  let passed: vscode.Uri | undefined;
  if (uri instanceof vscode.Uri) {
    passed = uri;
  } else if (typeof uri === "string") {
    passed = vscode.Uri.file(uri);
  } else if (uri && uri.contextValue === "exampleFile") {
    passed = vscode.Uri.file(uri.id.slice("example:".length));
  }
  const target = passed ?? vscode.window.activeTextEditor?.document.uri;
  if (!target || target.scheme !== "file" || !target.fsPath.endsWith(".ow")) {
    void vscode.window.showWarningMessage("OpenWork: open an .ow file first.");
    return undefined;
  }
  if (saveFirst && config().get<boolean>("saveBeforeRun", true)) {
    const document = vscode.workspace.textDocuments.find(
      (doc) => doc.uri.fsPath === target.fsPath,
    );
    if (document?.isDirty) {
      await document.save();
    }
  }
  return target;
}

async function formatWithOw(document: vscode.TextDocument): Promise<string | undefined> {
  // `ow fmt <file>` prints the formatted source on stdout. Format a temp
  // copy so unsaved changes work and the real file is never touched here;
  // the editor applies the returned edit.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "openwork-fmt-"));
  const temp = path.join(dir, "format.ow");
  try {
    fs.writeFileSync(temp, document.getText(), "utf8");
    const result = await runOw(["fmt", temp], workspaceCwd(document.uri));
    if (result.missing) {
      await warnMissingOw();
      return undefined;
    }
    if (result.exitCode !== 0) {
      output.appendLine(result.stderr || result.stdout);
      return undefined;
    }
    return result.stdout;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}


// ---- Activity-bar sidebar -------------------------------------------------

let owStatus: OwStatus = { found: false, path: "ow" };
const sidebarChanged = new vscode.EventEmitter<void>();

class SidebarProvider implements vscode.TreeDataProvider<SidebarItem> {
  readonly onDidChangeTreeData = sidebarChanged.event;

  constructor(private readonly items: () => SidebarItem[] | Promise<SidebarItem[]>) {}

  getTreeItem(item: SidebarItem): vscode.TreeItem {
    const tree = new vscode.TreeItem(
      item.label,
      item.children
        ? vscode.TreeItemCollapsibleState.Expanded
        : vscode.TreeItemCollapsibleState.None,
    );
    tree.id = item.id;
    tree.description = item.description;
    tree.tooltip = item.tooltip ?? item.label;
    tree.iconPath = new vscode.ThemeIcon(item.icon);
    tree.contextValue = item.contextValue;
    if (item.command) {
      tree.command = {
        command: item.command,
        title: item.label,
        arguments: item.contextValue === "exampleFile" ? [item.id.slice("example:".length)] : [],
      };
    }
    // Example items carry their file path for context menus.
    if (item.contextValue === "exampleFile") {
      tree.resourceUri = vscode.Uri.file(item.id.slice("example:".length));
    }
    return tree;
  }

  getChildren(item?: SidebarItem): SidebarItem[] | Promise<SidebarItem[]> {
    return item ? (item.children ?? []) : this.items();
  }
}

function currentOwName(): string | undefined {
  const editor = vscode.window.activeTextEditor;
  if (editor && isOwDocument(editor.document)) {
    return path.basename(editor.document.uri.fsPath);
  }
  return undefined;
}

async function refreshOwStatus(): Promise<void> {
  const result = await runOw(["--version"], workspaceCwd());
  owStatus = result.missing
    ? { found: false, path: owPath() }
    : {
        found: result.exitCode === 0,
        version: parseVersion(result.stdout || result.stderr),
        path: owPath(),
      };
  sidebarChanged.fire();
}

async function exampleItems(): Promise<SidebarItem[]> {
  const uris = await vscode.workspace.findFiles(
    "**/examples/**/*.ow",
    "**/{node_modules,target,dist,build,vendor}/**",
    200,
  );
  const files: ExampleFile[] = uris.map((uri) => {
    const folder = vscode.workspace.getWorkspaceFolder(uri);
    const relative = folder
      ? path.relative(folder.uri.fsPath, uri.fsPath).split(path.sep).join("/")
      : path.basename(uri.fsPath);
    return { path: uri.fsPath, relative };
  });
  return buildExampleItems(files);
}

/** Run an ow command and show its output in the OpenWork channel. */
async function owToOutput(title: string, args: string[], cwd: string | undefined): Promise<void> {
  output.clear();
  output.appendLine(`$ ow ${args.join(" ")}`);
  const result = await runOw(args, cwd);
  if (result.missing) {
    await warnMissingOw();
    return;
  }
  if (result.stdout.trim()) {
    output.append(result.stdout);
  }
  if (result.stderr.trim()) {
    output.append(result.stderr);
  }
  output.show(true);
  if (result.exitCode !== 0) {
    void vscode.window.showErrorMessage(`OpenWork: ${title} failed (exit ${result.exitCode}).`);
  }
}

export function activate(context: vscode.ExtensionContext): void {
  diagnostics = vscode.languages.createDiagnosticCollection("openwork");
  output = vscode.window.createOutputChannel("OpenWork");
  context.subscriptions.push(diagnostics, output);

  const status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 90);
  status.command = "openwork.runFile";
  status.text = "$(play) OpenWork";
  status.tooltip = "Run this .ow file with ow";
  context.subscriptions.push(status);
  const syncStatus = (): void => {
    const editor = vscode.window.activeTextEditor;
    if (editor && isOwDocument(editor.document)) {
      status.show();
    } else {
      status.hide();
    }
  };
  context.subscriptions.push(vscode.window.onDidChangeActiveTextEditor(syncStatus));
  syncStatus();
  void startLsp();

  context.subscriptions.push(
    vscode.commands.registerCommand("openwork.runFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, true);
      if (!file) {
        return;
      }
      const args = config().get<string[]>("runArguments", []);
      const extra = args.length > 0 ? ["--", ...args] : [];
      runInTerminal(["run", file.fsPath, ...extra], workspaceCwd(file));
    }),
    vscode.commands.registerCommand("openwork.watchFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, true);
      if (file) {
        runInTerminal(["run", "--watch", file.fsPath], workspaceCwd(file));
      }
    }),
    vscode.commands.registerCommand("openwork.checkFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, true);
      if (!file) {
        return;
      }
      const document = await vscode.workspace.openTextDocument(file);
      await checkDocument(document, true);
    }),
    vscode.commands.registerCommand("openwork.formatFile", async () => {
      await vscode.commands.executeCommand("editor.action.formatDocument");
    }),
    vscode.commands.registerCommand("openwork.testFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, true);
      if (file) {
        runInTerminal(["test", file.fsPath], workspaceCwd(file));
      }
    }),
    vscode.commands.registerCommand("openwork.testWorkspace", async () => {
      const cwd = workspaceCwd(vscode.window.activeTextEditor?.document.uri);
      runInTerminal(["test"], cwd);
    }),
    vscode.commands.registerCommand("openwork.repl", async () => {
      const cwd = workspaceCwd(vscode.window.activeTextEditor?.document.uri);
      runInTerminal(["repl"], cwd);
    }),
  );


  // Sidebar views in the OpenWork activity-bar container.
  const actionsProvider = new SidebarProvider(() =>
    buildActionItems(owStatus, currentOwName()),
  );
  const examplesProvider = new SidebarProvider(() => exampleItems());
  const projectProvider = new SidebarProvider(() => {
    const cwd = workspaceCwd(vscode.window.activeTextEditor?.document.uri);
    return buildProjectItems(cwd ? path.basename(cwd) : undefined, currentOwName());
  });
  context.subscriptions.push(
    vscode.window.registerTreeDataProvider("openwork.actions", actionsProvider),
    vscode.window.registerTreeDataProvider("openwork.examples", examplesProvider),
    vscode.window.registerTreeDataProvider("openwork.project", projectProvider),
    vscode.window.onDidChangeActiveTextEditor(() => sidebarChanged.fire()),
    vscode.workspace.onDidChangeWorkspaceFolders(() => sidebarChanged.fire()),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration("openwork.owPath")) {
        warnedMissingOw = false;
        void refreshOwStatus();
      }
      if (
        event.affectsConfiguration("openwork.owPath") ||
        event.affectsConfiguration("openwork.useLanguageServer")
      ) {
        void stopLsp().then(() => startLsp());
      }
    }),
  );
  const exampleWatcher = vscode.workspace.createFileSystemWatcher("**/examples/**/*.ow");
  exampleWatcher.onDidCreate(() => sidebarChanged.fire());
  exampleWatcher.onDidDelete(() => sidebarChanged.fire());
  context.subscriptions.push(exampleWatcher);
  void refreshOwStatus();

  context.subscriptions.push(
    vscode.commands.registerCommand("openwork.refreshSidebar", async () => {
      await refreshOwStatus();
      sidebarChanged.fire();
    }),
    vscode.commands.registerCommand("openwork.openOwPathSetting", async () => {
      await vscode.commands.executeCommand(
        "workbench.action.openSettings",
        "openwork.owPath",
      );
    }),
    vscode.commands.registerCommand("openwork.openExample", async (filePath: string) => {
      const document = await vscode.workspace.openTextDocument(vscode.Uri.file(filePath));
      await vscode.window.showTextDocument(document);
    }),
    vscode.commands.registerCommand("openwork.newFile", async () => {
      const document = await vscode.workspace.openTextDocument({
        language: LANGUAGE,
        content: NEW_FILE_TEMPLATE,
      });
      await vscode.window.showTextDocument(document);
    }),
    vscode.commands.registerCommand("openwork.compileProject", async () => {
      const cwd = workspaceCwd(vscode.window.activeTextEditor?.document.uri);
      if (!cwd) {
        void vscode.window.showWarningMessage(
          "OpenWork: open a project folder to compile it.",
        );
        return;
      }
      await owToOutput("Compile project", ["compile", cwd], cwd);
      sidebarChanged.fire();
    }),
    vscode.commands.registerCommand("openwork.verifyFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, true);
      if (file) {
        await owToOutput("Verify wrapper", ["verify", file.fsPath], workspaceCwd(file));
      }
    }),
    vscode.commands.registerCommand("openwork.infoFile", async (uri?: vscode.Uri | SidebarItem) => {
      const file = await activeOwFile(uri, false);
      if (file) {
        await owToOutput("File info", ["info", file.fsPath], workspaceCwd(file));
      }
    }),
    vscode.commands.registerCommand("openwork.languages", async () => {
      await owToOutput("Supported languages", ["languages"], workspaceCwd());
    }),
  );

  context.subscriptions.push(
    vscode.languages.registerDocumentFormattingEditProvider(LANGUAGE, {
      async provideDocumentFormattingEdits(document) {
        const fromServer = (await lspRequest("textDocument/formatting", document)) as
          | { range: LspRange; newText: string }[]
          | undefined;
        if (fromServer) {
          return fromServer.map((edit) =>
            vscode.TextEdit.replace(toVsRange(edit.range), edit.newText),
          );
        }
        const formatted = await formatWithOw(document);
        if (formatted === undefined || formatted === document.getText()) {
          return [];
        }
        const full = new vscode.Range(
          document.positionAt(0),
          document.positionAt(document.getText().length),
        );
        return [vscode.TextEdit.replace(full, formatted)];
      },
    }),
  );

  context.subscriptions.push(
    vscode.languages.registerHoverProvider(LANGUAGE, {
      async provideHover(document, position) {
        const fromServer = (await lspRequest("textDocument/hover", document, position)) as
          | { contents: { value: string }; range?: LspRange }
          | null
          | undefined;
        if (fromServer) {
          return new vscode.Hover(
            new vscode.MarkdownString(fromServer.contents.value),
            fromServer.range ? toVsRange(fromServer.range) : undefined,
          );
        }
        const range = document.getWordRangeAtPosition(position, /[A-Za-z_][A-Za-z0-9_]*/);
        if (!range) {
          return undefined;
        }
        const word = document.getText(range);
        const builtin = builtinByName(word);
        if (builtin) {
          const md = new vscode.MarkdownString();
          md.appendCodeblock(builtin.signature, LANGUAGE);
          md.appendMarkdown(`${builtin.detail}\n\n_${builtin.category} built-in_`);
          return new vscode.Hover(md, range);
        }
        const keyword = KEYWORDS.find((entry) => entry.name === word);
        if (keyword) {
          const md = new vscode.MarkdownString();
          md.appendCodeblock(keyword.name, LANGUAGE);
          md.appendMarkdown(keyword.detail);
          return new vscode.Hover(md, range);
        }
        return undefined;
      },
    }),
    vscode.languages.registerCompletionItemProvider(
      LANGUAGE,
      {
        async provideCompletionItems(document, position) {
          const fromServer = (await lspRequest(
            "textDocument/completion",
            document,
            position,
          )) as
            | {
                label: string;
                kind?: number;
                detail?: string;
                insertText?: string;
                insertTextFormat?: number;
                documentation?: { value: string };
              }[]
            | undefined;
          if (fromServer) {
            return fromServer.map((entry) => {
              const item = new vscode.CompletionItem(
                entry.label,
                entry.kind as vscode.CompletionItemKind | undefined,
              );
              item.detail = entry.detail;
              if (entry.documentation) {
                item.documentation = new vscode.MarkdownString(
                  entry.documentation.value,
                );
              }
              if (entry.insertText) {
                item.insertText =
                  entry.insertTextFormat === 2
                    ? new vscode.SnippetString(entry.insertText)
                    : entry.insertText;
              }
              return item;
            });
          }
        const items: vscode.CompletionItem[] = [];
        for (const builtin of BUILTINS) {
          const item = new vscode.CompletionItem(
            builtin.name,
            vscode.CompletionItemKind.Function,
          );
          item.detail = builtin.signature;
          item.documentation = new vscode.MarkdownString(
            `${builtin.detail}\n\n_${builtin.category} built-in_`,
          );
          const params = signatureParams(builtin.signature);
          const snippet =
            params.length === 0
              ? `${builtin.name}()$0`
              : `${builtin.name}(${params
                  .map((param, index) => `\${${index + 1}:${param}}`)
                  .join(", ")})$0`;
          item.insertText = new vscode.SnippetString(snippet);
          items.push(item);
        }
        for (const keyword of KEYWORDS) {
          const item = new vscode.CompletionItem(
            keyword.name,
            vscode.CompletionItemKind.Keyword,
          );
          item.detail = "keyword";
          item.documentation = new vscode.MarkdownString(keyword.detail);
          items.push(item);
        }
          return items;
        },
      },
      ".",
    ),
    vscode.languages.registerDefinitionProvider(LANGUAGE, {
      async provideDefinition(document, position) {
        const fromServer = (await lspRequest(
          "textDocument/definition",
          document,
          position,
        )) as { uri: string; range: LspRange } | null | undefined;
        if (!fromServer) {
          return undefined;
        }
        return new vscode.Location(
          vscode.Uri.parse(fromServer.uri),
          toVsRange(fromServer.range),
        );
      },
    }),
    vscode.languages.registerDocumentSymbolProvider(LANGUAGE, {
      async provideDocumentSymbols(document) {
        const fromServer = (await lspRequest(
          "textDocument/documentSymbol",
          document,
        )) as
          | {
              name: string;
              detail?: string;
              kind: number;
              range: LspRange;
              selectionRange: LspRange;
            }[]
          | undefined;
        if (!fromServer) {
          return undefined;
        }
        return fromServer.map(
          (entry) =>
            new vscode.DocumentSymbol(
              entry.name,
              entry.detail ?? "",
              entry.kind as vscode.SymbolKind,
              toVsRange(entry.range),
              toVsRange(entry.selectionRange),
            ),
        );
      },
    }),
  );

  context.subscriptions.push(
    vscode.workspace.onDidSaveTextDocument((document) => {
      if (lspReady() && lsp && isOwDocument(document)) {
        lsp.notify("textDocument/didSave", {
          textDocument: { uri: document.uri.toString() },
          text: document.getText(),
        });
      }
      if (config().get<boolean>("checkOnSave", true)) {
        void checkDocument(document, false);
      }
    }),
    vscode.workspace.onDidOpenTextDocument((document) => {
      lspDidOpen(document);
      if (config().get<boolean>("checkOnOpen", true)) {
        void checkDocument(document, false);
      }
    }),
    vscode.workspace.onDidChangeTextDocument((event) => {
      lspDidChange(event.document);
    }),
    vscode.workspace.onDidCloseTextDocument((document) => {
      if (isOwDocument(document)) {
        if (lspReady() && lsp) {
          lsp.notify("textDocument/didClose", {
            textDocument: { uri: document.uri.toString() },
          });
        }
        lspVersions.delete(document.uri.toString());
        diagnostics.delete(document.uri);
        reportedByEntry.delete(document.uri.fsPath);
      }
    }),
    vscode.window.onDidCloseTerminal((closed) => {
      if (closed === terminal) {
        terminal = undefined;
      }
    }),
  );

  if (config().get<boolean>("checkOnOpen", true)) {
    for (const document of vscode.workspace.textDocuments) {
      void checkDocument(document, false);
    }
  }
}

export function deactivate(): void {
  void stopLsp();
  // Subscriptions and the diagnostic collection are disposed by VS Code.
}
