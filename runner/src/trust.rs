//! Trust: permission manifests, consent, secret scanning and the
//! per-app secret vault.
//!
//! An app declares what it needs in `openwork.toml`:
//!
//! ```toml
//! [permissions]
//! read = ["data/**", "assets/**"]
//! write = ["out/**"]
//! env = ["HOME", "LANG"]
//! net = ["api.example.com"]
//! secrets = ["API_KEY"]
//! run = false
//! notify = true
//! ```
//!
//! `ow compile` records the manifest in the wrapper as
//! `let permissions = "{...}"`, covered by the certificate like every
//! other wrapper line. The first run of a compiled app that declares
//! permissions asks for consent and remembers the decision for that
//! exact wrapper content plus permission set: change either and the
//! question is asked again. Apps without a manifest keep the legacy
//! unrestricted behaviour, documented in `docs/trust.md`.
//!
//! Enforcement is real where `ow` controls the access: the `.ow`
//! built-ins (`read`, `write`, `env`, `open`, assets, `secret`) check
//! the manifest, and for other languages the child process only
//! inherits the declared environment variables plus the essentials.
//! There is no OS sandbox: a Python or JavaScript app that was
//! granted consent can still read files and use the network with the
//! user's rights. The consent prompt says so instead of pretending
//! otherwise.
//!
//! Secrets live in the operating system keychain when one is
//! available (`secret-tool` on Linux, `security` on macOS, DPAPI on
//! Windows). The fallback is a file under `~/.openwork/secrets/` with
//! mode 0600, and `ow secret set` says plainly when it is used: it is
//! protected by file permissions, not by encryption. Secret values
//! are never written into a wrapper, a log or scan output.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use openwork_framework::{Permissions, RunPermission};

use crate::{json_escape, note, out_line, user_error, user_error_message};

/// `--yes` / `--deny` on `ow run`, set once by the command parser.
/// Watch mode reruns through the same process, so a flag given once
/// covers every rerun.
static TRUST_YES: AtomicBool = AtomicBool::new(false);
static TRUST_DENY: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_run_flags(yes: bool, deny: bool) {
    TRUST_YES.store(yes, Ordering::Relaxed);
    TRUST_DENY.store(deny, Ordering::Relaxed);
}

/// The trust context of the app being run, read by the `.ow`
/// execution path so embedded and project apps get the same
/// permissions and secrets as the consent gate approved.
#[derive(Clone, Default)]
pub(crate) struct AppTrust {
    pub(crate) permissions: Option<Permissions>,
    pub(crate) secrets: Vec<(String, String)>,
}

static CURRENT: Mutex<Option<AppTrust>> = Mutex::new(None);

pub(crate) fn set_current(trust: AppTrust) {
    if let Ok(mut current) = CURRENT.lock() {
        *current = Some(trust);
    }
}

pub(crate) fn current() -> AppTrust {
    CURRENT
        .lock()
        .ok()
        .and_then(|current| current.clone())
        .unwrap_or_default()
}

/// Where trust state lives: `$OW_HOME`, else `~/.openwork`, the same
/// folder as `config.toml`.
pub(crate) fn trust_home() -> PathBuf {
    if let Ok(dir) = std::env::var("OW_HOME") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    match crate::dirs_home() {
        Some(home) => home.join(".openwork"),
        None => PathBuf::from(".openwork"),
    }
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

fn write_private(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, contents)
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temporary, path)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

/* ------------------------------------------------------------------ */
/* Permission manifest: openwork.toml [permissions]                    */
/* ------------------------------------------------------------------ */

/// Validate an app name used for vault and consent records.
pub(crate) fn valid_app_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Validate a secret or environment variable name.
pub(crate) fn valid_secret_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    name.len() <= 128 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn validate_permissions(permissions: &Permissions, source: &str) -> Result<(), String> {
    for name in permissions.env.iter().chain(permissions.secrets.iter()) {
        if name != "*" && !valid_secret_name(name) {
            return Err(format!(
                "{source}: `{name}` is not a valid environment or secret name"
            ));
        }
    }
    for host in &permissions.net {
        // Host names, `*`, `*.example.com` for subdomains, and an
        // optional `:port` pin — the forms the http built-ins check.
        let (name, port_ok) = match host.rsplit_once(':') {
            Some((name, port)) => (
                name,
                !port.is_empty()
                    && port.bytes().all(|b| b.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|port| port != 0),
            ),
            None => (host.as_str(), true),
        };
        let name = name.strip_prefix("*.").unwrap_or(name);
        let valid = port_ok
            && (host == "*"
                || (!name.is_empty()
                    && !name.starts_with('.')
                    && !name.ends_with('.')
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))));
        if !valid {
            return Err(format!(
                "{source}: `{host}` is not a valid host name for the net permission"
            ));
        }
    }
    for pattern in permissions.read.iter().chain(permissions.write.iter()) {
        if pattern.is_empty() || pattern.contains('\n') {
            return Err(format!("{source}: empty read/write path pattern"));
        }
    }
    Ok(())
}

/// Read the `[permissions]` section of `openwork.toml` in `directory`.
/// `Ok(None)` means no manifest or no permissions section: the legacy
/// unrestricted app. Other sections and keys (such as `kind`) are
/// ignored here; they belong to other parts of the runner.
pub(crate) fn load_manifest(directory: &Path) -> Result<Option<Permissions>, String> {
    let path = directory.join("openwork.toml");
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    parse_manifest(&text, &path.display().to_string())
}

