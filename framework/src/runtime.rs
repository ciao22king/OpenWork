use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fmt;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::csv;
use crate::data;
use crate::http;
use crate::json;
use crate::logic::{self, LogicError, Operation};
use crate::parser::{
    self, BinaryOperator, Expression, ExpressionKind, Literal, ModuleExports, Statement,
    UnaryOperator,
};
use crate::{lexer, modules, Error, Program};

pub const DEFAULT_EXECUTION_LIMIT: usize = 1_000_000;

/// Nested calls allowed before the runtime stops with an error. This is a
/// language limit, the same in debug and release builds: `execute` runs the
/// program on a thread with [`RUNTIME_STACK_SIZE`] of stack, so reaching the
/// limit reports an error instead of overflowing whatever stack the host
/// happened to call from (1 MB for a Windows main thread, far less per call
/// in a debug build than in a release one).
const MAX_CALL_DEPTH: usize = 384;

/// Stack size of the thread `execute` runs a program on. A debug build needs
/// roughly 30 KB of native stack per nested `.ow` call, so the 384-call
/// limit alone needs about 12 MB there; long operator chains also evaluate
/// recursively. 32 MiB keeps a wide margin over both. The stack is mostly
/// virtual memory: only the pages a program touches are committed.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const RUNTIME_STACK_SIZE: usize = 32 * 1024 * 1024;

/// Largest text `repeat` may build, so a bad count cannot exhaust memory.
const MAX_REPEAT_LENGTH: usize = 10_000_000;

/// A value in a running `.ow` program. Maps keep their entries in
/// insertion order: `keys`, `for`, printing and JSON output are all
/// deterministic and follow the order keys were first added.
#[derive(Debug, Clone)]
pub enum Value {
    String(String),
    Number(f64),
    Boolean(bool),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
    Null,
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::String(left), Self::String(right)) => left == right,
            (Self::Number(left), Self::Number(right)) => left == right,
            (Self::Boolean(left), Self::Boolean(right)) => left == right,
            (Self::List(left), Self::List(right)) => left == right,
            // Maps are equal when they hold the same keys and values,
            // whatever order the keys were added in.
            (Self::Map(left), Self::Map(right)) => {
                left.len() == right.len()
                    && left.iter().all(|(key, value)| {
                        right
                            .iter()
                            .find(|(other_key, _)| other_key == key)
                            .is_some_and(|(_, other_value)| other_value == value)
                    })
            }
            (Self::Null, Self::Null) => true,
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(value) => f.write_str(value),
            Self::Number(value) => {
                if *value == 0.0 {
                    f.write_str("0")
                } else {
                    write!(f, "{value}")
                }
            }
            Self::Boolean(value) => write!(f, "{value}"),
            Self::Null => f.write_str("null"),
            Self::List(values) => {
                write!(f, "[")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{value}")?;
                }
                write!(f, "]")
            }
            Self::Map(entries) => {
                write!(f, "{{")?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", quoted(key))?;
                    write!(f, ": {value}")?;
                }
                write!(f, "}}")
            }
        }
    }
}

fn quoted(text: &str) -> String {
    let mut result = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            other => result.push(other),
        }
    }
    result.push('"');
    result
}

pub struct Runtime {
    execution_limit: usize,
    input: Option<Box<dyn BufRead + Send>>,
    opener: fn(&str) -> bool,
    notifier: fn(&str, &str) -> bool,
    random_seed: Option<u64>,
    snapshots: Option<SnapshotContext>,
    assets: AssetStore,
    permissions: Option<Permissions>,
    secrets: HashMap<String, String>,
    data_dir: Option<PathBuf>,
    typed_args: HashMap<String, Value>,
}

/// Files an app ships with itself, read through `asset_text`,
/// `asset_bytes` and `assets`. In a compiled single-file app the runner
/// embeds the project's `assets/` folder and hands the bytes over with
/// [`Runtime::with_assets`]; while developing, [`Runtime::with_asset_dir`]
/// reads the same names from disk, so one program runs in both worlds.
/// Names are relative paths with `/` separators, such as
/// `data/words.txt`; absolute names and `..` are refused.
#[derive(Clone, Default)]
struct AssetStore {
    embedded: std::collections::HashMap<String, Vec<u8>>,
    directory: Option<PathBuf>,
}

impl AssetStore {
    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let name = normalize_asset_name(name)?;
        if let Some(bytes) = self.embedded.get(&name) {
            return Ok(bytes.clone());
        }
        if let Some(directory) = &self.directory {
            let path = directory.join(&name);
            return std::fs::read(&path)
                .map_err(|error| format!("cannot read asset `{name}`: {error}"));
        }
        Err(format!(
            "asset `{name}` is not embedded in this app and no assets folder is available"
        ))
    }

    fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = self.embedded.keys().cloned().collect();
        if let Some(directory) = &self.directory {
            collect_asset_names(directory, directory, &mut names, 0);
        }
        names.sort();
        names.dedup();
        names
    }
}

fn normalize_asset_name(name: &str) -> Result<String, String> {
    let unified = name.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(format!(
                    "asset name `{name}` must stay inside the assets folder"
                ))
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() || unified.starts_with('/') {
        return Err(format!("asset name `{name}` must be a relative path"));
    }
    Ok(parts.join("/"))
}

fn collect_asset_names(root: &Path, directory: &Path, names: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_asset_names(root, &path, names, depth + 1);
        } else if path.is_file() {
            if let Ok(relative) = path.strip_prefix(root) {
                names.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// What an app may do, declared in `openwork.toml` under `[permissions]`
/// and recorded in a compiled wrapper. A runtime without permissions
/// (`None`, the legacy default) is unrestricted; a runtime with
/// `Some(Permissions)` starts from deny-all and only the declared
/// entries are allowed:
///
/// - `read` / `write`: path patterns such as `data/**`, `notes.txt`,
///   `out/*.log` or `*`. Relative patterns resolve against the working
///   directory. Assets are checked as `assets/<name>`.
/// - `env`: environment variable names `env()` may read (`*` for all).
/// - `secrets`: secret names `secret()` may read. Values are supplied
///   by the host with [`Runtime::with_secrets`]; they are never part of
///   the program or the wrapper.
/// - `net`: host names the `http_*` built-ins may talk to, exact,
///   `*` for any, or `*.example.com` for subdomains. Every redirect
///   hop is re-checked against this list.
/// - `run`: whether `open()` may hand a path to the operating system,
///   or the list of external commands the app declares.
/// - `notify`: whether `notify(title, body)` may show a desktop
///   notification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub env: Vec<String>,
    pub net: Vec<String>,
    pub secrets: Vec<String>,
    pub run: RunPermission,
    pub notify: bool,
}

/// The `run` permission: no external commands, any, or a named list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RunPermission {
    #[default]
    Deny,
    Allow,
    Commands(Vec<String>),
}

impl Permissions {
    fn allows_name(list: &[String], name: &str) -> bool {
        list.iter().any(|entry| entry == "*" || entry == name)
    }

    pub fn allows_env(&self, name: &str) -> bool {
        // The runner injects these for every app (its own data folder
        // and its declared argument values), so reading them needs no
        // declaration: they describe the app itself, not the user.
        name == "OW_DATA_DIR" || name.starts_with("OW_ARG_") || Self::allows_name(&self.env, name)
    }

    pub fn allows_secret(&self, name: &str) -> bool {
        Self::allows_name(&self.secrets, name)
    }

    pub fn allows_open(&self) -> bool {
        match &self.run {
            RunPermission::Allow => true,
            RunPermission::Commands(commands) => commands.iter().any(|c| c == "*" || c == "open"),
            RunPermission::Deny => false,
        }
    }

    pub fn allows_notify(&self) -> bool {
        self.notify
    }

    pub fn allows_host(&self, host: &str, port: u16) -> bool {
        http::host_allowed(&self.net, host, port)
    }

    pub fn allows_read(&self, path: &str) -> bool {
        self.read.iter().any(|pattern| path_matches(pattern, path))
    }

    pub fn allows_write(&self, path: &str) -> bool {
        self.write.iter().any(|pattern| path_matches(pattern, path))
    }
}

/// Match a permission path pattern against a path the app asked for.
/// Both sides are made absolute against the working directory and
/// normalized lexically; when the target exists (or its parent does,
/// for a file about to be written) it is canonicalized first, so a
/// symlink inside an allowed folder cannot smuggle the app outside
/// it. `**` matches any number of path segments, `*` and `?` match
/// inside one segment, and a pattern ending in `/` means the folder
/// and everything under it.
fn path_matches(pattern: &str, path: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let pattern = pattern.replace('\\', "/");
    let pattern = pattern
        .strip_suffix('/')
        .map(|p| format!("{p}/**"))
        .unwrap_or(pattern);
    let target = absolute_normalized(path);
    // Canonicalize as much of the target as exists, so symlinks are
    // resolved before the check instead of after it.
    let target = canonical_prefix(&target);
    let pattern_abs = absolute_pattern(&pattern);
    let pattern_abs = canonical_pattern_prefix(&pattern_abs);
    glob_match(&segments(&pattern_abs), &segments(&target))
}

fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

fn absolute_normalized(path: &str) -> String {
    let unified = path.replace('\\', "/");
    let joined = if unified.starts_with('/') || is_windows_absolute(&unified) {
        unified
    } else {
        let cwd = env::current_dir()
            .map(|dir| dir.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| ".".to_owned());
        format!("{cwd}/{unified}")
    };
    normalize_lexical(&joined)
}

fn absolute_pattern(pattern: &str) -> String {
    if pattern.starts_with('/') || is_windows_absolute(pattern) {
        normalize_lexical(pattern)
    } else {
        let cwd = env::current_dir()
            .map(|dir| dir.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| ".".to_owned());
        normalize_lexical(&format!("{cwd}/{pattern}"))
    }
}

fn is_windows_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[1] == b':' && bytes[2] == b'/'
}

fn normalize_lexical(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

/// Canonicalize the longest existing prefix of `path` and keep the
/// rest lexical. On any failure the lexical path is returned.
fn canonical_prefix(path: &str) -> String {
    let mut current = PathBuf::from(path);
    let mut rest: Vec<String> = Vec::new();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(&current) {
            let mut result = canonical.to_string_lossy().replace('\\', "/");
            // macOS and some Windows paths canonicalize with a prefix
            // the lexical side does not have; strip the verbatim one.
            if let Some(stripped) = result.strip_prefix("//?/") {
                result = format!("/{stripped}");
            }
            for part in rest.iter().rev() {
                result.push('/');
                result.push_str(part);
            }
            return normalize_lexical(&result);
        }
        match current.file_name() {
            Some(name) => {
                rest.push(name.to_string_lossy().into_owned());
                if !current.pop() {
                    return path.to_owned();
                }
            }
            None => return path.to_owned(),
        }
    }
}

/// Canonicalize the static (non-glob) prefix of a pattern the same
/// way, so `/tmp` patterns still match targets canonicalized through
/// a symlinked `/tmp`.
fn canonical_pattern_prefix(pattern: &str) -> String {
    let parts = segments(pattern);
    let static_count = parts
        .iter()
        .take_while(|part| !part.contains('*') && !part.contains('?'))
        .count();
    if static_count == 0 {
        return pattern.to_owned();
    }
    let static_path = format!("/{}", parts[..static_count].join("/"));
    let canonical = canonical_prefix(&static_path);
    if static_count == parts.len() {
        canonical
    } else {
        format!("{canonical}/{}", parts[static_count..].join("/"))
    }
}

fn glob_match(pattern: &[&str], path: &[&str]) -> bool {
    if pattern.is_empty() {
        return path.is_empty();
    }
    if pattern[0] == "**" {
        // `**` eats zero or more segments.
        return (0..=path.len()).any(|skip| glob_match(&pattern[1..], &path[skip..]));
    }
    if path.is_empty() {
        return false;
    }
    segment_match(pattern[0], path[0]) && glob_match(&pattern[1..], &path[1..])
}

fn segment_match(pattern: &str, text: &str) -> bool {
    // Classic two-pointer wildcard match with `*` and `?`.
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut retry) = (usize::MAX, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = p;
            retry = t;
            p += 1;
        } else if star != usize::MAX {
            p = star + 1;
            retry += 1;
            t = retry;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// Where `assert_snapshot` reads and writes, set by `ow test`: a
/// `__snapshots__` folder next to the test file, one
/// `<prefix>-<name>.snap` file per snapshot.
#[derive(Clone)]
struct SnapshotContext {
    directory: PathBuf,
    prefix: String,
    update: bool,
}

/// The result of one `test_*` function run by [`Runtime::execute_tests`].
#[derive(Debug, Clone)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
    /// The failure, with file and line, when the test did not pass.
    pub error: Option<Error>,
    /// Everything the test printed, captured instead of shown.
    pub output: String,
}

/// The result of running every test in one program.
#[derive(Debug, Clone)]
pub struct TestRun {
    /// What the top level of the program and its modules printed while
    /// loading, before any test ran.
    pub setup_output: String,
    pub outcomes: Vec<TestOutcome>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new(DEFAULT_EXECUTION_LIMIT)
    }
}

impl Runtime {
    pub fn new(execution_limit: usize) -> Self {
        Self {
            execution_limit,
            input: None,
            opener: open_path,
            notifier: notify_desktop,
            random_seed: None,
            snapshots: None,
            assets: AssetStore::default(),
            permissions: None,
            secrets: HashMap::new(),
            data_dir: None,
            typed_args: HashMap::new(),
        }
    }

