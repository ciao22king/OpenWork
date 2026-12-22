//! Per-app data and declared arguments.
//!
//! Every app gets a data folder, `~/.openwork/data/<app>/`
//! (`$OW_HOME` respected), injected as `OW_DATA_DIR` for every
//! language and returned by `data_dir()` in `.ow`. The identity is
//! the app name — the same name the secret vault uses — so data
//! survives recompilation; two different apps with the same name
//! share a folder, exactly as they share vault entries, and the docs
//! say so. The folder is the app's sandbox: with a permission
//! manifest, `kv_*`, `db_*` and `read`/`write` inside it are always
//! allowed, everything outside stays gated.
//!
//! An app may declare typed arguments in `openwork.toml`:
//!
//! ```toml
//! [[args]]
//! name = "count"
//! type = "number"
//! label = "How many"
//! default = 3
//! required = false
//! help = "Items to process"
//! ```
//!
//! `ow compile` records the declaration in the wrapper (covered by
//! the certificate), `ow info` shows it, `ow run app.ow -- --count 5`
//! validates it, the Launcher renders a form from it, `.ow` reads
//! `arg("count")` typed and other languages read `OW_ARG_COUNT`.

use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use openwork_framework::Value;

use crate::{json_escape, note, out_line, user_error, user_error_message};

/* ------------------------------------------------------------------ */
/* App identity and data folder                                       */
/* ------------------------------------------------------------------ */

/// The run context of the app being executed: name, data folder and
/// validated declared arguments. Set by `ow run` before anything
/// runs, read by the `.ow` execution path and the child environment.
#[derive(Clone, Default)]
pub(crate) struct AppContext {
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) typed_args: Vec<(String, Value)>,
}

static CURRENT: Mutex<Option<AppContext>> = Mutex::new(None);

pub(crate) fn set_current(context: AppContext) {
    if let Ok(mut current) = CURRENT.lock() {
        *current = Some(context);
    }
}

pub(crate) fn current() -> AppContext {
    CURRENT
        .lock()
        .ok()
        .and_then(|current| current.clone())
        .unwrap_or_default()
}

/// The name an app's data folder uses: the app name itself when it
/// is already a safe folder name (the common case, and the same name
/// the vault uses), otherwise with unsafe characters replaced.
pub(crate) fn data_app_name(app: &str) -> String {
    let cleaned: String = app
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', '-']).to_owned();
    if cleaned.is_empty() {
        "app".to_owned()
    } else {
        cleaned.chars().take(64).collect()
    }
}

