# Per-app data and declared arguments

Every app gets its own data folder and may declare typed arguments.
Together they cover the two things a small app usually needs to be
usable by someone else: somewhere to keep state, and a way to ask
for inputs without hand-parsing the command line.

## The data folder

```text
~/.openwork/data/<app>/
```

`$OW_HOME` moves the whole `~/.openwork` tree, data included. The
identity is the app **name** — the project name for a compiled app,
the file stem for a plain `.ow` file — the same name the secret vault
uses (`ow secret set <app> ...`). Data therefore survives
recompilation and updates. The other side of that choice: two
different apps with the same name share a folder, exactly as they
share vault entries. Rename one of them if that is not what you want.

The folder is created lazily on first use, mode `0700` on Unix, and
is available to every language:

- `.ow`: `data_dir()` returns the path.
- Every language: the `OW_DATA_DIR` environment variable points at
  it, including for apps that declare permissions (it is injected by
  the runner and never scrubbed from the child environment).

With a `[permissions]` manifest the data folder is the app's
sandbox: `kv_*`, `db_*` and `read`/`write` inside it are always
allowed, `env("OW_DATA_DIR")` and `env("OW_ARG_...")` need no
declaration, and everything outside the folder stays gated by the
manifest. See [trust.md](trust.md).

`ow test` runs each test file against a throwaway data folder, so
tests can use `kv_*`/`db_*` without touching real app data. `ow repl`
uses the folder of the app named `repl`. A program read from standard
input (`ow run -`) uses the folder of the app named `stdin`.

## Key/value store (`.ow`)

```ow
let runs = kv_get("runs", 0) + 1
kv_set("runs", runs)
print kv_keys("user:")
kv_delete("runs")
```

- `kv_get(key[, default])` returns the stored JSON value (text,
  number, bool, list, map or `null`), or the default (`null` when
  omitted) when the key is absent.
- `kv_set(key, value)` stores any JSON value and returns `true`.
- `kv_delete(key)` returns whether the key existed.
- `kv_keys([prefix])` lists keys in insertion order, optionally only
  those starting with the prefix.

Storage is one JSON object in `kv.json` inside the data folder.
Writes are atomic (temporary file, fsync, rename) under a simple
cross-process lock file, so two runs of the same app cannot corrupt
each other; a lock abandoned by a crashed process is taken over
after 30 seconds. Limits: keys up to 512 characters, the whole store
up to 10 MB — bigger data belongs in files under `data_dir()`. If
`kv.json` is corrupt, the built-ins refuse, copy it to `kv.json.bak`
and say so; nothing is silently reset.

## SQLite (`.ow`)

```ow
db_exec("CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY, body TEXT)")
db_exec("INSERT INTO notes (body) VALUES (?)", ["hello"])
let rows = db_query("SELECT id, body FROM notes WHERE body = ?", ["hello"])
print rows[0].body
```

- `db_query(sql[, params])` runs one statement and returns rows as a
  list of maps with SQLite types: numbers stay numbers, `NULL`
  becomes `null`, text stays text. Blob columns come back as text
  (the JSON output mode of the tool); cast or hex them in SQL when
  that matters.
- `db_exec(sql[, params])` runs one or more statements inside a
  single transaction — any error rolls everything back — and returns
  a map with `changes` (rows changed by the last statement) and
  `last_insert_rowid`. Transaction-control statements (`BEGIN`,
  `COMMIT`, `ROLLBACK`, `VACUUM`, `ATTACH`, `DETACH`) are refused,
  because the transaction is already managed.
- Parameters are a list for `?` placeholders or a map for `@name`
  placeholders. They are handed to SQLite through its parameter
  binding table, never interpolated into the SQL text, so a value
  like `x'); DROP TABLE notes; --` is stored as plain text. A list
  of byte numbers (0–255) binds as a blob, matching `asset_bytes`.

The database file is `data.db` in the data folder, in WAL mode with
foreign keys on and a 5-second busy timeout. Limits: 10,000 rows and
10 MB of output per query, a 256 MB database file, and 10 seconds
per call before it is stopped.

### Why the system `sqlite3` tool

