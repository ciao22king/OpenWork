# OpenWork Launcher v2

OpenWork Launcher is the desktop and Android app for OpenWork. Version 2 is a
full redesign: a warm paper, clay, honey and olive palette, a friendlier flow
for new users, a button for every `ow` action and a complete Store that
replaces the old Packages page.

The product name stays **OpenWork Launcher**, the Android package stays
`dev.openwork.launcher` and the signing key does not change.

![Home](screenshots/launcher-home.png)

## Look and feel

- **Palette**: paper `#FBF7F2`, clay `#B4553A`, honey `#D3913C`, olive
  `#5B7A52`, ink `#241C16`. A dark theme ("Dark ink") uses the same warm
  tones on a deep brown background.
- **New app icon**: a clay tile with an open ring, a honey spark and an olive
  dot. The SVG source is `launcher/app-icon.svg`; `npx tauri icon app-icon.svg`
  regenerates the desktop icons (`.png`, `.ico`, `.icns`, Windows tiles), the
  Android mipmaps and the iOS icons. The Flatpak icon and the favicon use the
  same SVG.
- **Typography**: serif display headings, a clean sans-serif body and a
  monospace face for commands, paths and logs.
- **Components**: rounded cards, soft shadows, pill badges, toasts, light
  transitions and empty states with an illustration and a next step.
- **Microcopy**: short English sentences. Every error says what happened and
  what to do next. Italian translations appear inline when the interface
  language is Italian.

## First-run onboarding

On the first start the Launcher opens a three-step tour:

1. **Welcome**: what OpenWork is and what the Launcher does for you.
2. **Environment**: checks `ow`, the framework and the language tools. A
   missing tool shows the exact command for the current system (for example
   `sudo apt install python3` on Linux Mint, `brew install python` on macOS,
   `winget install ...` on Windows, `pkg install python` on Termux) with a
   copy button and an install button. You can install the `ow` CLI from here.
3. **Projects folder**: pick the folder for new projects.

You can skip the tour and open it again from **Settings** or **Help & docs**.
The tour is keyboard and screen-reader friendly: the step indicator is a
progress bar (`Step X of 3`) with `aria-current="step"` on the active step,
and the Environment step ends with a one-line guided diagnostic (ready,
optional tools missing, or the `ow` CLI to install first). The Launcher
also honours the system reduced-motion, higher-contrast and forced-colors
(Windows High Contrast) settings. Performance and cache budgets are in
[performance.md](performance.md); the Environment view states the cache
budget and the `ow doctor` / `ow clean --dry-run` commands.

## Views

| View | What it does |
|---|---|
| **Home** | Welcome banner, quick actions, environment card with missing tools, recent projects, Store highlights, favorites and a tip. |
| **Store** | Full catalog with categories, search, filters, sorting and rich project cards. |
| **My projects** | Lists the projects folder (folders and `.ow` files) with Open, Run and favorite buttons. |
| **Build & run** | Workspace for one project: Check, Verify, Info, Validate, Format, Build, Run, Package `.ow`, Install, Launch, Uninstall, plus the readable log. |
| **Installed** | Installed packages with Run, Open folder, Uninstall and update state. |
| **Favorites** | Favorite packages and favorite project folders. |
| **Activity** | Recent actions with their result and time. |
| **Environment** | `ow doctor` results: core tools, every language tool, missing tools with the exact command, copy and install buttons. |
| **Updates** | Installed version, latest release, update notes and the update button. |
| **Terminal** | Run shell commands inside the app, with a **Run as root (Magisk)** switch on Android. |
| **Settings** | Theme, interface language, colored logs, default language, projects folder, `ow` path, Android root, tooling cards and the onboarding replay. |
| **Help & docs** | Three steps to start, the `ow` command table with copy buttons, keyboard shortcuts, links and the app version. |

## Actions in the GUI

Every action that needs an `ow` command has a button. The Launcher shows the
exact command, streams the output, marks the current step and gives a clear
result. The full output stays in a collapsible **Command output** panel.

| Action | `ow` command | Where |
|---|---|---|
| New project | `ow new <name> --template ...` or `ow new <dir> --lang <language> [--kind gui]` | Home, top bar, My projects |
| Check | `ow check <dir>` | Build & run |
| Verify | `ow verify <dir>` | Build & run |
| Info | `ow info <dir>` | Build & run |
| Validate | `ow validate <dir>` | Build & run |
| Format | `ow fmt <dir>` | Build & run |
| Build / compile | `ow compile <dir> -o <file.ow> --force` | Build & run, drag-and-drop |
| Run | `ow run <dir>` | Build & run, Store, Installed, My projects |
| Package | `ow compile` to a `.ow` file | Build & run |
| Install | `ow install <name> [--upgrade]` | Store, Installed, Updates |
| Launch | `ow launch <name>` | Store, Installed |
| Uninstall | `ow uninstall <name>` | Store, Installed |
| Doctor | `ow doctor` | Environment, Home |
| Register | `ow register` | Environment, Settings |
| Service | `ow service ...`, `ow open` | Settings (Background service card) |
| Update | `ow update-check`, `ow install --upgrade` | Updates |
| Clean | `ow clean` | Settings |