/// Data folder of an app, without creating it.
pub(crate) fn data_dir_for(app: &str) -> PathBuf {
    crate::trust::trust_home().join("data").join(app)
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Inject `OW_DATA_DIR` and `OW_ARG_<NAME>` into this process, so
/// child processes of every language inherit them. Values are the
/// validated declared arguments (bool as `true`/`false`, number in
/// plain form, everything else as text).
pub(crate) fn inject_env(context: &AppContext) {
    if let Some(dir) = &context.data_dir {
        std::env::set_var("OW_DATA_DIR", dir);
    }
    for (name, value) in &context.typed_args {
        let key = format!("OW_ARG_{}", name.to_ascii_uppercase().replace('-', "_"));
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => format!("{number}"),
            Value::Boolean(flag) => flag.to_string(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        std::env::set_var(key, text);
    }
}

/* ------------------------------------------------------------------ */
/* Declared arguments: [[args]] in openwork.toml                      */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ArgSpec {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) default: Option<Value>,
    pub(crate) required: bool,
    pub(crate) choices: Vec<String>,
    pub(crate) help: String,
}

const ARG_KINDS: &[&str] = &["string", "number", "bool", "choice", "file", "dir"];

fn valid_arg_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    name.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn validate_specs(specs: &[ArgSpec], source: &str) -> Result<(), String> {
    let mut seen: Vec<&str> = Vec::new();
    for spec in specs {
        if !valid_arg_name(&spec.name) {
            return Err(format!(
                "{source}: argument name `{}` is not valid: start with a lowercase letter, then lowercase letters, digits, `-` or `_`",
                spec.name
            ));
        }
        if seen.contains(&spec.name.as_str()) {
            return Err(format!(
                "{source}: argument `{}` is declared more than once",
                spec.name
            ));
        }
        seen.push(&spec.name);
        if !ARG_KINDS.contains(&spec.kind.as_str()) {
            return Err(format!(
                "{source}: argument `{}` has unknown type `{}` (known: {})",
                spec.name,
                spec.kind,
                ARG_KINDS.join(", ")
            ));
        }
        if spec.kind == "choice" && spec.choices.is_empty() {
            return Err(format!(
                "{source}: choice argument `{}` needs `choices = [\"a\", \"b\"]`",
                spec.name
            ));
        }
        if spec.kind != "choice" && !spec.choices.is_empty() {
            return Err(format!(
                "{source}: argument `{}` declares choices but its type is not choice",
                spec.name
            ));
        }
        if let Some(default) = &spec.default {
            coerce_value(spec, default.clone(), source)?;
        }
        if spec.required && spec.default.is_some() {
            return Err(format!(
                "{source}: argument `{}` is required and has a default; keep one of the two",
                spec.name
            ));
        }
    }
    Ok(())
}

/// Check a typed value against a spec, returning the value to use
/// (numbers stay numbers, bools stay bools, paths stay text).
fn coerce_value(spec: &ArgSpec, value: Value, source: &str) -> Result<Value, String> {
    let bad = |expected: &str| format!("{source}: argument `{}` must be {expected}", spec.name);
    match spec.kind.as_str() {
        "string" | "file" | "dir" => match value {
            Value::String(text) => Ok(Value::String(text)),
            _ => Err(bad("text")),
        },
        "choice" => match value {
            Value::String(text) if spec.choices.contains(&text) => Ok(Value::String(text)),
            Value::String(text) => Err(format!(
                "{source}: argument `{}` must be one of {} (got `{text}`)",
                spec.name,
                spec.choices.join(", ")
            )),
            _ => Err(bad("one of the declared choices")),
        },
        "number" => match value {
            Value::Number(number) if number.is_finite() => Ok(Value::Number(number)),
            _ => Err(bad("a number")),
        },
        "bool" => match value {
            Value::Boolean(flag) => Ok(Value::Boolean(flag)),
            _ => Err(bad("true or false")),
        },
        _ => Err(bad("a declared type")),
    }
}

/// Parse one TOML scalar/array value from an `[[args]]` line: string,
/// number, bool or array of strings. Deliberately small, like the
/// permission manifest parser.
fn parse_toml_value(text: &str) -> Option<Value> {
    let text = text.trim();
    // Strip a trailing comment outside quotes/brackets.
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut end = text.len();
    for (index, ch) in text.char_indices() {
        match ch {
            '\\' if in_string => escaped = !escaped,
            '"' if !escaped => in_string = !in_string,
            '[' if !in_string => depth += 1,
            ']' if !in_string => depth -= 1,
            '#' if !in_string && depth == 0 => {
                end = index;
                break;
            }
            _ => escaped = false,
        }
    }
    let text = text[..end].trim();
    if let Some(inner) = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        // Reuse the JSON string reader for escapes.
        return openwork_framework::parse_json(&format!("\"{inner}\"")).ok();
    }
    if let Some(inner) = text
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return Some(Value::String(inner.to_owned()));
    }
    if text == "true" {
        return Some(Value::Boolean(true));
    }
    if text == "false" {
        return Some(Value::Boolean(false));
    }
    if let Ok(number) = text.replace('_', "").parse::<f64>() {
        if number.is_finite() {
            return Some(Value::Number(number));
        }
    }
    if text.starts_with('[') && text.ends_with(']') {
        let inner = &text[1..text.len() - 1];
        let mut items = Vec::new();
        let mut rest = inner.trim();
        while !rest.is_empty() {
            let stripped = rest.strip_prefix('"')?;
            // Find the closing quote, honouring escapes.
            let mut escaped = false;
            let mut close = None;
            for (index, ch) in stripped.char_indices() {
                match ch {
                    '\\' => escaped = !escaped,
                    '"' if !escaped => {
                        close = Some(index);
                        break;
                    }
                    _ => escaped = false,
                }
            }
            let close = close?;
            let raw = &stripped[..close];
            let value = openwork_framework::parse_json(&format!("\"{raw}\"")).ok()?;
            items.push(value);
            rest = stripped[close + 1..].trim();
            if let Some(tail) = rest.strip_prefix(',') {
                rest = tail.trim();
            } else if !rest.is_empty() {
                return None;
            }
        }
        return Some(Value::List(items));
    }
    None
}

/// Read the `[[args]]` declarations of `openwork.toml` in `directory`.
/// `Ok(empty)` means none declared.
pub(crate) fn load_arg_specs(directory: &Path) -> Result<Vec<ArgSpec>, String> {
    let path = directory.join("openwork.toml");
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    parse_arg_specs(&text, &path.display().to_string())
}

pub(crate) fn parse_arg_specs(text: &str, source: &str) -> Result<Vec<ArgSpec>, String> {
    let mut specs: Vec<ArgSpec> = Vec::new();
    let mut current: Option<ArgSpec> = None;
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        let line_no = index + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if let Some(spec) = current.take() {
                specs.push(spec);
            }
            if line == "[[args]]" {
                current = Some(ArgSpec {
                    name: String::new(),
                    kind: "string".to_owned(),
                    label: String::new(),
                    default: None,
                    required: false,
                    choices: Vec::new(),
                    help: String::new(),
                });
            }
            continue;
        }
        let Some(spec) = current.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "{source}:{line_no}: expected `key = value` in [[args]]"
            ));
        };
        let key = key.trim();
        let value = parse_toml_value(value).ok_or_else(|| {
            format!("{source}:{line_no}: could not read the value of `{key}` in [[args]]")
        })?;
        match key {
            "name" | "type" | "label" | "help" => {
                let Value::String(text) = value else {
                    return Err(format!("{source}:{line_no}: `{key}` must be text"));
                };
                match key {
                    "name" => spec.name = text,
                    "type" => spec.kind = text,
                    "label" => spec.label = text,
                    _ => spec.help = text,
                }
            }
            "default" => spec.default = Some(value),
            "required" => {
                let Value::Boolean(flag) = value else {
                    return Err(format!("{source}:{line_no}: `required` must be true or false"));
                };
                spec.required = flag;
            }
            "choices" => {
                let Value::List(items) = value else {
                    return Err(format!(
                        "{source}:{line_no}: `choices` must be a list of text"
                    ));
                };
                let mut choices = Vec::new();
                for item in items {
                    let Value::String(choice) = item else {
                        return Err(format!(
                            "{source}:{line_no}: `choices` must be a list of text"
                        ));
                    };
                    choices.push(choice);
                }
                spec.choices = choices;
            }
            other => {
                return Err(format!(
                    "{source}:{line_no}: unknown [[args]] key `{other}` (known: name, type, label, default, required, choices, help)"
                ))
            }
        }
    }
    if let Some(spec) = current.take() {
        specs.push(spec);
    }
    for spec in &mut specs {
        if spec.label.is_empty() {
            spec.label = spec.name.clone();
        }
    }
    validate_specs(&specs, source)?;
    Ok(specs)
}

