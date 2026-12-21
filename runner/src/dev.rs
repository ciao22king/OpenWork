//! The development loop: `ow test`, `ow repl` and `ow run --watch`.
//!
//! Everything here is standard library only. The watcher polls file
//! metadata and a content hash a few times a second instead of using an
//! OS notification crate: the watched sets are small (one app and its
//! modules, or one project's sources), polling behaves the same on every
//! platform, and it cannot miss an editor's atomic save the way a watch
//! on a single inode can.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::{
    collect_sources, find_project_dir, json_escape, language_row, note, out_line,
    parse_wrapper_meta, read_source, report, run_file, user_error,
};

// ---------------------------------------------------------------------------
// ow test
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct TestOptions {
    paths: Vec<String>,
    update_snapshots: bool,
    json: bool,
    verbose: bool,
}

fn parse_test_options(args: &[String]) -> Result<TestOptions, String> {
    let mut options = TestOptions {
        paths: Vec::new(),
        update_snapshots: false,
        json: false,
        verbose: false,
    };
    for argument in args {
        match argument.as_str() {
            "-u" | "--update-snapshots" if !options.update_snapshots => {
                options.update_snapshots = true;
            }
            "--json" if !options.json => options.json = true,
            "-v" | "--verbose" if !options.verbose => options.verbose = true,
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(user_error(
                    "test",
                    &format!("unknown option `{flag}` for `test`"),
                    "known options are -u/--update-snapshots, --verbose and --json. Run `ow test --help`",
                ));
            }
            path => options.paths.push(path.to_owned()),
        }
    }
    Ok(options)
}

/// Test files named by the user, or every `*_test.ow` under the current
/// folder. Hidden folders and build output are skipped, as in
/// `ow compile`, and the order is sorted so runs are deterministic.
fn discover_tests(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();
    let roots: Vec<PathBuf> = if paths.is_empty() {
        vec![env::current_dir().unwrap_or_else(|_| PathBuf::from("."))]
    } else {
        paths.iter().map(PathBuf::from).collect()
    };
    for root in &roots {
        if root.is_file() {
            if !is_test_file(root) {
                return Err(user_error(
                    "test",
                    &format!("{} is not a test file", root.display()),
                    "name test files `*_test.ow`, or pass a folder to search",
                ));
            }
            found.insert(root.clone());
        } else if root.is_dir() {
            for path in collect_sources(root, &["ow"]) {
                if is_test_file(&path) {
                    found.insert(path);
                }
            }
        } else {
            return Err(user_error(
                "test",
                &format!("no such file or folder: {}", root.display()),
                "check the path and try again",
            ));
        }
    }
    if found.is_empty() {
        return Err(user_error(
            "test",
            "no test files found",
            "create a `*_test.ow` file with `fn test_name() { ... }` functions, or pass a file or folder",
        ));
    }
    Ok(found.into_iter().collect())
}

fn is_test_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("_test.ow") && !name.starts_with('.'))
}

struct TestRecord {
    file: String,
    name: Option<String>,
    passed: bool,
    error: Option<String>,
    output: String,
}

pub(crate) fn test_command(args: &[String]) -> Result<i32, String> {
    let options = parse_test_options(args)?;
    let files = discover_tests(&options.paths)?;
    let mut records: Vec<TestRecord> = Vec::new();
    for file in &files {
        run_test_file(file, options.update_snapshots, &mut records);
    }
    let passed = records.iter().filter(|record| record.passed).count();
    let failed = records.len() - passed;
    if options.json {
        out_line(test_json(&records, passed, failed, files.len()));
    } else {
        for record in &records {
            let label = match &record.name {
                Some(name) => format!("{}::{name}", record.file),
                None => record.file.clone(),
            };
            if record.passed {
                if options.verbose {
                    out_line(format_args!("ok {label}"));
                }
            } else {
                out_line(format_args!("FAIL {label}"));
                if let Some(error) = &record.error {
                    for line in error.lines() {
                        out_line(format_args!("  {line}"));
                    }
                }
            }
            if (options.verbose || !record.passed) && !record.output.is_empty() {
                out_line("  output:");
                for line in record.output.lines() {
                    out_line(format_args!("    {line}"));
                }
            }
        }
        out_line(format_args!(
            "test result: {passed} passed; {failed} failed; {} file{}",
            files.len(),
            if files.len() == 1 { "" } else { "s" }
        ));
        if options.update_snapshots && failed == 0 {
            note("ow test: snapshots updated where they differed; check the __snapshots__ files before committing them");
        }
    }
    Ok(if failed == 0 { 0 } else { 1 })
}

