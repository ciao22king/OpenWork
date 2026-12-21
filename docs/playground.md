# Web playground

The playground runs `.ow` programs in the browser: the real OpenWork
framework, compiled to WebAssembly, behind a static page with an
editor, an input box and an output pane. It is the fastest way to
try the language — no install, and nothing leaves the page. The
published copy sits next to the Launcher web preview at
<https://ciao22king.github.io/OpenWork/playground/>.

The page offers four built-in examples (hello, standard library,
functions, input), runs with the **Run** button or Ctrl+Enter, and
shows errors with their line number, keeping whatever the program
printed before the error.

```ow
let person = {"name": "Ada", "scores": [30, 10, 20]}
print person["name"]
print sort(person["scores"])
print os()
```

That last line prints `web` in the playground and the operating
system name under `ow run`: `os()` is how a program can tell where
it is.

## Share links

**Copy share link** puts the program in the page URL as
`#code=<base64url>` and copies the link. Whoever opens it gets the
same program in the editor. The code travels in the URL fragment,
which browsers do not send to the server, and the page itself makes
no network requests beyond loading its own files — but a share link
is still a copy of your program: anyone holding the link can read
it, so do not put secrets in shared code. Long programs make long
URLs, and some chat tools truncate them.

## Input, randomness and time

- `input()` reads lines from the input box under the editor, one
  line per call. The prompt argument is accepted; there is no
  terminal to show it on, so it is not displayed.
- `random()` and `random_int()` are seeded by the page on every
  run, so each run differs, as on the desktop. They are still not
  cryptographic.
- `now()` returns `0` (the epoch): the reduced runtime has no
  clock. `format_date` and `format_time` work as usual on values
  you pass in.

## What the reduced runtime cannot do

The playground is deliberately smaller than `ow run`. These
built-ins are a clear error in the browser, naming the playground
and pointing at `ow run`:

- files: `read`, `write`, `append_text`, `open`, and the `assets/`
  built-ins;
- network: `http_get`, `http_post`, `http_request` (see
  [http.md](http.md));
- per-app data: `data_dir`, `kv_*`, `db_*`;
- `notify`, `secret`, `env`, and command-line arguments
  (`arg`/`args` have nothing to read).

Everything else — variables, functions, maps, JSON, sorting, dates,
`try`/`catch`, the assertion built-ins — is the same framework code
that `ow run` executes, so a program that works in the playground
works on the desktop. The reverse needs the list above kept in
mind. There are no modules either: the editor holds one file, so
`import` has nothing to load.

## Building and serving it yourself

The playground is three static files in `playground/`:
`index.html`, `playground.js` and `ow.wasm`. The first two are
tracked in the repository; `ow.wasm` is a build artifact (about
370 KB, gitignored) produced from `playground/wasm/`, a small
standalone Rust crate that wraps the framework in a hand-written
C ABI — no wasm-bindgen, no JavaScript dependencies, no build step
for the page itself.

```sh
scripts/build-playground.sh
python3 -m http.server --directory playground 8000
```

Then open `http://localhost:8000/`. Any static file server works;
opening `index.html` as a `file://` URL does not, because the page
fetches `ow.wasm`. The build script needs a Rust toolchain: it adds
the `wasm32-unknown-unknown` target with `rustup` when rustup is
present, builds `playground/wasm/` in release mode and copies the
result to `playground/ow.wasm`. The crate is excluded from the root
workspace on purpose, so the vendored Flatpak, F-Droid and Android
builds never see it. On `wasm32` the framework's C logic core is
replaced by an identical Rust fallback, so no C compiler is needed
for this build.

The Node test in `playground/test/playground.test.mjs` loads the
same `playground.js` the page ships and runs it against the real
`ow.wasm` (examples, input, error lines, the reduced runtime,
`os()`):

```sh
scripts/build-playground.sh
node --test playground/test/playground.test.mjs
```

## How it is published

The `Web preview` workflow (`.github/workflows/web-preview.yml`)
builds the Launcher web preview for GitHub Pages. It also builds
the playground — Rust with the `wasm32-unknown-unknown` target,
`scripts/build-playground.sh` — and copies `index.html`,
`playground.js` and `ow.wasm` into `launcher/dist-web/playground/`
before the Pages artifact is uploaded, so the playground is served
under the same site as the preview. Changes under `playground/`,
`framework/` or `scripts/build-playground.sh` trigger the workflow
alongside Launcher changes.