    /// Read `input()` from a custom reader instead of standard input. The
    /// reader must be `Send`: `execute` runs the program on its own thread.
    pub fn with_input(mut self, input: Box<dyn BufRead + Send>) -> Self {
        self.input = Some(input);
        self
    }

    /// Seed `random()` and `random_int()` deterministically instead of
    /// from the operating system. Useful for tests and reproducible runs.
    /// The generator is not cryptographic, seeded or not.
    pub fn with_random_seed(mut self, seed: u64) -> Self {
        self.random_seed = Some(seed);
        self
    }

    /// Let `assert_snapshot(name, text)` compare against files in
    /// `directory`, named `<prefix>-<name>.snap`. With `update`, snapshots
    /// are written instead of compared. Without this, `assert_snapshot`
    /// is an error: snapshots belong to a test run, not to an app.
    pub fn with_snapshots(
        mut self,
        directory: impl Into<PathBuf>,
        prefix: impl Into<String>,
        update: bool,
    ) -> Self {
        self.snapshots = Some(SnapshotContext {
            directory: directory.into(),
            prefix: prefix.into(),
            update,
        });
        self
    }

    /// Embed asset files in the app: `asset_text(name)`,
    /// `asset_bytes(name)` and `assets()` read them by relative name,
    /// such as `data/words.txt`. A compiled single-file app carries its
    /// project's `assets/` folder this way.
    pub fn with_assets(mut self, assets: impl IntoIterator<Item = (String, Vec<u8>)>) -> Self {
        for (name, bytes) in assets {
            if let Ok(name) = normalize_asset_name(&name) {
                self.assets.embedded.insert(name, bytes);
            }
        }
        self
    }

    /// Read assets from a folder on disk when they are not embedded:
    /// the development counterpart of [`Runtime::with_assets`], so the
    /// same program runs before and after `ow compile`.
    pub fn with_asset_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.assets.directory = Some(directory.into());
        self
    }

    /// Use a custom function for `open()`. A host without a desktop can pass
    /// a function that opens its own viewer and report whether it worked.
    pub fn with_opener(mut self, opener: fn(&str) -> bool) -> Self {
        self.opener = opener;
        self
    }

    /// Use a custom function for `notify(title, body)`. A host without
    /// a desktop can record notifications itself and report whether
    /// they were shown.
    pub fn with_notifier(mut self, notifier: fn(&str, &str) -> bool) -> Self {
        self.notifier = notifier;
        self
    }

    /// Restrict the program to the declared [`Permissions`]: `read`,
    /// `write`, `env`, `open`, asset reads and `secret` are denied
    /// unless declared. Without this the program is unrestricted
    /// (the legacy behaviour for apps with no permission manifest).
    pub fn with_permissions(mut self, permissions: Permissions) -> Self {
        self.permissions = Some(permissions);
        self
    }

    /// Supply secret values `secret(name)` may return. A name must
    /// also be declared in the permissions to be readable; values
    /// handed here are never printed by the runtime.
    pub fn with_secrets(mut self, secrets: impl IntoIterator<Item = (String, String)>) -> Self {
        self.secrets.extend(secrets);
        self
    }

    /// The app's own data folder, returned by `data_dir()` and used
    /// by the `kv_*` and `db_*` built-ins. It is the app's sandbox
    /// for persistent state: access to it is always allowed, even
    /// when the app declares permissions, while `read`/`write`
    /// outside it stay gated. Created lazily (mode 0700 on Unix) on
    /// first use. Without this, `data_dir()` and the data built-ins
    /// are a clear error instead of writing somewhere surprising.
    pub fn with_data_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(directory.into());
        self
    }

    /// Declared argument values for `arg("name")`, already validated
    /// and typed by the host from the app's `[[args]]` declaration.
    /// Positional arguments keep working through `arg(index)` and
    /// `args()`.
    pub fn with_typed_args(mut self, args: impl IntoIterator<Item = (String, Value)>) -> Self {
        self.typed_args.extend(args);
        self
    }

    /// Run a compiled program. The program runs on a dedicated thread with a
    /// large stack (32 MiB), so deep `.ow` recursion reaches the call-depth
    /// limit and reports an error instead of overflowing the host thread's
    /// stack; that is why `output` must be `Send`. If the thread cannot
    /// start, the program runs on the current thread instead.
    pub fn execute(
        &mut self,
        program: &Program,
        args: &[String],
        output: &mut (impl Write + Send),
    ) -> Result<(), Error> {
        let runtime = &mut *self;
        let output = &mut *output;
        on_runtime_thread(move || runtime.execute_inner(program, args, output))
    }

    /// Run the `test_*` functions of a program, in definition order: the
    /// top level of every module runs once first (dependencies first, as
    /// in [`Runtime::execute`]), then each top-level function whose name
    /// starts with `test_` and that takes no required arguments is called
    /// on its own. Printed output is captured per test, the execution
    /// limit applies per test, and a failing test does not stop the rest.
    /// An error from the top level itself is returned as `Err`, since no
    /// test could run. Tests in one program share its module state; run
    /// each test file as its own program for isolation between files.
    pub fn execute_tests(&mut self, program: &Program, args: &[String]) -> Result<TestRun, Error> {
        let runtime = &mut *self;
        on_runtime_thread(move || runtime.execute_tests_inner(program, args))
    }

    fn execute_inner(
        &mut self,
        program: &Program,
        args: &[String],
        output: &mut impl Write,
    ) -> Result<(), Error> {
        let graph = &program.graph;
        let mut engine = Engine {
            scopes: Vec::new(),
            args,
            output,
            input: self.input.as_deref_mut(),
            scope_pool: Vec::new(),
            steps: 0,
            execution_limit: self.execution_limit,
            modules: build_modules(graph),
            current_module: graph.entry,
            call_depth: 0,
            opener: self.opener,
            notifier: self.notifier,
            random: Random::new(self.random_seed),
            snapshots: self.snapshots.clone(),
            assets: self.assets.clone(),
            permissions: self.permissions.clone(),
            secrets: self.secrets.clone(),
            data_dir: self.data_dir.clone(),
            typed_args: self.typed_args.clone(),
        };
        run_module_top_levels(&mut engine, graph)
    }

    fn execute_tests_inner(
        &mut self,
        program: &Program,
        args: &[String],
    ) -> Result<TestRun, Error> {
        let graph = &program.graph;
        let mut captured: Vec<u8> = Vec::new();
        let mut engine = Engine {
            scopes: Vec::new(),
            args,
            output: &mut captured,
            input: self.input.as_deref_mut(),
            scope_pool: Vec::new(),
            steps: 0,
            execution_limit: self.execution_limit,
            modules: build_modules(graph),
            current_module: graph.entry,
            call_depth: 0,
            opener: self.opener,
            notifier: self.notifier,
            random: Random::new(self.random_seed),
            snapshots: self.snapshots.clone(),
            assets: self.assets.clone(),
            permissions: self.permissions.clone(),
            secrets: self.secrets.clone(),
            data_dir: self.data_dir.clone(),
            typed_args: self.typed_args.clone(),
        };
        run_module_top_levels(&mut engine, graph)?;
        let setup_output = String::from_utf8_lossy(engine.output).into_owned();
        engine.output.clear();

        let mut outcomes = Vec::new();
        for statement in &graph.modules[graph.entry].statements {
            let Statement::Function {
                name,
                params,
                defaults,
                line,
                ..
            } = statement
            else {
                continue;
            };
            if !name.starts_with("test_") {
                continue;
            }
            let required = defaults.iter().filter(|default| default.is_none()).count();
            if required > 0 {
                outcomes.push(TestOutcome {
                    name: name.clone(),
                    passed: false,
                    error: Some(
                        Error::new(
                            *line,
                            format!(
                                "test function `{name}` must take no arguments, but it requires {required}"
                            ),
                        )
                        .in_source(&graph.modules[graph.entry].name),
                    ),
                    output: String::new(),
                });
                continue;
            }
            let _ = params;
            engine.output.clear();
            engine.steps = 0;
            engine.call_depth = 0;
            engine.current_module = graph.entry;
            engine.scopes = vec![engine.modules[graph.entry].globals.clone()];
            let result = engine.call_function_values(graph.entry, name, Vec::new(), *line);
            let output = String::from_utf8_lossy(engine.output).into_owned();
            outcomes.push(match result {
                Ok(_) => TestOutcome {
                    name: name.clone(),
                    passed: true,
                    error: None,
                    output,
                },
                Err(error) => TestOutcome {
                    name: name.clone(),
                    passed: false,
                    error: Some(error),
                    output,
                },
            });
        }
        Ok(TestRun {
            setup_output,
            outcomes,
        })
    }
}

/// Run `work` on a dedicated thread with a large stack, so deep `.ow`
/// recursion reaches the call-depth limit and reports an error instead of
/// overflowing whatever stack the host happened to call from. If such a
/// thread cannot start at all, `work` runs on the current thread instead.
/// The check uses an empty thread because, once the real closure is handed
/// to `spawn_scoped`, a failed spawn cannot give the borrows back for an
/// inline run.
fn on_runtime_thread<T: Send>(work: impl FnOnce() -> Result<T, Error> + Send) -> Result<T, Error> {
    // wasm32-unknown-unknown has no threads: the playground runs the
    // program inline. Deep recursion is still bounded by the
    // call-depth limit; the browser stack is the host's concern.
    #[cfg(target_arch = "wasm32")]
    {
        return work();
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::scope(|scope| {
        let probe = std::thread::Builder::new()
            .stack_size(RUNTIME_STACK_SIZE)
            .spawn_scoped(scope, || {});
        let Ok(probe) = probe else {
            return work();
        };
        let _ = probe.join();
        let spawned = std::thread::Builder::new()
            .name("openwork-runtime".to_owned())
            .stack_size(RUNTIME_STACK_SIZE)
            .spawn_scoped(scope, work);
        match spawned {
            Ok(handle) => match handle.join() {
                Ok(result) => result,
                // Keep the panic visible to the host, as it would be if the
                // program had run on the host thread.
                Err(payload) => std::panic::resume_unwind(payload),
            },
            Err(error) => Err(Error::new(
                0,
                format!("could not start the runtime thread: {error}"),
            )),
        }
    })
}

/// One running instance per module in the graph.
fn build_modules(graph: &modules::ProgramGraph) -> Vec<ModuleInstance> {
    graph
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let mut functions = HashMap::new();
            collect_functions(&module.statements, index, &mut functions);
            ModuleInstance {
                name: module.name.clone(),
                globals: Rc::new(RefCell::new(HashMap::new())),
                functions,
                imports: module
                    .imports
                    .iter()
                    .map(|import| (import.alias.clone(), import.module))
                    .collect(),
                executed: false,
            }
        })
        .collect()
}

/// Dependencies first, entry last; each module's top level runs once, in
/// its own namespace, however many files imported it.
fn run_module_top_levels<W: Write>(
    engine: &mut Engine<'_, '_, W>,
    graph: &modules::ProgramGraph,
) -> Result<(), Error> {
    for &index in &graph.order {
        engine.current_module = index;
        engine.scopes = vec![engine.modules[index].globals.clone()];
        engine.modules[index].executed = true;
        let name = engine.modules[index].name.clone();
        engine
            .execute_statements(&graph.modules[index].statements)
            .map_err(|error| error.in_source(&name))?;
    }
    Ok(())
}

/// One running module: its own globals and functions, plus the aliases it
/// imported. Globals are shared so a function can update a module variable
/// and every importer sees the new value.
struct ModuleInstance {
    name: String,
    globals: Rc<RefCell<HashMap<String, Value>>>,
    functions: HashMap<String, Rc<Function>>,
    imports: HashMap<String, usize>,
    /// Whether the top level already ran. A session imports a module once;
    /// a module whose top level failed is not run again on a retry.
    executed: bool,
}

struct Engine<'a, 'input, W> {
    /// Local scopes of the code running now. The first entry is always the
    /// current module's globals; blocks and calls push more.
    scopes: Vec<Rc<RefCell<HashMap<String, Value>>>>,
    args: &'a [String],
    output: &'a mut W,
    input: Option<&'input mut (dyn BufRead + Send + 'static)>,
    scope_pool: Vec<Rc<RefCell<HashMap<String, Value>>>>,
    steps: usize,
    execution_limit: usize,
    modules: Vec<ModuleInstance>,
    current_module: usize,
    call_depth: usize,
    opener: fn(&str) -> bool,
    notifier: fn(&str, &str) -> bool,
    random: Random,
    snapshots: Option<SnapshotContext>,
    assets: AssetStore,
    permissions: Option<Permissions>,
    secrets: HashMap<String, String>,
    data_dir: Option<PathBuf>,
    typed_args: HashMap<String, Value>,
}

/// A function body, shared between calls instead of cloned for each one.
struct Function {
    /// The module the function was defined in: it sees that module's
    /// globals and imports, wherever it is called from.
    module: usize,
    params: Vec<String>,
    defaults: Vec<Option<Expression>>,
    body: Rc<Vec<Statement>>,
}

#[derive(Clone, PartialEq)]
enum Flow {
    None,
    Continue,
    Break,
    Return(Option<Value>),
}

