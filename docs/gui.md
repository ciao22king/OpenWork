# GUI apps with `ow`

`ow new <folder> --lang <language> --kind gui` creates a project that opens a
window instead of printing to the terminal.

## Supported languages

| Language | GUI toolkit | Notes |
|---|---|---|
| Python | tkinter (built into Python) | Needs a display. On a headless machine `ow run` fails with a clear message. |
| JavaScript | local web page served by Node | Prints the URL; open it in a browser. |

Other languages do not have a built-in GUI toolkit, so `--kind gui` fails with a
clear message naming the tool to install.

## Manifest

A project declares its kind in `openwork.toml`:

```toml
kind = "gui"
```

`kind = "cli"` is the default when the file is missing. `ow info` shows the kind
and `ow info --json` includes `"kind"`.