pub(crate) fn parse_manifest(text: &str, source: &str) -> Result<Option<Permissions>, String> {
    let mut permissions = Permissions::default();
    let mut in_permissions = false;
    let mut seen = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let line_no = index + 1;
        let line = strip_toml_comment(lines[index]).trim().to_owned();
        index += 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_permissions = line == "[permissions]";
            if in_permissions {
                seen = true;
            }
            continue;
        }
        if !in_permissions {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "{source}:{line_no}: expected `key = value` in [permissions]"
            ));
        };
        let key = key.trim();
        let mut value = value.trim().to_owned();
        // Arrays may span lines.
        while value.starts_with('[') && !value.ends_with(']') && index < lines.len() {
            value.push(' ');
            value.push_str(strip_toml_comment(lines[index]).trim());
            index += 1;
        }
        match key {
            "read" | "write" | "env" | "net" | "secrets" => {
                let items = parse_toml_string_array(&value).ok_or_else(|| {
                    format!("{source}:{line_no}: `{key}` must be an array of strings")
                })?;
                match key {
                    "read" => permissions.read = items,
                    "write" => permissions.write = items,
                    "env" => permissions.env = items,
                    "net" => permissions.net = items,
                    _ => permissions.secrets = items,
                }
            }
            "notify" => {
                permissions.notify = match value.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => {
                        return Err(format!(
                            "{source}:{line_no}: `notify` must be true or false"
                        ))
                    }
                };
            }
            "run" => {
                permissions.run = if value == "true" {
                    RunPermission::Allow
                } else if value == "false" {
                    RunPermission::Deny
                } else if let Some(commands) = parse_toml_string_array(&value) {
                    RunPermission::Commands(commands)
                } else {
                    return Err(format!(
                        "{source}:{line_no}: `run` must be true, false or an array of command names"
                    ));
                };
            }
            other => {
                return Err(format!(
                    "{source}:{line_no}: unknown permission `{other}` (known: read, write, env, net, secrets, run, notify)"
                ));
            }
        }
    }
    if !seen {
        return Ok(None);
    }
    validate_permissions(&permissions, source)?;
    Ok(Some(permissions))
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '\\' if in_string => escaped = !escaped,
            '"' if !escaped => in_string = !in_string,
            '#' if !in_string => return &line[..index],
            _ => escaped = false,
        }
    }
    line
}

fn parse_toml_string_array(value: &str) -> Option<Vec<String>> {
    let inner = value.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut items = Vec::new();
    let mut rest = inner;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let (item, tail) = parse_toml_string(rest)?;
        items.push(item);
        let tail = tail.trim_start();
        if tail.is_empty() {
            break;
        }
        rest = tail.strip_prefix(',')?;
    }
    Some(items)
}

fn parse_toml_string(text: &str) -> Option<(String, &str)> {
    let quote = text.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut value = String::new();
    let mut chars = text[quote.len_utf8()..].char_indices();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if quote == '"' => match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 't')) => value.push('\t'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, other)) => value.push(other),
                None => return None,
            },
            c if c == quote => {
                return Some((value, &text[quote.len_utf8() + index + c.len_utf8()..]));
            }
            c => value.push(c),
        }
    }
    None
}

/* Canonical JSON form recorded in the wrapper. */

pub(crate) fn permissions_to_json(permissions: &Permissions) -> String {
    fn array(items: &[String]) -> String {
        let parts: Vec<String> = items
            .iter()
            .map(|item| format!("\"{}\"", json_escape(item)))
            .collect();
        format!("[{}]", parts.join(","))
    }
    let run = match &permissions.run {
        RunPermission::Deny => "false".to_owned(),
        RunPermission::Allow => "true".to_owned(),
        RunPermission::Commands(commands) => array(commands),
    };
    format!(
        "{{\"read\":{},\"write\":{},\"env\":{},\"net\":{},\"secrets\":{},\"run\":{},\"notify\":{}}}",
        array(&permissions.read),
        array(&permissions.write),
        array(&permissions.env),
        array(&permissions.net),
        array(&permissions.secrets),
        run,
        permissions.notify
    )
}

pub(crate) fn permissions_from_json(text: &str) -> Result<Permissions, String> {
    let mut permissions = Permissions::default();
    for key in ["read", "write", "env", "net", "secrets"] {
        if let Some(items) = json_string_array(text, key) {
            match key {
                "read" => permissions.read = items,
                "write" => permissions.write = items,
                "env" => permissions.env = items,
                "net" => permissions.net = items,
                _ => permissions.secrets = items,
            }
        }
    }
    if let Some(rest) = json_value(text, "run") {
        let rest = rest.trim_start();
        if rest.starts_with("true") {
            permissions.run = RunPermission::Allow;
        } else if rest.starts_with('[') {
            if let Some(items) = json_string_array(text, "run") {
                permissions.run = RunPermission::Commands(items);
            }
        }
    }
    if let Some(rest) = json_value(text, "notify") {
        permissions.notify = rest.trim_start().starts_with("true");
    }
    validate_permissions(&permissions, "wrapper permissions")?;
    Ok(permissions)
}

/// The raw JSON value after `"key":`, for the small canonical object
/// this module writes. Not a general JSON parser.
fn json_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    Some(&text[start..])
}

fn json_string_array(text: &str, key: &str) -> Option<Vec<String>> {
    let rest = json_value(text, key)?.trim_start();
    let inner = rest.strip_prefix('[')?;
    let mut items = Vec::new();
    let mut rest = inner.trim_start();
    if let Some(tail) = rest.strip_prefix(']') {
        let _ = tail;
        return Some(items);
    }
    loop {
        let (item, tail) = parse_json_string(rest)?;
        items.push(item);
        let tail = tail.trim_start();
        if tail.starts_with(']') {
            return Some(items);
        }
        rest = tail.strip_prefix(',')?.trim_start();
    }
}

fn parse_json_string(text: &str) -> Option<(String, &str)> {
    let mut chars = text.strip_prefix('"')?.char_indices();
    let mut value = String::new();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 't')) => value.push('\t'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, '"')) => value.push('"'),
                Some((_, '\\')) => value.push('\\'),
                Some((_, '/')) => value.push('/'),
                Some((_, 'u')) => {
                    let hex: String = chars.by_ref().take(4).map(|(_, c)| c).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    value.push(char::from_u32(code)?);
                }
                _ => return None,
            },
            '"' => return Some((value, &text[1 + index + 1..])),
            c => value.push(c),
        }
    }
    None
}

/// Human-readable permission lines for the consent prompt and
/// `ow info`. Empty categories are shown as denied, so the user sees
/// the whole picture instead of only what was granted.
pub(crate) fn describe_permissions(permissions: &Permissions) -> Vec<String> {
    fn list(items: &[String]) -> String {
        if items.is_empty() {
            "none".to_owned()
        } else {
            items.join(", ")
        }
    }
    let run = match &permissions.run {
        RunPermission::Deny => "none".to_owned(),
        RunPermission::Allow => "any external command / open files".to_owned(),
        RunPermission::Commands(commands) => list(commands),
    };
    vec![
        format!("read files:    {}", list(&permissions.read)),
        format!("write files:   {}", list(&permissions.write)),
        format!("environment:   {}", list(&permissions.env)),
        format!("network hosts: {}", list(&permissions.net)),
        format!("secrets:       {}", list(&permissions.secrets)),
        format!("run commands:  {run}"),
        format!(
            "notifications: {}",
            if permissions.notify { "yes" } else { "none" }
        ),
    ]
}

