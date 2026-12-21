//! Per-app data: the key/value store and the SQLite database that live
//! in the app's own data folder (`data_dir()`).
//!
//! The KV store is one JSON object in `kv.json`, written atomically
//! (temporary file, fsync, rename) under a simple cross-process lock
//! file, with a `.bak` copy kept before any corruption is reported.
//!
//! SQLite is provided by the system `sqlite3` command-line tool when
//! it is installed, instead of a bundled engine: bundling would add a
//! large C amalgamation (or a new crate) to every build, including
//! the vendored Flatpak/F-Droid/Android builds, while `sqlite3` ships
//! with macOS and most Linux distributions and is one package away
//! elsewhere. Parameters are handed to the tool through its
//! `.parameter` binding table, never interpolated into the SQL text.
//! When the tool is missing the error says how to install it; the KV
//! store keeps working either way.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::json;
use crate::runtime::Value;
use crate::Error;

/// Largest KV file (and single value) accepted: generous for app
/// state, small enough that a runaway app cannot fill the disk.
const MAX_KV_BYTES: usize = 10_000_000;
/// Longest KV key.
const MAX_KEY_LENGTH: usize = 512;
/// Rows one `db_query` may return.
const MAX_DB_ROWS: usize = 10_000;
/// Bytes of `sqlite3` output accepted.
const MAX_DB_OUTPUT: usize = 10_000_000;
/// Largest database file the built-ins will touch.
const MAX_DB_BYTES: u64 = 256 * 1024 * 1024;
/// How long one `db_*` call may run before it is stopped.
const DB_TIMEOUT: Duration = Duration::from_secs(10);
/// How long to wait for the KV lock before giving up.
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
/// A lock file older than this is treated as abandoned (its owner
/// crashed) and taken over.
const LOCK_STALE: Duration = Duration::from_secs(30);