/// One file, isolated from the others: a fresh runtime, empty standard
/// input (a test that calls `input()` reads end of file instead of
/// blocking the suite), and snapshots in `__snapshots__` next to it.
fn run_test_file(file: &Path, update_snapshots: bool, records: &mut Vec<TestRecord>) {
    let display = file.display().to_string();
    let fail_file = |records: &mut Vec<TestRecord>, error: String, output: String| {
        records.push(TestRecord {
            file: display.clone(),
            name: None,
            passed: false,
            error: Some(error),
            output,
        });
    };
    let source = match read_source(file, "test") {
        Ok(source) => source,
        Err(message) => return fail_file(records, message, String::new()),
    };
    let program = match openwork_framework::compile_file(file) {
        Ok(program) => program,
        Err(error) => return fail_file(records, report(file, &source, &error), String::new()),
    };
    let snapshot_dir = file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("__snapshots__");
    let prefix = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("test")
        .to_owned();
    // Tests get a throwaway data folder: kv_*/db_* work, but a test
    // run never touches the real app data.
    let test_data = std::env::temp_dir().join(format!(
        "openwork-test-data-{}-{}",
        std::process::id(),
        prefix
    ));
    let _ = std::fs::remove_dir_all(&test_data);
    let mut runtime = openwork_framework::Runtime::default()
        .with_input(Box::new(io::Cursor::new(Vec::new())))
        .with_snapshots(snapshot_dir, prefix, update_snapshots)
        .with_data_dir(test_data.clone());
    let asset_dir = file
        .parent()
        .map(|parent| parent.join("assets"))
        .filter(|dir| dir.is_dir());
    if let Some(dir) = asset_dir {
        runtime = runtime.with_asset_dir(dir);
    }
    let run = runtime.execute_tests(&program, &[]);
    let _ = std::fs::remove_dir_all(&test_data);
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            return fail_file(records, report(file, &source, &error), String::new());
        }
    };
    if run.outcomes.is_empty() {
        return fail_file(
            records,
            format!(
                "{display}: no tests found: define `fn test_name() {{ ... }}` functions in this file"
            ),
            run.setup_output,
        );
    }
    for outcome in run.outcomes {
        records.push(TestRecord {
            file: display.clone(),
            name: Some(outcome.name),
            passed: outcome.passed,
            error: outcome
                .error
                .as_ref()
                .map(|error| report(file, &source, error)),
            output: outcome.output,
        });
    }
}

fn test_json(records: &[TestRecord], passed: usize, failed: usize, files: usize) -> String {
    let mut out =
        format!("{{\"passed\":{passed},\"failed\":{failed},\"files\":{files},\"tests\":[");
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let name = match &record.name {
            Some(name) => format!("\"{}\"", json_escape(name)),
            None => "null".to_owned(),
        };
        let error = match &record.error {
            Some(error) => format!("\"{}\"", json_escape(error)),
            None => "null".to_owned(),
        };
        out.push_str(&format!(
            "{{\"file\":\"{}\",\"name\":{name},\"passed\":{},\"error\":{error},\"output\":\"{}\"}}",
            json_escape(&record.file),
            record.passed,
            json_escape(&record.output)
        ));
    }
    out.push_str("]}");
    out
}

// ---------------------------------------------------------------------------
// ow repl
// ---------------------------------------------------------------------------

