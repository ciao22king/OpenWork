//! Automatic Python and JavaScript dependencies.
//!
//! A Python project declares dependencies in PEP 723 inline metadata in its
//! entry file, in `requirements.txt`, or in `pyproject.toml`
//! (`[project] dependencies`). A JavaScript or TypeScript project declares
//! them in `package.json` (`dependencies`), locked by `package-lock.json`
//! when present. On `ow run`, the declared set is installed once into an
//! isolated environment under the OpenWork cache and reused while nothing
//! changed:
//!
//! ```text
//! <cache>/deps/python-<key>/venv          a `python -m venv` environment
//! <cache>/deps/javascript-<key>/node_modules
//! ```
//!
//! The key hashes the dependency declarations, the contents of local path
//! dependencies, the runtime version and the platform, so a changed
//! declaration builds a fresh environment instead of mutating a shared one,
//! and two projects with the same dependencies share one environment. The
//! build happens in a temporary sibling folder and is renamed into place, so
//! a killed install never leaves a half-built environment behind; a lock
//! serializes concurrent first runs. `ow compile` records the manifest hash
//! in the wrapper (`let dependencies = "python:<sha256>"`), which the
//! certificate covers; `ow info` compares it with the project as it is now.
//!
//! Nothing is installed silently: the first run says on standard error what
//! it installs, from which files, and where. `--no-deps` restores the old
//! behaviour (run with whatever the machine has), `--offline` (or
//! `OW_OFFLINE=1`) only reuses a prepared environment, plus local path
//! dependencies, which need no network. `OW_CACHE_DIR` moves the cache.
//!
//! Standalone toolchains (downloading a pinned Python or Node when the
//! machine has none, or the wrong version) are deliberately not part of
//! this: `requires-python` and `engines.node` are checked against the
//! installed runtime and a mismatch is a clear error. See
//! `docs/dependencies.md` for the design and the limits.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{cache_root, note, read_config, user_error, user_error_message};

static NO_DEPS_FLAG: AtomicBool = AtomicBool::new(false);
static OFFLINE_FLAG: AtomicBool = AtomicBool::new(false);

/// Record the `--no-deps` / `--offline` flags of one `ow run`.
pub(crate) fn set_run_flags(no_deps: bool, offline: bool) {
    NO_DEPS_FLAG.store(no_deps, Ordering::Relaxed);
    OFFLINE_FLAG.store(offline, Ordering::Relaxed);
}