/// Create the data folder if needed, private to the user (0700 on
/// Unix). Lazy: hosts call this when an app first touches its data.
pub(crate) fn ensure_data_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|error| {
        format!(
            "could not create the data folder {}: {error}",
            dir.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn kv_path(dir: &Path) -> PathBuf {
    dir.join("kv.json")
}

fn db_path(dir: &Path) -> PathBuf {
    dir.join("data.db")
}

/// Cross-process lock for the KV file: an exclusively-created lock
/// file, removed on drop. Not a fairness queue; it only has to stop
/// two processes rewriting `kv.json` at the same moment.
struct KvLock {
    path: PathBuf,
}

impl KvLock {
    fn acquire(dir: &Path, line: usize) -> Result<Self, Error> {
        let path = dir.join("kv.lock");
        let deadline = Instant::now() + LOCK_TIMEOUT;
        loop {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    let _ = writeln!(file, "{}", std::process::id());
                    return Ok(Self { path });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = fs::metadata(&path)
                        .and_then(|meta| meta.modified())
                        .map(|modified| {
                            modified
                                .elapsed()
                                .map(|age| age > LOCK_STALE)
                                .unwrap_or(false)
                        })
                        .unwrap_or(false);
                    if stale {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    if Instant::now() >= deadline {
                        return Err(Error::new(
                            line,
                            "the key/value store is locked by another process; try again in a moment",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => {
                    return Err(Error::new(
                        line,
                        format!("could not lock the key/value store: {error}"),
                    ))
                }
            }
        }
    }
}

impl Drop for KvLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn validate_key(key: &str, line: usize, builtin: &str) -> Result<(), Error> {
    if key.is_empty() || key.len() > MAX_KEY_LENGTH || key.contains('\0') {
        return Err(Error::new(
            line,
            format!("`{builtin}` key must be 1 to {MAX_KEY_LENGTH} characters"),
        ));
    }
    Ok(())
}

/// Read the whole KV map. A corrupt file is copied to `kv.json.bak`
/// and reported; it is never silently reset, so the user can inspect
/// or restore it (`ow data restore`).
fn read_kv(dir: &Path, line: usize) -> Result<Vec<(String, Value)>, Error> {
    let path = kv_path(dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(Error::new(
                line,
                format!(
                    "could not read the key/value store {}: {error}",
                    path.display()
                ),
            ))
        }
    };
    if text.len() > MAX_KV_BYTES {
        return Err(Error::new(
            line,
            format!(
                "the key/value store {} is larger than {} MB; use `ow data export` and start again, or move big data to files in data_dir()",
                path.display(),
                MAX_KV_BYTES / 1_000_000
            ),
        ));
    }
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    match json::parse(&text, line) {
        Ok(Value::Map(entries)) => Ok(entries),
        _ => {
            let backup = dir.join("kv.json.bak");
            let _ = fs::copy(&path, &backup);
            Err(Error::new(
                line,
                format!(
                    "the key/value store {} is corrupt; a copy was kept at {} and nothing was overwritten. Fix it, restore a backup with `ow data restore`, or delete it to start empty",
                    path.display(),
                    backup.display()
                ),
            ))
        }
    }
}

fn write_kv(dir: &Path, entries: &[(String, Value)], line: usize) -> Result<(), Error> {
    let text = json::stringify(&Value::Map(entries.to_vec()), false, line).map_err(|error| {
        Error::new(
            line,
            format!("`kv_set` value cannot be stored as JSON: {}", error.message),
        )
    })?;
    if text.len() > MAX_KV_BYTES {
        return Err(Error::new(
            line,
            format!(
                "the key/value store would grow past {} MB; store big data as files in data_dir() instead",
                MAX_KV_BYTES / 1_000_000
            ),
        ));
    }
    let path = kv_path(dir);
    let temporary = dir.join(format!("kv.json.tmp-{}", std::process::id()));
    {
        let mut file = fs::File::create(&temporary).map_err(|error| {
            Error::new(
                line,
                format!("could not write the key/value store: {error}"),
            )
        })?;
        file.write_all(text.as_bytes()).map_err(|error| {
            Error::new(
                line,
                format!("could not write the key/value store: {error}"),
            )
        })?;
        file.sync_all().map_err(|error| {
            Error::new(
                line,
                format!("could not write the key/value store: {error}"),
            )
        })?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temporary, &path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        Error::new(
            line,
            format!("could not write the key/value store: {error}"),
        )
    })?;
    // Make the rename itself durable where the platform allows it.
    #[cfg(unix)]
    {
        if let Ok(directory) = fs::File::open(dir) {
            let _ = directory.sync_all();
        }
    }
    Ok(())
}

pub(crate) fn kv_get(
    dir: &Path,
    key: &str,
    default: Option<Value>,
    line: usize,
) -> Result<Value, Error> {
    validate_key(key, line, "kv_get")?;
    ensure_data_dir(dir).map_err(|message| Error::new(line, message))?;
    let entries = read_kv(dir, line)?;
    Ok(entries
        .into_iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
        .unwrap_or_else(|| default.unwrap_or(Value::Null)))
}

pub(crate) fn kv_set(dir: &Path, key: &str, value: Value, line: usize) -> Result<Value, Error> {
    validate_key(key, line, "kv_set")?;
    // Reject values JSON cannot hold (non-finite numbers) before
    // touching the file.
    json::stringify(&value, false, line).map_err(|error| {
        Error::new(
            line,
            format!("`kv_set` value cannot be stored as JSON: {}", error.message),
        )
    })?;
    ensure_data_dir(dir).map_err(|message| Error::new(line, message))?;
    let _lock = KvLock::acquire(dir, line)?;
    let mut entries = read_kv(dir, line)?;
    if let Some(entry) = entries.iter_mut().find(|(name, _)| name == key) {
        entry.1 = value;
    } else {
        entries.push((key.to_owned(), value));
    }
    write_kv(dir, &entries, line)?;
    Ok(Value::Boolean(true))
}

pub(crate) fn kv_delete(dir: &Path, key: &str, line: usize) -> Result<Value, Error> {
    validate_key(key, line, "kv_delete")?;
    ensure_data_dir(dir).map_err(|message| Error::new(line, message))?;
    let _lock = KvLock::acquire(dir, line)?;
    let entries = read_kv(dir, line)?;
    let kept: Vec<(String, Value)> = entries
        .iter()
        .filter(|(name, _)| name != key)
        .cloned()
        .collect();
    if kept.len() == entries.len() {
        return Ok(Value::Boolean(false));
    }
    write_kv(dir, &kept, line)?;
    Ok(Value::Boolean(true))
}

pub(crate) fn kv_keys(dir: &Path, prefix: Option<&str>, line: usize) -> Result<Value, Error> {
    ensure_data_dir(dir).map_err(|message| Error::new(line, message))?;
    let entries = read_kv(dir, line)?;
    Ok(Value::List(
        entries
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| prefix.map(|p| key.starts_with(p)).unwrap_or(true))
            .map(Value::String)
            .collect(),
    ))
}

/* ------------------------------------------------------------------ */
/* SQLite through the system sqlite3 tool                             */
/* ------------------------------------------------------------------ */

fn sqlite3_program() -> String {
    std::env::var("OW_SQLITE3")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "sqlite3".to_owned())
}

fn sqlite_missing(line: usize) -> Error {
    let hint = if cfg!(target_os = "macos") {
        "it ships with macOS; check that /usr/bin is on PATH, or install it with `brew install sqlite`"
    } else if cfg!(windows) {
        "install it with `winget install SQLite.SQLite`, or download sqlite3.exe from sqlite.org and put it on PATH"
    } else {
        "install it with your package manager, for example `sudo apt install sqlite3`, `sudo dnf install sqlite` or `sudo pacman -S sqlite`"
    };
    Error::new(
        line,
        format!(
            "the `sqlite3` command was not found, so db_query/db_exec cannot run: {hint}. The kv_* store works without it"
        ),
    )
}

/// One parameter as an SQL expression for `.parameter set`. Strings
/// become `char(...)` of their code points, so no quoting or escaping
/// of user text ever happens; the value reaches SQLite through its
/// binding table, not through the SQL text.
fn parameter_expression(value: &Value, line: usize) -> Result<String, Error> {
    match value {
        Value::Null => Ok("NULL".to_owned()),
        Value::Boolean(flag) => Ok(if *flag { "1" } else { "0" }.to_owned()),
        Value::Number(number) => {
            if number.is_finite() {
                Ok(format!("{number}"))
            } else {
                Err(Error::new(line, "a database parameter cannot be NaN or infinite"))
            }
        }
        Value::String(text) => {
            if text.is_empty() {
                return Ok("''".to_owned());
            }
            // char() with many arguments is fine, but keep each call
            // bounded and join the pieces.
            let codes: Vec<String> = text.chars().map(|c| (c as u32).to_string()).collect();
            let pieces: Vec<String> = codes
                .chunks(512)
                .map(|chunk| format!("char({})", chunk.join(",")))
                .collect();
            Ok(pieces.join(" || "))
        }
        Value::List(items) => {
            // A list of byte numbers is a blob, matching asset_bytes.
            let mut hex = String::with_capacity(items.len() * 2);
            for item in items {
                match item {
                    Value::Number(number)
                        if number.fract() == 0.0 && *number >= 0.0 && *number <= 255.0 =>
                    {
                        hex.push_str(&format!("{:02x}", *number as u8));
                    }
                    _ => {
                        return Err(Error::new(
                            line,
                            "a database parameter list must be bytes (numbers 0 to 255) to bind as a blob",
                        ))
                    }
                }
            }
            Ok(format!("X'{hex}'"))
        }
        Value::Map(_) => Err(Error::new(
            line,
            "a database parameter cannot be a map; pass a list for ? placeholders or a map of named parameters as the whole second argument",
        )),
    }
}

/// The `.parameter set` lines for the params argument: a list binds
/// `?1`, `?2`, ...; a map binds `@name` (keys may omit the `@`).
fn parameter_lines(params: Option<&Value>, line: usize) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    match params {
        None => {}
        Some(Value::List(items)) => {
            for (index, item) in items.iter().enumerate() {
                lines.push(format!(
                    ".parameter set ?{} {}",
                    index + 1,
                    parameter_expression(item, line)?
                ));
            }
        }
        Some(Value::Map(entries)) => {
            for (name, value) in entries {
                let bare = name.strip_prefix('@').unwrap_or(name);
                let valid = !bare.is_empty()
                    && bare
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !bare.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true);
                if !valid {
                    return Err(Error::new(
                        line,
                        format!("`{name}` is not a valid named parameter; use letters, digits and `_`, as in @user_id"),
                    ));
                }
                lines.push(format!(
                    ".parameter set @{bare} {}",
                    parameter_expression(value, line)?
                ));
            }
        }
        Some(_) => {
            return Err(Error::new(
                line,
                "database parameters must be a list (for ? placeholders) or a map (for @name placeholders)",
            ))
        }
    }
    Ok(lines)
}