impl<W: Write> Engine<'_, '_, W> {
    fn execute_statements(&mut self, statements: &[Statement]) -> Result<Flow, Error> {
        for statement in statements {
            self.tick(statement_line(statement))?;
            match statement {
                // Imports were resolved and run before this module started.
                Statement::Import { .. } => {}
                Statement::Let { name, value, .. } => {
                    let value = self.evaluate(value)?;
                    // The root scope is always on the stack. If it is not, that
                    // is a bug: report it instead of stopping the host.
                    let Some(scope) = self.scopes.last() else {
                        return Err(Error::new(
                            statement_line(statement),
                            "internal error: the scope stack is empty",
                        ));
                    };
                    scope.borrow_mut().insert(name.clone(), value);
                }
                Statement::Set { name, value, .. } => {
                    let value = self.evaluate(value)?;
                    let line = statement_line(statement);
                    let mut assigned = false;
                    for scope in self.scopes.iter().rev() {
                        let mut scope = scope.borrow_mut();
                        if let Some(target) = scope.get_mut(name) {
                            *target = value.clone();
                            assigned = true;
                            break;
                        }
                    }
                    if !assigned {
                        return Err(Error::new(
                            line,
                            format!("variable `{name}` is not defined"),
                        ));
                    }
                }
                Statement::Print { value, line } => {
                    let value = self.evaluate(value)?;
                    writeln!(self.output, "{value}").map_err(|error| {
                        Error::new(*line, format!("could not write output: {error}"))
                    })?;
                }
                Statement::If {
                    condition,
                    then_branch,
                    else_branch,
                    line,
                } => {
                    let condition = self.evaluate(condition)?.as_boolean(*line)?;
                    let flow = if condition {
                        self.execute_block(then_branch)?
                    } else {
                        self.execute_block(else_branch)?
                    };
                    if flow != Flow::None {
                        return Ok(flow);
                    }
                }
                Statement::While {
                    condition,
                    body,
                    line,
                } => loop {
                    self.tick(*line)?;
                    if !self.evaluate(condition)?.as_boolean(*line)? {
                        break;
                    }
                    match self.execute_block(body)? {
                        Flow::Break => break,
                        Flow::None | Flow::Continue => {}
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                },
                Statement::For {
                    name,
                    source,
                    body,
                    line,
                } => {
                    use crate::parser::ForSource;
                    let values: Vec<Value> = match source {
                        ForSource::Range(start, end) => {
                            let start = self.evaluate(start)?.as_index(*line)?;
                            let end = self.evaluate(end)?.as_index(*line)?;
                            // The range becomes a list before the loop starts, so
                            // a huge range would take all memory before the
                            // execution limit can stop the loop. A range longer
                            // than the limit could never finish anyway.
                            if end.saturating_sub(start) > self.execution_limit {
                                return Err(Error::new(
                                    *line,
                                    "range is too large: it has more values than the execution limit allows",
                                ));
                            }
                            (start..end).map(|v| Value::Number(v as f64)).collect()
                        }
                        ForSource::Iterable(expr) => match self.evaluate(expr)? {
                            Value::List(items) => items,
                            Value::String(text) => {
                                text.chars().map(|c| Value::String(c.to_string())).collect()
                            }
                            Value::Map(entries) => entries
                                .into_iter()
                                .map(|(key, _)| Value::String(key))
                                .collect(),
                            _ => {
                                return Err(Error::new(
                                    *line,
                                    "`for ... in ...` expects a list, map, or string",
                                ))
                            }
                        },
                    };
                    for value in values {
                        self.tick(*line)?;
                        let scope = self.take_scope();
                        scope.borrow_mut().insert(name.clone(), value);
                        self.scopes.push(scope);
                        let flow = self.execute_statements(body);
                        if let Some(scope) = self.scopes.pop() {
                            self.release_scope(scope);
                        }
                        let flow = flow?;
                        match flow {
                            Flow::Break => break,
                            Flow::None | Flow::Continue => {}
                            Flow::Return(value) => return Ok(Flow::Return(value)),
                        }
                    }
                }
                Statement::Try {
                    try_block,
                    catch_name,
                    catch_block,
                    line,
                } => {
                    self.tick(*line)?;
                    let result = self.execute_block(try_block);
                    match result {
                        Ok(flow) => {
                            if flow != Flow::None {
                                return Ok(flow);
                            }
                        }
                        Err(error) => {
                            // execute catch block with catch_name bound to error message
                            let scope = self.take_scope();
                            scope
                                .borrow_mut()
                                .insert(catch_name.clone(), Value::String(error.message.clone()));
                            self.scopes.push(scope);
                            let catch_flow = self.execute_statements(catch_block);
                            if let Some(scope) = self.scopes.pop() {
                                self.release_scope(scope);
                            }
                            let flow = catch_flow?;
                            if flow != Flow::None {
                                return Ok(flow);
                            }
                        }
                    }
                }
                Statement::Expression { value, .. } => {
                    self.evaluate(value)?;
                }
                Statement::Function { .. } => {}
                Statement::Return { value, line: _ } => {
                    let value = match value {
                        Some(expression) => Some(self.evaluate(expression)?),
                        None => Some(Value::Number(0.0)),
                    };
                    return Ok(Flow::Return(value));
                }
                Statement::Break { .. } => return Ok(Flow::Break),
                Statement::Continue { .. } => return Ok(Flow::Continue),
            }
        }
        Ok(Flow::None)
    }

    fn execute_block(&mut self, statements: &[Statement]) -> Result<Flow, Error> {
        let scope = self.take_scope();
        self.scopes.push(scope);
        let result = self.execute_statements(statements);
        if let Some(scope) = self.scopes.pop() {
            self.release_scope(scope);
        }
        result
    }

    fn take_scope(&mut self) -> Rc<RefCell<HashMap<String, Value>>> {
        let scope = self
            .scope_pool
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(HashMap::new())));
        scope.borrow_mut().clear();
        scope
    }

    fn release_scope(&mut self, scope: Rc<RefCell<HashMap<String, Value>>>) {
        scope.borrow_mut().clear();
        self.scope_pool.push(scope);
    }

    /// The module behind an import alias in the current module, unless a
    /// local variable shadows the alias.
    fn imported_module(&self, alias: &str) -> Option<usize> {
        let shadowed = self
            .scopes
            .iter()
            .skip(1)
            .any(|scope| scope.borrow().contains_key(alias));
        if shadowed {
            return None;
        }
        self.modules[self.current_module]
            .imports
            .get(alias)
            .copied()
    }

    fn evaluate(&mut self, expression: &Expression) -> Result<Value, Error> {
        match &expression.kind {
            ExpressionKind::Literal(literal) => Ok(match literal {
                Literal::String(value) => Value::String(value.clone()),
                Literal::Number(value) => Value::Number(*value),
                Literal::Boolean(value) => Value::Boolean(*value),
                Literal::Null => Value::Null,
            }),
            ExpressionKind::Variable(name) => {
                let value = self
                    .scopes
                    .iter()
                    .rev()
                    .find_map(|scope| scope.borrow().get(name).cloned());
                match value {
                    Some(value) => Ok(value),
                    None if self.imported_module(name).is_some() => Err(Error::new(
                        expression.line,
                        format!(
                            "`{name}` is a module, not a value: use `{name}.name` to reach what it exports"
                        ),
                    )),
                    None => Err(Error::new(
                        expression.line,
                        format!("variable `{name}` is not defined"),
                    )),
                }
            }
            ExpressionKind::Unary { operator, operand } => {
                let value = self.evaluate(operand)?;
                match operator {
                    UnaryOperator::Not => Ok(Value::Boolean(!value.as_boolean(expression.line)?)),
                    UnaryOperator::Negate => {
                        let number = value.as_number(expression.line)?;
                        logic_number(Operation::Negate, number, 0.0, expression.line)
                    }
                }
            }
            ExpressionKind::Binary {
                left,
                operator,
                right,
            } => self.evaluate_binary(left, *operator, right, expression.line),
            ExpressionKind::Call { name, arguments } => self.call(name, arguments, expression.line),
            ExpressionKind::List(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::List(values))
            }
            ExpressionKind::Map(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    values.push((key.clone(), self.evaluate(value)?));
                }
                Ok(Value::Map(values))
            }
            ExpressionKind::Index { target, index } => {
                let target = self.evaluate(target)?;
                let index = self.evaluate(index)?;
                match target {
                    Value::List(values) => {
                        let index = index.as_index(expression.line)?;
                        values.get(index).cloned().ok_or_else(|| {
                            Error::new(
                                expression.line,
                                format!("list index {index} is out of range"),
                            )
                        })
                    }
                    Value::String(text) => {
                        let index = index.as_index(expression.line)?;
                        let ch = text.chars().nth(index).ok_or_else(|| {
                            Error::new(
                                expression.line,
                                format!("string index {index} is out of range"),
                            )
                        })?;
                        Ok(Value::String(ch.to_string()))
                    }
                    Value::Map(entries) => {
                        let key = match index {
                            Value::String(key) => key,
                            _ => {
                                return Err(type_error(
                                    expression.line,
                                    "map index must be a string key",
                                ))
                            }
                        };
                        entries
                            .iter()
                            .find(|(name, _)| *name == key)
                            .map(|(_, value)| value.clone())
                            .ok_or_else(|| {
                                Error::new(expression.line, format!("map has no key `{key}`"))
                            })
                    }
                    _ => Err(type_error(
                        expression.line,
                        "expected a list, map, or string",
                    )),
                }
            }
            ExpressionKind::Member { target, name } => {
                if let ExpressionKind::Variable(alias) = &target.kind {
                    if let Some(module) = self.imported_module(alias) {
                        let instance = &self.modules[module];
                        if let Some(value) = instance.globals.borrow().get(name).cloned() {
                            return Ok(value);
                        }
                        if instance.functions.contains_key(name) {
                            return Err(Error::new(
                                expression.line,
                                format!(
                                    "`{alias}.{name}` is a function: call it as `{alias}.{name}(...)`"
                                ),
                            ));
                        }
                        return Err(Error::new(
                            expression.line,
                            format!("module `{alias}` has no variable or function `{name}`"),
                        ));
                    }
                }
                match self.evaluate(target)? {
                    Value::Map(entries) => entries
                        .iter()
                        .find(|(key, _)| key == name)
                        .map(|(_, value)| value.clone())
                        .ok_or_else(|| {
                            Error::new(expression.line, format!("map has no key `{name}`"))
                        }),
                    _ => Err(type_error(
                        expression.line,
                        "member access expects a map or an imported module",
                    )),
                }
            }
            ExpressionKind::CallMember {
                target,
                name,
                arguments,
            } => {
                if let ExpressionKind::Variable(alias) = &target.kind {
                    if let Some(module) = self.imported_module(alias) {
                        return self.call_function(module, name, arguments, expression.line);
                    }
                }
                // Only module functions are callable through a dot: map
                // values are data, never functions.
                let _ = self.evaluate(target)?;
                Err(type_error(
                    expression.line,
                    "only a function from an imported module can be called with `.name(...)`",
                ))
            }
        }
    }

    fn evaluate_binary(
        &mut self,
        left: &Expression,
        operator: BinaryOperator,
        right: &Expression,
        line: usize,
    ) -> Result<Value, Error> {
        let left_value = self.evaluate(left)?;
        if matches!(operator, BinaryOperator::And | BinaryOperator::Or) {
            let left_boolean = left_value.as_boolean(line)?;
            if matches!(operator, BinaryOperator::And) && !left_boolean {
                return Ok(Value::Boolean(false));
            }
            if matches!(operator, BinaryOperator::Or) && left_boolean {
                return Ok(Value::Boolean(true));
            }
            return Ok(Value::Boolean(self.evaluate(right)?.as_boolean(line)?));
        }

        let right_value = self.evaluate(right)?;
        match operator {
            BinaryOperator::Add => match (left_value, right_value) {
                (Value::Number(left), Value::Number(right)) => {
                    logic_number(Operation::Add, left, right, line)
                }
                (Value::String(mut left), Value::String(right)) => {
                    left.push_str(&right);
                    Ok(Value::String(left))
                }
                _ => Err(type_error(line, "`+` expects two numbers or two strings")),
            },
            BinaryOperator::Subtract
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Remainder => {
                let left = left_value.as_number(line)?;
                let right = right_value.as_number(line)?;
                let operation = match operator {
                    BinaryOperator::Subtract => Operation::Subtract,
                    BinaryOperator::Multiply => Operation::Multiply,
                    BinaryOperator::Divide => Operation::Divide,
                    BinaryOperator::Remainder => Operation::Remainder,
                    _ => unreachable!(),
                };
                logic_number(operation, left, right, line)
            }
            BinaryOperator::Equal => Ok(Value::Boolean(left_value == right_value)),
            BinaryOperator::NotEqual => Ok(Value::Boolean(left_value != right_value)),
            BinaryOperator::Less
            | BinaryOperator::LessEqual
            | BinaryOperator::Greater
            | BinaryOperator::GreaterEqual => {
                compare_values(left_value, right_value, operator, line)
            }
            BinaryOperator::And | BinaryOperator::Or => unreachable!(),
        }
    }

    fn call(&mut self, name: &str, arguments: &[Expression], line: usize) -> Result<Value, Error> {
        if self.modules[self.current_module]
            .functions
            .contains_key(name)
        {
            return self.call_function(self.current_module, name, arguments, line);
        }
        match name {
            "arg" => match self.evaluate(&arguments[0])? {
                // Declared argument by name: typed (number, bool or
                // text) from the app's [[args]] declaration.
                Value::String(name) => self.typed_args.get(&name).cloned().ok_or_else(|| {
                    Error::new(
                        line,
                        format!(
                            "argument `{name}` is not declared for this app: declare it under [[args]] in openwork.toml, or use arg(index) for positional arguments"
                        ),
                    )
                }),
                value => {
                    let index = value.as_index(line)?;
                    self.args
                        .get(index)
                        .cloned()
                        .map(Value::String)
                        .ok_or_else(|| {
                            Error::new(line, format!("argument index {index} is out of range"))
                        })
                }
            },
            "args" => Ok(Value::List(
                self.args.iter().cloned().map(Value::String).collect(),
            )),
            "data_dir" => {
                let dir = self.require_data_dir(line, name)?;
                data::ensure_data_dir(&dir).map_err(|message| Error::new(line, message))?;
                Ok(Value::String(dir.to_string_lossy().into_owned()))
            }
            "kv_get" => {
                let dir = self.require_data_dir(line, name)?;
                let key = self.text_argument(&arguments[0], line, name)?;
                let default = if arguments.len() == 2 {
                    Some(self.evaluate(&arguments[1])?)
                } else {
                    None
                };
                data::kv_get(&dir, &key, default, line)
            }
            "kv_set" => {
                let dir = self.require_data_dir(line, name)?;
                let key = self.text_argument(&arguments[0], line, name)?;
                let value = self.evaluate(&arguments[1])?;
                data::kv_set(&dir, &key, value, line)
            }
            "kv_delete" => {
                let dir = self.require_data_dir(line, name)?;
                let key = self.text_argument(&arguments[0], line, name)?;
                data::kv_delete(&dir, &key, line)
            }
            "kv_keys" => {
                let dir = self.require_data_dir(line, name)?;
                let prefix = if arguments.len() == 1 {
                    Some(self.text_argument(&arguments[0], line, name)?)
                } else {
                    None
                };
                data::kv_keys(&dir, prefix.as_deref(), line)
            }
            "db_query" | "db_exec" => {
                let dir = self.require_data_dir(line, name)?;
                let sql = self.text_argument(&arguments[0], line, name)?;
                let params = if arguments.len() == 2 {
                    Some(self.evaluate(&arguments[1])?)
                } else {
                    None
                };
                if name == "db_query" {
                    data::db_query(&dir, &sql, params.as_ref(), line)
                } else {
                    data::db_exec(&dir, &sql, params.as_ref(), line)
                }
            }
            "len" => match self.evaluate(&arguments[0])? {
                Value::String(value) => Ok(Value::Number(value.chars().count() as f64)),
                Value::List(value) => Ok(Value::Number(value.len() as f64)),
                Value::Map(value) => Ok(Value::Number(value.len() as f64)),
                _ => Err(Error::new(
                    line,
                    "`len` expects a string, list, or map argument",
                )),
            },
            "str" => Ok(Value::String(self.evaluate(&arguments[0])?.to_string())),
            "num" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let trimmed = text.trim();
                match trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                {
                    Some(value) => Ok(Value::Number(value)),
                    None => Err(Error::new(
                        line,
                        format!("`num` cannot read `{trimmed}` as a number"),
                    )),
                }
            }
            "upper" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .to_uppercase(),
            )),
            "lower" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .to_lowercase(),
            )),
            "trim" => Ok(Value::String(
                self.text_argument(&arguments[0], line, name)?
                    .trim()
                    .to_owned(),
            )),
            "contains" => {
                let left = self.evaluate(&arguments[0])?;
                let right = self.evaluate(&arguments[1])?;
                match left {
                    Value::String(text) => {
                        let part = match right {
                            Value::String(value) => value,
                            _ => {
                                return Err(type_error(
                                    line,
                                    "`contains` expects a string as its second argument",
                                ))
                            }
                        };
                        Ok(Value::Boolean(text.contains(&part)))
                    }
                    Value::List(items) => {
                        Ok(Value::Boolean(items.iter().any(|item| item == &right)))
                    }
                    Value::Map(entries) => {
                        let key = match right {
                            Value::String(key) => key,
                            _ => {
                                return Err(type_error(
                                    line,
                                    "`contains` expects a string key for a map",
                                ))
                            }
                        };
                        Ok(Value::Boolean(entries.iter().any(|(name, _)| *name == key)))
                    }
                    _ => Err(type_error(
                        line,
                        "`contains` expects a string, list, or map as its first argument",
                    )),
                }
            }
            "starts" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let prefix = self.text_argument(&arguments[1], line, name)?;
                Ok(Value::Boolean(text.starts_with(&prefix)))
            }
            "ends" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let suffix = self.text_argument(&arguments[1], line, name)?;
                Ok(Value::Boolean(text.ends_with(&suffix)))
            }
            "replace" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let from = self.text_argument(&arguments[1], line, name)?;
                let to = self.text_argument(&arguments[2], line, name)?;
                Ok(Value::String(text.replace(&from, &to)))
            }
            "append" => {
                let list = self.evaluate(&arguments[0])?;
                let value = self.evaluate(&arguments[1])?;
                match list {
                    Value::List(mut values) => {
                        values.push(value);
                        Ok(Value::List(values))
                    }
                    _ => Err(type_error(
                        line,
                        "`append` expects a list as its first argument",
                    )),
                }
            }
            "abs" => logic_value(
                logic::absolute(self.number_argument(&arguments[0], line, name)?),
                line,
            ),
            "index" => {
                let left = self.evaluate(&arguments[0])?;
                let right = self.evaluate(&arguments[1])?;
                match left {
                    Value::String(text) => {
                        let part = match right {
                            Value::String(value) => value,
                            _ => {
                                return Err(type_error(
                                    line,
                                    "`index` expects a string as its second argument",
                                ))
                            }
                        };
                        let value = if part.is_empty() {
                            0.0
                        } else if let Some(byte_index) = text.find(&part) {
                            text[..byte_index].chars().count() as f64
                        } else {
                            -1.0
                        };
                        Ok(Value::Number(value))
                    }
                    Value::List(items) => {
                        let position = items.iter().position(|item| item == &right);
                        Ok(Value::Number(position.map(|p| p as f64).unwrap_or(-1.0)))
                    }
                    _ => Err(type_error(
                        line,
                        "`index` expects a string or list as its first argument",
                    )),
                }
            }
            "repeat" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let count = self.number_argument(&arguments[1], line, name)?;
                if count < 0.0 || count.fract() != 0.0 {
                    return Err(Error::new(
                        line,
                        format!("`{name}` count must be a non-negative integer"),
                    ));
                }
                let count = count as usize;
                if text.len().saturating_mul(count) > MAX_REPEAT_LENGTH {
                    return Err(Error::new(line, format!("`{name}` result is too large")));
                }
                Ok(Value::String(text.repeat(count)))
            }
            "sub" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let start = self.number_argument(&arguments[1], line, name)?;
                let length = self.number_argument(&arguments[2], line, name)?;
                if start < 0.0 || length < 0.0 || start.fract() != 0.0 || length.fract() != 0.0 {
                    return Err(Error::new(
                        line,
                        format!("`{name}` start and length must be non-negative integers"),
                    ));
                }
                let start = start as usize;
                let length = length as usize;
                let chars: Vec<char> = text.chars().collect();
                let end = start.checked_add(length).filter(|end| *end <= chars.len());
                let Some(end) = end else {
                    return Err(Error::new(
                        line,
                        format!("`{name}` range is outside the text"),
                    ));
                };
                Ok(Value::String(chars[start..end].iter().collect()))
            }
            "min" => {
                let left = self.number_argument(&arguments[0], line, name)?;
                let right = self.number_argument(&arguments[1], line, name)?;
                logic_value(logic::minimum(left, right), line)
            }
            "max" => {
                let left = self.number_argument(&arguments[0], line, name)?;
                let right = self.number_argument(&arguments[1], line, name)?;
                logic_value(logic::maximum(left, right), line)
            }
            "pow" => {
                let base = self.number_argument(&arguments[0], line, name)?;
                let exponent = self.number_argument(&arguments[1], line, name)?;
                if base == 0.0 && exponent < 0.0 {
                    return Err(Error::new(
                        line,
                        "`pow` cannot raise zero to a negative exponent",
                    ));
                }
                logic_value(logic::power(base, exponent), line)
            }
            "gcd" => {
                let left = self.integer_argument(&arguments[0], line, name)?;
                let right = self.integer_argument(&arguments[1], line, name)?;
                logic_value(logic::gcd(left, right), line)
            }
            "lcm" => {
                let left = self.integer_argument(&arguments[0], line, name)?;
                let right = self.integer_argument(&arguments[1], line, name)?;
                logic_value(logic::lcm(left, right), line)
            }
            "clamp" => {
                let value = self.number_argument(&arguments[0], line, name)?;
                let minimum = self.number_argument(&arguments[1], line, name)?;
                let maximum = self.number_argument(&arguments[2], line, name)?;
                if minimum > maximum {
                    return Err(Error::new(line, "`clamp` minimum is greater than maximum"));
                }
                logic_value(logic::clamp(value, minimum, maximum), line)
            }
            "sqrt" => {
                let value = self.number_argument(&arguments[0], line, name)?;
                if value < 0.0 {
                    return Err(Error::new(line, "`sqrt` expects a non-negative number"));
                }
                logic_value(logic::square_root(value), line)
            }
            "input" => {
                let prompt = if arguments.is_empty() {
                    String::new()
                } else {
                    self.text_argument(&arguments[0], line, name)?
                };
                self.read_line(&prompt, line).map(Value::String)
            }
            "os" => Ok(Value::String(current_os().to_owned())),
            "home" => Ok(Value::String(home_dir())),
            "sep" => Ok(Value::String(path_separator().to_owned())),
            "cwd" => Ok(Value::String(current_dir())),
            "env" => {
                let key = self.text_argument(&arguments[0], line, name)?;
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_env(&key) {
                        return Err(permission_error(line, "env", &key));
                    }
                }
                Ok(Value::String(env::var(&key).unwrap_or_default()))
            }
            "secret" => {
                let key = self.text_argument(&arguments[0], line, name)?;
                match &self.permissions {
                    Some(permissions) if !permissions.allows_secret(&key) => {
                        Err(permission_error(line, "secrets", &key))
                    }
                    _ => match self.secrets.get(&key) {
                        Some(value) => Ok(Value::String(value.clone())),
                        None => Err(Error::new(
                            line,
                            format!(
                                "secret `{key}` is not set for this app: set it with `ow secret set <app> {key}`"
                            ),
                        )),
                    },
                }
            }
            "notify" => {
                let title = self.text_argument(&arguments[0], line, name)?;
                let body = self.text_argument(&arguments[1], line, name)?;
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_notify() {
                        return Err(permission_error(line, "notify", "desktop notifications"));
                    }
                }
                // A notification that cannot be shown is not an app
                // failure: report it as `false` and keep running.
                Ok(Value::Boolean((self.notifier)(&title, &body)))
            }
            "open" => {
                let path = self.text_argument(&arguments[0], line, name)?;
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_open() {
                        return Err(permission_error(line, "run", "open"));
                    }
                }
                Ok(Value::Boolean((self.opener)(&path)))
            }
            "read" => {
                let path = self.text_argument(&arguments[0], line, name)?;
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_read(&path) && !self.in_data_dir(&path) {
                        return Err(permission_error(line, "read", &path));
                    }
                }
                match std::fs::read_to_string(&path) {
                    Ok(contents) => Ok(Value::String(contents)),
                    Err(error) => Err(Error::new(
                        line,
                        format!("`read` cannot read `{path}`: {error}"),
                    )),
                }
            }
            "asset_text" => {
                let name = self.text_argument(&arguments[0], line, name)?;
                self.check_asset_permission(&name, line)?;
                let bytes = self
                    .assets
                    .read(&name)
                    .map_err(|message| Error::new(line, format!("`asset_text` {message}")))?;
                String::from_utf8(bytes).map(Value::String).map_err(|_| {
                    Error::new(
                        line,
                        format!("asset `{name}` is not UTF-8 text; use `asset_bytes`"),
                    )
                })
            }
            "asset_bytes" => {
                let name = self.text_argument(&arguments[0], line, name)?;
                self.check_asset_permission(&name, line)?;
                let bytes = self
                    .assets
                    .read(&name)
                    .map_err(|message| Error::new(line, format!("`asset_bytes` {message}")))?;
                Ok(Value::List(
                    bytes
                        .into_iter()
                        .map(|byte| Value::Number(f64::from(byte)))
                        .collect(),
                ))
            }
            "assets" => {
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_read("assets") {
                        return Err(permission_error(line, "read", "assets/**"));
                    }
                }
                Ok(Value::List(
                    self.assets.list().into_iter().map(Value::String).collect(),
                ))
            }
            "split" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                if arguments.len() == 1 {
                    let parts: Vec<Value> = text
                        .split_whitespace()
                        .map(|s| Value::String(s.to_owned()))
                        .collect();
                    Ok(Value::List(parts))
                } else {
                    let sep = self.text_argument(&arguments[1], line, name)?;
                    if sep.is_empty() {
                        return Err(Error::new(line, "`split` separator must not be empty"));
                    }
                    let parts: Vec<Value> = text
                        .split(&sep)
                        .map(|s| Value::String(s.to_owned()))
                        .collect();
                    Ok(Value::List(parts))
                }
            }
            "join" => {
                let value = self.evaluate(&arguments[0])?;
                let sep = self.text_argument(&arguments[1], line, name)?;
                match value {
                    Value::List(items) => {
                        let parts: Vec<String> = items.iter().map(|v| format!("{v}")).collect();
                        Ok(Value::String(parts.join(&sep)))
                    }
                    _ => Err(type_error(
                        line,
                        "`join` expects a list as its first argument",
                    )),
                }
            }
            "put" => {
                let map = self.evaluate(&arguments[0])?;
                let key = self.text_argument(&arguments[1], line, name)?;
                let value = self.evaluate(&arguments[2])?;
                match map {
                    Value::Map(mut entries) => {
                        if let Some(entry) = entries.iter_mut().find(|(name, _)| *name == key) {
                            entry.1 = value;
                        } else {
                            entries.push((key, value));
                        }
                        Ok(Value::Map(entries))
                    }
                    _ => Err(type_error(
                        line,
                        "`put` expects a map as its first argument",
                    )),
                }
            }
            "remove" => {
                let map = self.evaluate(&arguments[0])?;
                let key = self.text_argument(&arguments[1], line, name)?;
                match map {
                    Value::Map(entries) => Ok(Value::Map(
                        entries
                            .into_iter()
                            .filter(|(name, _)| *name != key)
                            .collect(),
                    )),
                    _ => Err(type_error(
                        line,
                        "`remove` expects a map as its first argument",
                    )),
                }
            }
            "keys" => match self.evaluate(&arguments[0])? {
                Value::Map(entries) => Ok(Value::List(
                    entries
                        .into_iter()
                        .map(|(key, _)| Value::String(key))
                        .collect(),
                )),
                _ => Err(type_error(line, "`keys` expects a map argument")),
            },
            "values" => match self.evaluate(&arguments[0])? {
                Value::Map(entries) => Ok(Value::List(
                    entries.into_iter().map(|(_, value)| value).collect(),
                )),
                _ => Err(type_error(line, "`values` expects a map argument")),
            },
            "has" => {
                let map = self.evaluate(&arguments[0])?;
                let key = self.text_argument(&arguments[1], line, name)?;
                match map {
                    Value::Map(entries) => {
                        Ok(Value::Boolean(entries.iter().any(|(name, _)| *name == key)))
                    }
                    _ => Err(type_error(
                        line,
                        "`has` expects a map as its first argument",
                    )),
                }
            }
            "merge" => {
                let left = self.evaluate(&arguments[0])?;
                let right = self.evaluate(&arguments[1])?;
                match (left, right) {
                    (Value::Map(mut entries), Value::Map(other)) => {
                        for (key, value) in other {
                            if let Some(entry) = entries.iter_mut().find(|(name, _)| *name == key) {
                                entry.1 = value;
                            } else {
                                entries.push((key, value));
                            }
                        }
                        Ok(Value::Map(entries))
                    }
                    _ => Err(type_error(line, "`merge` expects two map arguments")),
                }
            }
            "json_parse" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                json::parse(&text, line)
            }
            "json_stringify" => {
                let value = self.evaluate(&arguments[0])?;
                let pretty = if arguments.len() == 2 {
                    self.evaluate(&arguments[1])?
                        .as_boolean(line)
                        .map_err(|_| {
                            Error::new(
                                line,
                                "`json_stringify` expects true or false as its second argument",
                            )
                        })?
                } else {
                    false
                };
                json::stringify(&value, pretty, line).map(Value::String)
            }
            "csv_parse" => {
                let text = self.text_argument(&arguments[0], line, name)?;
                let options = if arguments.len() == 2 {
                    let value = self.evaluate(&arguments[1])?;
                    csv::options(Some(&value), line, name)?
                } else {
                    csv::options(None, line, name)?
                };
                csv::parse(&text, &options, line)
            }
            "csv_stringify" => {
                let rows = self.evaluate(&arguments[0])?;
                let options = if arguments.len() == 2 {
                    let value = self.evaluate(&arguments[1])?;
                    csv::options(Some(&value), line, name)?
                } else {
                    csv::options(None, line, name)?
                };
                csv::stringify(&rows, &options, line).map(Value::String)
            }
            "http_get" | "http_post" | "http_request" => {
                self.http_call(name, arguments, line)
            }
            "write" | "append_text" => {
                let path = self.text_argument(&arguments[0], line, name)?;
                if let Some(permissions) = &self.permissions {
                    if !permissions.allows_write(&path) && !self.in_data_dir(&path) {
                        return Err(permission_error(line, "write", &path));
                    }
                }
                let text = self.text_argument(&arguments[1], line, name)?;
                write_text_file(&path, &text, name == "append_text", line)
                    .map(|bytes| Value::Number(bytes as f64))
            }
            "sort" => match self.evaluate(&arguments[0])? {
                Value::List(items) => sort_values(items, line).map(Value::List),
                _ => Err(type_error(line, "`sort` expects a list argument")),
            },
            "reverse" => match self.evaluate(&arguments[0])? {
                Value::List(mut items) => {
                    items.reverse();
                    Ok(Value::List(items))
                }
                _ => Err(type_error(line, "`reverse` expects a list argument")),
            },
            "random" => Ok(Value::Number(self.random.next_f64())),
            "random_int" => {
                let minimum = self.number_argument(&arguments[0], line, name)?;
                let maximum = self.number_argument(&arguments[1], line, name)?;
                if minimum.fract() != 0.0 || maximum.fract() != 0.0 {
                    return Err(Error::new(line, "`random_int` expects whole-number bounds"));
                }
                if minimum > maximum {
                    return Err(Error::new(
                        line,
                        "`random_int` minimum is greater than maximum",
                    ));
                }
                // Bounds beyond the exact-integer range of a double cannot
                // name every integer in between, so refuse them instead of
                // returning a skewed result.
                const MAX_EXACT: f64 = 9_007_199_254_740_992.0; // 2^53
                if minimum < -MAX_EXACT || maximum > MAX_EXACT {
                    return Err(Error::new(line, "`random_int` bounds are too large"));
                }
                let span = (maximum - minimum) as u64;
                let offset = self.random.next_below(span.saturating_add(1));
                Ok(Value::Number(minimum + offset as f64))
            }
            "now" => Ok(Value::Number(epoch_seconds_now())),
            "format_date" => {
                let epoch = self.number_argument(&arguments[0], line, name)?;
                format_date(epoch, line).map(Value::String)
            }
            "format_time" => {
                let epoch = self.number_argument(&arguments[0], line, name)?;
                format_time(epoch, line).map(Value::String)
            }
            "assert" => {
                let condition = self
                    .evaluate(&arguments[0])?
                    .as_boolean(line)
                    .map_err(|_| {
                        Error::new(line, "`assert` expects true or false as its first argument")
                    })?;
                if condition {
                    Ok(Value::Boolean(true))
                } else {
                    Err(assertion_error(
                        line,
                        "assertion failed".to_owned(),
                        self.optional_message(arguments, 1, line, name)?,
                    ))
                }
            }
            "assert_eq" | "assert_ne" => {
                let expected = self.evaluate(&arguments[0])?;
                let actual = self.evaluate(&arguments[1])?;
                let equal = expected == actual;
                if equal == (name == "assert_eq") {
                    Ok(Value::Boolean(true))
                } else {
                    let detail = if name == "assert_eq" {
                        format!(
                            "assertion failed: expected {}, got {}",
                            value_repr(&expected),
                            value_repr(&actual)
                        )
                    } else {
                        format!(
                            "assertion failed: expected values to differ, both were {}",
                            value_repr(&expected)
                        )
                    };
                    Err(assertion_error(
                        line,
                        detail,
                        self.optional_message(arguments, 2, line, name)?,
                    ))
                }
            }
            "assert_approx" => {
                let expected = self.number_argument(&arguments[0], line, name)?;
                let actual = self.number_argument(&arguments[1], line, name)?;
                let epsilon = self.number_argument(&arguments[2], line, name)?;
                if !epsilon.is_finite() || epsilon < 0.0 {
                    return Err(Error::new(
                        line,
                        "`assert_approx` epsilon must be a non-negative number",
                    ));
                }
                if (expected - actual).abs() <= epsilon {
                    Ok(Value::Boolean(true))
                } else {
                    Err(assertion_error(
                        line,
                        format!(
                            "assertion failed: expected {expected} within {epsilon}, got {actual}"
                        ),
                        self.optional_message(arguments, 3, line, name)?,
                    ))
                }
            }
            "assert_snapshot" => {
                let snapshot_name = self.text_argument(&arguments[0], line, name)?;
                let text = self.text_argument(&arguments[1], line, name)?;
                let message = self.optional_message(arguments, 2, line, name)?;
                self.check_snapshot(&snapshot_name, &text, line).map_err(
                    |error| match message {
                        Some(message) => Error {
                            message: format!("{}: {message}", error.message),
                            ..error
                        },
                        None => error,
                    },
                )?;
                Ok(Value::Boolean(true))
            }
            _ => Err(Error::new(line, format!("unknown function `{name}`"))),
        }
    }

    /// `http_get(url[, options])`, `http_post(url, body[, options])`
    /// and `http_request(method, url[, options])`. Options is a map
    /// with optional `headers` (map of text), `body` (text), `json`
    /// (any value, serialized with a JSON content type) and
    /// `timeout_ms`. Returns `{status, headers, body, url}`.
    fn http_call(
        &mut self,
        name: &str,
        arguments: &[Expression],
        line: usize,
    ) -> Result<Value, Error> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (name, arguments);
            return Err(Error::new(
                line,
                "`http_get`/`http_post`/`http_request` are not available in the web playground: run the app with `ow run` for network access",
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (method, url, body_argument, options_argument) = match name {
                "http_get" => (
                    "GET".to_owned(),
                    self.text_argument(&arguments[0], line, name)?,
                    None,
                    arguments.get(1),
                ),
                "http_post" => (
                    "POST".to_owned(),
                    self.text_argument(&arguments[0], line, name)?,
                    Some(self.text_argument(&arguments[1], line, name)?),
                    arguments.get(2),
                ),
                _ => {
                    let method = self
                        .text_argument(&arguments[0], line, name)?
                        .to_ascii_uppercase();
                    if method.is_empty()
                        || !method
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                    {
                        return Err(Error::new(
                            line,
                            format!("`{name}` method `{method}` is not a valid HTTP method"),
                        ));
                    }
                    (
                        method,
                        self.text_argument(&arguments[1], line, name)?,
                        None,
                        arguments.get(2),
                    )
                }
            };
            let mut headers: Vec<(String, String)> = Vec::new();
            let mut body = body_argument;
            let mut timeout_ms = http::DEFAULT_TIMEOUT_MS;
            if let Some(options_expression) = options_argument {
                let options = match self.evaluate(options_expression)? {
                    Value::Map(entries) => entries,
                    _ => {
                        return Err(Error::new(
                            line,
                            format!("`{name}` options must be a map, such as {{\"headers\": {{\"Accept\": \"application/json\"}}}}"),
                        ))
                    }
                };
                for (key, value) in options {
                    match (key.as_str(), value) {
                        ("headers", Value::Map(entries)) => {
                            for (header, header_value) in entries {
                                match header_value {
                                    Value::String(text) => headers.push((header, text)),
                                    _ => {
                                        return Err(Error::new(
                                            line,
                                            format!("`{name}` header `{header}` must be text"),
                                        ))
                                    }
                                }
                            }
                        }
                        ("headers", _) => {
                            return Err(Error::new(
                                line,
                                format!("`{name}` option `headers` must be a map of text"),
                            ))
                        }
                        ("body", Value::String(text)) => {
                            if body.is_some() {
                                return Err(Error::new(
                                    line,
                                    format!("`{name}` got a body twice: pass it once"),
                                ));
                            }
                            body = Some(text);
                        }
                        ("body", _) => {
                            return Err(Error::new(
                                line,
                                format!("`{name}` option `body` must be text"),
                            ))
                        }
                        ("json", value) => {
                            if body.is_some() {
                                return Err(Error::new(
                                    line,
                                    format!("`{name}` got a body twice: pass `body` or `json`, not both"),
                                ));
                            }
                            body = Some(json::stringify(&value, false, line)?);
                            if !headers
                                .iter()
                                .any(|(header, _)| header.eq_ignore_ascii_case("content-type"))
                            {
                                headers.push((
                                    "Content-Type".to_owned(),
                                    "application/json".to_owned(),
                                ));
                            }
                        }
                        ("timeout_ms", Value::Number(value))
                            if value.fract() == 0.0 && value >= 1.0 =>
                        {
                            timeout_ms = value as u64;
                        }
                        ("timeout_ms", _) => {
                            return Err(Error::new(
                                line,
                                format!("`{name}` option `timeout_ms` must be a positive whole number"),
                            ))
                        }
                        (other, _) => {
                            return Err(Error::new(
                                line,
                                format!(
                                    "`{name}` has no option `{other}`; options are `headers`, `body`, `json` and `timeout_ms`"
                                ),
                            ))
                        }
                    }
                }
            }
            http::validate_headers(&headers, line)?;
            let response = http::request(
                http::Request {
                    method,
                    url,
                    headers,
                    body,
                    timeout_ms,
                },
                self.permissions.as_ref(),
                line,
            )?;
            response.into_value(line)
        }
    }

    /// The optional trailing message of an assertion, when present.
    fn optional_message(
        &mut self,
        arguments: &[Expression],
        index: usize,
        line: usize,
        function: &str,
    ) -> Result<Option<String>, Error> {
        match arguments.get(index) {
            Some(expression) => match self.evaluate(expression)? {
                Value::String(text) => Ok(Some(text)),
                _ => Err(Error::new(
                    line,
                    format!("`{function}` expects a string message"),
                )),
            },
            None => Ok(None),
        }
    }

    fn check_snapshot(&self, name: &str, text: &str, line: usize) -> Result<(), Error> {
        let Some(context) = &self.snapshots else {
            return Err(Error::new(
                line,
                "`assert_snapshot` only works under `ow test`, where snapshots live next to the test file",
            ));
        };
        if name.is_empty()
            || !name.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            })
        {
            return Err(Error::new(
                line,
                format!("snapshot name `{name}` must use only letters, digits, `-` and `_`"),
            ));
        }
        if text.len() > MAX_WRITE_LENGTH {
            return Err(Error::new(line, "snapshot text is too large"));
        }
        let path = context
            .directory
            .join(format!("{}-{name}.snap", context.prefix));
        // Line endings are not part of a snapshot: a checkout on Windows
        // must compare the same as one on Linux.
        let actual = text.replace("\r\n", "\n");
        if context.update {
            std::fs::create_dir_all(&context.directory).map_err(|error| {
                Error::new(
                    line,
                    format!(
                        "could not create the snapshot folder {}: {error}",
                        context.directory.display()
                    ),
                )
            })?;
            std::fs::write(&path, &actual).map_err(|error| {
                Error::new(
                    line,
                    format!("could not write snapshot {}: {error}", path.display()),
                )
            })?;
            return Ok(());
        }
        let expected = match std::fs::read_to_string(&path) {
            Ok(contents) => contents.replace("\r\n", "\n"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(
                    line,
                    format!(
                        "snapshot `{name}` does not exist yet ({}): run `ow test -u` to create it, then check the file before committing it\nactual:\n{actual}",
                        path.display()
                    ),
                ));
            }
            Err(error) => {
                return Err(Error::new(
                    line,
                    format!("could not read snapshot {}: {error}", path.display()),
                ));
            }
        };
        if expected == actual {
            Ok(())
        } else {
            Err(Error::new(
                line,
                format!(
                    "snapshot `{name}` does not match {}:\n{}\nrun `ow test -u` to update it if the new output is right",
                    path.display(),
                    snapshot_diff(&expected, &actual)
                ),
            ))
        }
    }

    fn call_function(
        &mut self,
        module: usize,
        name: &str,
        arguments: &[Expression],
        line: usize,
    ) -> Result<Value, Error> {
        let function = self.function(module, name, line)?;
        check_arity(&function, name, arguments.len(), line)?;
        // Arguments are evaluated where the call is written, in the caller's
        // module and scopes.
        let mut arg_values = Vec::with_capacity(arguments.len());
        for argument in arguments {
            arg_values.push(self.evaluate(argument)?);
        }
        self.invoke_function(function, name, arg_values, line)
    }

    /// Call a function with values already evaluated: how `ow test` calls
    /// a `test_*` function, which takes no arguments from source.
    fn call_function_values(
        &mut self,
        module: usize,
        name: &str,
        arg_values: Vec<Value>,
        line: usize,
    ) -> Result<Value, Error> {
        let function = self.function(module, name, line)?;
        check_arity(&function, name, arg_values.len(), line)?;
        self.invoke_function(function, name, arg_values, line)
    }

    fn function(&self, module: usize, name: &str, line: usize) -> Result<Rc<Function>, Error> {
        self.modules[module]
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| {
                Error::new(
                    line,
                    format!(
                        "module `{}` has no function `{name}`",
                        self.modules[module].name
                    ),
                )
            })
    }

    fn invoke_function(
        &mut self,
        function: Rc<Function>,
        name: &str,
        arg_values: Vec<Value>,
        line: usize,
    ) -> Result<Value, Error> {
        if self.call_depth >= MAX_CALL_DEPTH {
            return Err(Error::new(line, "function call depth limit exceeded"));
        }
        let _ = name;
        // The body runs in its defining module: its globals and imports,
        // never the caller's locals. Defaults are evaluated there too, with
        // the earlier parameters already in scope.
        let caller_module = self.current_module;
        let caller_scopes = std::mem::replace(
            &mut self.scopes,
            vec![self.modules[function.module].globals.clone()],
        );
        self.current_module = function.module;
        let scope = self.take_scope();
        for (i, param) in function.params.iter().enumerate() {
            if i < arg_values.len() {
                scope
                    .borrow_mut()
                    .insert(param.clone(), arg_values[i].clone());
            }
        }
        self.scopes.push(scope);
        let mut result = Ok(());
        for i in arg_values.len()..function.params.len() {
            if let Some(Some(default_expr)) = function.defaults.get(i) {
                match self.evaluate(default_expr) {
                    Ok(value) => {
                        if let Some(scope) = self.scopes.last() {
                            scope.borrow_mut().insert(function.params[i].clone(), value);
                        }
                    }
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                }
            }
        }
        let flow = match result {
            Ok(()) => {
                self.call_depth += 1;
                let flow = self.execute_statements(&function.body);
                self.call_depth -= 1;
                flow
            }
            Err(error) => Err(error),
        };
        if let Some(scope) = self.scopes.pop() {
            self.release_scope(scope);
        }
        self.scopes = caller_scopes;
        self.current_module = caller_module;
        let module_name = self.modules[function.module].name.clone();
        match flow.map_err(|error| error.in_source(&module_name))? {
            Flow::Return(value) => Ok(value.unwrap_or(Value::Number(0.0))),
            Flow::None | Flow::Continue | Flow::Break => Ok(Value::Number(0.0)),
        }
    }

    fn require_data_dir(&self, line: usize, builtin: &str) -> Result<PathBuf, Error> {
        self.data_dir.clone().ok_or_else(|| {
            Error::new(
                line,
                format!(
                    "`{builtin}` needs an app data folder, but this host did not provide one: run the app with `ow run`, which sets OW_DATA_DIR"
                ),
            )
        })
    }

    /// Whether `path` is inside the app's own data folder. That
    /// folder is the app's sandbox, so `read`/`write` there are
    /// always allowed; the canonical-prefix check keeps symlinks
    /// from smuggling the app outside it.
    fn in_data_dir(&self, path: &str) -> bool {
        let Some(dir) = &self.data_dir else {
            return false;
        };
        let base = canonical_prefix(&absolute_normalized(&dir.to_string_lossy()));
        let target = canonical_prefix(&absolute_normalized(path));
        target == base || target.starts_with(&format!("{base}/"))
    }

    fn check_asset_permission(&self, name: &str, line: usize) -> Result<(), Error> {
        if let Some(permissions) = &self.permissions {
            let path = format!("assets/{name}");
            if !permissions.allows_read(&path) {
                return Err(permission_error(line, "read", &path));
            }
        }
        Ok(())
    }

    fn text_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<String, Error> {
        match self.evaluate(expression)? {
            Value::String(value) => Ok(value),
            _ => Err(Error::new(
                line,
                format!("`{function}` expects a string argument"),
            )),
        }
    }

    fn number_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<f64, Error> {
        self.evaluate(expression)?
            .as_number(line)
            .map_err(|_| Error::new(line, format!("`{function}` expects a number argument")))
    }

    fn integer_argument(
        &mut self,
        expression: &Expression,
        line: usize,
        function: &str,
    ) -> Result<f64, Error> {
        let value = self.number_argument(expression, line, function)?;
        if value < 0.0 || value.fract() != 0.0 {
            return Err(Error::new(
                line,
                format!("`{function}` expects non-negative integers"),
            ));
        }
        Ok(value)
    }

    /// Write the prompt, then read one line from the runtime input.
    fn read_line(&mut self, prompt: &str, line: usize) -> Result<String, Error> {
        if !prompt.is_empty() {
            use std::io::Write as _;
            let mut stderr = std::io::stderr();
            write!(stderr, "{prompt}")
                .and_then(|_| stderr.flush())
                .map_err(|error| Error::new(line, format!("could not write output: {error}")))?;
        }
        let mut buffer = String::new();
        let result = match self.input {
            Some(ref mut reader) => reader.read_line(&mut buffer),
            None => std::io::stdin().read_line(&mut buffer),
        };
        result.map_err(|error| Error::new(line, format!("could not read input: {error}")))?;
        if buffer.ends_with('\n') {
            buffer.pop();
            if buffer.ends_with('\r') {
                buffer.pop();
            }
        }
        Ok(buffer)
    }

    fn tick(&mut self, line: usize) -> Result<(), Error> {
        if self.steps >= self.execution_limit {
            return Err(Error::new(line, "execution limit exceeded"));
        }
        self.steps += 1;
        Ok(())
    }
}