fn env_flag(name: &str) -> bool {
    match env::var(name) {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

/// Whether dependency preparation is enabled: the flag wins, then the
/// environment, then `dependencies = "off"` in the config file.
pub(crate) fn deps_enabled() -> bool {
    if NO_DEPS_FLAG.load(Ordering::Relaxed) || env_flag("OW_NO_DEPS") {
        return false;
    }
    match read_config() {
        Ok(config) => !matches!(
            config.get("dependencies").map(|value| value.as_str()),
            Some("off") | Some("false") | Some("no")
        ),
        Err(_) => true,
    }
}

/// Whether only the cache (and local path dependencies) may be used.
pub(crate) fn offline() -> bool {
    if OFFLINE_FLAG.load(Ordering::Relaxed) || env_flag("OW_OFFLINE") {
        return true;
    }
    match read_config() {
        Ok(config) => matches!(
            config.get("offline").map(|value| value.as_str()),
            Some("true") | Some("yes") | Some("on") | Some("1")
        ),
        Err(_) => false,
    }
}

fn install_timeout() -> Duration {
    let seconds = env::var("OW_DEPS_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .unwrap_or(600);
    Duration::from_secs(seconds)
}

fn sha256_hex(data: &[u8]) -> String {
    crate::certificate::hex(&crate::certificate::digest(data))
}

/// The dependency declarations of one project, as found on disk.
#[derive(Debug, Clone)]
pub(crate) struct Manifest {
    /// `python` or `javascript`.
    pub kind: &'static str,
    /// Human-readable sources, e.g. `requirements.txt`, `PEP 723 metadata in main.py`.
    pub sources: Vec<String>,
    /// Hash of the declarations as written; recorded in the wrapper.
    pub manifest_hash: String,
    /// Normalized install input (absolute local paths), hashed into the key.
    install_input: String,
    /// Local path dependencies whose contents feed the key.
    local_paths: Vec<PathBuf>,
    /// True when every dependency is a local path (no network needed).
    local_only: bool,
    /// `requires-python` / `engines.node`, when declared.
    runtime_requirement: Option<String>,
    /// Number of declared dependencies.
    pub count: usize,
    /// For JavaScript: the `package.json` to install from (scripts removed,
    /// local `file:` paths made absolute) and the lockfile, when present.
    js_package_json: Option<String>,
    js_lock: Option<String>,
    /// For JavaScript: whether the entry is an ES module.
    pub esm: bool,
}

impl Manifest {
    /// The value `ow compile` writes into the wrapper.
    pub(crate) fn wrapper_value(&self) -> String {
        format!("{}:{}", self.kind, self.manifest_hash)
    }

    fn env_key(&self, runtime_version: &str, installer_version: &str) -> Result<String, String> {
        let mut material = String::new();
        material.push_str(self.kind);
        material.push('\n');
        material.push_str(&self.manifest_hash);
        material.push('\n');
        // Local paths are absolute in the install input; replace them with
        // a placeholder so the same dependency set shares one environment
        // wherever the project folder sits. Their contents are hashed
        // separately below.
        let mut install_input = self.install_input.clone();
        for local in &self.local_paths {
            install_input = install_input.replace(&local.display().to_string(), "<local>");
        }
        material.push_str(&install_input);
        material.push('\n');
        material.push_str(runtime_version);
        material.push('\n');
        material.push_str(installer_version);
        material.push('\n');
        material.push_str(env::consts::OS);
        material.push('/');
        material.push_str(env::consts::ARCH);
        for local in &self.local_paths {
            material.push('\n');
            material.push_str(
                &local
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            material.push('=');
            material.push_str(&hash_local_path(local)?);
        }
        Ok(sha256_hex(material.as_bytes()))
    }

    fn env_dir(&self, key: &str) -> PathBuf {
        deps_root().join(format!("{}-{}", self.kind, &key[..32]))
    }
}

/// Where dependency environments live.
pub(crate) fn deps_root() -> PathBuf {
    cache_root().join("deps")
}

fn ready_marker(env_dir: &Path) -> PathBuf {
    env_dir.join(".ow-deps-ready")
}

fn is_ready(env_dir: &Path) -> bool {
    ready_marker(env_dir).is_file()
}

/// Hash a local dependency: a file, or a folder tree (skipping version
/// control and cache folders). Bounded, so a stray huge folder is an error
/// with a clear message instead of a long hang.
fn hash_local_path(path: &Path) -> Result<String, String> {
    const MAX_FILES: usize = 10_000;
    const MAX_BYTES: u64 = 256 * 1024 * 1024;
    let mut files: Vec<PathBuf> = Vec::new();
    fn visit(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
        let entries = fs::read_dir(dir)
            .map_err(|error| format!("could not read {}: {error}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if matches!(
                    name.as_str(),
                    ".git" | "node_modules" | "__pycache__" | ".venv" | ".tox" | ".mypy_cache"
                ) {
                    continue;
                }
                visit(&path, files)?;
            } else if path.is_file() {
                files.push(path);
            }
        }
        Ok(())
    }
    if path.is_dir() {
        visit(path, &mut files)?;
    } else if path.is_file() {
        files.push(path.to_path_buf());
    } else {
        return Err(user_error_message(format!(
            "local dependency not found: {}",
            path.display()
        )));
    }
    if files.len() > MAX_FILES {
        return Err(user_error_message(format!(
            "local dependency {} has more than {MAX_FILES} files; point at the package folder itself",
            path.display()
        )));
    }
    files.sort();
    let mut material = String::new();
    let mut total: u64 = 0;
    for file in &files {
        let bytes = fs::read(file)
            .map_err(|error| format!("could not read {}: {error}", file.display()))?;
        total += bytes.len() as u64;
        if total > MAX_BYTES {
            return Err(user_error_message(format!(
                "local dependency {} is larger than 256 MB",
                path.display()
            )));
        }
        let relative = file.strip_prefix(path).unwrap_or(file);
        material.push_str(&relative.display().to_string());
        material.push('=');
        material.push_str(&sha256_hex(&bytes));
        material.push('\n');
    }
    Ok(sha256_hex(material.as_bytes()))
}

/// A lock on one environment key, held while it is built. The lock file
/// names its owner process; a lock whose owner is gone (or that is very
/// old) is stale and is taken over, so a killed install cannot wedge every
/// later run.
struct EnvLock {
    path: PathBuf,
}

impl Drop for EnvLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn process_alive(pid: u32) -> bool {
    crate::process_alive(pid)
}

fn acquire_env_lock(key: &str, env_dir: &Path) -> Result<EnvLock, String> {
    let locks = deps_root().join(".locks");
    fs::create_dir_all(&locks).map_err(|error| {
        user_error_message(format!(
            "could not create the dependency cache {}: {error}",
            locks.display()
        ))
    })?;
    let path = locks.join(format!("{key}.lock"));
    let deadline = std::time::Instant::now() + install_timeout() + Duration::from_secs(60);
    loop {
        if is_ready(env_dir) {
            // Another run finished while we waited; the caller rechecks.
            return Ok(EnvLock {
                path: PathBuf::new(),
            });
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                let _ = writeln!(file, "{}", std::process::id());
                return Ok(EnvLock { path });
            }
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(user_error_message(format!(
                    "could not create the dependency lock {}: {error}",
                    path.display()
                )));
            }
            Err(_) => {
                let stale = match fs::read_to_string(&path) {
                    Ok(text) => match text.trim().parse::<u32>() {
                        Ok(pid) => pid != std::process::id() && !process_alive(pid),
                        Err(_) => lock_age(&path) > Duration::from_secs(1800),
                    },
                    Err(_) => lock_age(&path) > Duration::from_secs(1800),
                };
                if stale {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if std::time::Instant::now() >= deadline {
                    return Err(user_error_message(format!(
                        "timed out waiting for another run to prepare dependencies (lock {}); if no `ow` is running, remove that file",
                        path.display()
                    )));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn lock_age(path: &Path) -> Duration {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .unwrap_or_default()
}

/// Run an installer command with inherited output (the user sees pip/npm
/// progress) and a timeout. The error names the exact command to retry by
/// hand.
fn run_installer(program: &Path, args: &[String], cwd: &Path, what: &str) -> Result<(), String> {
    let printable = std::iter::once(program.display().to_string())
        .chain(args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    // Installer output goes to standard error, so the app's standard
    // output stays clean for pipes on the first run too.
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| {
            user_error_message(format!("could not start {what} ({printable}): {error}"))
        })?;
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buffer = [0u8; 4096];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        eprint!("{}", String::from_utf8_lossy(&buffer[..read]));
                    }
                }
            }
        });
    }
    let deadline = std::time::Instant::now() + install_timeout();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(user_error_message(format!(
                    "{what} failed with {status}: the command was `{printable}` (in {}); fix the dependency declaration and run again, or prepare it by hand with that command",
                    cwd.display()
                )));
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(user_error_message(format!(
                        "{what} timed out after {} s: the command was `{printable}`; check the network, or raise OW_DEPS_TIMEOUT_SECS",
                        install_timeout().as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                return Err(user_error_message(format!(
                    "could not wait for {what}: {error}"
                )));
            }
        }
    }
}

fn tool_version_line(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|output| {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let text = if text.trim().is_empty() {
                String::from_utf8_lossy(&output.stderr).into_owned()
            } else {
                text
            };
            text.lines().next().map(|line| line.trim().to_owned())
        })
        .unwrap_or_default()
}