fn spec_to_json(spec: &ArgSpec) -> String {
    let default = match &spec.default {
        Some(value) => {
            openwork_framework::stringify_json(value).unwrap_or_else(|_| "null".to_owned())
        }
        None => "null".to_owned(),
    };
    let choices: Vec<String> = spec
        .choices
        .iter()
        .map(|choice| format!("\"{}\"", json_escape(choice)))
        .collect();
    format!(
        "{{\"name\":\"{}\",\"type\":\"{}\",\"label\":\"{}\",\"default\":{},\"required\":{},\"choices\":[{}],\"help\":\"{}\"}}",
        json_escape(&spec.name),
        json_escape(&spec.kind),
        json_escape(&spec.label),
        default,
        spec.required,
        choices.join(","),
        json_escape(&spec.help)
    )
}

pub(crate) fn specs_to_json(specs: &[ArgSpec]) -> String {
    let items: Vec<String> = specs.iter().map(spec_to_json).collect();
    format!("[{}]", items.join(","))
}

pub(crate) fn specs_from_json(text: &str) -> Result<Vec<ArgSpec>, String> {
    let value = openwork_framework::parse_json(text)
        .map_err(|_| "wrapper arguments are not valid JSON".to_owned())?;
    let Value::List(items) = value else {
        return Err("wrapper arguments are not a list".to_owned());
    };
    let mut specs = Vec::new();
    for item in items {
        let Value::Map(entries) = item else {
            return Err("wrapper arguments hold a non-object entry".to_owned());
        };
        let get = |key: &str| {
            entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        let text_of = |key: &str| match get(key) {
            Some(Value::String(text)) => text,
            _ => String::new(),
        };
        let choices = match get("choices") {
            Some(Value::List(items)) => items
                .into_iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        specs.push(ArgSpec {
            name: text_of("name"),
            kind: {
                let kind = text_of("type");
                if kind.is_empty() {
                    "string".to_owned()
                } else {
                    kind
                }
            },
            label: text_of("label"),
            default: match get("default") {
                Some(Value::Null) | None => None,
                Some(value) => Some(value),
            },
            required: matches!(get("required"), Some(Value::Boolean(true))),
            choices,
            help: text_of("help"),
        });
    }
    validate_specs(&specs, "wrapper arguments")?;
    Ok(specs)
}

/// The declarations recorded in a wrapper, if any.
pub(crate) fn wrapper_arg_specs(source: &str) -> Result<Vec<ArgSpec>, String> {
    for line in source.lines() {
        if let Some(json) = crate::parse_let(line.trim(), "arguments") {
            return specs_from_json(&json);
        }
    }
    Ok(Vec::new())
}

/// Human-readable declaration lines for `ow info` and app `--help`.
pub(crate) fn describe_specs(specs: &[ArgSpec]) -> Vec<String> {
    specs
        .iter()
        .map(|spec| {
            let mut line = format!("--{} <{}>", spec.name, spec.kind);
            if spec.kind == "choice" {
                line.push_str(&format!(" ({})", spec.choices.join("|")));
            }
            if spec.required {
                line.push_str(" (required)");
            }
            if let Some(default) = &spec.default {
                line.push_str(&format!(" (default: {default})"));
            }
            let detail = if !spec.help.is_empty() {
                spec.help.clone()
            } else if spec.label != spec.name {
                spec.label.clone()
            } else {
                String::new()
            };
            if !detail.is_empty() {
                line.push_str(&format!(" — {detail}"));
            }
            line
        })
        .collect()
}

pub(crate) fn app_help(app: &str, specs: &[ArgSpec]) -> String {
    let mut text = format!("{app} arguments:\n");
    for line in describe_specs(specs) {
        text.push_str(&format!("  {line}\n"));
    }
    text.push_str(
        "Pass them after `--`, as in `ow run app.ow -- --count 5`. Positional arguments stay available through arg(index) and args().\n",
    );
    text
}

/// Resolve declared arguments from the tokens after `--`.
/// Returns (typed values, positional leftovers). Unknown `--flags`
/// are an error when the app declares arguments, so a typo cannot
/// silently become a positional argument; without declarations the
/// tokens pass through untouched (legacy behaviour).
/// Typed values plus positional leftovers, as `resolve_args` returns.
pub(crate) type ResolvedArgs = (Vec<(String, Value)>, Vec<String>);

pub(crate) fn resolve_args(
    app: &str,
    specs: &[ArgSpec],
    tokens: &[String],
) -> Result<ResolvedArgs, String> {
    if specs.is_empty() {
        return Ok((Vec::new(), tokens.to_vec()));
    }
    let mut given: Vec<(String, Value)> = Vec::new();
    let mut positional: Vec<String> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        index += 1;
        let Some(flag) = token.strip_prefix("--") else {
            positional.push(token.clone());
            continue;
        };
        if flag.is_empty() {
            positional.extend(tokens[index..].iter().cloned());
            break;
        }
        let (name, inline) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (flag, None),
        };
        // --no-<name> for booleans.
        let (spec, negated) = match specs.iter().find(|spec| spec.name == name) {
            Some(spec) => (spec, false),
            None => match name
                .strip_prefix("no-")
                .and_then(|bare| specs.iter().find(|spec| spec.name == bare && spec.kind == "bool"))
            {
                Some(spec) => (spec, true),
                None => {
                    return Err(user_error_message(format!(
                        "unknown argument `--{name}` for `{app}`; declared arguments are: {}. Run `ow run {app}.ow -- --help`",
                        specs
                            .iter()
                            .map(|spec| format!("--{}", spec.name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )))
                }
            },
        };
        if given.iter().any(|(given_name, _)| given_name == &spec.name) {
            return Err(user_error_message(format!(
                "argument `--{}` is given more than once for `{app}`",
                spec.name
            )));
        }
        let value = if spec.kind == "bool" {
            match inline.as_deref() {
                None => Value::Boolean(!negated),
                Some("true") => Value::Boolean(true),
                Some("false") => Value::Boolean(false),
                Some(other) => {
                    return Err(user_error_message(format!(
                        "argument `--{}` is a bool: use --{}, --no-{} or --{}=true/false (got `{other}`)",
                        spec.name, spec.name, spec.name, spec.name
                    )))
                }
            }
        } else {
            let raw = match inline {
                Some(value) => value,
                None => {
                    let Some(value) = tokens.get(index) else {
                        return Err(user_error_message(format!(
                            "argument `--{}` needs a value: use `--{} <{}>`",
                            spec.name, spec.name, spec.kind
                        )));
                    };
                    index += 1;
                    value.clone()
                }
            };
            match spec.kind.as_str() {
                "number" => match raw.parse::<f64>().ok().filter(|n| n.is_finite()) {
                    Some(number) => Value::Number(number),
                    None => {
                        return Err(user_error_message(format!(
                            "argument `--{}` must be a number (got `{raw}`)",
                            spec.name
                        )))
                    }
                },
                "file" => {
                    if !Path::new(&raw).is_file() {
                        return Err(user_error_message(format!(
                            "argument `--{}` must be an existing file (got `{raw}`)",
                            spec.name
                        )));
                    }
                    Value::String(raw)
                }
                "dir" => {
                    if !Path::new(&raw).is_dir() {
                        return Err(user_error_message(format!(
                            "argument `--{}` must be an existing folder (got `{raw}`)",
                            spec.name
                        )));
                    }
                    Value::String(raw)
                }
                _ => Value::String(raw),
            }
        };
        let value = coerce_value(spec, value, &format!("argument --{}", spec.name))
            .map_err(user_error_message)?;
        given.push((spec.name.clone(), value));
    }
    let mut resolved = Vec::new();
    for spec in specs {
        if let Some((_, value)) = given.iter().find(|(name, _)| name == &spec.name) {
            resolved.push((spec.name.clone(), value.clone()));
        } else if let Some(default) = &spec.default {
            resolved.push((spec.name.clone(), default.clone()));
        } else if spec.required {
            return Err(user_error_message(format!(
                "argument `--{}` is required for `{app}`: pass `--{} <{}>` after `--`, or run `ow run {app}.ow -- --help`",
                spec.name, spec.name, spec.kind
            )));
        } else {
            // Optional without default: present as null/empty so
            // arg("name") and OW_ARG_NAME are predictable.
            let empty = match spec.kind.as_str() {
                "bool" => Value::Boolean(false),
                _ => Value::Null,
            };
            resolved.push((spec.name.clone(), empty));
        }
    }
    Ok((resolved, positional))
}

/* ------------------------------------------------------------------ */
/* Export / import / backup                                           */
/* ------------------------------------------------------------------ */

/// Archive format `OWDATA1`: a magic line, one JSON manifest line
/// (app, created epoch, files with size and sha256), then the file
/// bytes concatenated in manifest order. No compression and no new
/// dependency; hashes make tampering and truncation detectable, and
/// paths are validated on import.
const ARCHIVE_MAGIC: &str = "OWDATA1";
const MAX_ARCHIVE_FILES: usize = 10_000;
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

struct ArchiveFile {
    path: String,
    size: u64,
    sha256: String,
}

fn collect_data_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // Lock and temporary files are runtime state, not data.
            // SQLite -wal/-shm files do travel: without them recent
            // transactions that were not checkpointed would be lost.
            if name == "kv.lock" || name.contains(".tmp-") {
                continue;
            }
            let file_type = entry.file_type().ok();
            if file_type.map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(path);
            } else if file_type.map(|t| t.is_file()).unwrap_or(false) {
                let relative = path
                    .strip_prefix(root)
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .unwrap_or(name);
                files.push((relative, path));
            }
            // Symlinks are skipped: data export must not follow them
            // outside the app folder.
        }
    }
    files.sort();
    Ok(files)
}

