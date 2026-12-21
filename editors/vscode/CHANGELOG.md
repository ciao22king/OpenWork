# Changelog

## 0.1.0

First release.

- Syntax highlighting for `.ow` files: comments, interpolated strings, maps
  and lists, module imports, member access, and all built-ins.
- Diagnostics from `ow check` on open and on save, including errors inside
  imported modules.
- Formatting through `ow fmt` (Format Document and format on save).
- Commands: Run File, Run File (Watch), Check File, Format File, Test File,
  Test Workspace, and Open REPL, in the editor title bar, context menus,
  Command Palette, and a status bar button.
- Hover and completion for the 55 built-ins and the keywords, with
  signatures and parameter placeholders.
- Snippets for functions, control flow, imports, tests, snapshots, maps,
  JSON, and an app template.
- OpenWork activity-bar sidebar: status and quick actions, workspace
  examples grouped by folder, and a Compile / Project view (compile,
  verify, info, languages) with output in the OpenWork channel.
- Settings for the `ow` path, check on open/save, save before run, and run
  arguments.