/// Parse a dotted version into comparable numbers (`3.12.1` -> [3, 12, 1]).
fn version_numbers(text: &str) -> Vec<u64> {
    text.split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

fn compare_versions(left: &[u64], right: &[u64]) -> std::cmp::Ordering {
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        match a.cmp(&b) {
            std::cmp::Ordering::Equal => {}
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

/// Check a version requirement in the common subset of PEP 440 / npm semver
/// ranges: comma/space separated `>=`, `>`, `<=`, `<`, `==`, `!=`, `~=`,
/// `^`, `~`, bare versions and `||` alternatives. An unparsable clause is
/// ignored rather than guessed at.
pub(crate) fn version_satisfies(requirement: &str, version: &str) -> bool {
    let actual = version_numbers(version);
    if actual.is_empty() {
        return true;
    }
    requirement.split("||").any(|alternative| {
        alternative
            .split(|character: char| character == ',' || character.is_whitespace())
            .filter(|clause| !clause.is_empty())
            .all(|clause| clause_satisfied(clause, &actual))
    })
}

fn clause_satisfied(clause: &str, actual: &[u64]) -> bool {
    use std::cmp::Ordering;
    let clause = clause.trim().trim_end_matches(".*").trim_end_matches(".x");
    if clause.is_empty() || clause == "*" || clause.eq_ignore_ascii_case("x") {
        return true;
    }
    let (operator, wanted) = if let Some(rest) = clause.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = clause.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = clause.strip_prefix("==") {
        ("==", rest)
    } else if let Some(rest) = clause.strip_prefix("!=") {
        ("!=", rest)
    } else if let Some(rest) = clause.strip_prefix("~=") {
        ("~=", rest)
    } else if let Some(rest) = clause.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = clause.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = clause.strip_prefix('^') {
        ("^", rest)
    } else if let Some(rest) = clause.strip_prefix('~') {
        ("~", rest)
    } else if let Some(rest) = clause.strip_prefix('=') {
        ("==", rest)
    } else {
        ("==", clause)
    };
    let wanted = version_numbers(wanted);
    if wanted.is_empty() {
        return true;
    }
    let order = compare_versions(actual, &wanted);
    match operator {
        ">=" => order != Ordering::Less,
        "<=" => order != Ordering::Greater,
        ">" => order == Ordering::Greater,
        "<" => order == Ordering::Less,
        "==" => order == Ordering::Equal,
        "!=" => order != Ordering::Equal,
        // Compatible release: same prefix up to the last given component.
        "~=" | "~" => {
            order != Ordering::Less
                && actual.first() == wanted.first()
                && (wanted.len() < 3 || actual.get(1) == wanted.get(1))
        }
        "^" => order != Ordering::Less && actual.first() == wanted.first(),
        _ => true,
    }
}

/// Extract the strings of a TOML array that starts at `text` (the part
/// after `key =`), spanning lines until the closing bracket.
fn toml_string_array(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut characters = text.chars().peekable();
    // Skip to the opening bracket.
    for character in characters.by_ref() {
        if character == '[' {
            break;
        }
        if character == '\n' {
            return values;
        }
    }
    let mut depth = 1usize;
    while let Some(character) = characters.next() {
        match character {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            '"' | '\'' => {
                let quote = character;
                let mut value = String::new();
                while let Some(inner) = characters.next() {
                    if inner == '\\' && quote == '"' {
                        if let Some(escaped) = characters.next() {
                            value.push(escaped);
                        }
                    } else if inner == quote {
                        break;
                    } else {
                        value.push(inner);
                    }
                }
                if depth == 1 {
                    values.push(value);
                }
            }
            '#' => {
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    values
}

/// Find `key = ...` inside one TOML section; returns the text after `=`
/// plus the following lines, so multiline arrays parse.
fn toml_section_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = section.is_empty();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed.trim_matches(|c| c == '[' || c == ']').trim() == section;
            continue;
        }
        if !in_section || trimmed.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == key {
                let mut rest = value.trim().to_owned();
                // Keep following lines for a multiline array.
                let mut depth = rest.matches('[').count() as i64 - rest.matches(']').count() as i64;
                while depth > 0 {
                    match lines.next() {
                        Some(next) => {
                            depth +=
                                next.matches('[').count() as i64 - next.matches(']').count() as i64;
                            rest.push('\n');
                            rest.push_str(next);
                        }
                        None => break,
                    }
                }
                return Some(rest);
            }
        }
    }
    None
}

fn toml_string_value(text: &str, section: &str, key: &str) -> Option<String> {
    let value = toml_section_value(text, section, key)?;
    let value = value.trim();
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &value[quote.len_utf8()..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_owned())
}

/// PEP 723 inline script metadata: the `# /// script` block of an entry
/// file. Returns (dependencies, requires-python, raw block).
fn pep723_metadata(entry_source: &str) -> Option<(Vec<String>, Option<String>, String)> {
    let mut block: Vec<String> = Vec::new();
    let mut inside = false;
    for line in entry_source.lines() {
        let trimmed = line.trim_end();
        if !inside {
            if trimmed.trim() == "# /// script" {
                inside = true;
            }
            continue;
        }
        if trimmed.trim() == "# ///" {
            let text = block.join("\n");
            let dependencies = toml_section_value(&text, "", "dependencies")
                .map(|value| toml_string_array(&value))
                .unwrap_or_default();
            let requires = toml_string_value(&text, "", "requires-python");
            return Some((dependencies, requires, text));
        }
        let content = trimmed
            .strip_prefix('#')
            .map(|rest| rest.strip_prefix(' ').unwrap_or(rest))
            .unwrap_or(trimmed);
        block.push(content.to_owned());
    }
    None
}

/// Is this requirement a local path (folder, archive or `file:` URL)?
fn python_local_path(requirement: &str, base: &Path) -> Option<PathBuf> {
    let requirement = requirement.trim();
    let requirement = requirement.split(';').next().unwrap_or(requirement).trim();
    if let Some(rest) = requirement.strip_prefix("file://") {
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(PathBuf::from(path));
    }
    if let Some(rest) = requirement.strip_prefix("file:") {
        return Some(base.join(rest));
    }
    // Direct reference: `name @ ./local/path`.
    let candidate = match requirement.split_once('@') {
        Some((_, rest)) => rest.trim(),
        None => requirement,
    };
    let looks_local = candidate.starts_with("./")
        || candidate.starts_with("../")
        || candidate.starts_with('/')
        || candidate.starts_with('~')
        || candidate.ends_with(".whl")
        || candidate.ends_with(".tar.gz")
        || candidate.ends_with(".zip")
        || (candidate.contains('/') && !candidate.contains("://"));
    if looks_local {
        let path = Path::new(candidate);
        return Some(if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        });
    }
    None
}

/// Normalize one requirement for the generated requirements file: local
/// paths become absolute, so pip finds them wherever it runs.
fn normalize_python_requirement(requirement: &str, base: &Path) -> String {
    let (main, marker) = match requirement.split_once(';') {
        Some((main, marker)) => (main.trim(), Some(marker.trim())),
        None => (requirement.trim(), None),
    };
    let normalized = if let Some((name, _)) = main.split_once('@') {
        match python_local_path(main, base) {
            Some(path) => format!("{} @ {}", name.trim(), path.display()),
            None => main.to_owned(),
        }
    } else {
        match python_local_path(main, base) {
            Some(path) => path.display().to_string(),
            None => main.to_owned(),
        }
    };
    match marker {
        Some(marker) => format!("{normalized} ; {marker}"),
        None => normalized,
    }
}

/// Read a requirements file into normalized lines, inlining `-r` includes
/// (relative to the including file) and rewriting local paths. Option lines
/// (`--index-url`, `--extra-index-url`, `--find-links`, `--hash` stays with
/// its requirement) pass through, so a private index keeps working.
fn read_requirements(
    path: &Path,
    depth: usize,
    sources: &mut Vec<String>,
    raw: &mut String,
) -> Result<(Vec<String>, Vec<PathBuf>, bool), String> {
    if depth > 8 {
        return Err(user_error_message(format!(
            "requirements files include each other too deeply at {}",
            path.display()
        )));
    }
    let text = fs::read_to_string(path).map_err(|error| {
        user_error_message(format!("could not read {}: {error}", path.display()))
    })?;
    // Only the file name: the manifest hash must be the same wherever the
    // project folder sits, so the wrapper can record it.
    raw.push_str(
        &path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    raw.push('\n');
    raw.push_str(&text);
    raw.push('\n');
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut lines: Vec<String> = Vec::new();
    let mut locals: Vec<PathBuf> = Vec::new();
    let mut local_only = true;
    // Join backslash continuations first.
    let mut logical: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(previous) = logical.last_mut() {
            if previous.ends_with('\\') {
                previous.pop();
                previous.push_str(line.trim());
                continue;
            }
        }
        logical.push(line.to_owned());
    }
    for line in logical {
        let mut line = line.trim().to_owned();
        // Strip comments that are not inside a URL fragment.
        if let Some(position) = line.find(" #") {
            line.truncate(position);
            line = line.trim_end().to_owned();
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(include) = line
            .strip_prefix("-r ")
            .or_else(|| line.strip_prefix("--requirement "))
            .or_else(|| line.strip_prefix("-c "))
            .or_else(|| line.strip_prefix("--constraint "))
        {
            let include = include.trim();
            let include_path = if Path::new(include).is_absolute() {
                PathBuf::from(include)
            } else {
                base.join(include)
            };
            sources.push(include_path.display().to_string());
            let (mut sub_lines, mut sub_locals, sub_local_only) =
                read_requirements(&include_path, depth + 1, sources, raw)?;
            lines.append(&mut sub_lines);
            locals.append(&mut sub_locals);
            local_only = local_only && sub_local_only;
            continue;
        }
        if let Some(editable) = line
            .strip_prefix("-e ")
            .or_else(|| line.strip_prefix("--editable "))
        {
            // An editable install would point the cached environment back
            // into the project folder; install a copy instead, so the
            // environment stays valid when the project moves.
            let editable = editable.trim();
            match python_local_path(editable, base) {
                Some(local) => {
                    lines.push(local.display().to_string());
                    locals.push(local);
                }
                None => {
                    lines.push(line.clone());
                    local_only = false;
                }
            }
            continue;
        }
        if line.starts_with('-') {
            // pip option line (index, find-links, trusted-host, ...).
            lines.push(line);
            continue;
        }
        match python_local_path(&line, base) {
            Some(local) => locals.push(local),
            None => local_only = false,
        }
        lines.push(normalize_python_requirement(&line, base));
    }
    Ok((lines, locals, local_only))
}

/// The Python dependency manifest of a project, when it declares any.
pub(crate) fn python_manifest(project_dir: &Path, entry_path: &Path) -> Option<Manifest> {
    let mut sources: Vec<String> = Vec::new();
    let mut raw = String::from("python\n");
    let mut requirements: Vec<String> = Vec::new();
    let mut locals: Vec<PathBuf> = Vec::new();
    let mut local_only = true;
    let mut runtime_requirement: Option<String> = None;

    // PEP 723 inline metadata in the entry file.
    if let Ok(entry_source) = fs::read_to_string(entry_path) {
        if let Some((dependencies, requires, block)) = pep723_metadata(&entry_source) {
            let entry_name = entry_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            sources.push(format!("PEP 723 metadata in {entry_name}"));
            raw.push_str(&block);
            raw.push('\n');
            let base = entry_path.parent().unwrap_or(project_dir);
            for dependency in &dependencies {
                match python_local_path(dependency, base) {
                    Some(local) => locals.push(local),
                    None => local_only = false,
                }
                requirements.push(normalize_python_requirement(dependency, base));
            }
            if requires.is_some() {
                runtime_requirement = requires;
            }
        }
    }

    // requirements.txt next to the project, and next to the entry when the
    // entry lives in a subfolder.
    let mut requirement_files: Vec<PathBuf> = vec![project_dir.join("requirements.txt")];
    if let Some(entry_dir) = entry_path.parent() {
        let candidate = entry_dir.join("requirements.txt");
        if candidate != requirement_files[0] {
            requirement_files.push(candidate);
        }
    }
    for file in requirement_files {
        if !file.is_file() {
            continue;
        }
        sources.push(
            file.strip_prefix(project_dir)
                .unwrap_or(&file)
                .display()
                .to_string(),
        );
        match read_requirements(&file, 0, &mut sources, &mut raw) {
            Ok((mut lines, mut file_locals, file_local_only)) => {
                requirements.append(&mut lines);
                locals.append(&mut file_locals);
                local_only = local_only && file_local_only;
            }
            Err(message) => {
                note(format_args!("ow: warning: {message}"));
                return None;
            }
        }
    }

    // pyproject.toml [project] dependencies.
    let pyproject = project_dir.join("pyproject.toml");
    if pyproject.is_file() {
        if let Ok(text) = fs::read_to_string(&pyproject) {
            let dependencies = toml_section_value(&text, "project", "dependencies")
                .map(|value| toml_string_array(&value))
                .unwrap_or_default();
            if !dependencies.is_empty() {
                sources.push("pyproject.toml".to_owned());
                raw.push_str(&text);
                raw.push('\n');
                for dependency in &dependencies {
                    match python_local_path(dependency, project_dir) {
                        Some(local) => locals.push(local),
                        None => local_only = false,
                    }
                    requirements.push(normalize_python_requirement(dependency, project_dir));
                }
            }
            if runtime_requirement.is_none() {
                runtime_requirement = toml_string_value(&text, "project", "requires-python");
                if runtime_requirement.is_some() && sources.is_empty() {
                    // A version requirement alone still deserves a check.
                    sources.push("pyproject.toml".to_owned());
                    raw.push_str(&text);
                }
            }
        }
    }

    let count = requirements
        .iter()
        .filter(|line| !line.starts_with('-'))
        .count();
    if count == 0 && runtime_requirement.is_none() {
        return None;
    }
    locals.sort();
    locals.dedup();
    Some(Manifest {
        kind: "python",
        sources,
        manifest_hash: sha256_hex(raw.as_bytes()),
        install_input: requirements.join("\n"),
        local_paths: locals,
        local_only,
        runtime_requirement,
        count,
        js_package_json: None,
        js_lock: None,
        esm: false,
    })
}

/// A minimal JSON value, enough for `package.json`: the runner has no JSON
/// dependency and the framework parser is not public.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<&Vec<(String, Json)>> {
        match self {
            Json::Object(fields) => Some(fields),
            _ => None,
        }
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    fn to_string_compact(&self) -> String {
        match self {
            Json::Null => "null".to_owned(),
            Json::Bool(value) => value.to_string(),
            Json::Number(value) => value.clone(),
            Json::Text(text) => json_quote(text),
            Json::Array(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|item| item.to_string_compact())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Json::Object(fields) => format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(name, value)| format!(
                        "{}:{}",
                        json_quote(name),
                        value.to_string_compact()
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
}

fn json_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut parser = JsonParser {
            bytes: text.as_bytes(),
            position: 0,
        };
        let value = parser.value(0)?;
        parser.skip_space();
        if parser.position != parser.bytes.len() {
            return Err("trailing text after the JSON value".to_owned());
        }
        Ok(value)
    }

    fn skip_space(&mut self) {
        while self
            .bytes
            .get(self.position)
            .map(|byte| byte.is_ascii_whitespace())
            .unwrap_or(false)
        {
            self.position += 1;
        }
    }

    fn peek(&mut self) -> Result<u8, String> {
        self.skip_space();
        self.bytes
            .get(self.position)
            .copied()
            .ok_or_else(|| "unexpected end of JSON".to_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 128 {
            return Err("JSON nested too deeply".to_owned());
        }
        match self.peek()? {
            b'{' => {
                self.position += 1;
                let mut fields = Vec::new();
                if self.peek()? == b'}' {
                    self.position += 1;
                    return Ok(Json::Object(fields));
                }
                loop {
                    let key = match self.value(depth + 1)? {
                        Json::Text(text) => text,
                        _ => return Err("object key is not a string".to_owned()),
                    };
                    if self.peek()? != b':' {
                        return Err("expected `:` in JSON object".to_owned());
                    }
                    self.position += 1;
                    let value = self.value(depth + 1)?;
                    fields.push((key, value));
                    match self.peek()? {
                        b',' => self.position += 1,
                        b'}' => {
                            self.position += 1;
                            return Ok(Json::Object(fields));
                        }
                        _ => return Err("expected `,` or `}` in JSON object".to_owned()),
                    }
                }
            }
            b'[' => {
                self.position += 1;
                let mut items = Vec::new();
                if self.peek()? == b']' {
                    self.position += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    match self.peek()? {
                        b',' => self.position += 1,
                        b']' => {
                            self.position += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err("expected `,` or `]` in JSON array".to_owned()),
                    }
                }
            }
            b'"' => Ok(Json::Text(self.string()?)),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            _ => {
                let start = self.position;
                while self
                    .bytes
                    .get(self.position)
                    .map(|byte| {
                        byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E')
                    })
                    .unwrap_or(false)
                {
                    self.position += 1;
                }
                if start == self.position {
                    return Err("unexpected character in JSON".to_owned());
                }
                Ok(Json::Number(
                    String::from_utf8_lossy(&self.bytes[start..self.position]).into_owned(),
                ))
            }
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.position..].starts_with(word.as_bytes()) {
            self.position += word.len();
            Ok(value)
        } else {
            Err(format!("expected `{word}` in JSON"))
        }
    }

    fn string(&mut self) -> Result<String, String> {
        // The opening quote is at the current position.
        self.position += 1;
        let mut out = String::new();
        loop {
            let byte = *self
                .bytes
                .get(self.position)
                .ok_or_else(|| "unterminated JSON string".to_owned())?;
            self.position += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = *self
                        .bytes
                        .get(self.position)
                        .ok_or_else(|| "unterminated JSON escape".to_owned())?;
                    self.position += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code) {
                                // Surrogate pair.
                                if self.bytes.get(self.position) == Some(&b'\\')
                                    && self.bytes.get(self.position + 1) == Some(&b'u')
                                {
                                    self.position += 2;
                                    let low = self.hex4()?;
                                    let combined =
                                        0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                    out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                            }
                        }
                        _ => return Err("unsupported JSON escape".to_owned()),
                    }
                }
                _ => {
                    // Copy the whole UTF-8 sequence.
                    let start = self.position - 1;
                    let width = if byte >= 0xF0 {
                        4
                    } else if byte >= 0xE0 {
                        3
                    } else if byte >= 0xC0 {
                        2
                    } else {
                        1
                    };
                    let end = (start + width).min(self.bytes.len());
                    out.push_str(&String::from_utf8_lossy(&self.bytes[start..end]));
                    self.position = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let slice = self
            .bytes
            .get(self.position..self.position + 4)
            .ok_or_else(|| "short \\u escape in JSON".to_owned())?;
        let text = std::str::from_utf8(slice).map_err(|_| "bad \\u escape".to_owned())?;
        self.position += 4;
        u32::from_str_radix(text, 16).map_err(|_| "bad \\u escape".to_owned())
    }
}

/// Is this npm dependency spec a local path (`file:`, `link:`, `./`, `../`)?
fn js_local_path(spec: &str, base: &Path) -> Option<PathBuf> {
    let spec = spec.trim();
    for prefix in ["file:", "link:", "portal:"] {
        if let Some(rest) = spec.strip_prefix(prefix) {
            let path = Path::new(rest);
            return Some(if path.is_absolute() {
                path.to_path_buf()
            } else {
                base.join(path)
            });
        }
    }
    if spec.starts_with("./") || spec.starts_with("../") || spec.starts_with('/') {
        let path = Path::new(spec);
        return Some(if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        });
    }
    None
}

/// The JavaScript dependency manifest of a project, when `package.json`
/// declares runtime dependencies (or a Node version requirement).
pub(crate) fn javascript_manifest(project_dir: &Path, entry_path: &Path) -> Option<Manifest> {
    // package.json at the project root; when the entry lives in a subfolder
    // with its own package.json, that one is closer to the code.
    let mut candidates = vec![project_dir.join("package.json")];
    if let Some(entry_dir) = entry_path.parent() {
        let candidate = entry_dir.join("package.json");
        if candidate != candidates[0] {
            candidates.insert(0, candidate);
        }
    }
    let package_path = candidates.into_iter().find(|path| path.is_file())?;
    let text = fs::read_to_string(&package_path).ok()?;
    let package = match JsonParser::parse(&text) {
        Ok(package) => package,
        Err(message) => {
            note(format_args!(
                "ow: warning: {} is not valid JSON ({message}); dependencies are not prepared",
                package_path.display()
            ));
            return None;
        }
    };
    let base = package_path.parent().unwrap_or(project_dir).to_path_buf();
    let dependencies = package
        .get("dependencies")
        .and_then(|value| value.as_object())
        .cloned()
        .unwrap_or_default();
    let runtime_requirement = package
        .get("engines")
        .and_then(|engines| engines.get("node"))
        .and_then(|node| node.as_text())
        .map(|node| node.to_owned());
    if dependencies.is_empty() && runtime_requirement.is_none() {
        return None;
    }

    let lock_path = base.join("package-lock.json");
    let lock_text = if lock_path.is_file() {
        fs::read_to_string(&lock_path).ok()
    } else {
        None
    };

    let mut sources = vec!["package.json".to_owned()];
    if lock_text.is_some() {
        sources.push("package-lock.json".to_owned());
    }
    let mut raw = String::from("javascript\n");
    raw.push_str(&text);
    if let Some(lock) = &lock_text {
        raw.push('\n');
        raw.push_str(lock);
    }

    // The copy npm installs from: project scripts removed (installing
    // dependencies must not run the project's own prepare/postinstall),
    // local file: paths made absolute, marked private.
    let mut locals: Vec<PathBuf> = Vec::new();
    let mut local_only = true;
    let mut install_dependencies: Vec<(String, Json)> = Vec::new();
    for (name, spec) in &dependencies {
        let spec_text = spec.as_text().unwrap_or_default();
        match js_local_path(spec_text, &base) {
            Some(local) => {
                install_dependencies.push((
                    name.clone(),
                    Json::Text(format!("file:{}", local.display())),
                ));
                locals.push(local);
            }
            None => {
                local_only = false;
                install_dependencies.push((name.clone(), spec.clone()));
            }
        }
    }
    let mut install_fields: Vec<(String, Json)> = Vec::new();
    if let Some(fields) = package.as_object() {
        for (name, value) in fields {
            match name.as_str() {
                "scripts" | "devDependencies" | "workspaces" => {}
                "dependencies" => {
                    install_fields.push((name.clone(), Json::Object(install_dependencies.clone())));
                }
                "private" => install_fields.push((name.clone(), Json::Bool(true))),
                _ => install_fields.push((name.clone(), value.clone())),
            }
        }
    }
    if !install_fields.iter().any(|(name, _)| name == "private") {
        install_fields.push(("private".to_owned(), Json::Bool(true)));
    }
    let install_package_json = Json::Object(install_fields).to_string_compact();

    let esm = entry_path
        .extension()
        .map(|extension| extension == "mjs" || extension == "mts")
        .unwrap_or(false)
        || package.get("type").and_then(|value| value.as_text()) == Some("module");

    locals.sort();
    locals.dedup();
    Some(Manifest {
        kind: "javascript",
        sources,
        manifest_hash: sha256_hex(raw.as_bytes()),
        install_input: install_package_json.clone(),
        local_paths: locals,
        local_only,
        runtime_requirement,
        count: dependencies.len(),
        js_package_json: Some(install_package_json),
        js_lock: lock_text,
        esm,
    })
}

/// The manifest for a wrapper language, when that language has automatic
/// dependencies.
pub(crate) fn manifest_for(
    language: &str,
    project_dir: &Path,
    entry_path: &Path,
) -> Option<Manifest> {
    match language {
        "python" => python_manifest(project_dir, entry_path),
        "javascript" | "typescript" => javascript_manifest(project_dir, entry_path),
        _ => None,
    }
}

/// A prepared Python environment.
pub(crate) struct PreparedPython {
    pub python: PathBuf,
    pub env_dir: PathBuf,
}

/// A prepared JavaScript environment.
pub(crate) struct PreparedJavaScript {
    pub node_modules: PathBuf,
    #[allow(dead_code)]
    pub env_dir: PathBuf,
    pub esm: bool,
}

fn announce(manifest: &Manifest, env_dir: &Path) {
    note(format_args!(
        "ow: installing {} {} {} from {} into {} (first run only; later runs reuse it, `ow clean` removes it)",
        manifest.count,
        manifest.kind,
        if manifest.count == 1 {
            "dependency"
        } else {
            "dependencies"
        },
        manifest.sources.join(", "),
        env_dir.display()
    ));
}

fn offline_error(manifest: &Manifest, env_dir: &Path) -> String {
    user_error(
        "run",
        &format!(
            "offline mode: the {} dependencies from {} are not prepared yet (no environment at {})",
            manifest.kind,
            manifest.sources.join(", "),
            env_dir.display()
        ),
        "run once without --offline to prepare them, or pass --no-deps to run without preparation",
    )
}

/// Build `env_dir` by running `build` in a temporary sibling folder, then
/// rename it into place. Concurrent runs serialize on the environment lock;
/// the loser of the race reuses the winner's environment.
fn build_env<F>(manifest: &Manifest, key: &str, env_dir: &Path, build: F) -> Result<(), String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    if is_ready(env_dir) {
        touch(env_dir);
        return Ok(());
    }
    if offline() && !manifest.local_only {
        return Err(offline_error(manifest, env_dir));
    }
    let _lock = acquire_env_lock(key, env_dir)?;
    if is_ready(env_dir) {
        touch(env_dir);
        return Ok(());
    }
    if offline() && !manifest.local_only {
        return Err(offline_error(manifest, env_dir));
    }
    let root = deps_root();
    fs::create_dir_all(&root).map_err(|error| {
        user_error_message(format!(
            "could not create the dependency cache {}: {error}",
            root.display()
        ))
    })?;
    let temporary = root.join(format!(".tmp-{}-{}", std::process::id(), &key[..12]));
    let _ = fs::remove_dir_all(&temporary);
    fs::create_dir_all(&temporary).map_err(|error| {
        user_error_message(format!("could not create {}: {error}", temporary.display()))
    })?;
    announce(manifest, env_dir);
    let result = build(&temporary).and_then(|()| {
        fs::write(
            ready_marker(&temporary),
            format!(
                "kind={}\nkey={}\nsources={}\n",
                manifest.kind,
                key,
                manifest.sources.join(", ")
            ),
        )
        .map_err(|error| {
            user_error_message(format!("could not mark the environment ready: {error}"))
        })
    });
    if let Err(message) = result {
        let _ = fs::remove_dir_all(&temporary);
        return Err(message);
    }
    match fs::rename(&temporary, env_dir) {
        Ok(()) => {}
        Err(_) if is_ready(env_dir) => {
            // Another run won the race despite the lock (for example a
            // stale lock was taken over): keep theirs.
            let _ = fs::remove_dir_all(&temporary);
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&temporary);
            return Err(user_error_message(format!(
                "could not move the prepared environment into {}: {error}",
                env_dir.display()
            )));
        }
    }
    prune_old_envs(env_dir);
    Ok(())
}