pub(crate) fn repl_command(args: &[String]) -> Result<i32, String> {
    if let Some(argument) = args.first() {
        return Err(user_error(
            "repl",
            &format!("`repl` takes no arguments, but got `{argument}`"),
            "run `ow repl`, then type code or :help",
        ));
    }
    // The session runs on a thread with a large stack, like a program
    // under `Runtime::execute`, so deep recursion in the REPL reaches the
    // call-depth limit instead of overflowing the main thread's stack.
    let spawned = std::thread::Builder::new()
        .name("openwork-repl".to_owned())
        .stack_size(32 * 1024 * 1024)
        .spawn(repl_loop);
    match spawned {
        Ok(handle) => match handle.join() {
            Ok(code) => Ok(code),
            Err(payload) => std::panic::resume_unwind(payload),
        },
        // A host that cannot start the thread still gets a REPL.
        Err(_) => Ok(repl_loop()),
    }
}

/// A reader shared between the REPL's own line reading and `input()`
/// inside evaluated code, so the two never fight over buffered input.
#[derive(Clone)]
struct SharedReader(Arc<Mutex<io::BufReader<io::Stdin>>>);

impl Read for SharedReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))?
            .read(buffer)
    }
}

impl BufRead for SharedReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        // The lock cannot be held across the returned borrow; `read_line`
        // and `read_until` use the default implementations over `read`
        // only when fill_buf is not usable, so delegate through a
        // temporary read instead. In practice the runtime calls
        // `read_line`, which the default `BufRead` implementation serves
        // from `fill_buf`/`consume`; to keep that correct this reader
        // overrides `read_line` below and this is never the hot path.
        Err(io::Error::other("shared reader: use read_line"))
    }

    fn consume(&mut self, _amount: usize) {}

    fn read_line(&mut self, buffer: &mut String) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))?
            .read_line(buffer)
    }
}

fn repl_loop() -> i32 {
    let interactive = io::stdin().is_terminal();
    let reader = SharedReader(Arc::new(Mutex::new(io::BufReader::new(io::stdin()))));
    let base = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut session =
        openwork_framework::Session::new(base.clone()).with_input(Box::new(reader.clone()));
    let asset_dir = base.join("assets");
    if asset_dir.is_dir() {
        session = session.with_asset_dir(asset_dir);
    }
    session = session.with_data_dir(crate::appdata::data_dir_for("repl"));
    if interactive {
        out_line("OpenWork REPL - type code, :help for commands, :quit to exit");
    }
    let mut chunk = String::new();
    let mut any_error = false;
    loop {
        if interactive {
            let prompt = if chunk.is_empty() { "ow> " } else { "... " };
            let mut stdout = io::stdout();
            let _ = write!(stdout, "{prompt}");
            let _ = stdout.flush();
        }
        let mut line = String::new();
        let read = reader.clone().read_line(&mut line);
        match read {
            Ok(0) => {
                // Ctrl-D / end of input. A half-typed block is evaluated
                // once, so its error is shown instead of silently dropped.
                if interactive {
                    out_line("");
                }
                if !chunk.trim().is_empty() {
                    any_error |= !eval_chunk(&mut session, &chunk);
                }
                break;
            }
            Ok(_) => {}
            Err(error) => {
                note(format_args!("ow: repl: could not read input: {error}"));
                return 1;
            }
        }
        if chunk.is_empty() {
            match line.trim() {
                ":quit" | ":exit" => break,
                ":help" => {
                    out_line("Type .ow code: expressions print their value, variables and");
                    out_line("functions persist, imports resolve against this folder.");
                    out_line("Blocks can span lines; the prompt shows ... until they close.");
                    out_line("Commands: :help, :clear (forget everything), :quit");
                    continue;
                }
                ":clear" => {
                    session.clear();
                    if interactive {
                        out_line("session cleared");
                    }
                    continue;
                }
                command if command.starts_with(':') => {
                    note(format_args!(
                        "unknown command `{command}`: use :help, :clear or :quit"
                    ));
                    any_error = true;
                    continue;
                }
                _ => {}
            }
        }
        chunk.push_str(&line);
        if bracket_depth(&chunk) <= 0 {
            let complete = std::mem::take(&mut chunk);
            any_error |= !eval_chunk(&mut session, &complete);
        }
    }
    // Scripted input reports failure; an interactive session does not
    // punish the shell for a typo along the way.
    if any_error && !interactive {
        1
    } else {
        0
    }
}