impl Value {
    fn as_boolean(&self, line: usize) -> Result<bool, Error> {
        match self {
            Self::Boolean(value) => Ok(*value),
            _ => Err(type_error(line, "expected a boolean value")),
        }
    }

    fn as_number(&self, line: usize) -> Result<f64, Error> {
        match self {
            Self::Number(value) => Ok(*value),
            _ => Err(type_error(line, "expected a number")),
        }
    }

    fn as_index(&self, line: usize) -> Result<usize, Error> {
        let number = self.as_number(line)?;
        if number < 0.0 || number.fract() != 0.0 || number > usize::MAX as f64 {
            return Err(type_error(line, "index must be a non-negative integer"));
        }
        Ok(number as usize)
    }
}

fn compare_values(
    left: Value,
    right: Value,
    operator: BinaryOperator,
    line: usize,
) -> Result<Value, Error> {
    let ordering = match (left, right) {
        (Value::Number(left), Value::Number(right)) => logic::compare(left, right),
        (Value::String(left), Value::String(right)) => Some(left.cmp(&right)),
        _ => {
            return Err(type_error(
                line,
                "comparison expects two numbers or two strings",
            ));
        }
    };
    let ordering = ordering.ok_or_else(|| type_error(line, "cannot compare these values"))?;
    let result = match operator {
        BinaryOperator::Less => ordering.is_lt(),
        BinaryOperator::LessEqual => ordering.is_le(),
        BinaryOperator::Greater => ordering.is_gt(),
        BinaryOperator::GreaterEqual => ordering.is_ge(),
        _ => unreachable!(),
    };
    Ok(Value::Boolean(result))
}