SQLite is provided by the `sqlite3` command-line tool installed on
the machine, not by a bundled engine. Bundling would add a large C
amalgamation (or a new crate) to every build — including the
vendored Flatpak, F-Droid and Android builds, where every dependency
must be declared and reproduced from source — while `sqlite3` ships
with macOS and most Linux distributions and is one package away
elsewhere (`sudo apt install sqlite3`, `winget install
SQLite.SQLite`). Set `OW_SQLITE3` to point at a specific binary.
When the tool is missing, `db_query`/`db_exec` fail with install
instructions for the platform; the `kv_*` store keeps working.

Honest limits of this choice: each call starts a process (fine for
app-scale work, not for thousands of tiny queries in a loop — batch
them into one `db_exec`), and there is no streaming of huge results.

Other languages use `OW_DATA_DIR` directly: the folder is theirs to
organize, and `data.db` is a normal SQLite file any library can open.

## Managing data: `ow data`

```text
ow data list
ow data path <app>
ow data export <app> <file.owdata>
ow data import <app> <file.owdata> [--force]
ow data backup <app>
ow data restore <app> [file.owdata] [--yes]
ow data verify <app> [file.owdata]
ow data clear <app> [--yes]
```

Export writes one portable `.owdata` archive: a manifest with the
app name and a SHA-256 per file, then the file bytes. No compression
and no new dependency; lock and temporary files are excluded, SQLite
`-wal`/`-shm` files travel so uncheckpointed transactions are not
lost, and symlinks are never followed. Import verifies every hash
and every path before writing anything, stages into a sibling folder
and swaps it in, and refuses to replace existing data without
`--force`. Backup writes a timestamped archive under
`~/.openwork/backups/`; restore takes the latest (or a given file)
and asks first unless `--yes`. Clear deletes the folder, also asking
first unless `--yes`. Limits: 10,000 files, 512 MB per archive.

`ow data verify <app>` is a restore drill for the latest backup (or
for a given archive): it checks every path and SHA-256, extracts the
archive into a throwaway folder, re-reads and re-hashes what landed
on disk, and removes the staging folder. Current data is never
touched, so a backup you have never tested stops being a hope: run
`verify` after `backup`, or on a schedule, and a damaged archive
fails loudly with the entry that does not match.

## Declared arguments

An app declares its inputs in `openwork.toml`:

```toml
[[args]]
name = "count"
type = "number"        # string, number, bool, choice, file, dir
label = "How many"
default = 3
help = "Items to process"

[[args]]
name = "mode"
type = "choice"
choices = ["fast", "slow"]
required = true

[[args]]
name = "verbose"
type = "bool"
```

`name` is lowercase letters, digits, `-` and `_`, starting with a
letter. `label` defaults to the name. A `required` argument cannot
also have a `default`. The declaration is validated at compile time;
`ow compile` records it in the wrapper under the certificate and
`ow info` (text and `--json`) shows it.

Running:

```text
ow run app.ow -- --mode fast --count 5 --verbose extra
ow run app.ow -- --help
```

`--name value` and `--name=value` both work; booleans accept
`--verbose`, `--no-verbose` and `--verbose=true|false`. Types are
checked (`number` must parse, `choice` must be one of the declared
values, `file`/`dir` must exist), unknown flags and missing required
arguments are clear errors, and `--help` after `--` prints the
generated argument help without running anything (or asking consent).
Positional leftovers stay available exactly as before.

Reading values:

- `.ow`: `arg("count")` returns the typed value (number, bool or
  text). Optional arguments without a default read as `null`
  (`false` for bools), so the result is predictable. `arg(index)` and
  the new `args()` keep giving positional arguments as text.
- Other languages: `OW_ARG_COUNT`, `OW_ARG_MODE`, ... environment
  variables (name uppercased, `-` becomes `_`), injected and never
  scrubbed, like `OW_DATA_DIR`. Booleans arrive as `true`/`false`.

Apps without `[[args]]` behave exactly as before: tokens after `--`
pass through untouched.

The Launcher renders a form from the declaration before running an
app that declares arguments — a field per argument (checkbox for
bool, dropdown for choice, number input, path text for file/dir),
with validation and values remembered per app for the next run.