/// Evaluate one chunk, printing captured output and the expression value.
/// Returns false when the chunk failed; the session stays usable either
/// way.
fn eval_chunk(session: &mut openwork_framework::Session, chunk: &str) -> bool {
    let mut output: Vec<u8> = Vec::new();
    match session.eval(chunk, &mut output) {
        Ok(value) => {
            let _ = io::stdout().write_all(&output);
            if let Some(value) = value {
                out_line(repl_repr(&value));
            }
            true
        }
        Err(error) => {
            let _ = io::stdout().write_all(&output);
            note(report(Path::new("<repl>"), chunk, &error));
            false
        }
    }
}

/// A value as the REPL shows it: strings quoted, so `"1"` and `1` differ.
fn repl_repr(value: &openwork_framework::Value) -> String {
    use openwork_framework::Value;
    match value {
        Value::String(text) => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
        Value::List(items) => {
            let parts: Vec<String> = items.iter().map(repl_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(key, value)| format!("\"{key}\": {}", repl_repr(value)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => other.to_string(),
    }
}

/// Net open brackets in a chunk, ignoring strings and comments. A
/// positive depth means the block is not closed yet and the REPL should
/// keep reading lines.
fn bracket_depth(source: &str) -> i32 {
    let mut depth: i32 = 0;
    let mut chars = source.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '#' => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                while let Some(next) = chars.next() {
                    match next {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    depth
}

// ---------------------------------------------------------------------------
// ow run --watch
// ---------------------------------------------------------------------------

const WATCH_POLL: Duration = Duration::from_millis(200);
const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Run, then rerun whenever a watched file changes. Never returns on its
/// own: Ctrl-C stops it (the app and the watcher share the terminal's
/// process group, so one Ctrl-C ends both). A syntax error is reported
/// like any failed run and watching continues, so fixing the file is
/// enough to run again.
pub(crate) fn watch_command(
    path: &str,
    args: &[String],
    timed: bool,
    list: bool,
) -> Result<i32, String> {
    loop {
        let baseline = snapshot(&watch_files(Path::new(path), list));
        note(format_args!(
            "[ow watch] {} UTC running {path}",
            utc_clock()
        ));
        let code = match run_file(path, args, timed, list) {
            Ok(code) => code,
            Err(message) => {
                note(format_args!(
                    "ow: {}",
                    message.strip_prefix("ow: ").unwrap_or(&message)
                ));
                1
            }
        };
        note(format_args!(
            "[ow watch] exit code {code}; waiting for changes (Ctrl-C to stop)"
        ));
        wait_for_change(path, list, &baseline);
    }
}

fn wait_for_change(path: &str, list: bool, baseline: &Snapshot) {
    loop {
        std::thread::sleep(WATCH_POLL);
        let current = snapshot(&watch_files(Path::new(path), list));
        if current == *baseline {
            continue;
        }
        // Debounce: editors often write a file in several steps, and a
        // save-all touches many files. Rerun once the set is stable.
        let mut stable = current;
        loop {
            std::thread::sleep(WATCH_DEBOUNCE);
            let next = snapshot(&watch_files(Path::new(path), list));
            if next == stable {
                break;
            }
            stable = next;
        }
        let changed: Vec<String> = changed_files(baseline, &stable)
            .iter()
            .map(|file| file.display().to_string())
            .collect();
        if !changed.is_empty() {
            note(format_args!("[ow watch] changed: {}", changed.join(", ")));
        }
        return;
    }
}

type Snapshot = BTreeMap<PathBuf, Option<(u64, Option<SystemTime>, u64)>>;

fn snapshot(files: &BTreeSet<PathBuf>) -> Snapshot {
    files
        .iter()
        .map(|file| {
            let state = fs::read(file).ok().map(|bytes| {
                use std::collections::hash_map::DefaultHasher;
                use std::hash::{Hash, Hasher};
                let mut hasher = DefaultHasher::new();
                bytes.hash(&mut hasher);
                let modified = fs::metadata(file).and_then(|meta| meta.modified()).ok();
                (bytes.len() as u64, modified, hasher.finish())
            });
            (file.clone(), state)
        })
        .collect()
}

fn changed_files(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for (file, state) in after {
        if before.get(file) != Some(state) {
            changed.push(file.clone());
        }
    }
    for file in before.keys() {
        if !after.contains_key(file) {
            changed.push(file.clone());
        }
    }
    changed.sort();
    changed.dedup();
    changed
}

/// What to watch for one `ow run --watch` target: a plain `.ow` file and
/// everything it imports; a wrapper and its project's sources (the entry
/// and its modules for an `.ow` project, the language's source files and
/// manifests otherwise); a project folder and every source in it.
fn watch_files(path: &Path, list: bool) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    if path.is_dir() {
        let wrapper = path.with_extension("ow");
        if wrapper.is_file() {
            files.insert(wrapper);
        }
        for extension in ALL_EXTENSIONS {
            files.extend(collect_sources(path, &[extension]));
        }
        add_manifests(path, &mut files);
        return files;
    }
    files.insert(path.to_path_buf());
    let Ok(source) = fs::read_to_string(path) else {
        return files;
    };
    // A single-file app carries its project inside the wrapper:
    // recompiling changes the wrapper, and that is what watch sees.
    if source.contains("let embedded_format =") {
        return files;
    }
    match parse_wrapper_meta(&source) {
        Some((_project, language, entry, project_dir, _kind)) if !list => {
            let dir = find_project_dir(path, &project_dir, &entry);
            if language == "openwork" {
                if !entry.is_empty() {
                    files.extend(scan_imports(&dir.join(&entry)));
                }
            } else {
                if let Some(row) = language_row(&language) {
                    let extensions: Vec<&str> = row
                        .extensions
                        .split(',')
                        .map(|extension| extension.trim().trim_start_matches('.'))
                        .collect();
                    files.extend(collect_sources(&dir, &extensions));
                }
                if !entry.is_empty() {
                    files.insert(dir.join(&entry));
                }
                add_manifests(&dir, &mut files);
            }
        }
        _ => files.extend(scan_imports(path)),
    }
    files
}

const ALL_EXTENSIONS: &[&str] = &[
    "ow", "py", "js", "ts", "rb", "pl", "php", "java", "kt", "cs", "swift", "dart", "go", "c",
    "cc", "cpp", "cxx", "rs", "lua", "R", "r", "exs", "sh",
];

const MANIFESTS: &[&str] = &[
    "Cargo.toml",
    "go.mod",
    "go.sum",
    "package.json",
    "tsconfig.json",
    "requirements.txt",
    "pyproject.toml",
    "package-lock.json",
    "Gemfile",
    "composer.json",
    "Package.swift",
    "pubspec.yaml",
];

fn add_manifests(dir: &Path, files: &mut BTreeSet<PathBuf>) {
    for manifest in MANIFESTS {
        let path = dir.join(manifest);
        if path.is_file() {
            files.insert(path);
        }
    }
    files.extend(collect_sources(dir, &["csproj"]));
}

/// An `.ow` file and everything it imports, found by reading `import`
/// lines. Textual on purpose: it must keep working while a file has a
/// syntax error or an imported module does not exist yet, so creating
/// the missing file also triggers a rerun.
fn scan_imports(entry: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut stack = vec![entry.to_path_buf()];
    while let Some(file) = stack.pop() {
        if !found.insert(file.clone()) {
            continue;
        }
        let Ok(source) = fs::read_to_string(&file) else {
            continue;
        };
        let parent = file.parent().unwrap_or_else(|| Path::new("."));
        for line in source.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("import") else {
                continue;
            };
            let rest = rest.trim_start();
            if !rest.starts_with('"') {
                continue;
            }
            let mut import_path = String::new();
            let mut characters = rest[1..].chars();
            let mut closed = false;
            while let Some(character) = characters.next() {
                match character {
                    '\\' => {
                        if let Some(next) = characters.next() {
                            import_path.push(next);
                        }
                    }
                    '"' => {
                        closed = true;
                        break;
                    }
                    other => import_path.push(other),
                }
            }
            if closed && import_path.ends_with(".ow") {
                stack.push(normalize(&parent.join(import_path.replace('\\', "/"))));
            }
        }
    }
    found
}

/// Lexically resolve `.` and `..` so the same module reached through
/// different spellings is one watched file.
fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push("..");
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn utc_clock() -> String {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}",
        (seconds / 3600) % 24,
        (seconds / 60) % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("openwork-dev-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discovers_tests_recursively_and_skips_build_output() {
        let dir = temporary("discover");
        fs::write(dir.join("a_test.ow"), "fn test_a() { assert(true) }\n").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/b_test.ow"), "fn test_b() { assert(true) }\n").unwrap();
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::write(
            dir.join("target/c_test.ow"),
            "fn test_c() { assert(true) }\n",
        )
        .unwrap();
        fs::write(dir.join("app.ow"), "print 1\n").unwrap();
        let found = discover_tests(&[dir.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("a_test.ow"));
        assert!(found[1].ends_with("sub/b_test.ow"));
        // An explicit non-test file and an empty folder are errors.
        assert!(discover_tests(&[dir.join("app.ow").to_string_lossy().into_owned()]).is_err());
        let empty = temporary("empty");
        assert!(discover_tests(&[empty.to_string_lossy().into_owned()]).is_err());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn parses_test_options() {
        let options =
            parse_test_options(&["-u".to_owned(), "--json".to_owned(), "tests".to_owned()])
                .unwrap();
        assert!(options.update_snapshots && options.json && !options.verbose);
        assert_eq!(options.paths, ["tests"]);
        assert!(parse_test_options(&["--nope".to_owned()]).is_err());
    }

    #[test]
    fn bracket_depth_ignores_strings_and_comments() {
        assert_eq!(bracket_depth("fn f() {"), 1);
        assert_eq!(bracket_depth("fn f() {\n  return \"}\"\n}"), 0);
        assert_eq!(bracket_depth("print 1 # {\n"), 0);
        assert_eq!(bracket_depth("let xs = [1,"), 1);
        assert_eq!(bracket_depth("}"), -1);
    }

    #[test]
    fn scan_imports_follows_modules_and_missing_files() {
        let dir = temporary("imports");
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::write(
            dir.join("main.ow"),
            "import \"lib/util.ow\" as util\nimport \"lib/missing.ow\"\nprint util.x\n",
        )
        .unwrap();
        fs::write(
            dir.join("lib/util.ow"),
            "import \"../shared.ow\"\nlet x = 1\n",
        )
        .unwrap();
        fs::write(dir.join("shared.ow"), "let y = 2\n").unwrap();
        let found = scan_imports(&dir.join("main.ow"));
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.contains(&dir.join("lib/missing.ow")));
        assert!(found.contains(&dir.join("shared.ow")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_detects_edits_additions_and_removals() {
        let dir = temporary("snapshot");
        let file = dir.join("app.ow");
        fs::write(&file, "print 1\n").unwrap();
        let files: BTreeSet<PathBuf> = [file.clone()].into_iter().collect();
        let before = snapshot(&files);
        assert_eq!(before, snapshot(&files));
        fs::write(&file, "print 2\n").unwrap();
        let after = snapshot(&files);
        assert_ne!(before, after);
        assert_eq!(changed_files(&before, &after), std::slice::from_ref(&file));
        fs::remove_file(&file).unwrap();
        assert_ne!(after, snapshot(&files));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_files_cover_a_python_project() {
        let dir = temporary("watch-python");
        let project = dir.join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("main.py"), "print('hi')\n").unwrap();
        fs::write(project.join("helper.py"), "x = 1\n").unwrap();
        fs::write(project.join("requirements.txt"), "").unwrap();
        let wrapper = dir.join("demo.ow");
        fs::write(
            &wrapper,
            "let project = \"demo\"\nlet language = \"python\"\nlet entry = \"main.py\"\nlet project_dir = \"demo\"\nlet kind = \"cli\"\n",
        )
        .unwrap();
        let files = watch_files(&wrapper, false);
        assert!(files.contains(&wrapper));
        assert!(files.contains(&project.join("main.py")), "{files:?}");
        assert!(files.contains(&project.join("helper.py")), "{files:?}");
        assert!(
            files.contains(&project.join("requirements.txt")),
            "{files:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