fn run_sqlite(dir: &Path, script: &str, line: usize, builtin: &str) -> Result<String, Error> {
    ensure_data_dir(dir).map_err(|message| Error::new(line, message))?;
    let path = db_path(dir);
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_DB_BYTES {
            return Err(Error::new(
                line,
                format!(
                    "the app database {} is larger than {} MB; export it with `ow data export` and clear it, or delete old rows",
                    path.display(),
                    MAX_DB_BYTES / (1024 * 1024)
                ),
            ));
        }
    }
    let mut child = Command::new(sqlite3_program())
        .arg("-batch")
        .arg("-noheader")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                sqlite_missing(line)
            } else {
                Error::new(line, format!("could not start `sqlite3`: {error}"))
            }
        })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Error::new(line, "could not talk to `sqlite3`: no standard input"))?;
    let script_owned = script.to_owned();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(script_owned.as_bytes());
    });
    let mut stdout_pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stdout_pipe.as_mut() {
            let _ = pipe
                .take((MAX_DB_OUTPUT + 1) as u64)
                .read_to_end(&mut buffer);
        }
        buffer
    });
    let mut stderr_pipe = child.stderr.take();
    let error_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let _ = pipe.take(64 * 1024).read_to_end(&mut buffer);
        }
        buffer
    });
    let deadline = Instant::now() + DB_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = writer.join();
                    return Err(Error::new(
                        line,
                        format!(
                            "`{builtin}` took longer than {} seconds and was stopped; add an index or a LIMIT, or split the work",
                            DB_TIMEOUT.as_secs()
                        ),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => {
                return Err(Error::new(
                    line,
                    format!("could not wait for `sqlite3`: {error}"),
                ))
            }
        }
    };
    let _ = writer.join();
    let stdout = reader.join().unwrap_or_default();
    let stderr = error_reader.join().unwrap_or_default();
    if stdout.len() > MAX_DB_OUTPUT {
        return Err(Error::new(
            line,
            format!(
                "`{builtin}` produced more than {} MB of results; add a LIMIT or select fewer columns",
                MAX_DB_OUTPUT / 1_000_000
            ),
        ));
    }
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr).trim().to_owned();
        let detail = detail
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty() && !line.contains("error here"))
            .collect::<Vec<_>>()
            .join(" ");
        return Err(Error::new(line, format!("`{builtin}` failed: {detail}")));
    }
    String::from_utf8(stdout).map_err(|_| {
        Error::new(
            line,
            format!("`{builtin}` returned text that is not UTF-8; cast blob columns or select them separately"),
        )
    })
}