/* ------------------------------------------------------------------ */
/* Consent                                                             */
/* ------------------------------------------------------------------ */

fn consent_path() -> PathBuf {
    trust_home().join("trust.tsv")
}

/// One remembered decision per line:
/// `<sha256>\t<app>\t<allow|deny>\t<permissions json>`.
fn read_consent() -> Vec<(String, String, bool, String)> {
    let Ok(text) = fs::read_to_string(consent_path()) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let hash = parts.next()?.to_owned();
            let app = parts.next()?.to_owned();
            let allow = match parts.next()? {
                "allow" => true,
                "deny" => false,
                _ => return None,
            };
            let json = parts.next().unwrap_or_default().to_owned();
            Some((hash, app, allow, json))
        })
        .collect()
}

fn record_consent(hash: &str, app: &str, allow: bool, json: &str) -> Result<(), String> {
    let mut entries: Vec<_> = read_consent()
        .into_iter()
        .filter(|(existing, _, _, _)| existing != hash)
        .collect();
    entries.push((hash.to_owned(), app.to_owned(), allow, json.to_owned()));
    let text: String = entries
        .iter()
        .map(|(hash, app, allow, json)| {
            format!(
                "{hash}\t{app}\t{}\t{json}\n",
                if *allow { "allow" } else { "deny" }
            )
        })
        .collect();
    write_private(&consent_path(), text.as_bytes())
}

/// The consent key: the exact wrapper content plus the permission
/// set. Editing the app or widening its permissions asks again.
pub(crate) fn consent_hash(wrapper_source: &str, permissions: &Permissions) -> String {
    let mut material = wrapper_source.as_bytes().to_vec();
    material.push(0);
    material.extend_from_slice(permissions_to_json(permissions).as_bytes());
    crate::certificate::hex(&crate::certificate::digest(&material))
}

/// Whether consent for this exact wrapper plus permission set is
/// already remembered, without asking. Dry runs and scheduling use
/// it so a scheduled run never surprises anyone with a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConsentStatus {
    Granted,
    Denied,
    Needed,
}

pub(crate) fn consent_status(wrapper_source: &str, permissions: &Permissions) -> ConsentStatus {
    if env_flag("OW_TRUST_YES") {
        return ConsentStatus::Granted;
    }
    let hash = consent_hash(wrapper_source, permissions);
    match read_consent()
        .into_iter()
        .find(|(existing, _, _, _)| existing == &hash)
    {
        Some((_, _, true, _)) => ConsentStatus::Granted,
        Some((_, _, false, _)) => ConsentStatus::Denied,
        None => ConsentStatus::Needed,
    }
}

