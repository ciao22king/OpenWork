# OpenWork for Visual Studio Code

Language support for [OpenWork](https://github.com/ciao22king/OpenWork)
`.ow` files: single-file console apps and multi-file projects that run with
the same `ow` binary on macOS, Linux, and Windows.

## Features

- **Syntax highlighting** for the full language: comments, strings with
  `${...}` interpolation, maps and lists, modules (`import ... as ...`),
  member access, and every built-in, from `json_parse` to `assert_snapshot`.
- **Language server**: the extension starts `ow lsp` and gets diagnostics
  as you type (imports included, errors inside imported modules land on
  the right file), hover, completion with parameter snippets,
  go-to-definition (including `alias.member` into modules), document
  symbols and formatting. The client is hand-written; there is no
  `vscode-languageclient` dependency. Turn it off with
  `openwork.useLanguageServer`, or when `ow` is missing or too old the
  extension falls back to `ow check` on open/save and its built-in
  hover/completion tables.
- **Formatting** through the language server or `ow fmt`, so Format
  Document and format on save use the same rules as the command line.
- **Run, watch, test, check, REPL** commands in the editor title bar, the
  Explorer and editor context menus, and the Command Palette. Run and watch
  use the integrated terminal; a status bar button runs the current file.
- **Hover and completion** for all 71 built-ins and the keywords, with
  signatures, short descriptions, and parameter placeholders.
- **OpenWork sidebar**: a dedicated activity-bar tab with three views.
  *OpenWork* shows the `ow` status (found version, or a shortcut to the
  `openwork.owPath` setting when missing) and quick actions: run, watch,
  check, format, test workspace, REPL, and new file from a template.
  *Examples* lists the workspace `examples/**/*.ow` files grouped by
  folder; a click opens one, and the context menu runs, checks, tests,
  verifies, or shows info for it. *Compile / Project* compiles the current
  folder into an `.ow` wrapper and runs verify, info, and languages, with
  output in the OpenWork output channel. Refresh buttons sit in each view
  title bar.
- **Snippets** for functions, loops, `try`/`catch`, imports, tests,
  snapshots, maps, JSON, and a small app template.

## Requirements

The `ow` command must be installed and on your `PATH`, or point the
`openwork.owPath` setting at the executable. See the
[install guide](https://github.com/ciao22king/OpenWork/blob/main/docs/install.md).
Highlighting, snippets, hover, and completion work without `ow`; diagnostics,
formatting, and the run commands need it. If `ow` is missing, the extension
says so once instead of failing on every save.

## Commands

| Command | What it does |
| --- | --- |
| OpenWork: Run File | `ow run <file>` in the integrated terminal (`Ctrl+F5`) |
| OpenWork: Run File (Watch) | `ow run --watch <file>`, reruns on every change |
| OpenWork: Check File | `ow check <file>`, problems shown inline (`Ctrl+Shift+B`) |
| OpenWork: Format File | Format the document with `ow fmt` |
| OpenWork: Test File | `ow test <file>` for a `*_test.ow` file |
| OpenWork: Test Workspace | `ow test` over the whole workspace |
| OpenWork: Open REPL | `ow repl` in the integrated terminal |
| OpenWork: Compile Project | `ow compile <folder>` for the workspace folder |
| OpenWork: Verify Wrapper | `ow verify <file>` |
| OpenWork: File Info | `ow info <file>` |
| OpenWork: Supported Languages | `ow languages` |
| OpenWork: New .ow File | New untitled `.ow` file from a template |

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `openwork.owPath` | `ow` | Path to the `ow` executable |
| `openwork.checkOnSave` | `true` | Run `ow check` on save |
| `openwork.checkOnOpen` | `true` | Run `ow check` when a file opens |
| `openwork.saveBeforeRun` | `true` | Save before run, watch, check, and test |
| `openwork.runArguments` | `[]` | Arguments passed to the app after `--` |
| `openwork.useLanguageServer` | `true` | Use `ow lsp` for diagnostics, hover, completion, definition, symbols and formatting, with built-in fallback |

Format on save is the standard editor setting: enable
`editor.formatOnSave` for the `openwork` language and the extension formats
with `ow fmt`.

## Development

The extension lives in `editors/vscode/` in the OpenWork repository and has
no runtime dependencies.

```sh
cd editors/vscode
npm install
npm test          # compile + unit tests for the error parser and tables
npm run package   # build openwork-0.1.0.vsix with vsce
```

The Marketplace icon (`icon.png`, 128x128) is generated from text source
instead of being committed as a binary: `npm run generate-icon` recreates it
with `scripts/generate-icon.mjs` (no dependencies), and the
`vscode:prepublish` script runs it automatically before packaging, so a fresh
checkout can build the `.vsix` without the PNG present.

Press `F5` in VS Code to launch an Extension Development Host with the
extension loaded, then open any `.ow` file from `examples/`.

The built-in table in `src/builtins.ts` mirrors `docs/language.md` and the
arity table in `framework/src/parser.rs`; update all three together when the
language grows.

## License

Apache-2.0, same as OpenWork.