fn logic_number(operation: Operation, left: f64, right: f64, line: usize) -> Result<Value, Error> {
    logic_value(logic::apply(operation, left, right), line)
}

fn logic_value(result: Result<f64, LogicError>, line: usize) -> Result<Value, Error> {
    match result {
        Ok(value) => Ok(Value::Number(value)),
        Err(LogicError::DivisionByZero) => Err(Error::new(line, "division by zero")),
        Err(LogicError::OutOfRange) => Err(Error::new(
            line,
            "numeric result is outside the supported range",
        )),
    }
}

fn check_arity(function: &Function, name: &str, count: usize, line: usize) -> Result<(), Error> {
    let required = function.defaults.iter().filter(|d| d.is_none()).count();
    let has_defaults = required < function.params.len();
    if !has_defaults {
        // no default parameters: keep the original strict arity message
        if count != function.params.len() {
            return Err(Error::new(
                line,
                format!(
                    "function `{name}` expects {} argument{}",
                    function.params.len(),
                    if function.params.len() == 1 { "" } else { "s" }
                ),
            ));
        }
    } else {
        if count > function.params.len() {
            return Err(Error::new(
                line,
                format!(
                    "function `{name}` expects at most {} argument{}",
                    function.params.len(),
                    if function.params.len() == 1 { "" } else { "s" }
                ),
            ));
        }
        if count < required {
            let param_name = function.params.get(count).cloned().unwrap_or_default();
            return Err(Error::new(
                line,
                format!("function `{name}` is missing argument `{param_name}`"),
            ));
        }
    }
    Ok(())
}