/// Ask (or recall) consent for a compiled app. `language` decides
/// how honest the prompt must be about enforcement limits.
pub(crate) fn ensure_consent(
    app: &str,
    language: &str,
    wrapper_source: &str,
    permissions: &Permissions,
) -> Result<(), String> {
    let hash = consent_hash(wrapper_source, permissions);
    let json = permissions_to_json(permissions);
    if TRUST_DENY.load(Ordering::Relaxed) || env_flag("OW_TRUST_DENY") {
        return Err(user_error_message(format!(
            "run refused by --deny: `{app}` was not given its declared permissions"
        )));
    }
    if TRUST_YES.load(Ordering::Relaxed) || env_flag("OW_TRUST_YES") {
        record_consent(&hash, app, true, &json)?;
        return Ok(());
    }
    if let Some((_, _, allow, _)) = read_consent()
        .into_iter()
        .find(|(existing, _, _, _)| existing == &hash)
    {
        if allow {
            return Ok(());
        }
        return Err(user_error_message(format!(
            "you previously denied `{app}` its declared permissions; run `ow trust forget {app}` to be asked again, or `ow run --yes` to allow it"
        )));
    }
    if !io::stdin().is_terminal() {
        return Err(user_error_message(format!(
            "`{app}` declares permissions and needs your consent before its first run; run it in a terminal, or pass `ow run --yes` (CI: OW_TRUST_YES=1). Permissions: {}",
            describe_permissions(permissions).join("; ")
        )));
    }
    note(format_args!("ow: `{app}` asks for these permissions:"));
    for line in describe_permissions(permissions) {
        note(format_args!("  {line}"));
    }
    if language == "openwork" {
        note("ow: these are enforced for the .ow built-ins (read, write, env, open, assets, secret).");
    } else {
        note(format_args!(
            "ow: warning: {language} apps are not sandboxed. Only the declared environment variables and secrets are passed in; file and network access cannot be restricted by ow. Allow only if you trust this app."
        ));
    }
    eprint!("Allow `{app}` to run with these permissions? [y/N] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|error| format!("could not read the consent answer: {error}"))?;
    let allow = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    record_consent(&hash, app, allow, &json)?;
    if allow {
        Ok(())
    } else {
        Err(user_error_message(format!(
            "run refused: `{app}` was not given its declared permissions (remembered; `ow trust forget {app}` asks again)"
        )))
    }
}

fn env_flag(name: &str) -> bool {
    matches!(
        std::env::var(name).ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

/// `ow trust list|forget <app>`.
pub(crate) fn trust_command(args: &[String]) -> Result<i32, String> {
    match args {
        [sub] if sub == "list" => {
            let entries = read_consent();
            if entries.is_empty() {
                out_line("No remembered permission decisions.");
                return Ok(0);
            }
            for (hash, app, allow, json) in entries {
                out_line(format_args!(
                    "{} {} {} {}",
                    if allow { "allow" } else { "deny " },
                    app,
                    &hash[..hash.len().min(12)],
                    json
                ));
            }
            Ok(0)
        }
        [sub, app] if sub == "forget" => {
            let entries = read_consent();
            let kept: Vec<_> = entries
                .iter()
                .filter(|(_, name, _, _)| name != app)
                .cloned()
                .collect();
            if kept.len() == entries.len() {
                return Err(user_error_message(format!(
                    "no remembered decision for `{app}` (see `ow trust list`)"
                )));
            }
            let text: String = kept
                .iter()
                .map(|(hash, name, allow, json)| {
                    format!(
                        "{hash}\t{name}\t{}\t{json}\n",
                        if *allow { "allow" } else { "deny" }
                    )
                })
                .collect();
            write_private(&consent_path(), text.as_bytes())?;
            out_line(format_args!(
                "Forgot the permission decision for `{app}`; the next run asks again."
            ));
            Ok(0)
        }
        _ => Err(user_error("trust", "usage", "ow trust <list|forget <app>>")),
    }
}

/* ------------------------------------------------------------------ */
/* Secret vault                                                        */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Backend {
    Keychain,
    File,
}

fn backend_choice() -> Result<Option<Backend>, String> {
    match std::env::var("OW_SECRET_BACKEND").ok().as_deref() {
        None | Some("") | Some("auto") => Ok(None),
        Some("keychain") => Ok(Some(Backend::Keychain)),
        Some("file") => Ok(Some(Backend::File)),
        Some(other) => Err(user_error_message(format!(
            "OW_SECRET_BACKEND={other} is not known: use auto, keychain or file"
        ))),
    }
}

fn secrets_dir() -> PathBuf {
    trust_home().join("secrets")
}

fn index_path(app: &str) -> PathBuf {
    secrets_dir().join(format!("{app}.index"))
}

fn file_vault_path(app: &str) -> PathBuf {
    secrets_dir().join(format!("{app}.vault"))
}

/// Names stored for an app, from the index (names only, never
/// values). The index exists for every backend so `list` does not
/// need to enumerate a keychain.
fn secret_names(app: &str) -> Vec<String> {
    let Ok(text) = fs::read_to_string(index_path(app)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = text
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn write_index(app: &str, names: &[String]) -> Result<(), String> {
    let mut sorted = names.to_vec();
    sorted.sort();
    sorted.dedup();
    if sorted.is_empty() {
        let _ = fs::remove_file(index_path(app));
        return Ok(());
    }
    write_private(
        &index_path(app),
        format!("{}\n", sorted.join("\n")).as_bytes(),
    )
}

/* File fallback: `NAME\t<base64>` lines, mode 0600. Base64 here is
 * only an encoding so any value fits one line; it is not encryption
 * and the docs and the set command say so. */

fn base64_encode(bytes: &[u8]) -> String {
    crate::embed::base64_encode(bytes)
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    crate::embed::base64_decode(text).ok()
}

fn file_vault_read(app: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(text) = fs::read_to_string(file_vault_path(app)) {
        for line in text.lines() {
            if let Some((name, encoded)) = line.split_once('\t') {
                if let Some(bytes) = base64_decode(encoded.trim()) {
                    if let Ok(value) = String::from_utf8(bytes) {
                        map.insert(name.to_owned(), value);
                    }
                }
            }
        }
    }
    map
}

fn file_vault_write(app: &str, map: &BTreeMap<String, String>) -> Result<(), String> {
    if map.is_empty() {
        let _ = fs::remove_file(file_vault_path(app));
        return Ok(());
    }
    let text: String = map
        .iter()
        .map(|(name, value)| format!("{name}\t{}\n", base64_encode(value.as_bytes())))
        .collect();
    write_private(&file_vault_path(app), text.as_bytes())
}

/* OS keychain backends. Values travel on stdin/stdout of the system
 * tool, never in argv where another process could read them from
 * the process list (macOS `security -w` prompts on stdin when no
 * value follows it). */

fn keychain_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        command_exists("secret-tool")
    }
    #[cfg(target_os = "macos")]
    {
        command_exists("security")
    }
    #[cfg(windows)]
    {
        command_exists("powershell")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

fn command_exists(name: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(name);
        candidate.is_file() || (cfg!(windows) && dir.join(format!("{name}.exe")).is_file())
    })
}

fn run_tool(program: &str, args: &[&str], stdin_data: Option<&str>) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not run {program}: {error}"))?;
    if let Some(data) = stdin_data {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data.as_bytes());
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("could not run {program}: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn keychain_set(app: &str, name: &str, value: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        run_tool(
            "secret-tool",
            &[
                "store",
                &format!("--label=OpenWork {app} {name}"),
                "service",
                "openwork",
                "app",
                app,
                "name",
                name,
            ],
            Some(value),
        )?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        // `-w` with no following value prompts for the password; the
        // value is fed on stdin instead of argv.
        let _ = run_tool(
            "security",
            &[
                "delete-generic-password",
                "-a",
                &format!("{app}:{name}"),
                "-s",
                "openwork",
            ],
            None,
        );
        run_tool(
            "security",
            &[
                "add-generic-password",
                "-a",
                &format!("{app}:{name}"),
                "-s",
                "openwork",
                "-w",
            ],
            Some(&format!("{value}\n{value}\n")),
        )?;
        Ok(())
    }
    #[cfg(windows)]
    {
        // DPAPI (CurrentUser) through PowerShell: the value arrives
        // on stdin, only the protected blob is stored, in the vault
        // file. Decryption needs the same Windows user account.
        let script = "Add-Type -AssemblyName System.Security; \
            $v=[Console]::In.ReadToEnd(); \
            $b=[Text.Encoding]::UTF8.GetBytes($v); \
            $p=[Security.Cryptography.ProtectedData]::Protect($b,$null,'CurrentUser'); \
            [Console]::Out.Write([Convert]::ToBase64String($p))";
        let protected = run_tool(
            "powershell",
            &["-NoProfile", "-Command", script],
            Some(value),
        )?;
        let mut map = file_vault_read(app);
        map.insert(format!("dpapi:{name}"), protected.trim().to_owned());
        file_vault_write(app, &map)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (app, name, value);
        Err("no OS keychain tool on this platform".to_owned())
    }
}

fn keychain_get(app: &str, name: &str) -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        match run_tool(
            "secret-tool",
            &["lookup", "service", "openwork", "app", app, "name", name],
            None,
        ) {
            Ok(value) if !value.is_empty() => Ok(Some(value)),
            Ok(_) => Ok(None),
            Err(_) => Ok(None),
        }
    }
    #[cfg(target_os = "macos")]
    {
        match run_tool(
            "security",
            &[
                "find-generic-password",
                "-a",
                &format!("{app}:{name}"),
                "-s",
                "openwork",
                "-w",
            ],
            None,
        ) {
            Ok(value) => Ok(Some(value.trim_end_matches(['\n', '\r']).to_owned())),
            Err(_) => Ok(None),
        }
    }
    #[cfg(windows)]
    {
        let map = file_vault_read(app);
        let Some(protected) = map.get(&format!("dpapi:{name}")) else {
            return Ok(None);
        };
        let script = "Add-Type -AssemblyName System.Security; \
            $v=[Console]::In.ReadToEnd().Trim(); \
            $b=[Convert]::FromBase64String($v); \
            $p=[Security.Cryptography.ProtectedData]::Unprotect($b,$null,'CurrentUser'); \
            [Console]::Out.Write([Text.Encoding]::UTF8.GetString($p))";
        let value = run_tool(
            "powershell",
            &["-NoProfile", "-Command", script],
            Some(protected),
        )?;
        Ok(Some(value))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (app, name);
        Ok(None)
    }
}