/// Refresh the last-used time of an environment (its ready marker), for the
/// age-based garbage collection.
fn touch(env_dir: &Path) {
    let marker = ready_marker(env_dir);
    if let Ok(text) = fs::read(&marker) {
        let _ = fs::write(&marker, text);
    }
}

/// Remove environments unused for 90 days. Best effort, never the one just
/// prepared, never a locked one.
fn prune_old_envs(keep: &Path) {
    let Ok(entries) = fs::read_dir(deps_root()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || path == keep {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            // Stale temporary build folders older than a day.
            if lock_age(&path) > Duration::from_secs(86_400) {
                let _ = fs::remove_dir_all(&path);
            }
            continue;
        }
        if lock_age(&ready_marker(&path)) > Duration::from_secs(90 * 86_400) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn venv_python(env_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        env_dir.join("venv").join("Scripts").join("python.exe")
    } else {
        env_dir.join("venv").join("bin").join("python")
    }
}

/// Prepare the Python environment of a project, when it declares
/// dependencies. `interpreter` is the system Python found by the runner.
pub(crate) fn prepare_python(
    project_dir: &Path,
    entry_path: &Path,
    interpreter: &str,
) -> Result<Option<PreparedPython>, String> {
    if !deps_enabled() {
        return Ok(None);
    }
    let Some(manifest) = python_manifest(project_dir, entry_path) else {
        return Ok(None);
    };
    let version = tool_version_line(interpreter, &["--version"]);
    if let Some(requirement) = &manifest.runtime_requirement {
        if !version_satisfies(requirement, &version) {
            return Err(user_error(
                "run",
                &format!(
                    "this project requires Python {requirement}, but {interpreter} is {version}"
                ),
                "install a matching Python (OpenWork does not download toolchains yet; see docs/dependencies.md), or pass --no-deps to run anyway",
            ));
        }
    }
    if manifest.count == 0 {
        return Ok(None);
    }
    let pip_version = tool_version_line(interpreter, &["-m", "pip", "--version"]);
    let key = manifest.env_key(&version, &pip_version)?;
    let env_dir = manifest.env_dir(&key);
    let requirements = manifest.install_input.clone();
    let local_only = manifest.local_only;
    let interpreter = interpreter.to_owned();
    let project_dir_owned = project_dir.to_path_buf();
    build_env(&manifest, &key, &env_dir, |temporary| {
        let venv = temporary.join("venv");
        run_installer(
            Path::new(&interpreter),
            &[
                "-m".to_owned(),
                "venv".to_owned(),
                venv.display().to_string(),
            ],
            &project_dir_owned,
            "python -m venv",
        )
        .map_err(|message| {
            format!(
                "{message}\nIf the venv module is missing, install it (for example `sudo apt install python3-venv` on Debian/Ubuntu) and run again."
            )
        })?;
        let python = if cfg!(windows) {
            venv.join("Scripts").join("python.exe")
        } else {
            venv.join("bin").join("python")
        };
        // Some distributions ship venv without pip; ensurepip is the
        // standard-library way to add it.
        let pip_check = Command::new(&python)
            .args(["-m", "pip", "--version"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !pip_check {
            run_installer(
                &python,
                &[
                    "-m".to_owned(),
                    "ensurepip".to_owned(),
                    "--upgrade".to_owned(),
                ],
                &project_dir_owned,
                "python -m ensurepip",
            )?;
        }
        let requirements_path = temporary.join("requirements.txt");
        fs::write(&requirements_path, format!("{requirements}\n")).map_err(|error| {
            user_error_message(format!(
                "could not write {}: {error}",
                requirements_path.display()
            ))
        })?;
        let mut args = vec![
            "-m".to_owned(),
            "pip".to_owned(),
            "install".to_owned(),
            "--disable-pip-version-check".to_owned(),
            "--no-input".to_owned(),
        ];
        if offline() && local_only {
            args.push("--no-index".to_owned());
        }
        args.push("-r".to_owned());
        args.push(requirements_path.display().to_string());
        run_installer(&python, &args, &project_dir_owned, "pip install")
    })?;
    Ok(Some(PreparedPython {
        python: venv_python(&env_dir),
        env_dir,
    }))
}

fn npm_program() -> Option<String> {
    // npm ships with Node; on Windows it is a .cmd shim.
    for candidate in ["npm", "npm.cmd"] {
        if Command::new(candidate)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
        {
            return Some(candidate.to_owned());
        }
    }
    None
}

/// Prepare the JavaScript environment of a project, when `package.json`
/// declares dependencies.
pub(crate) fn prepare_javascript(
    project_dir: &Path,
    entry_path: &Path,
) -> Result<Option<PreparedJavaScript>, String> {
    if !deps_enabled() {
        return Ok(None);
    }
    let Some(manifest) = javascript_manifest(project_dir, entry_path) else {
        return Ok(None);
    };
    let node_version = tool_version_line("node", &["--version"]);
    if let Some(requirement) = &manifest.runtime_requirement {
        if !version_satisfies(requirement, &node_version) {
            return Err(user_error(
                "run",
                &format!(
                    "this project requires Node {requirement}, but node is {node_version}"
                ),
                "install a matching Node.js (OpenWork does not download toolchains yet; see docs/dependencies.md), or pass --no-deps to run anyway",
            ));
        }
    }
    if manifest.count == 0 {
        return Ok(None);
    }
    let Some(npm) = npm_program() else {
        return Err(user_error(
            "run",
            "this project declares npm dependencies, but npm was not found",
            "install Node.js with npm, or pass --no-deps to run without preparation",
        ));
    };
    let npm_version = tool_version_line(&npm, &["--version"]);
    let key = manifest.env_key(&node_version, &npm_version)?;
    let env_dir = manifest.env_dir(&key);
    let package_json = manifest.js_package_json.clone().unwrap_or_default();
    let lock = manifest.js_lock.clone();
    let local_only = manifest.local_only;
    let project_dir_owned = project_dir.to_path_buf();
    build_env(&manifest, &key, &env_dir, |temporary| {
        fs::write(temporary.join("package.json"), &package_json).map_err(|error| {
            user_error_message(format!("could not write the cached package.json: {error}"))
        })?;
        let mut args: Vec<String> = Vec::new();
        if let Some(lock) = &lock {
            fs::write(temporary.join("package-lock.json"), lock).map_err(|error| {
                user_error_message(format!(
                    "could not write the cached package-lock.json: {error}"
                ))
            })?;
            args.push("ci".to_owned());
        } else {
            args.push("install".to_owned());
            args.push("--package-lock=false".to_owned());
        }
        args.push("--no-audit".to_owned());
        args.push("--no-fund".to_owned());
        args.push("--loglevel=error".to_owned());
        if offline() && local_only {
            args.push("--offline".to_owned());
        }
        run_installer(Path::new(&npm), &args, temporary, "npm install").map_err(|message| {
            let _ = &project_dir_owned;
            message
        })
    })?;
    Ok(Some(PreparedJavaScript {
        node_modules: env_dir.join("node_modules"),
        env_dir,
        esm: manifest.esm,
    }))
}

/// Make a prepared `node_modules` visible to an ES module entry: Node's ESM
/// loader ignores `NODE_PATH`, so when the project has no `node_modules` of
/// its own, link the cached one in. A real folder is never touched; a stale
/// link left by `ow clean` is repaired.
pub(crate) fn link_node_modules(project_dir: &Path, prepared: &PreparedJavaScript) {
    if !prepared.esm {
        return;
    }
    let link = project_dir.join("node_modules");
    match fs::symlink_metadata(&link) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let current = fs::read_link(&link).unwrap_or_default();
            if current == prepared.node_modules && prepared.node_modules.is_dir() {
                return;
            }
            // Windows junctions are directories; remove_dir handles those,
            // remove_file handles plain symlinks.
            if fs::remove_file(&link).is_err() {
                let _ = fs::remove_dir(&link);
            }
        }
        Ok(_) => return, // The project's own node_modules wins.
        Err(_) => {}
    }
    if !prepared.node_modules.is_dir() {
        return;
    }
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink(&prepared.node_modules, &link);
    }
    #[cfg(windows)]
    {
        // A junction needs no administrator rights, unlike a symlink.
        let _ = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&prepared.node_modules)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (&link, &prepared.node_modules);
    }
}