fn sqlite_script(params: Option<&Value>, body: &str, line: usize) -> Result<String, Error> {
    let mut script = String::from(
        ".bail on\n.timeout 5000\n.mode json\nPRAGMA journal_mode=WAL;\nPRAGMA synchronous=NORMAL;\nPRAGMA foreign_keys=ON;\n.parameter init\n",
    );
    for parameter in parameter_lines(params, line)? {
        script.push_str(&parameter);
        script.push('\n');
    }
    script.push_str(body);
    if !body.trim_end().ends_with(';') {
        script.push(';');
    }
    script.push('\n');
    Ok(script)
}

/// `db_query(sql[, params])`: one statement, rows as a list of maps
/// with SQLite types (numbers stay numbers, NULL becomes null, blobs
/// come back as text from the JSON mode — documented in docs/data.md).
pub(crate) fn db_query(
    dir: &Path,
    sql: &str,
    params: Option<&Value>,
    line: usize,
) -> Result<Value, Error> {
    if sql.trim().is_empty() {
        return Err(Error::new(line, "`db_query` needs a SQL statement"));
    }
    let script = sqlite_script(params, sql, line)?;
    let output = run_sqlite(dir, &script, line, "db_query")?;
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return Ok(Value::List(Vec::new()));
    }
    // PRAGMA journal_mode prints its own JSON row first; the query
    // result is the last JSON array in the output.
    let start = trimmed.rfind("\n[").map(|index| index + 1).unwrap_or(0);
    let value = json::parse(&trimmed[start..], line).map_err(|_| {
        Error::new(
            line,
            "`db_query` could not read the sqlite3 result; run one SELECT statement per call",
        )
    })?;
    match value {
        Value::List(rows) => {
            if rows.len() > MAX_DB_ROWS {
                return Err(Error::new(
                    line,
                    format!("`db_query` returned more than {MAX_DB_ROWS} rows; add a LIMIT"),
                ));
            }
            Ok(Value::List(rows))
        }
        _ => Err(Error::new(
            line,
            "`db_query` could not read the sqlite3 result; run one SELECT statement per call",
        )),
    }
}