fn keychain_remove(app: &str, name: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = run_tool(
            "secret-tool",
            &["clear", "service", "openwork", "app", app, "name", name],
            None,
        );
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = run_tool(
            "security",
            &[
                "delete-generic-password",
                "-a",
                &format!("{app}:{name}"),
                "-s",
                "openwork",
            ],
            None,
        );
        Ok(())
    }
    #[cfg(windows)]
    {
        let mut map = file_vault_read(app);
        map.remove(&format!("dpapi:{name}"));
        file_vault_write(app, &map)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (app, name);
        Ok(())
    }
}

fn pick_backend() -> Result<Backend, String> {
    match backend_choice()? {
        Some(backend) => Ok(backend),
        None => Ok(if keychain_available() {
            Backend::Keychain
        } else {
            Backend::File
        }),
    }
}

/// Store one secret. Returns the backend actually used so the
/// command can say where the value went.
pub(crate) fn secret_set(app: &str, name: &str, value: &str) -> Result<&'static str, String> {
    let backend = pick_backend()?;
    match backend {
        Backend::Keychain => {
            keychain_set(app, name, value).map_err(|error| {
                user_error_message(format!(
                    "could not store the secret in the OS keychain: {error}. Set OW_SECRET_BACKEND=file to use the 0600 file fallback instead"
                ))
            })?;
            // A value previously kept in the file fallback must not
            // linger after moving to the keychain.
            let mut map = file_vault_read(app);
            if map.remove(name).is_some() {
                file_vault_write(app, &map)?;
            }
        }
        Backend::File => {
            let mut map = file_vault_read(app);
            map.insert(name.to_owned(), value.to_owned());
            file_vault_write(app, &map)?;
        }
    }
    let mut names = secret_names(app);
    names.push(name.to_owned());
    write_index(app, &names)?;
    Ok(match backend {
        Backend::Keychain => "keychain",
        Backend::File => "file",
    })
}