fn assertion_error(line: usize, detail: String, message: Option<String>) -> Error {
    match message {
        Some(message) => Error::new(line, format!("{detail}: {message}")),
        None => Error::new(line, detail),
    }
}

/// A value as an assertion failure shows it: strings quoted, so `"1"` and
/// `1` cannot be confused, and nested strings quoted too.
fn value_repr(value: &Value) -> String {
    match value {
        Value::String(text) => quoted(text),
        Value::List(items) => {
            let parts: Vec<String> = items.iter().map(value_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(key, value)| format!("{}: {}", quoted(key), value_repr(value)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => other.to_string(),
    }
}

/// A readable line diff for a snapshot mismatch: `-` lines are what the
/// snapshot holds, `+` lines are what the test produced. Longest common
/// subsequence for ordinary sizes; very large snapshots show only the
/// first differing lines instead of building a huge table.
fn snapshot_diff(expected: &str, actual: &str) -> String {
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let mut out = String::from("--- expected (snapshot)\n+++ actual");
    if expected_lines.len() > 400 || actual_lines.len() > 400 {
        for (index, (left, right)) in expected_lines.iter().zip(actual_lines.iter()).enumerate() {
            if left != right {
                out.push_str(&format!(
                    "\nfirst difference at line {}:\n- {left}\n+ {right}",
                    index + 1
                ));
                return out;
            }
        }
        out.push_str(&format!(
            "\nexpected {} lines, got {} lines",
            expected_lines.len(),
            actual_lines.len()
        ));
        return out;
    }
    // lengths[i][j] = LCS length of expected_lines[i..] and actual_lines[j..]
    let mut lengths = vec![vec![0usize; actual_lines.len() + 1]; expected_lines.len() + 1];
    for i in (0..expected_lines.len()).rev() {
        for j in (0..actual_lines.len()).rev() {
            lengths[i][j] = if expected_lines[i] == actual_lines[j] {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < expected_lines.len() && j < actual_lines.len() {
        if expected_lines[i] == actual_lines[j] {
            out.push_str(&format!("\n  {}", expected_lines[i]));
            i += 1;
            j += 1;
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            out.push_str(&format!("\n- {}", expected_lines[i]));
            i += 1;
        } else {
            out.push_str(&format!("\n+ {}", actual_lines[j]));
            j += 1;
        }
    }
    for line in &expected_lines[i..] {
        out.push_str(&format!("\n- {line}"));
    }
    for line in &actual_lines[j..] {
        out.push_str(&format!("\n+ {line}"));
    }
    // A trailing-newline-only difference has no differing lines to show.
    if expected_lines == actual_lines {
        out.push_str("\n(the lines match; the trailing newline differs)");
    }
    out
}

fn type_error(line: usize, message: &str) -> Error {
    Error::new(line, message)
}

fn current_os() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "web"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        // Termux on Android reports target_os = "android". It shares the
        // Linux code paths (paths, separators, home), but it is its own
        // platform name so users can branch on it.
        "android"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

fn path_separator() -> &'static str {
    if cfg!(target_os = "windows") {
        "\\"
    } else {
        "/"
    }
}

fn home_dir() -> String {
    if cfg!(target_os = "windows") {
        env::var("USERPROFILE")
            .or_else(|_| env::var("HOMEDRIVE").map(|drive| drive + "\\"))
            .unwrap_or_default()
    } else {
        env::var("HOME").unwrap_or_default()
    }
}

fn current_dir() -> String {
    env::current_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_default()
}

fn open_path(path: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        spawn_opener("explorer", path)
    }
    #[cfg(target_os = "macos")]
    {
        spawn_opener("open", path)
    }
    #[cfg(target_os = "linux")]
    {
        spawn_opener("xdg-open", path)
    }
    #[cfg(target_os = "android")]
    {
        // Termux provides `termux-open` to hand a path to the Android viewer.
        spawn_opener("termux-open", path)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        let _ = path;
        false
    }
}

/// Show a desktop notification with the operating system's own tool:
/// `notify-send` on Linux, `osascript` on macOS, a PowerShell toast on
/// Windows, `termux-notification` on Android. No dependency is added;
/// a missing tool simply returns `false`.
///
/// Two environment variables keep automation honest and testable:
/// `OW_NOTIFY=off` disables notifications, and `OW_NOTIFY_LOG=<file>`
/// appends `title\tbody` lines to that file instead of showing
/// anything (what the test suite uses). Title and body are always
/// passed as separate arguments or through the environment, never
/// interpolated into a shell command, so app text cannot inject one.
pub fn notify_desktop(title: &str, body: &str) -> bool {
    if matches!(
        env::var("OW_NOTIFY").ok().as_deref(),
        Some("off") | Some("0") | Some("false")
    ) {
        return false;
    }
    if let Ok(log) = env::var("OW_NOTIFY_LOG") {
        if !log.trim().is_empty() {
            use std::io::Write as _;
            let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
            let line = format!("{}\t{}\n", clean(title), clean(body));
            return std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .and_then(|mut file| file.write_all(line.as_bytes()))
                .is_ok();
        }
    }
    #[cfg(target_os = "linux")]
    {
        run_quiet("notify-send", &["--app-name=OpenWork", title, body])
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                title,
                body,
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "windows")]
    {
        // Title/body travel in the environment, not in the script text.
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                WINDOWS_TOAST_SCRIPT,
            ])
            .env("OW_NOTIFY_TITLE", title)
            .env("OW_NOTIFY_BODY", body)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "android")]
    {
        run_quiet(
            "termux-notification",
            &["--title", title, "--content", body],
        )
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "windows",
        target_os = "android"
    )))]
    {
        let _ = (title, body);
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn run_quiet(program: &str, args: &[&str]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
const WINDOWS_TOAST_SCRIPT: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$title = [System.Security.SecurityElement]::Escape($env:OW_NOTIFY_TITLE)
$body = [System.Security.SecurityElement]::Escape($env:OW_NOTIFY_BODY)
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml("<toast><visual><binding template='ToastGeneric'><text>$title</text><text>$body</text></binding></visual></toast>")
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('OpenWork').Show($toast)
"#;

/// Start the system handler for a path. The handler runs on its own, so `ow`
/// only reports whether it could start.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn spawn_opener(program: &str, path: &str) -> bool {
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .is_ok()
}

/// Largest text `write` and `append_text` accept, matching `repeat`.
const MAX_WRITE_LENGTH: usize = 10_000_000;

fn permission_error(line: usize, permission: &str, what: &str) -> Error {
    Error::new(
        line,
        format!(
            "permission denied: `{permission}` access to `{what}` is not declared in the app permissions (openwork.toml [permissions])"
        ),
    )
}

/// Write text to a file, creating or replacing it, or appending to it.
/// Parent folders are not created: a missing folder is an error the
/// program can catch, not a surprise directory tree.
fn write_text_file(path: &str, text: &str, append: bool, line: usize) -> Result<usize, Error> {
    if text.len() > MAX_WRITE_LENGTH {
        return Err(Error::new(line, "text to write is too large"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    let verb = if append { "append_text" } else { "write" };
    let mut file = options
        .open(path)
        .map_err(|error| Error::new(line, format!("`{verb}` cannot open `{path}`: {error}")))?;
    file.write_all(text.as_bytes())
        .map_err(|error| Error::new(line, format!("`{verb}` cannot write `{path}`: {error}")))?;
    Ok(text.len())
}

/// Sort a list of numbers or a list of strings. The sort is stable, so
/// equal elements keep their order. Mixed or other types are an error
/// instead of an arbitrary order.
fn sort_values(items: Vec<Value>, line: usize) -> Result<Vec<Value>, Error> {
    let all_numbers = items.iter().all(|item| matches!(item, Value::Number(_)));
    let all_strings = items.iter().all(|item| matches!(item, Value::String(_)));
    if !all_numbers && !all_strings {
        return Err(Error::new(
            line,
            "`sort` expects a list of numbers or a list of strings",
        ));
    }
    let mut items = items;
    // sort_by is stable. Numbers are always finite here: the runtime
    // refuses non-finite results, and JSON parsing does the same.
    items.sort_by(|left, right| match (left, right) {
        (Value::Number(left), Value::Number(right)) => {
            left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
        }
        (Value::String(left), Value::String(right)) => left.cmp(right),
        _ => std::cmp::Ordering::Equal,
    });
    Ok(items)
}

/// Seconds since the Unix epoch (1970-01-01 00:00:00 UTC), as a whole
/// number. A clock set before the epoch reports 0 rather than failing.
fn epoch_seconds_now() -> f64 {
    // std has no clock on wasm32-unknown-unknown (it panics); the
    // playground host cannot inject one through this API yet, so
    // `now()` reports the epoch there instead of crashing the page.
    #[cfg(target_arch = "wasm32")]
    {
        return 0.0;
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as f64)
        .unwrap_or(0.0)
}

/// Split epoch seconds into days and seconds of day, flooring so negative
/// values land on the right calendar day.
fn split_epoch(epoch: f64, line: usize, name: &str) -> Result<(i64, i64), Error> {
    if !epoch.is_finite() {
        return Err(Error::new(line, format!("`{name}` expects a finite epoch")));
    }
    let seconds = epoch.floor();
    // Years 0000..=9999 keep the output a fixed-width ISO date.
    const MIN_EPOCH: f64 = -62_167_219_200.0; // 0000-01-01
    const MAX_EPOCH: f64 = 253_402_300_799.0; // 9999-12-31 23:59:59
    if !(MIN_EPOCH..=MAX_EPOCH).contains(&seconds) {
        return Err(Error::new(
            line,
            format!("`{name}` epoch is outside the supported range (years 0000 to 9999)"),
        ));
    }
    let seconds = seconds as i64;
    Ok((seconds.div_euclid(86_400), seconds.rem_euclid(86_400)))
}

/// Civil date from days since the epoch, after Howard Hinnant's
/// `civil_from_days` algorithm. Exact for the whole supported range,
/// leap years included, with no dependency.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn format_date(epoch: f64, line: usize) -> Result<String, Error> {
    let (days, _) = split_epoch(epoch, line, "format_date")?;
    let (year, month, day) = civil_from_days(days);
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

fn format_time(epoch: f64, line: usize) -> Result<String, Error> {
    let (_, seconds) = split_epoch(epoch, line, "format_time")?;
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let second = seconds % 60;
    Ok(format!("{hour:02}:{minute:02}:{second:02}"))
}

/// A small, fast, non-cryptographic random generator (xoshiro256** seeded
/// through SplitMix64). Good enough for games, shuffling and sampling;
/// never use it for tokens, passwords, or anything security-shaped.
struct Random {
    state: [u64; 4],
}

impl Random {
    fn new(seed: Option<u64>) -> Self {
        let mut splitmix = seed.unwrap_or_else(entropy_seed);
        let mut next = || {
            splitmix = splitmix.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = splitmix;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        let mut state = [next(), next(), next(), next()];
        if state.iter().all(|value| *value == 0) {
            state[0] = 0x9e37_79b9_7f4a_7c15;
        }
        Self { state }
    }

    fn next_u64(&mut self) -> u64 {
        let result = (self.state[1].wrapping_mul(5))
            .rotate_left(7)
            .wrapping_mul(9);
        let t = self.state[1] << 17;
        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];
        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);
        result
    }

    /// A number in [0, 1) with 53 bits of precision, like a double.
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A number in [0, bound), without modulo bias.
    fn next_below(&mut self, bound: u64) -> u64 {
        if bound <= 1 {
            return 0;
        }
        // Reject the first `2^64 mod bound` outcomes so every result is
        // equally likely.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % bound;
            }
        }
    }
}

/// Seed material from the operating system where std can reach it
/// (`/dev/urandom` on Unix), falling back to time, process id and a
/// counter elsewhere. Not cryptographic either way.
fn entropy_seed() -> u64 {
    #[cfg(unix)]
    {
        use std::io::Read as _;
        let mut bytes = [0u8; 8];
        if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
            if file.read_exact(&mut bytes).is_ok() {
                return u64::from_le_bytes(bytes);
            }
        }
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    #[cfg(target_arch = "wasm32")]
    let nanos = 0u64;
    #[cfg(not(target_arch = "wasm32"))]
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    nanos ^ (u64::from(std::process::id()) << 32) ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn statement_line(statement: &Statement) -> usize {
    match statement {
        Statement::Let { line, .. }
        | Statement::Set { line, .. }
        | Statement::Print { line, .. }
        | Statement::Expression { line, .. }
        | Statement::If { line, .. }
        | Statement::While { line, .. }
        | Statement::For { line, .. }
        | Statement::Function { line, .. }
        | Statement::Return { line, .. }
        | Statement::Break { line }
        | Statement::Continue { line }
        | Statement::Try { line, .. }
        | Statement::Import { line, .. } => *line,
    }
}

fn collect_functions(
    statements: &[Statement],
    module: usize,
    functions: &mut HashMap<String, Rc<Function>>,
) {
    for statement in statements {
        match statement {
            Statement::Function {
                name,
                params,
                defaults,
                body,
                ..
            } => {
                functions.insert(
                    name.clone(),
                    Rc::new(Function {
                        module,
                        params: params.clone(),
                        defaults: defaults.clone(),
                        body: Rc::new(body.clone()),
                    }),
                );
                collect_functions(body, module, functions);
            }
            Statement::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_functions(then_branch, module, functions);
                collect_functions(else_branch, module, functions);
            }
            Statement::While { body, .. } => collect_functions(body, module, functions),
            Statement::For { body, .. } => collect_functions(body, module, functions),
            Statement::Try {
                try_block,
                catch_block,
                ..
            } => {
                collect_functions(try_block, module, functions);
                collect_functions(catch_block, module, functions);
            }
            _ => {}
        }
    }
}

/// An interactive session: variables, functions and imports persist from
/// one [`Session::eval`] chunk to the next, which is what `ow repl` runs
/// on. A chunk is either one expression (its value is returned) or any
/// number of statements. Redefining a top-level variable or function
/// replaces it, and importing a module runs it once; [`Session::clear`]
/// forgets everything, including loaded modules, so edited files reload.
///
/// A session runs on the caller's thread: a host that expects deep
/// recursion should call `eval` from a thread with a large stack, as
/// `ow repl` does, so the call-depth limit reports an error instead of
/// overflowing a small host stack.
pub struct Session {
    base_dir: PathBuf,
    modules: Vec<ModuleInstance>,
    exports: Vec<ModuleExports>,
    identities: HashMap<PathBuf, usize>,
    execution_limit: usize,
    input: Option<Box<dyn BufRead + Send>>,
    opener: fn(&str) -> bool,
    notifier: fn(&str, &str) -> bool,
    random: Random,
    args: Vec<String>,
    assets: AssetStore,
    permissions: Option<Permissions>,
    secrets: HashMap<String, String>,
    data_dir: Option<PathBuf>,
    typed_args: HashMap<String, Value>,
}

impl Session {
    /// A session whose `import` paths resolve against `base_dir`.
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        let mut session = Self {
            base_dir: base_dir.into(),
            modules: Vec::new(),
            exports: Vec::new(),
            identities: HashMap::new(),
            execution_limit: DEFAULT_EXECUTION_LIMIT,
            input: None,
            opener: open_path,
            notifier: notify_desktop,
            random: Random::new(None),
            args: Vec::new(),
            assets: AssetStore::default(),
            permissions: None,
            secrets: HashMap::new(),
            data_dir: None,
            typed_args: HashMap::new(),
        };
        session.reset_modules();
        session
    }

    pub fn with_execution_limit(mut self, execution_limit: usize) -> Self {
        self.execution_limit = execution_limit;
        self
    }

    /// Read `input()` from a custom reader instead of standard input.
    pub fn with_input(mut self, input: Box<dyn BufRead + Send>) -> Self {
        self.input = Some(input);
        self
    }

    /// Seed `random()` and `random_int()` deterministically.
    pub fn with_random_seed(mut self, seed: u64) -> Self {
        self.random = Random::new(Some(seed));
        self
    }

    /// Embed asset files in the app: `asset_text(name)`,
    /// `asset_bytes(name)` and `assets()` read them by relative name,
    /// such as `data/words.txt`. A compiled single-file app carries its
    /// project's `assets/` folder this way.
    pub fn with_assets(mut self, assets: impl IntoIterator<Item = (String, Vec<u8>)>) -> Self {
        for (name, bytes) in assets {
            if let Ok(name) = normalize_asset_name(&name) {
                self.assets.embedded.insert(name, bytes);
            }
        }
        self
    }

    /// Read assets from a folder on disk when they are not embedded:
    /// the development counterpart of [`Runtime::with_assets`], so the
    /// same program runs before and after `ow compile`.
    pub fn with_asset_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.assets.directory = Some(directory.into());
        self
    }

    /// Use a custom function for `open()`.
    pub fn with_opener(mut self, opener: fn(&str) -> bool) -> Self {
        self.opener = opener;
        self
    }

    /// Use a custom function for `notify(title, body)`.
    pub fn with_notifier(mut self, notifier: fn(&str, &str) -> bool) -> Self {
        self.notifier = notifier;
        self
    }

    /// Restrict the session to the declared [`Permissions`], as
    /// [`Runtime::with_permissions`] does for a whole program.
    pub fn with_permissions(mut self, permissions: Permissions) -> Self {
        self.permissions = Some(permissions);
        self
    }

    /// Supply secret values `secret(name)` may return.
    pub fn with_secrets(mut self, secrets: impl IntoIterator<Item = (String, String)>) -> Self {
        self.secrets.extend(secrets);
        self
    }

    /// Arguments available through `arg(index)`.
    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }

    /// The app data folder for `data_dir()`, `kv_*` and `db_*`, as
    /// [`Runtime::with_data_dir`].
    pub fn with_data_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(directory.into());
        self
    }

    /// Declared argument values for `arg("name")`, as
    /// [`Runtime::with_typed_args`].
    pub fn with_typed_args(mut self, args: impl IntoIterator<Item = (String, Value)>) -> Self {
        self.typed_args.extend(args);
        self
    }

    /// Forget every variable, function and imported module.
    pub fn clear(&mut self) {
        self.reset_modules();
    }

    fn reset_modules(&mut self) {
        self.modules = vec![ModuleInstance {
            name: "<repl>".to_owned(),
            globals: Rc::new(RefCell::new(HashMap::new())),
            functions: HashMap::new(),
            imports: HashMap::new(),
            executed: true,
        }];
        self.exports = vec![ModuleExports::default()];
        self.identities.clear();
    }

    fn initial_scope(&self) -> HashSet<String> {
        self.modules[0].globals.borrow().keys().cloned().collect()
    }

    fn function_arities(&self) -> HashMap<String, (usize, usize)> {
        self.exports[0].functions.clone()
    }

    /// Evaluate one chunk. Returns the value when the chunk is a single
    /// expression, `None` for statements. Printed output goes to
    /// `output`. An error leaves earlier definitions in place, so the
    /// session can continue after it.
    pub fn eval(&mut self, source: &str, output: &mut impl Write) -> Result<Option<Value>, Error> {
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let tokens = lexer::lex(source)?;
        let meaningful: Vec<_> = tokens
            .iter()
            .filter(|token| {
                !matches!(
                    token.kind,
                    crate::lexer::TokenKind::Newline
                        | crate::lexer::TokenKind::Semicolon
                        | crate::lexer::TokenKind::Eof
                )
            })
            .collect();
        if meaningful.is_empty() {
            return Ok(None);
        }
        let starts_statement = matches!(
            &meaningful[0].kind,
            crate::lexer::TokenKind::Identifier(keyword)
                if matches!(
                    keyword.as_str(),
                    "import" | "let" | "set" | "print" | "if" | "while" | "for" | "fn" | "try"
                        | "catch" | "return" | "break" | "continue"
                )
        );
        if !starts_statement {
            // One expression on its own: separators around it are fine,
            // anything between tokens is not.
            let mut trimmed: Vec<_> = tokens.clone();
            while matches!(
                trimmed.first().map(|token| &token.kind),
                Some(crate::lexer::TokenKind::Newline | crate::lexer::TokenKind::Semicolon)
            ) {
                trimmed.remove(0);
            }
            while trimmed.len() > 1
                && matches!(
                    trimmed.get(trimmed.len() - 2).map(|token| &token.kind),
                    Some(crate::lexer::TokenKind::Newline | crate::lexer::TokenKind::Semicolon)
                )
            {
                trimmed.remove(trimmed.len() - 2);
            }
            if let Ok(expression) =
                parser::parse_expression_from_tokens(trimmed, meaningful[0].line)
            {
                parser::validate_chunk_expression(
                    &expression,
                    &self.modules[0].imports,
                    &self.exports,
                    &self.function_arities(),
                    self.initial_scope(),
                )?;
                let value = self.with_engine(output, |engine| {
                    engine.current_module = 0;
                    engine.scopes = vec![engine.modules[0].globals.clone()];
                    engine.evaluate(&expression)
                })?;
                return Ok(Some(value));
            }
            // Not a single expression: fall through to statements, which
            // either run (several calls) or report the real error.
        }
        let statements = parser::parse(tokens)?;
        self.eval_statements(&statements, output)?;
        Ok(None)
    }

    fn eval_statements(
        &mut self,
        statements: &[Statement],
        output: &mut impl Write,
    ) -> Result<(), Error> {
        // Resolve and load imports first, but run nothing yet: a chunk
        // that fails validation must not execute module top levels.
        let mut new_bindings: Vec<(String, usize)> = Vec::new();
        let mut to_run: Vec<(usize, Vec<Statement>)> = Vec::new();
        for statement in statements {
            let Statement::Import { path, alias, line } = statement else {
                continue;
            };
            let target = modules::resolve_import_path(&self.base_dir, path)
                .map_err(|message| Error::new(*line, message))?;
            let alias = match alias {
                Some(alias) => alias.clone(),
                None => modules::default_alias(path).ok_or_else(|| {
                    Error::new(
                        *line,
                        format!(
                            "cannot use `{path}` as a module name: add an alias, as in import \"{path}\" as name"
                        ),
                    )
                })?,
            };
            if parser::is_keyword(&alias) || parser::is_builtin(&alias) {
                return Err(Error::new(
                    *line,
                    format!("module alias `{alias}` is a reserved name"),
                ));
            }
            if new_bindings.iter().any(|(name, _)| name == &alias) {
                return Err(Error::new(
                    *line,
                    format!("module alias `{alias}` is already used"),
                ));
            }
            if !self.modules[0].imports.contains_key(&alias)
                && (self.modules[0].globals.borrow().contains_key(&alias)
                    || self.modules[0].functions.contains_key(&alias))
            {
                return Err(Error::new(
                    *line,
                    format!("module alias `{alias}` collides with a name defined in this session"),
                ));
            }
            let identity = std::fs::canonicalize(&target).map_err(|error| {
                Error::new(
                    *line,
                    format!("cannot find module `{}`: {error}", target.display()),
                )
            })?;
            if let Some(&index) = self.identities.get(&identity) {
                if !self.modules[index].executed {
                    // Loaded by an earlier chunk that never ran it (its
                    // validation failed); run it now, once.
                    let source = std::fs::read_to_string(&identity).map_err(|error| {
                        Error::new(
                            *line,
                            format!("cannot read module `{}`: {error}", target.display()),
                        )
                    })?;
                    let base = target.parent().unwrap_or_else(|| std::path::Path::new("."));
                    let graph = modules::load(
                        &source,
                        &target.display().to_string(),
                        base,
                        Some(identity),
                    )?;
                    self.merge_graph(&graph, &mut to_run);
                }
                new_bindings.push((alias, index));
                continue;
            }
            let source = std::fs::read_to_string(&identity).map_err(|error| {
                Error::new(
                    *line,
                    format!("cannot read module `{}`: {error}", target.display()),
                )
            })?;
            let base = target.parent().unwrap_or_else(|| std::path::Path::new("."));
            let graph =
                modules::load(&source, &target.display().to_string(), base, Some(identity))?;
            let entry = self.merge_graph(&graph, &mut to_run);
            new_bindings.push((alias, entry));
        }

        let chunk_exports = parser::collect_exports(statements)?;
        let mut functions = self.function_arities();
        for (name, arity) in &chunk_exports.functions {
            functions.insert(name.clone(), *arity);
        }
        let mut imports = self.modules[0].imports.clone();
        for (alias, index) in &new_bindings {
            imports.insert(alias.clone(), *index);
        }
        parser::validate_chunk(
            statements,
            &imports,
            &self.exports,
            &functions,
            self.initial_scope(),
        )?;

        // Valid: bind aliases, register functions (replacing older ones),
        // then run new module top levels before the chunk itself.
        for (alias, index) in new_bindings {
            self.modules[0].imports.insert(alias, index);
        }
        collect_functions(statements, 0, &mut self.modules[0].functions);
        for name in chunk_exports.variables {
            self.exports[0].variables.insert(name);
        }
        for (name, arity) in chunk_exports.functions {
            self.exports[0].functions.insert(name, arity);
        }
        let statements = statements.to_vec();
        self.with_engine(output, |engine| {
            for (index, module_statements) in &to_run {
                engine.current_module = *index;
                engine.scopes = vec![engine.modules[*index].globals.clone()];
                engine.modules[*index].executed = true;
                let name = engine.modules[*index].name.clone();
                engine
                    .execute_statements(module_statements)
                    .map_err(|error| error.in_source(&name))?;
            }
            engine.current_module = 0;
            engine.scopes = vec![engine.modules[0].globals.clone()];
            engine.execute_statements(&statements)?;
            Ok(())
        })
    }

    /// Add every module of a loaded graph that the session does not hold
    /// yet, queueing new top levels in `to_run` (dependencies first).
    /// Returns the session index of the graph entry module.
    fn merge_graph(
        &mut self,
        graph: &modules::ProgramGraph,
        to_run: &mut Vec<(usize, Vec<Statement>)>,
    ) -> usize {
        let mut mapping: HashMap<usize, usize> = HashMap::new();
        for &graph_index in &graph.order {
            let module = &graph.modules[graph_index];
            if let Some(identity) = &module.identity {
                if let Some(&existing) = self.identities.get(identity) {
                    mapping.insert(graph_index, existing);
                    if !self.modules[existing].executed
                        && !to_run.iter().any(|(index, _)| *index == existing)
                    {
                        to_run.push((existing, module.statements.clone()));
                    }
                    continue;
                }
            }
            let mut functions = HashMap::new();
            let session_index = self.modules.len();
            collect_functions(&module.statements, session_index, &mut functions);
            self.modules.push(ModuleInstance {
                name: module.name.clone(),
                globals: Rc::new(RefCell::new(HashMap::new())),
                functions,
                imports: module
                    .imports
                    .iter()
                    .filter_map(|import| {
                        mapping
                            .get(&import.module)
                            .map(|index| (import.alias.clone(), *index))
                    })
                    .collect(),
                executed: false,
            });
            self.exports.push(module.exports.clone());
            if let Some(identity) = &module.identity {
                self.identities.insert(identity.clone(), session_index);
            }
            mapping.insert(graph_index, session_index);
            to_run.push((session_index, module.statements.clone()));
        }
        mapping[&graph.entry]
    }

    fn with_engine<T>(
        &mut self,
        output: &mut impl Write,
        run: impl FnOnce(&mut Engine<'_, '_, &mut dyn Write>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let args = self.args.clone();
        let modules = std::mem::take(&mut self.modules);
        let random = std::mem::replace(&mut self.random, Random::new(Some(0)));
        let mut output: &mut dyn Write = output;
        let mut engine = Engine {
            scopes: Vec::new(),
            args: &args,
            output: &mut output,
            input: self.input.as_deref_mut(),
            scope_pool: Vec::new(),
            steps: 0,
            execution_limit: self.execution_limit,
            modules,
            current_module: 0,
            call_depth: 0,
            opener: self.opener,
            notifier: self.notifier,
            random,
            snapshots: None,
            assets: self.assets.clone(),
            permissions: self.permissions.clone(),
            secrets: self.secrets.clone(),
            data_dir: self.data_dir.clone(),
            typed_args: self.typed_args.clone(),
        };
        let result = run(&mut engine);
        self.modules = engine.modules;
        self.random = engine.random;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{current_os, spawn_opener};

    #[test]
    fn reports_a_failed_opener_spawn() {
        assert!(!spawn_opener(
            "openwork-no-such-opener-program",
            "notes.txt"
        ));
    }

    // Every target we support must report a real platform name, never the
    // "unknown" fallback. On an unsupported target (none in CI) the fallback
    // is still allowed, so this only asserts the supported set.
    #[test]
    fn current_os_is_never_unknown_on_a_supported_target() {
        let os = current_os();
        assert!(
            matches!(os, "windows" | "macos" | "linux" | "android"),
            "current_os() returned an unsupported value: {os}"
        );
    }
}