/// Summary of the dependency cache for `ow doctor`.
pub(crate) fn cache_status() -> (PathBuf, usize, u64) {
    let root = deps_root();
    let mut environments = 0usize;
    let mut bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && is_ready(&path) {
                environments += 1;
                bytes += directory_size(&path, 0);
            }
        }
    }
    (root, environments, bytes)
}

fn directory_size(path: &Path, depth: usize) -> u64 {
    if depth > 12 {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                total += directory_size(&path, depth + 1);
            } else if let Ok(metadata) = entry.metadata() {
                total += metadata.len();
            }
        }
    }
    total
}

/// Remove every prepared dependency environment (they are reproducible).
/// Returns (found, removed). Locked environments are left alone.
pub(crate) fn clean_dependency_cache(dry_run: bool) -> (usize, usize) {
    let root = deps_root();
    let mut found = 0usize;
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(&root) {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if !path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name == ".locks" {
                continue;
            }
            found += 1;
            if dry_run {
                crate::out_line(format_args!(
                    "would remove dependency environment {}",
                    path.display()
                ));
            } else if fs::remove_dir_all(&path).is_ok() {
                removed += 1;
            }
        }
    }
    (found, removed)
}

/// One-line dependency status for `ow info`: what is declared, the manifest
/// hash recorded in the wrapper versus the project now, and whether a
/// matching environment is already prepared for this machine's runtime.
pub(crate) fn info_line(
    language: &str,
    project_dir: &Path,
    entry_path: &Path,
    recorded: Option<&str>,
) -> Option<String> {
    let manifest = manifest_for(language, project_dir, entry_path);
    match (manifest, recorded) {
        (None, None) => None,
        (None, Some(recorded)) => Some(format!(
            "declared in the wrapper ({recorded}) but no dependency files were found in the project"
        )),
        (Some(manifest), recorded) => {
            let mut line = format!(
                "{} {} from {} (manifest {})",
                manifest.count,
                manifest.kind,
                manifest.sources.join(", "),
                &manifest.manifest_hash[..12]
            );
            match recorded {
                Some(recorded) if recorded == manifest.wrapper_value() => {
                    line.push_str(", matches the wrapper");
                }
                Some(_) => {
                    line.push_str(", changed since `ow compile` (run `ow compile --force` to record the new set)");
                }
                None => line.push_str(", not recorded in the wrapper"),
            }
            line.push_str(&format!(
                "; cache {}",
                if prepared_exists(&manifest) {
                    "prepared"
                } else {
                    "not prepared yet"
                }
            ));
            Some(line)
        }
    }
}