/// Read one secret, wherever it was stored. Keychain first when
/// available, then the file fallback, so a value set before a
/// keychain appeared (or the reverse) is still found.
pub(crate) fn secret_get(app: &str, name: &str) -> Option<String> {
    if backend_choice().ok().flatten() != Some(Backend::File) && keychain_available() {
        if let Ok(Some(value)) = keychain_get(app, name) {
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    file_vault_read(app).get(name).cloned()
}

pub(crate) fn secret_remove(app: &str, name: &str) -> Result<bool, String> {
    let existed = secret_names(app).iter().any(|existing| existing == name)
        || file_vault_read(app).contains_key(name);
    if keychain_available() {
        let _ = keychain_remove(app, name);
    }
    let mut map = file_vault_read(app);
    map.remove(name);
    map.remove(&format!("dpapi:{name}"));
    file_vault_write(app, &map)?;
    let names: Vec<String> = secret_names(app)
        .into_iter()
        .filter(|existing| existing != name)
        .collect();
    write_index(app, &names)?;
    Ok(existed)
}

/// The declared secrets of an app, loaded for injection. Missing
/// ones are reported by name with the command that sets them; the
/// app still runs and fails clearly if it actually reads one.
pub(crate) fn load_declared_secrets(app: &str, permissions: &Permissions) -> Vec<(String, String)> {
    let mut loaded = Vec::new();
    for name in &permissions.secrets {
        if name == "*" {
            for stored in secret_names(app) {
                if let Some(value) = secret_get(app, &stored) {
                    loaded.push((stored, value));
                }
            }
            continue;
        }
        match secret_get(app, name) {
            Some(value) => loaded.push((name.clone(), value)),
            None => note(format_args!(
                "ow: warning: secret `{name}` is declared by `{app}` but not set; set it with `ow secret set {app} {name}`"
            )),
        }
    }
    loaded
}

/// Read a secret value for `ow secret set`: from a hidden prompt on
/// a terminal, else all of stdin. Never from argv, where the process
/// list would show it.
fn read_secret_value(app: &str, name: &str) -> Result<String, String> {
    if io::stdin().is_terminal() {
        eprint!("Value for {app} {name} (input hidden): ");
        let _ = io::stderr().flush();
        let hidden = hide_terminal_echo();
        let mut line = String::new();
        let result = io::stdin().read_line(&mut line);
        restore_terminal_echo(hidden);
        eprintln!();
        result.map_err(|error| format!("could not read the secret: {error}"))?;
        let value = line.trim_end_matches(['\n', '\r']).to_owned();
        if value.is_empty() {
            return Err(user_error_message("empty secret value: nothing stored"));
        }
        Ok(value)
    } else {
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| format!("could not read the secret from stdin: {error}"))?;
        let value = text.trim_end_matches(['\n', '\r']).to_owned();
        if value.is_empty() {
            return Err(user_error_message(
                "empty secret value on stdin: nothing stored (pipe the value, or run in a terminal for a hidden prompt)",
            ));
        }
        Ok(value)
    }
}

/// Best-effort echo-off on Unix through `stty`; std has no terminal
/// mode API and this crate forbids unsafe code. Returns whether the
/// echo was actually hidden, so the caller can warn when it was not.
#[cfg(unix)]
fn hide_terminal_echo() -> bool {
    Command::new("stty")
        .arg("-echo")
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(unix)]
fn restore_terminal_echo(hidden: bool) {
    if hidden {
        let _ = Command::new("stty")
            .arg("echo")
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        note("ow: warning: could not hide terminal echo on this system");
    }
}

#[cfg(not(unix))]
fn hide_terminal_echo() -> bool {
    // Windows has no stty; the prompt still reads one line, and the
    // warning in restore_terminal_echo says echo stayed on. Piping
    // the value on stdin avoids the terminal entirely.
    false
}

#[cfg(not(unix))]
fn restore_terminal_echo(_hidden: bool) {
    note("ow: warning: terminal echo could not be hidden; pipe the value on stdin to avoid showing it");
}

/// `ow secret set|list|remove <app> [NAME]`.
pub(crate) fn secret_command(args: &[String]) -> Result<i32, String> {
    let usage = "ow secret <set|list|remove> <app> [NAME]";
    let (sub, app, name) = match args {
        [sub, app] if sub == "list" => (sub.as_str(), app.as_str(), None),
        [sub, app, name] if sub == "set" || sub == "remove" => {
            (sub.as_str(), app.as_str(), Some(name.as_str()))
        }
        _ => return Err(user_error("secret", "usage", usage)),
    };
    if !valid_app_name(app) {
        return Err(user_error_message(format!(
            "`{app}` is not a valid app name (letters, digits, `-`, `_`, `.`)"
        )));
    }
    match sub {
        "list" => {
            let names = secret_names(app);
            if names.is_empty() {
                out_line(format_args!("No secrets stored for `{app}`."));
            } else {
                for name in names {
                    out_line(format_args!("{name}"));
                }
            }
            Ok(0)
        }
        "set" => {
            let name = name.unwrap();
            if !valid_secret_name(name) {
                return Err(user_error_message(format!(
                    "`{name}` is not a valid secret name (letters, digits and `_`, starting with a letter or `_`)"
                )));
            }
            let value = read_secret_value(app, name)?;
            let backend = secret_set(app, name, &value)?;
            if backend == "file" {
                note(format_args!(
                    "ow: warning: no OS keychain available, so `{name}` is stored unencrypted in {} (mode 0600). File permissions are the only protection.",
                    file_vault_path(app).display()
                ));
            }
            out_line(format_args!(
                "Stored secret {name} for `{app}` ({backend})."
            ));
            Ok(0)
        }
        _ => {
            let name = name.unwrap();
            if secret_remove(app, name)? {
                out_line(format_args!("Removed secret {name} for `{app}`."));
                Ok(0)
            } else {
                Err(user_error_message(format!(
                    "no secret `{name}` stored for `{app}` (see `ow secret list {app}`)"
                )))
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Secret scan                                                         */
/* ------------------------------------------------------------------ */

/// One scan finding. The message names the rule and never carries
/// the matched value: findings are safe to print in CI logs.
#[derive(Debug, Clone)]
pub(crate) struct Finding {
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) rule: &'static str,
    pub(crate) message: String,
}

const SCAN_SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    "dist",
    "build",
    ".next",
    "vendor",
];

/// Scan a file or folder for likely secrets. A `.ow` wrapper is
/// scanned through its embedded bundle (the base64 payload itself is
/// not text to scan); `.env` files are reported by key name only.
pub(crate) fn scan_path(path: &Path) -> Result<Vec<Finding>, String> {
    let mut findings = Vec::new();
    if path.is_file() {
        scan_file(path, &path.display().to_string(), &[], &mut findings)?;
    } else if path.is_dir() {
        let ignores = load_scan_ignores(path);
        scan_dir(path, path, &ignores, &mut findings)?;
    } else {
        return Err(user_error(
            "scan",
            &format!("{} does not exist", path.display()),
            "pass a file or a project folder",
        ));
    }
    findings.sort_by(|a, b| (&a.file, a.line, a.rule).cmp(&(&b.file, b.line, b.rule)));
    Ok(findings)
}

fn load_scan_ignores(root: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(root.join(".owignore-secrets")) else {
        return Vec::new();
    };
    text.lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

fn scan_ignored(relative: &str, ignores: &[String]) -> bool {
    ignores.iter().any(|pattern| {
        let pattern = pattern.trim_end_matches('/');
        relative == pattern
            || relative.starts_with(&format!("{pattern}/"))
            || pattern
                .strip_prefix("*.")
                .is_some_and(|ext| relative.ends_with(&format!(".{ext}")))
    })
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    ignores: &[String],
    findings: &mut Vec<Finding>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|error| format!("could not read {}: {error}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if scan_ignored(&relative, ignores) {
            continue;
        }
        if path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if SCAN_SKIP_DIRS.contains(&name.as_ref()) {
                continue;
            }
            scan_dir(root, &path, ignores, findings)?;
        } else if path.is_file() {
            scan_file(&path, &relative, ignores, findings)?;
        }
    }
    Ok(())
}

fn scan_file(
    path: &Path,
    display: &str,
    _ignores: &[String],
    findings: &mut Vec<Finding>,
) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name == ".owignore-secrets" || name == "certificate.json" {
        return Ok(());
    }
    let Ok(bytes) = fs::read(path) else {
        return Ok(());
    };
    if bytes.len() > 10_000_000 || bytes.contains(&0) {
        return Ok(());
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(());
    };
    if name == ".env" || (name.starts_with(".env.") && name != ".env.example") {
        let keys: Vec<&str> = text
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                line.split_once('=').map(|(key, _)| key.trim())
            })
            .collect();
        findings.push(Finding {
            file: display.to_owned(),
            line: 1,
            rule: "dotenv",
            message: format!(
                ".env file declares {} (values not shown); it is excluded from embedding, keep it out of version control and declare the names under [permissions] secrets instead",
                if keys.is_empty() {
                    "no keys".to_owned()
                } else {
                    keys.join(", ")
                }
            ),
        });
        return Ok(());
    }
    // A compiled wrapper: scan the embedded sources, not the base64.
    if name.ends_with(".ow") {
        if let Ok(Some(bundle)) = crate::embed::parse(&text) {
            for file in &bundle.files {
                if let Ok(source) = String::from_utf8(file.bytes.clone()) {
                    scan_text(&format!("{display}!{}", file.path), &source, findings);
                }
            }
            // The wrapper header itself (metadata) is still text.
            let header = text
                .split("# --- OpenWork embedded bundle")
                .next()
                .unwrap_or_default();
            scan_text(display, header, findings);
            return Ok(());
        }
    }
    scan_text(display, &text, findings);
    Ok(())
}

fn scan_text(file: &str, text: &str, findings: &mut Vec<Finding>) {
    for (index, line) in text.lines().enumerate() {
        if line.contains("ow:allow-secret") {
            continue;
        }
        for (rule, message) in scan_line(line) {
            findings.push(Finding {
                file: file.to_owned(),
                line: index + 1,
                rule,
                message,
            });
        }
    }
}