fn dir_size(root: &Path) -> u64 {
    collect_data_files(root)
        .map(|files| {
            files
                .iter()
                .filter_map(|(_, path)| fs::metadata(path).ok())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0)
}

fn export_archive(app: &str, target: &Path) -> Result<(usize, u64), String> {
    let root = data_dir_for(app);
    if !root.is_dir() {
        return Err(user_error_message(format!(
            "app `{app}` has no data folder yet ({}); run the app first, or check the name with `ow data list`",
            root.display()
        )));
    }
    let files = collect_data_files(&root)?;
    if files.len() > MAX_ARCHIVE_FILES {
        return Err(user_error_message(format!(
            "app `{app}` data holds more than {MAX_ARCHIVE_FILES} files; export refused"
        )));
    }
    let mut manifest_files = Vec::new();
    let mut payload: Vec<u8> = Vec::new();
    for (relative, path) in &files {
        let bytes = fs::read(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if payload.len() as u64 + bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err(user_error_message(format!(
                "app `{app}` data is larger than {} MB; export refused",
                MAX_ARCHIVE_BYTES / (1024 * 1024)
            )));
        }
        manifest_files.push(format!(
            "{{\"path\":\"{}\",\"size\":{},\"sha256\":\"{}\"}}",
            json_escape(relative),
            bytes.len(),
            crate::certificate::hex(&crate::certificate::digest(&bytes))
        ));
        payload.extend_from_slice(&bytes);
    }
    let created = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let manifest = format!(
        "{{\"app\":\"{}\",\"created\":{},\"files\":[{}]}}",
        json_escape(app),
        created,
        manifest_files.join(",")
    );
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let temporary = target.with_extension("owdata.tmp");
    {
        let mut file = fs::File::create(&temporary)
            .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
        file.write_all(format!("{ARCHIVE_MAGIC}\n{manifest}\n").as_bytes())
            .and_then(|()| file.write_all(&payload))
            .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
        let _ = file.sync_all();
    }
    fs::rename(&temporary, target)
        .map_err(|error| format!("could not write {}: {error}", target.display()))?;
    Ok((files.len(), payload.len() as u64))
}

fn read_archive(source: &Path) -> Result<(String, Vec<ArchiveFile>, Vec<u8>), String> {
    let bytes = fs::read(source)
        .map_err(|error| format!("could not read {}: {error}", source.display()))?;
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES + 16 * 1024 * 1024 {
        return Err(user_error_message(format!(
            "{} is too large to be an OpenWork data archive",
            source.display()
        )));
    }
    let mut lines = bytes.splitn(3, |byte| *byte == b'\n');
    let magic = lines.next().unwrap_or_default();
    if magic != ARCHIVE_MAGIC.as_bytes() {
        return Err(user_error_message(format!(
            "{} is not an OpenWork data archive (missing {ARCHIVE_MAGIC} header); create one with `ow data export <app> <file>`",
            source.display()
        )));
    }
    let manifest_line = lines.next().unwrap_or_default();
    let payload = lines.next().unwrap_or_default().to_vec();
    let manifest_text = String::from_utf8(manifest_line.to_vec()).map_err(|_| {
        user_error_message(format!(
            "{} has a corrupt archive manifest",
            source.display()
        ))
    })?;
    let manifest = openwork_framework::parse_json(&manifest_text).map_err(|_| {
        user_error_message(format!(
            "{} has a corrupt archive manifest",
            source.display()
        ))
    })?;
    let Value::Map(entries) = manifest else {
        return Err(user_error_message(
            "archive manifest is not an object".to_owned(),
        ));
    };
    let get = |key: &str| {
        entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    let app = match get("app") {
        Some(Value::String(app)) => app,
        _ => {
            return Err(user_error_message(
                "archive manifest has no app name".to_owned(),
            ))
        }
    };
    let Some(Value::List(items)) = get("files") else {
        return Err(user_error_message(
            "archive manifest has no file list".to_owned(),
        ));
    };
    if items.len() > MAX_ARCHIVE_FILES {
        return Err(user_error_message(
            "archive holds too many files".to_owned(),
        ));
    }
    let mut files = Vec::new();
    let mut total: u64 = 0;
    for item in items {
        let Value::Map(fields) = item else {
            return Err(user_error_message(
                "archive manifest entry is not an object".to_owned(),
            ));
        };
        let field = |key: &str| {
            fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        let (Some(Value::String(path)), Some(Value::Number(size)), Some(Value::String(sha256))) =
            (field("path"), field("size"), field("sha256"))
        else {
            return Err(user_error_message(
                "archive manifest entry is missing path, size or sha256".to_owned(),
            ));
        };
        if size < 0.0 || size.fract() != 0.0 {
            return Err(user_error_message(
                "archive manifest has a bad file size".to_owned(),
            ));
        }
        total += size as u64;
        if total > MAX_ARCHIVE_BYTES {
            return Err(user_error_message("archive is too large".to_owned()));
        }
        files.push(ArchiveFile {
            path,
            size: size as u64,
            sha256,
        });
    }
    if total != payload.len() as u64 {
        return Err(user_error_message(format!(
            "{} is truncated or damaged: the manifest promises {total} bytes, the file holds {}",
            source.display(),
            payload.len()
        )));
    }
    Ok((app, files, payload))
}

fn valid_archive_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn import_archive(app: &str, source: &Path, force: bool) -> Result<(usize, u64), String> {
    let (archive_app, files, payload) = read_archive(source)?;
    // Verify every hash and path before writing anything.
    let mut offset = 0usize;
    for file in &files {
        if !valid_archive_path(&file.path) {
            return Err(user_error_message(format!(
                "archive entry `{}` would escape the data folder; import refused",
                file.path
            )));
        }
        let slice = &payload[offset..offset + file.size as usize];
        let actual = crate::certificate::hex(&crate::certificate::digest(slice));
        if actual != file.sha256 {
            return Err(user_error_message(format!(
                "archive entry `{}` does not match its sha256; the archive is damaged or was modified, import refused",
                file.path
            )));
        }
        offset += file.size as usize;
    }
    let root = data_dir_for(app);
    let existing = if root.is_dir() {
        collect_data_files(&root)?.len()
    } else {
        0
    };
    if existing > 0 && !force {
        return Err(user_error_message(format!(
            "app `{app}` already has data in {}; import would replace it. Back it up with `ow data backup {app}`, then import with --force",
            root.display()
        )));
    }
    if archive_app != app {
        note(format_args!(
            "ow: warning: this archive was exported from app `{archive_app}` and is being imported into `{app}`"
        ));
    }
    // Stage into a sibling folder, then swap, so a failure midway
    // never leaves half-imported data.
    let staging = root.with_file_name(format!(".{app}.import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    ensure_private_dir(&staging)?;
    let mut offset = 0usize;
    for file in &files {
        let target = staging.join(&file.path);
        if let Some(parent) = target.parent() {
            ensure_private_dir(parent)?;
        }
        fs::write(&target, &payload[offset..offset + file.size as usize])
            .map_err(|error| format!("could not write {}: {error}", target.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
        }
        offset += file.size as usize;
    }
    let previous = root.with_file_name(format!(".{app}.previous-{}", std::process::id()));
    let _ = fs::remove_dir_all(&previous);
    if root.exists() {
        fs::rename(&root, &previous)
            .map_err(|error| format!("could not replace {}: {error}", root.display()))?;
    }
    if let Err(error) = fs::rename(&staging, &root) {
        let _ = fs::rename(&previous, &root);
        return Err(format!("could not install imported data: {error}"));
    }
    let _ = fs::remove_dir_all(&previous);
    Ok((files.len(), payload.len() as u64))
}

/// The newest backup archive for `app` in the backups folder, if any.
fn latest_backup(app: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(backups_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{app}-")) && name.ends_with(".owdata") {
                candidates.push(entry.path());
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

/// Restore drill for a data archive: verify every path and sha256,
/// extract into a throwaway staging folder, then re-read and
/// re-hash what landed on disk. The app's real data is never
/// touched, so `ow data verify` proves a backup can actually be
/// restored before the day it has to be. Returns the archive's app
/// name, file count and payload bytes.
fn verify_archive(source: &Path) -> Result<(String, usize, u64), String> {
    let (archive_app, files, payload) = read_archive(source)?;
    let mut offset = 0usize;
    for file in &files {
        if !valid_archive_path(&file.path) {
            return Err(user_error_message(format!(
                "archive entry `{}` would escape the data folder; verification failed",
                file.path
            )));
        }
        let slice = &payload[offset..offset + file.size as usize];
        let actual = crate::certificate::hex(&crate::certificate::digest(slice));
        if actual != file.sha256 {
            return Err(user_error_message(format!(
                "archive entry `{}` does not match its sha256; the archive is damaged or was modified, verification failed",
                file.path
            )));
        }
        offset += file.size as usize;
    }
    // Extract to staging and hash the extracted files back: this is
    // the part a hash check alone cannot prove (paths, folders and
    // writes all have to work on this machine).
    let staging = std::env::temp_dir().join(format!(
        "openwork-verify-{}-{}",
        std::process::id(),
        archive_app
    ));
    let _ = fs::remove_dir_all(&staging);
    let result = (|| -> Result<(), String> {
        ensure_private_dir(&staging)?;
        let mut offset = 0usize;
        for file in &files {
            let target = staging.join(&file.path);
            if let Some(parent) = target.parent() {
                ensure_private_dir(parent)?;
            }
            fs::write(&target, &payload[offset..offset + file.size as usize])
                .map_err(|error| format!("could not write {}: {error}", target.display()))?;
            offset += file.size as usize;
        }
        for file in &files {
            let extracted = fs::read(staging.join(&file.path))
                .map_err(|error| format!("could not re-read extracted {}: {error}", file.path))?;
            let actual = crate::certificate::hex(&crate::certificate::digest(&extracted));
            if actual != file.sha256 {
                return Err(user_error_message(format!(
                    "extracted entry `{}` does not match its sha256; verification failed",
                    file.path
                )));
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    result?;
    Ok((archive_app, files.len(), payload.len() as u64))
}

fn backups_dir() -> PathBuf {
    crate::trust::trust_home().join("backups")
}

fn confirm(prompt: &str) -> Result<bool, String> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    eprint!("{prompt} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|error| format!("could not read the answer: {error}"))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn check_app_name(app: &str) -> Result<(), String> {
    if crate::trust::valid_app_name(app) {
        Ok(())
    } else {
        Err(user_error(
            "data",
            &format!("invalid app name `{app}`"),
            "use the app name shown by `ow data list` (letters, digits, `-`, `_`, `.`)",
        ))
    }
}

fn verify_report(app: &str, source: &Path) -> Result<i32, String> {
    let (archive_app, count, bytes) = verify_archive(source)?;
    if archive_app != app {
        note(format_args!(
            "ow: warning: this archive was exported from app `{archive_app}`, not `{app}`"
        ));
    }
    out_line(format_args!(
        "Verified {}: {count} file(s), {bytes} bytes of `{archive_app}` data restore cleanly (hashes checked, extracted to a throwaway folder, re-hashed; current data untouched).",
        source.display()
    ));
    Ok(0)
}

/// `ow data list|path|export|import|backup|restore|verify|clear`.
pub(crate) fn data_command(args: &[String]) -> Result<i32, String> {
    let force = args.iter().any(|arg| arg == "--force");
    let yes = args.iter().any(|arg| arg == "--yes");
    let positional: Vec<&String> = args
        .iter()
        .filter(|arg| *arg != "--force" && *arg != "--yes")
        .collect();
    match positional.as_slice() {
        [sub] if *sub == "list" => {
            let root = crate::trust::trust_home().join("data");
            let mut apps: Vec<String> = Vec::new();
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        apps.push(entry.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            apps.sort();
            if apps.is_empty() {
                out_line("No app data yet. Apps create their folder on first use (data_dir(), kv_*, db_*).");
                return Ok(0);
            }
            for app in apps {
                let dir = data_dir_for(&app);
                out_line(format_args!(
                    "{app}\t{} bytes\t{}",
                    dir_size(&dir),
                    dir.display()
                ));
            }
            Ok(0)
        }
        [sub, app] if *sub == "path" => {
            check_app_name(app)?;
            out_line(data_dir_for(app).display());
            Ok(0)
        }
        [sub, app, file] if *sub == "export" => {
            check_app_name(app)?;
            let (count, bytes) = export_archive(app, Path::new(file))?;
            out_line(format_args!(
                "Exported {count} file(s), {bytes} bytes of `{app}` data to {file}."
            ));
            Ok(0)
        }
        [sub, app, file] if *sub == "import" => {
            check_app_name(app)?;
            let (count, bytes) = import_archive(app, Path::new(file), force)?;
            out_line(format_args!(
                "Imported {count} file(s), {bytes} bytes into `{app}` data."
            ));
            Ok(0)
        }
        [sub, app] if *sub == "backup" => {
            check_app_name(app)?;
            let created = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            let target = backups_dir().join(format!("{app}-{created}.owdata"));
            let (count, bytes) = export_archive(app, &target)?;
            out_line(format_args!(
                "Backed up {count} file(s), {bytes} bytes of `{app}` data to {}.",
                target.display()
            ));
            Ok(0)
        }
        [sub, app] if *sub == "restore" => {
            check_app_name(app)?;
            let Some(latest) = latest_backup(app) else {
                return Err(user_error_message(format!(
                    "no backup for `{app}` in {}; create one with `ow data backup {app}`",
                    backups_dir().display()
                )));
            };
            if !yes
                && !confirm(&format!(
                    "Restore `{app}` data from {}? Current data is replaced.",
                    latest.display()
                ))?
            {
                return Err(user_error_message(format!(
                    "restore cancelled; pass --yes to restore {} without asking",
                    latest.display()
                )));
            }
            let (count, bytes) = import_archive(app, &latest, true)?;
            out_line(format_args!(
                "Restored {count} file(s), {bytes} bytes into `{app}` data from {}.",
                latest.display()
            ));
            Ok(0)
        }
        [sub, app, file] if *sub == "restore" => {
            check_app_name(app)?;
            if !yes
                && !confirm(&format!(
                    "Restore `{app}` data from {file}? Current data is replaced."
                ))?
            {
                return Err(user_error_message(
                    "restore cancelled; pass --yes to restore without asking".to_owned(),
                ));
            }
            let (count, bytes) = import_archive(app, Path::new(file), true)?;
            out_line(format_args!(
                "Restored {count} file(s), {bytes} bytes into `{app}` data from {file}."
            ));
            Ok(0)
        }
        [sub, app] if *sub == "verify" => {
            check_app_name(app)?;
            let Some(latest) = latest_backup(app) else {
                return Err(user_error_message(format!(
                    "no backup for `{app}` in {}; create one with `ow data backup {app}`, then verify it",
                    backups_dir().display()
                )));
            };
            verify_report(app, &latest)
        }
        [sub, app, file] if *sub == "verify" => {
            check_app_name(app)?;
            verify_report(app, Path::new(file))
        }
        [sub, app] if *sub == "clear" => {
            check_app_name(app)?;
            let root = data_dir_for(app);
            if !root.is_dir() {
                out_line(format_args!("App `{app}` has no data folder; nothing to clear."));
                return Ok(0);
            }
            if !yes
                && !confirm(&format!(
                    "Delete all data of `{app}` in {}? This cannot be undone (back up first with `ow data backup {app}`).",
                    root.display()
                ))?
            {
                return Err(user_error_message(
                    "clear cancelled; pass --yes to delete without asking".to_owned(),
                ));
            }
            fs::remove_dir_all(&root)
                .map_err(|error| format!("could not delete {}: {error}", root.display()))?;
            out_line(format_args!("Cleared all data of `{app}`."));
            Ok(0)
        }
        _ => Err(user_error(
            "data",
            "usage",
            "ow data <list|path <app>|export <app> <file>|import <app> <file> [--force]|backup <app>|restore <app> [file] [--yes]|verify <app> [file]|clear <app> [--yes]>",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specs() -> Vec<ArgSpec> {
        parse_arg_specs(
            "kind = \"cli\"\n\n[[args]]\nname = \"count\"\ntype = \"number\"\nlabel = \"How many\"\ndefault = 3\nhelp = \"Items\"\n\n[[args]]\nname = \"mode\"\ntype = \"choice\"\nchoices = [\"fast\", \"slow\"]\nrequired = true\n\n[[args]]\nname = \"verbose\"\ntype = \"bool\"\n",
            "openwork.toml",
        )
        .unwrap()
    }

    #[test]
    fn arg_specs_parse_validate_and_round_trip_json() {
        let specs = specs();
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].default, Some(Value::Number(3.0)));
        assert!(specs[1].required);
        let json = specs_to_json(&specs);
        assert_eq!(specs_from_json(&json).unwrap(), specs);
        assert!(parse_arg_specs("[[args]]\nname = \"Bad Name\"\n", "x").is_err());
        assert!(parse_arg_specs("[[args]]\nname = \"mode\"\ntype = \"choice\"\n", "x").is_err());
        assert!(parse_arg_specs(
            "[[args]]\nname = \"n\"\ntype = \"number\"\ndefault = \"three\"\n",
            "x"
        )
        .is_err());
        assert!(parse_arg_specs(
            "[[args]]\nname = \"n\"\nrequired = true\ndefault = 1\n",
            "x"
        )
        .is_err());
    }

    #[test]
    fn resolve_args_types_defaults_and_errors() {
        let specs = specs();
        let tokens: Vec<String> = ["--mode", "fast", "--verbose", "extra"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (typed, positional) = resolve_args("demo", &specs, &tokens).unwrap();
        assert_eq!(positional, vec!["extra"]);
        assert_eq!(typed[0].1, Value::Number(3.0));
        assert_eq!(typed[1].1, Value::String("fast".to_owned()));
        assert_eq!(typed[2].1, Value::Boolean(true));
        let tokens: Vec<String> = ["--count=5", "--mode=slow", "--no-verbose"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (typed, _) = resolve_args("demo", &specs, &tokens).unwrap();
        assert_eq!(typed[0].1, Value::Number(5.0));
        assert_eq!(typed[2].1, Value::Boolean(false));
        // Required missing, bad number, bad choice, unknown flag.
        for bad in [
            vec!["--count", "2"],
            vec!["--mode", "fast", "--count", "many"],
            vec!["--mode", "medium"],
            vec!["--mode", "fast", "--bogus", "1"],
        ] {
            let tokens: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            assert!(resolve_args("demo", &specs, &tokens).is_err(), "{bad:?}");
        }
        // No declarations: tokens pass through untouched.
        let tokens: Vec<String> = vec!["--anything".to_owned()];
        let (typed, positional) = resolve_args("demo", &[], &tokens).unwrap();
        assert!(typed.is_empty());
        assert_eq!(positional, tokens);
    }

    #[test]
    fn archive_round_trip_and_tamper_refusal() {
        let home = std::env::temp_dir().join(format!("openwork-appdata-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        std::env::set_var("OW_HOME", &home);
        let root = data_dir_for("demo");
        ensure_private_dir(&root.join("sub")).unwrap();
        fs::write(root.join("kv.json"), "{\"a\":1}").unwrap();
        fs::write(root.join("sub/blob.bin"), [0u8, 1, 2, 255]).unwrap();
        fs::write(root.join("kv.lock"), "123").unwrap();
        let archive = home.join("demo.owdata");
        let (count, _) = export_archive("demo", &archive).unwrap();
        assert_eq!(count, 2, "lock file excluded");
        // Import over existing data needs --force.
        assert!(import_archive("demo", &archive, false).is_err());
        fs::remove_dir_all(&root).unwrap();
        let (count, _) = import_archive("demo", &archive, false).unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            fs::read(root.join("sub/blob.bin")).unwrap(),
            vec![0u8, 1, 2, 255]
        );
        // Restore drill: a good archive verifies without touching data.
        let (archive_app, count, _) = verify_archive(&archive).unwrap();
        assert_eq!(archive_app, "demo");
        assert_eq!(count, 2);
        assert_eq!(fs::read(root.join("kv.json")).unwrap(), b"{\"a\":1}");
        // Tampered payload: hash check refuses before writing.
        let mut bytes = fs::read(&archive).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        fs::write(&archive, &bytes).unwrap();
        let error = import_archive("other", &archive, true).unwrap_err();
        assert!(error.contains("sha256"), "{error}");
        let error = verify_archive(&archive).unwrap_err();
        assert!(error.contains("verification failed"), "{error}");
        assert!(!data_dir_for("other").exists());
        std::env::remove_var("OW_HOME");
        let _ = fs::remove_dir_all(&home);
    }
}