fn prepared_exists(manifest: &Manifest) -> bool {
    let (runtime, installer) = match manifest.kind {
        "python" => {
            let interpreter = crate::find_python_interpreter().unwrap_or_default();
            (
                tool_version_line(&interpreter, &["--version"]),
                tool_version_line(&interpreter, &["-m", "pip", "--version"]),
            )
        }
        _ => (
            tool_version_line("node", &["--version"]),
            npm_program()
                .map(|npm| tool_version_line(&npm, &["--version"]))
                .unwrap_or_default(),
        ),
    };
    match manifest.env_key(&runtime, &installer) {
        Ok(key) => is_ready(&manifest.env_dir(&key)),
        Err(_) => false,
    }
}

/// Map of environment variables a prepared environment contributes.
pub(crate) fn python_env(prepared: &PreparedPython) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert(
        "VIRTUAL_ENV".to_owned(),
        prepared.env_dir.join("venv").display().to_string(),
    );
    env.insert("PYTHONNOUSERSITE".to_owned(), "1".to_owned());
    env
}

pub(crate) fn javascript_env(prepared: &PreparedJavaScript) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let mut node_path = prepared.node_modules.display().to_string();
    if let Ok(existing) = env::var("NODE_PATH") {
        if !existing.is_empty() {
            node_path.push(if cfg!(windows) { ';' } else { ':' });
            node_path.push_str(&existing);
        }
    }
    env.insert("NODE_PATH".to_owned(), node_path);
    env
}

