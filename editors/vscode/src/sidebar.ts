// Pure model for the OpenWork activity-bar sidebar: no vscode import, so
// the item layout can be unit tested with node:test. extension.ts turns
// these descriptors into TreeItems.

export interface SidebarItem {
  id: string;
  label: string;
  description?: string;
  tooltip?: string;
  /** Codicon name without the $(...) wrapper. */
  icon: string;
  command?: string;
  contextValue: string;
  children?: SidebarItem[];
}

export interface OwStatus {
  found: boolean;
  /** Version text from `ow --version`, when found. */
  version?: string;
  /** Configured ow path, shown when ow is missing. */
  path: string;
}

/** First non-empty line of `ow --version`, trimmed. */
export function parseVersion(output: string): string | undefined {
  const line = output
    .split(/\r?\n/)
    .map((part) => part.trim())
    .find((part) => part.length > 0);
  return line?.replace(/^ow\s+/, "");
}

export function buildActionItems(
  status: OwStatus,
  currentFile: string | undefined,
): SidebarItem[] {
  const statusItem: SidebarItem = status.found
    ? {
        id: "ow-status",
        label: status.version ? `ow ${status.version}` : "ow found",
        description: status.path,
        tooltip: "The ow command used by this extension. Click to refresh.",
        icon: "check",
        command: "openwork.refreshSidebar",
        contextValue: "owStatusFound",
      }
    : {
        id: "ow-status",
        label: "ow not found",
        description: status.path,
        tooltip:
          "Install OpenWork or set openwork.owPath. Click to open the setting.",
        icon: "warning",
        command: "openwork.openOwPathSetting",
        contextValue: "owStatusMissing",
      };
  const fileNote = currentFile ?? "no .ow file open";
  return [
    statusItem,
    {
      id: "run",
      label: "Run current file",
      description: fileNote,
      icon: "play",
      command: "openwork.runFile",
      contextValue: "action",
    },
    {
      id: "watch",
      label: "Run with watch",
      description: "rerun on change",
      icon: "eye",
      command: "openwork.watchFile",
      contextValue: "action",
    },
    {
      id: "check",
      label: "Check current file",
      description: fileNote,
      icon: "checklist",
      command: "openwork.checkFile",
      contextValue: "action",
    },
    {
      id: "format",
      label: "Format current file",
      description: "ow fmt",
      icon: "symbol-color",
      command: "openwork.formatFile",
      contextValue: "action",
    },
    {
      id: "test-workspace",
      label: "Test workspace",
      description: "ow test",
      icon: "beaker",
      command: "openwork.testWorkspace",
      contextValue: "action",
    },
    {
      id: "repl",
      label: "Open REPL",
      description: "ow repl",
      icon: "terminal",
      command: "openwork.repl",
      contextValue: "action",
    },
    {
      id: "new-file",
      label: "New .ow file",
      description: "from a template",
      icon: "new-file",
      command: "openwork.newFile",
      contextValue: "action",
    },
  ];
}

export function buildProjectItems(
  projectFolder: string | undefined,
  currentFile: string | undefined,
): SidebarItem[] {
  return [
    {
      id: "compile",
      label: "Compile project",
      description: projectFolder ?? "open a folder first",
      tooltip: "ow compile <folder>: build the .ow wrapper for this project.",
      icon: "package",
      command: "openwork.compileProject",
      contextValue: "projectAction",
    },
    {
      id: "verify",
      label: "Verify wrapper",
      description: currentFile ?? "no .ow file open",
      tooltip: "ow verify <file>: check the wrapper certificate and sources.",
      icon: "shield",
      command: "openwork.verifyFile",
      contextValue: "projectAction",
    },
    {
      id: "info",
      label: "File info",
      description: currentFile ?? "no .ow file open",
      tooltip: "ow info <file>: language, sources, and tool for this file.",
      icon: "info",
      command: "openwork.infoFile",
      contextValue: "projectAction",
    },
    {
      id: "languages",
      label: "Supported languages",
      description: "ow languages",
      tooltip: "List every language OpenWork can wrap.",
      icon: "globe",
      command: "openwork.languages",
      contextValue: "projectAction",
    },
  ];
}

export interface ExampleFile {
  /** Absolute path. */
  path: string;
  /** Path relative to the workspace folder, with forward slashes. */
  relative: string;
}

/** Group example files by their folder under examples/, sorted. */
export function buildExampleItems(files: ExampleFile[]): SidebarItem[] {
  const sorted = [...files].sort((a, b) => a.relative.localeCompare(b.relative));
  const groups = new Map<string, SidebarItem[]>();
  for (const file of sorted) {
    const parts = file.relative.split("/");
    const name = parts[parts.length - 1];
    const folder = parts.slice(0, -1).join("/") || "examples";
    const item: SidebarItem = {
      id: `example:${file.path}`,
      label: name,
      description: folder === "examples" ? undefined : folder.replace(/^examples\//, ""),
      tooltip: file.relative,
      icon: name.endsWith("_test.ow") ? "beaker" : "file-code",
      command: "openwork.openExample",
      contextValue: "exampleFile",
    };
    const list = groups.get(folder) ?? [];
    list.push(item);
    groups.set(folder, list);
  }
  if (groups.size <= 1) {
    return [...groups.values()].flat();
  }
  return [...groups.entries()].map(([folder, children]) => ({
    id: `folder:${folder}`,
    label: folder.replace(/^examples\//, "") || "examples",
    icon: "folder",
    contextValue: "exampleFolder",
    children,
  }));
}

export const NEW_FILE_TEMPLATE = `# New OpenWork app - run it with the play button or: ow run app.ow

fn main() {
  let name = input("Your name: ")
  print "Hello, \${name}!"
}

main()
`;