Drag a project folder or a `.ow` file onto the window to open it in the
workspace. The Terminal page keeps the existing shell and root support.

## Store

The Store replaces the old Packages page. It never uses the word "Packages"
in the interface.

- **Categories**: All, Demo, Development, Education, Games, Graphics, Music,
  Utilities.
- **Search**: name, description, tags, language, author and category.
- **Filters**: language and type (GUI, CLI, web, library), plus sorting by
  name, category, newest or size.
- **Cards**: preview image, category, name, version, favorite button,
  description, language and type pills, installed or updatable state, size
  and buttons Install, Run, Open folder, Uninstall and Details.
- **Detail window**: large preview, full description, tags, category,
  language, type, author, license, version, size, entry, homepage, file list,
  dependencies, the `ow` command and the same actions.

### Catalog source

The Store merges two sources:

1. **Local packages**: `list_packages` in the Launcher reads `packages/*/package.toml`
   (bundled with the app and the repository).
2. **Online index**: `docs/store/index.json`, fetched from
   `https://raw.githubusercontent.com/ciao22king/OpenWork/main/docs/store/index.json`
   with a short timeout. When the network is down the Store falls back to the
   local catalog and shows a **Local catalog** badge. No proprietary service is
   involved.

Regenerate the index and the preview cards after you change a package:

```text
python3 scripts/build-store-index.py
```

The script writes `docs/store/index.json`, `docs/store/screenshots/<name>.svg`
and copies both to `launcher/public/store/` for the bundled app.

### Projects in the Store

| Package | Category | Type | Language | What it does |
|---|---|---|---|---|
| `rust-gui` (OpenWork Atelier) | Graphics | GUI | Rust | Native paint window with the OpenWork palette, mouse painting, buttons and a PNG screenshot flag. |
| `pixel-board` | Graphics | web | JavaScript | Local web canvas board served by a small Node HTTP server. |
| `fractal` | Graphics | CLI | Python | ASCII Mandelbrot explorer with size and zoom options. |
| `maze` | Games | CLI | Python | Generates a maze with DFS and solves it with BFS. |
| `chiptune` | Music | CLI | Python | Synthesizes a looping 8-bit melody into a WAV file. |
| `csv-insights` | Utilities | CLI | Python | Profiles a CSV file: column types, ranges, averages, top values and a summary. |
| `flashcards` | Education | CLI | Python | Study deck with spaced repetition and a JSON card file. |
| `snippet-vault` | Development | CLI | Python | Saves, searches and tags code snippets in a local JSON vault. |
| `textkit` | Development | library | Python | Text statistics and cleanup library with a demo script. |
| `hello` | Demo | CLI | Shell | The classic first OpenWork package. |
| `clock` | Utilities | CLI | Shell | Prints the current date and time. |
| `json` | Development | CLI | Shell | Formats and inspects JSON from a file or stdin. |
| `tree` | Utilities | CLI | Shell | Prints a folder tree. |

Each package has a `package.toml` with `name`, `version`, `description`,
`author`, `entry`, `files`, `kind`, `display_name`, `language`, `category`,
`type`, `tags`, `license`, `homepage` and `screenshot`. See
[packages/README.md](../packages/README.md).

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+K` | Command palette: views, actions, packages, recent projects |
| `Ctrl+N` | New project |
| `Ctrl+,` | Settings |
| `Ctrl+Enter` | Run the current project in the workspace |
| `Esc` | Close a window, the palette or the mobile sidebar |

## Files

- `launcher/src/main.ts`: views, actions, modals, onboarding, palette.
- `launcher/src/store.ts`: catalog merge, filters, sorting, formatting.
- `launcher/src/bridge.ts`: Tauri commands and the browser mock mode.
- `launcher/src/icons.ts`: line icons, brand mark and illustrations.
- `launcher/src/styles.css`: light and dark themes, layout, components.
- `launcher/src-tauri/src/lib.rs`: `list_packages`, `list_projects`,
  `run_install` with a language override, `PackageInfo` metadata.
- `scripts/build-store-index.py`: Store index and preview generator.

## Checks

```text
cd launcher && npm run build
cd launcher/src-tauri && cargo test --lib
cd launcher && npx tauri build
cd launcher && npx tauri android build --apk --split-per-abi
```

The browser preview (`npm run dev` or `vite preview`) runs the same interface
with sample data and no Rust toolchain. The screenshots in this folder come
from that preview.