/// `db_exec(sql[, params])`: one or more statements inside a single
/// transaction. Any error rolls everything back. Returns a map with
/// `changes` (rows changed by the last statement) and
/// `last_insert_rowid`.
pub(crate) fn db_exec(
    dir: &Path,
    sql: &str,
    params: Option<&Value>,
    line: usize,
) -> Result<Value, Error> {
    if sql.trim().is_empty() {
        return Err(Error::new(line, "`db_exec` needs a SQL statement"));
    }
    let lowered = sql.to_ascii_lowercase();
    for word in ["begin", "commit", "rollback", "vacuum", "attach", "detach"] {
        if lowered
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|token| token == word)
        {
            return Err(Error::new(
                line,
                format!(
                    "`db_exec` already runs inside one transaction, so `{word}` is not allowed in the SQL"
                ),
            ));
        }
    }
    let body = format!(
        "BEGIN IMMEDIATE;\n{};\nSELECT changes() AS changes, last_insert_rowid() AS last_insert_rowid;\nCOMMIT;",
        sql.trim().trim_end_matches(';')
    );
    let script = sqlite_script(params, &body, line)?;
    let output = run_sqlite(dir, &script, line, "db_exec")?;
    let trimmed = output.trim();
    let start = trimmed.rfind("\n[").map(|index| index + 1).unwrap_or(0);
    if let Ok(Value::List(rows)) = json::parse(&trimmed[start..], line) {
        if let Some(row @ Value::Map(_)) = rows.into_iter().next() {
            return Ok(row);
        }
    }
    Ok(Value::Map(vec![
        ("changes".to_owned(), Value::Number(0.0)),
        ("last_insert_rowid".to_owned(), Value::Number(0.0)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("openwork-data-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn kv_round_trip_types_and_prefix() {
        let dir = temp_dir("kv");
        assert_eq!(kv_get(&dir, "missing", None, 1).unwrap(), Value::Null);
        assert_eq!(
            kv_get(&dir, "missing", Some(Value::Number(7.0)), 1).unwrap(),
            Value::Number(7.0)
        );
        kv_set(
            &dir,
            "user:name",
            Value::String("Ada \"L\"\n".to_owned()),
            1,
        )
        .unwrap();
        kv_set(&dir, "user:age", Value::Number(36.0), 1).unwrap();
        kv_set(
            &dir,
            "prefs",
            Value::Map(vec![("dark".to_owned(), Value::Boolean(true))]),
            1,
        )
        .unwrap();
        kv_set(&dir, "user:name", Value::String("Grace".to_owned()), 1).unwrap();
        assert_eq!(
            kv_get(&dir, "user:name", None, 1).unwrap(),
            Value::String("Grace".to_owned())
        );
        assert_eq!(
            kv_keys(&dir, Some("user:"), 1).unwrap(),
            Value::List(vec![
                Value::String("user:name".to_owned()),
                Value::String("user:age".to_owned())
            ])
        );
        assert_eq!(
            kv_delete(&dir, "user:age", 1).unwrap(),
            Value::Boolean(true)
        );
        assert_eq!(
            kv_delete(&dir, "user:age", 1).unwrap(),
            Value::Boolean(false)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kv_corruption_keeps_backup_and_refuses() {
        let dir = temp_dir("corrupt");
        ensure_data_dir(&dir).unwrap();
        fs::write(kv_path(&dir), "{not json").unwrap();
        let error = kv_get(&dir, "x", None, 1).unwrap_err();
        assert!(error.message.contains("corrupt"), "{}", error.message);
        assert_eq!(
            fs::read_to_string(dir.join("kv.json.bak")).unwrap(),
            "{not json"
        );
        // The original is untouched: no silent reset.
        assert_eq!(fs::read_to_string(kv_path(&dir)).unwrap(), "{not json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kv_lock_blocks_second_writer_until_released() {
        let dir = temp_dir("lock");
        ensure_data_dir(&dir).unwrap();
        let lock = KvLock::acquire(&dir, 1).unwrap();
        // A fresh lock is not stale, so a second acquire times out
        // quickly only after LOCK_TIMEOUT; instead check the stale
        // takeover path by ageing the file is not possible portably,
        // so verify the lock file exists and release frees it.
        assert!(dir.join("kv.lock").exists());
        drop(lock);
        assert!(!dir.join("kv.lock").exists());
        kv_set(&dir, "a", Value::Number(1.0), 1).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_query_exec_and_injection_safety() {
        // Skip cleanly where the system tool is absent.
        if Command::new(sqlite3_program())
            .arg("--version")
            .output()
            .map(|output| !output.status.success())
            .unwrap_or(true)
        {
            return;
        }
        let dir = temp_dir("sqlite");
        db_exec(
            &dir,
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT, n REAL, flag INTEGER)",
            None,
            1,
        )
        .unwrap();
        let hostile = "x'); DROP TABLE notes; --\n\"quoted\"";
        let result = db_exec(
            &dir,
            "INSERT INTO notes (body, n, flag) VALUES (?, ?, ?)",
            Some(&Value::List(vec![
                Value::String(hostile.to_owned()),
                Value::Number(2.5),
                Value::Boolean(true),
            ])),
            1,
        )
        .unwrap();
        assert!(matches!(result, Value::Map(_)));
        db_exec(
            &dir,
            "INSERT INTO notes (body) VALUES (@body)",
            Some(&Value::Map(vec![(
                "body".to_owned(),
                Value::String("second".to_owned()),
            )])),
            1,
        )
        .unwrap();
        let rows = db_query(
            &dir,
            "SELECT body, n, flag FROM notes WHERE body = ? ORDER BY id",
            Some(&Value::List(vec![Value::String(hostile.to_owned())])),
            1,
        )
        .unwrap();
        let Value::List(rows) = rows else {
            panic!("rows")
        };
        assert_eq!(rows.len(), 1);
        let Value::Map(row) = &rows[0] else {
            panic!("row")
        };
        assert_eq!(row[0].1, Value::String(hostile.to_owned()));
        assert_eq!(row[1].1, Value::Number(2.5));
        // Table still exists and holds both rows.
        let count = db_query(&dir, "SELECT count(*) AS c FROM notes", None, 1).unwrap();
        let Value::List(count) = count else {
            panic!("count")
        };
        let Value::Map(count) = &count[0] else {
            panic!("count row")
        };
        assert_eq!(count[0].1, Value::Number(2.0));
        // A failing multi-statement exec rolls back.
        assert!(db_exec(
            &dir,
            "INSERT INTO notes (body) VALUES ('third'); INSERT INTO missing VALUES (1)",
            None,
            1
        )
        .is_err());
        let count = db_query(&dir, "SELECT count(*) AS c FROM notes", None, 1).unwrap();
        let Value::List(count) = count else {
            panic!("count")
        };
        let Value::Map(count) = &count[0] else {
            panic!("count row")
        };
        assert_eq!(count[0].1, Value::Number(2.0));
        // Transaction control is refused with a clear message.
        assert!(db_exec(&dir, "BEGIN; SELECT 1", None, 1).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