/// Rules for one line. Hand-written matchers, no regex crate: each
/// looks for a known token shape. Values are never returned.
fn scan_line(line: &str) -> Vec<(&'static str, String)> {
    let mut hits = Vec::new();
    let mut push = |rule: &'static str, what: &str| {
        hits.push((
            rule,
            format!("possible {what} (value redacted); move it to `ow secret set` and declare the name, or mark a false positive with `ow:allow-secret`"),
        ));
    };
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY-----") {
        push("private-key", "private key block");
    }
    if contains_token(line, &["AKIA", "ASIA"], 16, is_upper_alnum) {
        push("aws-access-key", "AWS access key id");
    }
    if contains_token(
        line,
        &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"],
        20,
        is_alnum,
    ) || contains_token(line, &["github_pat_"], 20, is_alnum_underscore)
    {
        push("github-token", "GitHub token");
    }
    if contains_token(
        line,
        &["sk-proj-", "sk-ant-", "sk-"],
        20,
        is_alnum_dash_underscore,
    ) {
        push("api-key", "API key (sk-...)");
    }
    if contains_token(
        line,
        &["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"],
        10,
        is_alnum_dash,
    ) {
        push("slack-token", "Slack token");
    }
    if contains_token(line, &["AIza"], 35, is_alnum_dash_underscore) {
        push("google-api-key", "Google API key");
    }
    if looks_like_jwt(line) {
        push("jwt", "JSON Web Token");
    }
    if url_has_password(line) {
        push("url-password", "password inside a URL");
    }
    if hits.is_empty() {
        if let Some(key) = generic_secret_assignment(line) {
            hits.push((
                "generic-secret",
                format!(
                    "possible hard-coded secret assigned to `{key}` (value redacted); move it to `ow secret set` and declare the name, or mark a false positive with `ow:allow-secret`"
                ),
            ));
        }
    }
    hits
}

fn is_upper_alnum(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}
fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}
fn is_alnum_underscore(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
fn is_alnum_dash(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}
fn is_alnum_dash_underscore(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// True when `line` holds one of `prefixes` followed by at least
/// `min_tail` characters accepted by `tail_ok`. The prefix must not
/// be glued to a longer identifier on the left.
fn contains_token(
    line: &str,
    prefixes: &[&str],
    min_tail: usize,
    tail_ok: fn(char) -> bool,
) -> bool {
    for prefix in prefixes {
        let mut search = line;
        while let Some(position) = search.find(prefix) {
            let before_ok = search[..position]
                .chars()
                .next_back()
                .map_or(true, |c| !c.is_ascii_alphanumeric() && c != '_');
            let tail = &search[position + prefix.len()..];
            let tail_len = tail.chars().take_while(|c| tail_ok(*c)).count();
            if before_ok && tail_len >= min_tail {
                return true;
            }
            search = &search[position + prefix.len()..];
        }
    }
    false
}

fn looks_like_jwt(line: &str) -> bool {
    // eyJ<header>.eyJ<payload>.<signature>, base64url segments.
    let Some(start) = line.find("eyJ") else {
        return false;
    };
    let token: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts[1].starts_with("eyJ")
        && parts.iter().all(|part| part.len() >= 10)
}

fn url_has_password(line: &str) -> bool {
    for scheme in [
        "https://",
        "http://",
        "postgres://",
        "mysql://",
        "redis://",
        "amqp://",
    ] {
        let mut search = line;
        while let Some(position) = search.find(scheme) {
            let rest = &search[position + scheme.len()..];
            let authority: String = rest
                .chars()
                .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '/' | '`'))
                .collect();
            if let Some((userinfo, _host)) = authority.rsplit_once('@') {
                if let Some((user, password)) = userinfo.split_once(':') {
                    if !user.is_empty() && password.len() >= 4 && !is_placeholder(password) {
                        return true;
                    }
                }
            }
            search = &search[position + scheme.len()..];
        }
    }
    false
}

fn is_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [
        "example",
        "changeme",
        "change-me",
        "your-",
        "your_",
        "placeholder",
        "xxxx",
        "test",
        "dummy",
        "sample",
        "redacted",
        "password",
        "secret",
        "null",
        "none",
        "true",
        "false",
        "<",
        "${",
        "{{",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
        || value.chars().all(|c| c == 'x' || c == '*' || c == '.')
}

/// `password = "..."`, `api_key: "..."` and friends with a value
/// that looks like a real secret: long enough and not a placeholder,
/// an environment lookup or a variable reference.
fn generic_secret_assignment(line: &str) -> Option<String> {
    const KEYS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "api-key",
        "access_token",
        "auth_token",
        "private_key",
        "client_secret",
    ];
    let lower = line.to_ascii_lowercase();
    for key in KEYS {
        let mut search = lower.as_str();
        let mut offset = 0usize;
        while let Some(position) = search.find(key) {
            let at = offset + position;
            let after = &line[at + key.len()..];
            let after = after.trim_start_matches(['"', '\'', ' ', '\t']);
            if let Some(rest) = after.strip_prefix('=').or_else(|| after.strip_prefix(':')) {
                let rest = rest.trim_start();
                // References and lookups are the right pattern.
                let lowered = rest.to_ascii_lowercase();
                if lowered.starts_with("env(")
                    || lowered.starts_with("secret(")
                    || lowered.starts_with("os.environ")
                    || lowered.starts_with("process.env")
                    || lowered.starts_with("getenv")
                    || lowered.starts_with("std::env")
                {
                    return None;
                }
                let value: String = rest
                    .trim_start_matches(['"', '\''])
                    .chars()
                    .take_while(|c| {
                        !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | ';' | ')')
                    })
                    .collect();
                if value.len() >= 12
                    && !is_placeholder(&value)
                    && value.chars().any(|c| c.is_ascii_digit())
                    && value.chars().any(|c| c.is_ascii_alphabetic())
                {
                    return Some(key.to_string());
                }
            }
            offset = at + key.len();
            search = &lower[offset..];
        }
    }
    None
}

pub(crate) fn print_findings(findings: &[Finding], json: bool) {
    if json {
        let items: Vec<String> = findings
            .iter()
            .map(|finding| {
                format!(
                    "{{\"file\":\"{}\",\"line\":{},\"rule\":\"{}\",\"message\":\"{}\"}}",
                    json_escape(&finding.file),
                    finding.line,
                    finding.rule,
                    json_escape(&finding.message)
                )
            })
            .collect();
        out_line(format_args!("[{}]", items.join(",")));
    } else {
        for finding in findings {
            note(format_args!(
                "ow: {}:{}: [{}] {}",
                finding.file, finding.line, finding.rule, finding.message
            ));
        }
    }
}

/// `ow scan [path] [--json]`. Exit 1 when anything is found, so CI
/// can gate on it; values are always redacted.
pub(crate) fn scan_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--json" => return Err("`--json` is given more than once: keep one copy".to_owned()),
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "scan",
                    &format!("unknown option `{flag}` for `scan`"),
                    "known options are --json. Run `ow scan --help`",
                ));
            }
            other => {
                if path.is_some() {
                    return Err(user_error(
                        "scan",
                        "scan takes one file or folder",
                        "pass one path, or none for the current folder",
                    ));
                }
                path = Some(other.to_owned());
            }
        }
    }
    let path = path.unwrap_or_else(|| ".".to_owned());
    let findings = scan_path(Path::new(&path))?;
    print_findings(&findings, json);
    if findings.is_empty() {
        if !json {
            out_line(format_args!("No likely secrets found in {path}."));
        }
        Ok(0)
    } else {
        if !json {
            note(format_args!(
                "ow: {} likely secret(s) found; values are redacted above",
                findings.len()
            ));
        }
        Ok(1)
    }
}

