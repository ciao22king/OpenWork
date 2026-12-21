# Language server (`ow lsp`)

`ow lsp` is a [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
server for `.ow` files. Editors start it; there is nothing to type. It
speaks JSON-RPC on standard input/output with `Content-Length` framing,
hand-written on the framework JSON reader, so it needs no extra
dependency and ships inside the same `ow` binary.

```sh
ow lsp          # serve on stdio (what editors run)
ow lsp --stdio  # same, spelled out
```

Set `OW_LSP_DEBUG=1` to log method names on standard error. Nothing else
is ever written to standard error, and standard output carries only
protocol messages.

## What it serves

| Feature | Behavior |
| --- | --- |
| Diagnostics | The real `ow check` validation on open, change and save, imports included: a problem in an imported module is published on that module's URI and cleared when it goes away. Source is `ow`. |
| Hover | Built-ins with signature, description and category; keywords; functions and variables defined in the file; `alias.member` from an imported module. |
| Completion | Keywords, all 71 built-ins with parameter snippets, symbols defined in the file, and after `alias.` the exports of the imported module. |
| Go to definition | Functions and variables in the same file, an import alias jumps to the module file, `alias.member` jumps to the definition in the module. |
| Document symbols | Top-level functions, variables and imports. |
| Formatting | The same formatter as `ow fmt`, as one whole-document edit. |

References and rename are **not** offered: they are absent from the
server capabilities, so editors will not ask for them. Document sync is
full-text. Positions are UTF-16 code units, converted from the
framework's character columns, so non-ASCII text lines up.

Unsaved buffers work: the server analyzes the text the editor sends, and
resolves imports against the file's folder on disk. A module that is
also open in the editor is read from the editor buffer for hover,
completion and definition.

## VS Code

The [OpenWork Runner extension](../editors/vscode/README.md) starts
`ow lsp` automatically (`openwork.useLanguageServer`, on by default)
with a small hand-written client — no `vscode-languageclient`
dependency. When `ow` is missing or too old to know the command, the
extension falls back to its built-in hover/completion tables and
`ow check` diagnostics on open/save, exactly as before.

## Other editors

Point any LSP client at the command `ow lsp` for the `openwork`
language / `*.ow` files. For example, in Neovim:

```lua
vim.lsp.start({
  name = "openwork",
  cmd = { "ow", "lsp" },
  filetypes = { "openwork" },
})
```

Unknown methods get a clean JSON-RPC `method not found` error, malformed
JSON gets a parse error, and neither stops the server. A single message
is capped at 16 MiB.