/// Prepend a folder to PATH for a child command.
pub(crate) fn prepend_path(command: &mut Command, folder: &Path) {
    let separator = if cfg!(windows) { ";" } else { ":" };
    let existing = env::var("PATH").unwrap_or_default();
    command.env("PATH", format!("{}{separator}{existing}", folder.display()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pep723_block_is_parsed() {
        let source = "# /// script\n# requires-python = \">=3.11\"\n# dependencies = [\n#   \"requests>=2\",\n#   \"./vendor/pkg.whl\",\n# ]\n# ///\nprint('hi')\n";
        let (dependencies, requires, _block) = pep723_metadata(source).unwrap();
        assert_eq!(dependencies, vec!["requests>=2", "./vendor/pkg.whl"]);
        assert_eq!(requires.as_deref(), Some(">=3.11"));
        assert!(pep723_metadata("print('hi')\n").is_none());
    }

    #[test]
    fn pyproject_dependencies_are_parsed() {
        let text = "[build-system]\nrequires = [\"setuptools\"]\n\n[project]\nname = \"demo\"\nrequires-python = \">=3.10\"\ndependencies = [\n  \"httpx>=0.27\",\n  \"rich\",\n]\n";
        let dependencies =
            toml_string_array(&toml_section_value(text, "project", "dependencies").unwrap());
        assert_eq!(dependencies, vec!["httpx>=0.27", "rich"]);
        assert_eq!(
            toml_string_value(text, "project", "requires-python").as_deref(),
            Some(">=3.10")
        );
    }

    #[test]
    fn version_requirements_are_checked() {
        assert!(version_satisfies(">=3.11", "Python 3.12.3"));
        assert!(!version_satisfies(">=3.13", "Python 3.12.3"));
        assert!(version_satisfies(">=3.9,<3.13", "Python 3.12.3"));
        assert!(!version_satisfies(">=3.9,<3.12", "Python 3.12.3"));
        assert!(version_satisfies("~=3.11.2", "Python 3.11.9"));
        assert!(!version_satisfies("~=3.11.2", "Python 3.12.0"));
        assert!(version_satisfies("^18.0.0", "v18.19.0"));
        assert!(!version_satisfies("^18.0.0", "v20.11.0"));
        assert!(!version_satisfies("^18.0.0", "v16.0.0"));
        assert!(version_satisfies(">=16 || >=20", "v20.0.0"));
        assert!(version_satisfies("*", "v20.0.0"));
    }

    #[test]
    fn json_round_trips() {
        let parsed = JsonParser::parse(
            "{\"name\":\"demo\",\"private\":true,\"dependencies\":{\"left\":\"file:../left\"},\"count\":3}",
        )
        .unwrap();
        assert_eq!(
            parsed.get("name").and_then(|value| value.as_text()),
            Some("demo")
        );
        assert!(parsed.to_string_compact().contains("\"count\":3"));
        assert!(JsonParser::parse("{nope}").is_err());
    }

    #[test]
    fn local_python_paths_are_recognized() {
        let base = Path::new("/project");
        assert_eq!(
            python_local_path("./vendor/pkg.whl", base),
            Some(PathBuf::from("/project/./vendor/pkg.whl"))
        );
        assert_eq!(python_local_path("requests>=2", base), None);
        assert_eq!(
            python_local_path("pkg @ ../pkg", base),
            Some(PathBuf::from("/project/../pkg"))
        );
    }
}