/// Environment variables a child process always keeps, manifest or
/// not: without these most runtimes cannot start at all. They carry
/// no app secrets in normal use, and the docs list them.
const ESSENTIAL_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SHELL",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "SystemRoot",
    "WINDIR",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "COMSPEC",
    "PATHEXT",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
];

/// Prepare this process's environment for a non-`.ow` app: drop
/// every variable the manifest did not declare (essentials aside),
/// then inject the declared secrets. Child processes inherit the
/// result, so `env` declarations are enforced for inheritance even
/// though file and network access cannot be. Mutating our own
/// environment is safe here: one `ow run` runs one app, and watch
/// mode reruns the same app with the same manifest.
pub(crate) fn prepare_child_env(permissions: &Permissions, secrets: &[(String, String)]) {
    if !permissions.env.iter().any(|name| name == "*") {
        let remove: Vec<String> = std::env::vars_os()
            .filter_map(|(key, _)| key.into_string().ok())
            .filter(|key| {
                !ESSENTIAL_ENV.contains(&key.as_str())
                    && key != "OW_DATA_DIR"
                    && !key.starts_with("OW_ARG_")
                    && !permissions.env.iter().any(|name| name == key)
                    && !secrets.iter().any(|(name, _)| name == key)
            })
            .collect();
        for key in remove {
            std::env::remove_var(key);
        }
    }
    for (name, value) in secrets {
        std::env::set_var(name, value);
    }
}

/// The permissions recorded in a wrapper, if it declares any.
pub(crate) fn wrapper_permissions(source: &str) -> Result<Option<Permissions>, String> {
    for line in source.lines() {
        if let Some(json) = crate::parse_let(line.trim(), "permissions") {
            return permissions_from_json(&json).map(Some);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_parses_permissions_and_ignores_other_sections() {
        let text = "kind = \"gui\"\n\n[permissions]\nread = [\"data/**\", # comment\n  \"assets/**\"]\nwrite = [\"out/**\"]\nenv = [\"HOME\"]\nnet = [\"api.example.com\"]\nsecrets = [\"API_KEY\"]\nrun = [\"git\"]\n";
        let permissions = parse_manifest(text, "openwork.toml").unwrap().unwrap();
        assert_eq!(permissions.read, vec!["data/**", "assets/**"]);
        assert_eq!(permissions.secrets, vec!["API_KEY"]);
        assert_eq!(
            permissions.run,
            RunPermission::Commands(vec!["git".to_owned()])
        );
        assert!(parse_manifest("kind = \"cli\"\n", "x").unwrap().is_none());
        assert!(parse_manifest("[permissions]\nbogus = []\n", "x").is_err());
        assert!(parse_manifest("[permissions]\nsecrets = [\"not a name\"]\n", "x").is_err());
        // JSON round trip, as recorded in a wrapper.
        let json = permissions_to_json(&permissions);
        assert_eq!(permissions_from_json(&json).unwrap(), permissions);
    }

    #[test]
    fn scan_finds_known_shapes_and_redacts_values() {
        let text = concat!(
            "let a = \"ghp_0123456789abcdefghij0123456789\"\n",
            "key = \"AKIAIOSFODNN7EXAMPLE\"\n",
            "-----BEGIN RSA PRIVATE KEY-----\n",
            "let b = \"sk-proj-0123456789abcdefghij0123\"\n",
            "password = \"hunter2hunter2\"\n",
            "let ok = secret(\"API_KEY\")\n",
            "let example = \"ghp_0123456789abcdefghij0123456789\" # ow:allow-secret\n",
            "password = \"changeme123456\"\n",
        );
        let mut findings = Vec::new();
        scan_text("app.ow", text, &mut findings);
        let rules: Vec<&str> = findings.iter().map(|f| f.rule).collect();
        assert_eq!(
            rules,
            vec![
                "github-token",
                "aws-access-key",
                "private-key",
                "api-key",
                "generic-secret"
            ]
        );
        for finding in &findings {
            assert!(!finding.message.contains("ghp_0123"), "{}", finding.message);
            assert!(!finding.message.contains("hunter2"), "{}", finding.message);
            assert!(!finding.message.contains("AKIA"), "{}", finding.message);
        }
        assert_eq!(findings[0].line, 1);
    }

    #[test]
    fn scan_reports_dotenv_keys_without_values() {
        let dir = std::env::temp_dir().join("openwork-scan-dotenv-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".env"), "API_KEY=supersecretvalue1\nDEBUG=1\n").unwrap();
        fs::write(
            dir.join("main.py"),
            "import os\nprint(os.environ['API_KEY'])\n",
        )
        .unwrap();
        let findings = scan_path(&dir).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule, "dotenv");
        assert!(findings[0].message.contains("API_KEY"));
        assert!(!findings[0].message.contains("supersecretvalue1"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_vault_round_trip_with_private_permissions() {
        let dir = std::env::temp_dir().join("openwork-vault-test");
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("OW_HOME", &dir);
        std::env::set_var("OW_SECRET_BACKEND", "file");
        assert_eq!(secret_set("demo", "API_KEY", "value-123").unwrap(), "file");
        assert_eq!(secret_get("demo", "API_KEY").as_deref(), Some("value-123"));
        assert_eq!(secret_names("demo"), vec!["API_KEY"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(file_vault_path("demo"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(secret_remove("demo", "API_KEY").unwrap());
        assert!(secret_get("demo", "API_KEY").is_none());
        assert!(!secret_remove("demo", "API_KEY").unwrap());
        std::env::remove_var("OW_HOME");
        std::env::remove_var("OW_SECRET_BACKEND");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn consent_hash_changes_with_permissions() {
        let one = Permissions {
            read: vec!["data/**".to_owned()],
            ..Permissions::default()
        };
        let two = Permissions {
            read: vec!["**".to_owned()],
            ..Permissions::default()
        };
        assert_ne!(consent_hash("wrapper", &one), consent_hash("wrapper", &two));
        assert_ne!(consent_hash("wrapper", &one), consent_hash("edited", &one));
    }
}
