# Automatic dependencies

A Python or JavaScript project usually needs packages that the recipient's
machine does not have. OpenWork prepares them: on the first `ow run`, the
declared dependencies are installed once into an isolated environment in
the OpenWork cache, and later runs reuse it. The project folder itself is
never modified with a `venv` or `node_modules` of its own, except for the
one link described under JavaScript below.

Nothing is installed silently. The first run says on standard error what it
installs, from which files, and where; installer output also goes to
standard error, so the app's standard output stays clean for pipes.

## Python

Dependencies are read from, and combined across:

- PEP 723 inline metadata in the entry file:

  ```python
  # /// script
  # requires-python = ">=3.11"
  # dependencies = ["requests>=2", "rich"]
  # ///
  import requests
  ```

- `requirements.txt` in the project folder (and next to the entry file
  when the entry lives in a subfolder). `-r` includes are followed
  relative to the including file, option lines such as `--index-url` and
  `--extra-index-url` pass through to pip, and an editable local install
  (`-e ./pkg`) is installed as a copy, so the cached environment stays
  valid when the project moves.
- `pyproject.toml`, `[project] dependencies` and `requires-python`.
  Optional-dependency groups (`[project.optional-dependencies]`) are not
  installed; declare what the app needs to run in `dependencies`.

The environment is a real `python -m venv` created with the system Python,
filled by that environment's pip. The app then runs with the venv Python,
with `VIRTUAL_ENV` set and the venv `bin` folder first on `PATH`, so
console scripts installed by dependencies work too.

`requires-python` is checked against the installed Python before anything
is installed. A mismatch is a clear error, not a broken run halfway.

## JavaScript and TypeScript

Dependencies come from `package.json` (`dependencies` only;
`devDependencies` are not installed, except that a declared `typescript`
dependency is used as the project's `tsc`, so TypeScript projects no
longer need a global install). When `package-lock.json` is present, the
install is `npm ci` from the lockfile; without one it is `npm install`.
The copy of `package.json` that npm installs from has the project's own
`scripts` removed: installing dependencies never runs the project's
`prepare` or `postinstall`. Dependency lifecycle scripts still run, as
with any npm install.

The prepared `node_modules` lives in the cache. CommonJS entries find it
through `NODE_PATH`. Node's ES module loader ignores `NODE_PATH`, so for
an ES module entry (`"type": "module"` or `.mjs`) with no `node_modules`
of its own, OpenWork links the cached folder into the project as
`node_modules` (a symlink, or a junction on Windows, which needs no
administrator rights). A real `node_modules` folder is never touched and
always wins. Add `node_modules` to the project's `.gitignore` as usual;
`ow clean` removes the cache and the next run repairs the link.

`engines.node` in `package.json` is checked against the installed Node,
like `requires-python`.

## Cache layout and invalidation

Environments live under the cache folder:

```text
<cache>/deps/python-<key>/venv
<cache>/deps/javascript-<key>/node_modules
```

The key hashes the dependency declarations, the contents of local path
dependencies (a `./vendor/pkg.whl` wheel, a `file:./local-pkg` folder),
the runtime and installer versions, and the platform. Changing a
declaration or a local dependency therefore builds a fresh environment
instead of mutating a shared one, and two projects with the same
dependencies share one environment wherever their folders sit. The build
happens in a temporary folder and is renamed into place, so a killed
install leaves nothing half-built; a lock serializes concurrent first
runs, and a lock left by a dead process is taken over.

The cache folder is the system temporary folder (`openwork-<user>`), or
`OW_CACHE_DIR` when set. Environments unused for 90 days are removed
opportunistically; `ow clean` removes all of them (they are rebuilt on
the next run), and `ow clean --dry-run` only lists them. `ow doctor`
reports the cache location, the number of prepared environments and their
size, also as JSON.

Installs time out after 600 seconds by default; raise the limit with
`OW_DEPS_TIMEOUT_SECS`. A failed install reports the exact pip/npm
command, so it can be retried by hand.

## Offline and opting out

```sh
ow run --offline app.ow   # only reuse a prepared environment
ow run --no-deps app.ow   # do not prepare anything (the old behaviour)
```

`--offline` (or `OW_OFFLINE=1`, or `offline = true` in the config file)
never downloads: a prepared environment is reused, local path
dependencies are still installed because they need no network, and
anything else fails with a message that says what to do. `--no-deps` (or
`OW_NO_DEPS=1`, or `dependencies = "off"` in the config) runs with
whatever the machine already has.

## Compile, certificate and info

`ow compile` records the dependency manifest in the wrapper:

```ow
let dependencies = "python:<sha256>"
```

The certificate covers the wrapper, so it also covers which dependency
set the app was compiled with. The dependency files themselves stay in
the project folder and travel with it; on another machine the first
`ow run` prepares the environment there. `ow info` shows the declared
set, whether it still matches the wrapper, and whether an environment is
already prepared; `ow run` warns when the declarations changed since
`ow compile` and uses the current set.

## Limits

- A Python or Node runtime must already be installed. Downloading a
  pinned standalone toolchain when the machine has none, or the wrong
  version, is a documented reserve, not implemented: it needs signed,
  checksummed downloads per platform (python-build-standalone, official
  Node tarballs), a size and update policy, and care with antivirus
  reputation, and it belongs with the signing work. Until then,
  `requires-python` and `engines.node` mismatches are clear errors and
  `ow doctor` prints the exact install command for the system.
- Python environments need the `venv` module (on Debian/Ubuntu, the
  `python3-venv` package); the error says so when it is missing.
- Only `dependencies` are installed for JavaScript, and only
  `[project] dependencies` for Python: development and optional groups
  stay the project's own business.
- Workspaces/monorepos (`workspaces` in `package.json`, uv/Poetry lock
  files) are not resolved; declare the app's runtime dependencies in the
  files above.
- The cache is per user and per machine. It is not part of the delivered
  project and never needs to be sent.
