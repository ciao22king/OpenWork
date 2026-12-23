//! Platform commands, roadmap phases 8-12: local registry, sync bundles,
//! policy checks, plugin listing, stability report and payments status.
//!
//! Honesty rules, same as the rest of the runner:
//! - The registry is a *local* directory with a JSONL index. There is no
//!   hosted registry, no account and no network call in this module.
//!   Publishing enforces size limits, identical re-publishes are a
//!   no-op, conflicting duplicates need `--force`, and
//!   `ow registry verify` re-hashes every package against the index.
//! - Sync bundles are plain file copies plus a manifest of SHA-256
//!   hashes (v1 bundles with FNV-1a hashes still import). A hash in a
//!   manifest detects corruption and tampering *relative to that
//!   manifest*; it is not a signature and proves nothing about who
//!   produced the bundle. Size, count and depth limits are enforced on
//!   export, verify and import, and symlinks are never followed into
//!   or out of a bundle.
//! - Plugins are listed from their manifests, never executed here.
//! - Payments are not active: no provider, no charges, no accounts.
//!   `payments_command` says so instead of pretending otherwise.
//!
//! Zero dependencies, MSRV 1.75. SHA-256 comes from
//! `crate::certificate::digest`, the runner's existing implementation.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Platform API level reported by `stability_command`. Bump only when a
/// format below changes incompatibly.
pub(crate) const PLATFORM_API_LEVEL: u32 = 1;
pub(crate) const REGISTRY_INDEX_FORMAT: u32 = 1;
pub(crate) const SYNC_MANIFEST_FORMAT: u32 = 2;
pub(crate) const POLICY_FORMAT: u32 = 1;
pub(crate) const PLUGIN_MANIFEST_FORMAT: u32 = 1;
pub(crate) const MSRV: &str = "1.75";

const REGISTRY_INDEX_FILE: &str = "index.jsonl";
const REGISTRY_PACKAGES_DIR: &str = "packages";
const SYNC_MANIFEST_FILE: &str = "ow-sync-manifest.txt";
const PLUGIN_MANIFEST_FILE: &str = "plugin.toml";

/// Hardening limits. They are generous for real `.ow` apps and app
/// data (the embedded-bundle caps are 10 MB per file / 32 MB total),
/// and exist so a corrupt index, a hostile manifest or an accidental
/// huge tree fails with a clear message instead of unbounded reads,
/// writes or recursion.
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_REGISTRY_ENTRIES: usize = 10_000;
const MAX_REGISTRY_INDEX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REGISTRY_LINE_CHARS: usize = 8192;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_SYNC_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SYNC_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SYNC_ENTRIES: usize = 20_000;
const MAX_SYNC_FILES: usize = 10_000;
const MAX_SYNC_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SYNC_DEPTH: usize = 32;
const MAX_SYNC_PATH_CHARS: usize = 1024;

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

/// FNV-1a 64-bit hash. Integrity check against accidental corruption only;
/// it is not cryptographic and must never be presented as a signature.
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fnv_hex(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a64(bytes))
}

/// SHA-256 hex, from the runner's existing implementation.
fn sha256_hex(bytes: &[u8]) -> String {
    crate::certificate::hex(&crate::certificate::digest(bytes))
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Extract a string field from one flat JSON object line. This is a
/// deliberately small reader for index lines this module writes (and
/// hand edits of them), not a general JSON parser: it finds `"key"`,
/// then the following `:` and string value, honouring backslash escapes.
fn json_string_field(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut search_from = 0usize;
    loop {
        let found = line[search_from..].find(&needle)? + search_from;
        let rest = line[found + needle.len()..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let value = after_colon.trim_start().strip_prefix('"')?;
            let mut out = String::new();
            let mut chars = value.chars();
            loop {
                match chars.next()? {
                    '"' => return Some(out),
                    '\\' => match chars.next()? {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'u' => {
                            let hex: String = chars.by_ref().take(4).collect();
                            let code = u32::from_str_radix(&hex, 16).ok()?;
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return None,
                    },
                    c => out.push(c),
                }
            }
        }
        search_from = found + needle.len();
    }
}

/// Extract an unsigned integer field from one flat JSON object line.
fn json_u64_field(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let found = line.find(&needle)? + needle.len();
    let rest = line[found..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn is_help(arg: &str) -> bool {
    matches!(arg, "help" | "--help" | "-h")
}

/// Minimal flag parser shared by the commands below. Supports
/// `--flag value`, `--flag=value`, boolean `--flag` and a `--` terminator.
/// Unknown flags are an error, never silently ignored.
struct Parsed {
    positionals: Vec<String>,
    values: Vec<(String, String)>,
    switches: BTreeSet<String>,
}

impl Parsed {
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn has(&self, name: &str) -> bool {
        self.switches.contains(name)
    }
}

fn parse_args(
    args: &[String],
    value_flags: &[&str],
    switch_flags: &[&str],
    usage: &str,
) -> Result<Parsed, String> {
    let mut parsed = Parsed {
        positionals: Vec::new(),
        values: Vec::new(),
        switches: BTreeSet::new(),
    };
    let mut only_positional = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if only_positional || !arg.starts_with("--") || arg == "--" {
            if arg == "--" && !only_positional {
                only_positional = true;
            } else {
                parsed.positionals.push(arg.clone());
            }
            continue;
        }
        let body = &arg[2..];
        let (name, inline) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (body, None),
        };
        if value_flags.contains(&name) {
            let value = match inline {
                Some(value) => value,
                None => iter
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("--{name} needs a value\n{usage}"))?,
            };
            parsed.values.push((name.to_owned(), value));
        } else if switch_flags.contains(&name) {
            if inline.is_some() {
                return Err(format!("--{name} does not take a value\n{usage}"));
            }
            parsed.switches.insert(name.to_owned());
        } else {
            return Err(format!("unknown option --{name}\n{usage}"));
        }
    }
    Ok(parsed)
}

/// Names and versions end up in file names, so keep them to a safe set:
/// no path separators, no `..`, no leading dot or dash.
fn validate_token(value: &str, what: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && !value.starts_with(['.', '-'])
        && !value.contains("..")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "invalid {what} `{value}`: use letters, digits, `-`, `_` and `.` (no leading `.` or `-`, no `..`)"
        ))
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Read a regular file with a size cap checked from metadata first,
/// so an oversized file is refused before it is loaded. Symlinks are
/// refused: registry and sync paths must name real files, never a
/// link out of the tree.
fn read_file_limited(path: &Path, max_bytes: u64, what: &str) -> Result<Vec<u8>, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!(
            "{} is a symlink; refusing to follow it for {what}",
            path.display()
        ));
    }
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if metadata.len() > max_bytes {
        return Err(format!(
            "{} is {} bytes, more than the {max_bytes} byte limit for {what}",
            path.display(),
            metadata.len()
        ));
    }
    let bytes = read_file(path)?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "{} grew past the {max_bytes} byte limit for {what} while reading",
            path.display()
        ));
    }
    Ok(bytes)
}

/// Write via a temporary sibling and rename, so a crash cannot leave
/// a half-written index or package. Refuses to write through a
/// symlink at the destination.
fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "{} is a symlink; refusing to write through it",
                path.display()
            ));
        }
        if metadata.is_dir() {
            return Err(format!("{} is a directory", path.display()));
        }
    }
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&temporary, bytes)
        .map_err(|e| format!("cannot write {}: {e}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("cannot write {}: {e}", path.display())
    })
}

/// True when `path` exists and is a symlink (never followed).
fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

/// Canonical form of a path that may not exist yet: canonicalize the
/// deepest existing ancestor, then re-append the rest. Used to refuse
/// nested source/bundle/destination directories.
fn canonical_lenient(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut existing = absolute.as_path();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(canonical) = fs::canonicalize(existing) {
            let mut out = canonical;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                existing = parent;
            }
            _ => return absolute,
        }
    }
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let a = canonical_lenient(a);
    let b = canonical_lenient(b);
    a == b || a.starts_with(&b) || b.starts_with(&a)
}

fn create_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Phase 8: local registry (publish / index / search / list / verify)
// ---------------------------------------------------------------------------

const REGISTRY_USAGE: &str = "usage:
  ow registry publish <app.ow> --registry <dir> [--name <name>] [--version <x.y.z>] [--description <text>] [--force]
  ow registry search <query> --registry <dir> [--json]
  ow registry list --registry <dir> [--json]
  ow registry index --registry <dir>
  ow registry verify --registry <dir> [--json]
The registry is a local directory: packages/ holds the .ow files and
index.jsonl holds one JSON object per published version, with size,
FNV-1a and SHA-256 hashes. Publishing the identical name+version+
content again is a no-op; different content under the same
name+version is a conflict and needs --force. verify re-hashes every
package against the index. No network, no account. --dir is accepted
as an alias for --registry.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegistryEntry {
    pub(crate) name: String,
    pub(crate) version: String,
    /// Path relative to the registry directory, forward slashes.
    /// Always `packages/<name>-<version>.ow`; anything else in an
    /// index is rejected rather than followed.
    pub(crate) file: String,
    pub(crate) size: u64,
    /// FNV-1a 64 hex of the file contents (legacy corruption check).
    pub(crate) hash: String,
    /// SHA-256 hex of the file contents. Empty only in index lines
    /// written before this field existed; verify falls back to the
    /// FNV-1a hash for those and says so.
    pub(crate) sha256: String,
    pub(crate) description: String,
}

impl RegistryEntry {
    fn expected_file(name: &str, version: &str) -> String {
        format!("{REGISTRY_PACKAGES_DIR}/{name}-{version}.ow")
    }

    fn to_json_line(&self) -> String {
        format!(
            "{{\"name\":\"{}\",\"version\":\"{}\",\"file\":\"{}\",\"size\":{},\"fnv1a64\":\"{}\",\"sha256\":\"{}\",\"description\":\"{}\"}}",
            json_escape(&self.name),
            json_escape(&self.version),
            json_escape(&self.file),
            self.size,
            self.hash,
            self.sha256,
            json_escape(&self.description),
        )
    }

    fn from_json_line(line: &str) -> Option<Self> {
        Some(Self {
            name: json_string_field(line, "name")?,
            version: json_string_field(line, "version")?,
            file: json_string_field(line, "file")?,
            size: json_u64_field(line, "size").unwrap_or(0),
            hash: json_string_field(line, "fnv1a64").unwrap_or_default(),
            sha256: json_string_field(line, "sha256").unwrap_or_default(),
            description: json_string_field(line, "description").unwrap_or_default(),
        })
    }

    /// Structural validation for an index entry: safe name/version,
    /// canonical package path, plausible size and hash shapes. An
    /// entry failing this is never searched, listed or verified
    /// against a path outside `packages/`.
    fn validate(&self) -> Result<(), String> {
        validate_token(&self.name, "package name")?;
        validate_token(&self.version, "version")?;
        if self.file != Self::expected_file(&self.name, &self.version) {
            return Err(format!(
                "file `{}` is not the canonical `{}`",
                self.file,
                Self::expected_file(&self.name, &self.version)
            ));
        }
        if self.size > MAX_PACKAGE_BYTES {
            return Err(format!(
                "size {} is more than the {MAX_PACKAGE_BYTES} byte package limit",
                self.size
            ));
        }
        if !is_hex(&self.hash, 16) {
            return Err("fnv1a64 is not a 16-digit hex hash".to_owned());
        }
        if !self.sha256.is_empty() && !is_hex(&self.sha256, 64) {
            return Err("sha256 is not a 64-digit hex hash".to_owned());
        }
        validate_description(&self.description)?;
        Ok(())
    }
}

fn validate_description(description: &str) -> Result<(), String> {
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "description is longer than {MAX_DESCRIPTION_CHARS} characters"
        ));
    }
    if description.chars().any(char::is_control) {
        return Err("description contains control characters".to_owned());
    }
    Ok(())
}

fn registry_index_path(dir: &Path) -> PathBuf {
    dir.join(REGISTRY_INDEX_FILE)
}

fn read_registry_index(dir: &Path) -> Result<Vec<RegistryEntry>, String> {
    let index = registry_index_path(dir);
    if !index.exists() {
        return Ok(Vec::new());
    }
    let bytes = read_file_limited(&index, MAX_REGISTRY_INDEX_BYTES, "a registry index")?;
    let text =
        String::from_utf8(bytes).map_err(|_| format!("{} is not valid UTF-8", index.display()))?;
    let mut entries = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let invalid = |why: String| {
            format!(
                "{} line {} is not a valid registry entry ({why}); fix it or rebuild with `ow registry index --registry {}`",
                index.display(),
                number + 1,
                dir.display()
            )
        };
        if line.chars().count() > MAX_REGISTRY_LINE_CHARS {
            return Err(invalid(format!(
                "longer than {MAX_REGISTRY_LINE_CHARS} characters"
            )));
        }
        let entry = RegistryEntry::from_json_line(line)
            .ok_or_else(|| invalid("missing name, version or file".to_owned()))?;
        entry.validate().map_err(invalid)?;
        if !seen.insert((entry.name.clone(), entry.version.clone())) {
            return Err(invalid(format!(
                "duplicate {} {}",
                entry.name, entry.version
            )));
        }
        entries.push(entry);
        if entries.len() > MAX_REGISTRY_ENTRIES {
            return Err(format!(
                "{} lists more than {MAX_REGISTRY_ENTRIES} packages; refusing to read it",
                index.display()
            ));
        }
    }
    Ok(entries)
}

fn write_registry_index(dir: &Path, entries: &[RegistryEntry]) -> Result<(), String> {
    let mut sorted: Vec<&RegistryEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    let mut text = String::new();
    for entry in sorted {
        text.push_str(&entry.to_json_line());
        text.push('\n');
    }
    let index = registry_index_path(dir);
    write_file_atomic(&index, text.as_bytes())
}

/// Publish one app. Returns the entry and whether it was already
/// published identically (a no-op: same name, version, content and
/// description). Different content or description under an existing
/// name+version is a conflict and needs `force`.
fn registry_publish(
    app_path: &Path,
    dir: &Path,
    name: &str,
    version: &str,
    description: &str,
    force: bool,
) -> Result<(RegistryEntry, bool), String> {
    validate_token(name, "package name")?;
    validate_token(version, "version")?;
    validate_description(description)?;
    let is_ow = app_path
        .extension()
        .map(|ext| ext.eq_ignore_ascii_case("ow"))
        .unwrap_or(false);
    if !is_ow {
        return Err(format!(
            "{} is not a `.ow` file; the registry only publishes .ow apps",
            app_path.display()
        ));
    }
    let bytes = read_file_limited(app_path, MAX_PACKAGE_BYTES, "a registry package")?;
    let entry = RegistryEntry {
        name: name.to_owned(),
        version: version.to_owned(),
        file: RegistryEntry::expected_file(name, version),
        size: bytes.len() as u64,
        hash: fnv_hex(&bytes),
        sha256: sha256_hex(&bytes),
        description: description.to_owned(),
    };
    let packages = dir.join(REGISTRY_PACKAGES_DIR);
    if is_symlink(&packages) {
        return Err(format!(
            "{} is a symlink; refusing to publish through it",
            packages.display()
        ));
    }
    create_dir(&packages)?;
    let destination = packages.join(format!("{name}-{version}.ow"));
    let mut entries = read_registry_index(dir)?;
    let existing = entries
        .iter()
        .find(|old| old.name == name && old.version == version)
        .cloned();
    // What is on disk right now, if anything: a package file with no
    // index entry (crashed publish, hand copy) is adopted when it is
    // identical and treated as a conflict when it differs.
    let on_disk = if destination.exists() {
        Some(read_file_limited(
            &destination,
            MAX_PACKAGE_BYTES,
            "a registry package",
        )?)
    } else {
        None
    };
    let identical = on_disk.as_deref() == Some(bytes.as_slice())
        && existing
            .as_ref()
            .map_or(true, |old| old.description == description);
    if identical && existing.is_some() {
        return Ok((entry, true));
    }
    if (existing.is_some() || on_disk.is_some()) && !identical && !force {
        return Err(format!(
            "{name} {version} is already published in {} with different content or description; bump --version or pass --force to replace it",
            dir.display()
        ));
    }
    if on_disk.as_deref() != Some(bytes.as_slice()) {
        write_file_atomic(&destination, &bytes)?;
    }
    entries.retain(|old| !(old.name == name && old.version == version));
    entries.push(entry.clone());
    if entries.len() > MAX_REGISTRY_ENTRIES {
        return Err(format!(
            "registry {} would list more than {MAX_REGISTRY_ENTRIES} packages; refusing to publish",
            dir.display()
        ));
    }
    write_registry_index(dir, &entries)?;
    Ok((entry, false))
}

/// Rebuild `index.jsonl` from `packages/<name>-<version>.ow` files.
/// Descriptions are preserved from the old index when name+version
/// match; files whose name does not parse, symlinks, oversized files
/// and case-insensitive name collisions are reported, not silently
/// dropped or followed.
fn registry_reindex(dir: &Path) -> Result<(Vec<RegistryEntry>, Vec<String>), String> {
    let packages = dir.join(REGISTRY_PACKAGES_DIR);
    if is_symlink(&packages) {
        return Err(format!(
            "{} is a symlink; refusing to index through it",
            packages.display()
        ));
    }
    if !packages.is_dir() {
        return Err(format!(
            "no packages directory at {}; publish something first",
            packages.display()
        ));
    }
    let old = read_registry_index(dir).unwrap_or_default();
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for item in
        fs::read_dir(&packages).map_err(|e| format!("cannot list {}: {e}", packages.display()))?
    {
        let item = item.map_err(|e| format!("cannot list {}: {e}", packages.display()))?;
        names.push(item.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    if names.len() > MAX_REGISTRY_ENTRIES {
        return Err(format!(
            "{} holds more than {MAX_REGISTRY_ENTRIES} files; refusing to index it",
            packages.display()
        ));
    }
    let mut seen_folded: BTreeSet<String> = BTreeSet::new();
    for file_name in names {
        let path = packages.join(&file_name);
        if is_symlink(&path) {
            skipped.push(format!("{file_name}: symlink, not followed"));
            continue;
        }
        if !path.is_file() {
            skipped.push(format!("{file_name}: not a regular file"));
            continue;
        }
        if !seen_folded.insert(file_name.to_lowercase()) {
            skipped.push(format!(
                "{file_name}: collides with another package name on case-insensitive filesystems"
            ));
            continue;
        }
        let stem = file_name.strip_suffix(".ow");
        // Split at the last '-' that starts a version-like suffix.
        let parsed = stem.and_then(|stem| {
            let (name, version) = stem.rsplit_once('-')?;
            if validate_token(name, "package name").is_ok()
                && validate_token(version, "version").is_ok()
                && version.chars().next().is_some_and(|c| c.is_ascii_digit())
            {
                Some((name.to_owned(), version.to_owned()))
            } else {
                None
            }
        });
        match parsed {
            Some((name, version)) => {
                let bytes = match read_file_limited(&path, MAX_PACKAGE_BYTES, "a registry package")
                {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        skipped.push(format!("{file_name}: {error}"));
                        continue;
                    }
                };
                let description = old
                    .iter()
                    .find(|entry| entry.name == name && entry.version == version)
                    .map(|entry| entry.description.clone())
                    .unwrap_or_default();
                entries.push(RegistryEntry {
                    name,
                    version,
                    file: format!("{REGISTRY_PACKAGES_DIR}/{file_name}"),
                    size: bytes.len() as u64,
                    hash: fnv_hex(&bytes),
                    sha256: sha256_hex(&bytes),
                    description,
                });
            }
            None => skipped.push(format!("{file_name}: expected <name>-<version>.ow")),
        }
    }
    write_registry_index(dir, &entries)?;
    Ok((entries, skipped))
}

/// Problems found re-hashing every indexed package, plus orphan
/// package files the index does not mention. An empty list means the
/// registry matches its index. Hashes prove the files match the
/// index, not who published them.
fn registry_verify(dir: &Path) -> Result<Vec<String>, String> {
    if !dir.is_dir() {
        return Err(format!(
            "registry directory {} does not exist; publish into it first",
            dir.display()
        ));
    }
    let entries = read_registry_index(dir)?;
    let mut problems = Vec::new();
    for entry in &entries {
        let path = dir.join(&entry.file);
        if is_symlink(&path) {
            problems.push(format!("{}: package file is a symlink", entry.file));
            continue;
        }
        let bytes = match read_file_limited(&path, MAX_PACKAGE_BYTES, "a registry package") {
            Ok(bytes) => bytes,
            Err(error) => {
                problems.push(format!("{}: {error}", entry.file));
                continue;
            }
        };
        if bytes.len() as u64 != entry.size {
            problems.push(format!(
                "{}: size {} does not match index {}",
                entry.file,
                bytes.len(),
                entry.size
            ));
        } else if !entry.sha256.is_empty() && sha256_hex(&bytes) != entry.sha256 {
            problems.push(format!(
                "{}: content does not match index sha256",
                entry.file
            ));
        } else if fnv_hex(&bytes) != entry.hash {
            problems.push(format!(
                "{}: content does not match index fnv1a64{}",
                entry.file,
                if entry.sha256.is_empty() {
                    " (legacy entry without sha256; reindex to upgrade)"
                } else {
                    ""
                }
            ));
        }
    }
    // Orphans: package files no index entry mentions.
    let packages = dir.join(REGISTRY_PACKAGES_DIR);
    if packages.is_dir() && !is_symlink(&packages) {
        let indexed: BTreeSet<&str> = entries.iter().map(|entry| entry.file.as_str()).collect();
        let mut names: Vec<String> = Vec::new();
        if let Ok(items) = fs::read_dir(&packages) {
            for item in items.flatten() {
                names.push(item.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        for name in names {
            let rel = format!("{REGISTRY_PACKAGES_DIR}/{name}");
            if !indexed.contains(rel.as_str()) {
                problems.push(format!(
                    "{rel}: package file is not in the index (run `ow registry index` to rebuild)"
                ));
            }
        }
    }
    Ok(problems)
}

fn print_registry_entries(entries: &[RegistryEntry], json: bool) {
    for entry in entries {
        if json {
            println!("{}", entry.to_json_line());
        } else if entry.description.is_empty() {
            println!(
                "{} {} ({} bytes, {})",
                entry.name, entry.version, entry.size, entry.file
            );
        } else {
            println!(
                "{} {} - {} ({} bytes, {})",
                entry.name, entry.version, entry.description, entry.size, entry.file
            );
        }
    }
}

fn registry_dir(parsed: &Parsed) -> Result<PathBuf, String> {
    match parsed.value("registry").or_else(|| parsed.value("dir")) {
        Some(dir) if !dir.trim().is_empty() => Ok(PathBuf::from(dir)),
        _ => Err(format!(
            "choose the registry directory with --registry <dir>\n{REGISTRY_USAGE}"
        )),
    }
}

pub(crate) fn registry_command(args: &[String]) -> Result<i32, String> {
    let Some((sub, rest)) = args.split_first() else {
        println!("{REGISTRY_USAGE}");
        return Ok(0);
    };
    if is_help(sub) {
        println!("{REGISTRY_USAGE}");
        return Ok(0);
    }
    match sub.as_str() {
        "publish" => {
            let parsed = parse_args(
                rest,
                &["registry", "dir", "name", "version", "description"],
                &["force"],
                REGISTRY_USAGE,
            )?;
            let [app] = parsed.positionals.as_slice() else {
                return Err(format!(
                    "publish needs exactly one .ow file\n{REGISTRY_USAGE}"
                ));
            };
            let dir = registry_dir(&parsed)?;
            let app_path = Path::new(app);
            let default_name = app_path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = parsed.value("name").unwrap_or(&default_name);
            // No version is invented silently: the default is printed in
            // the result so the publisher sees exactly what was recorded.
            let version = parsed.value("version").unwrap_or("0.1.0");
            let description = parsed.value("description").unwrap_or("");
            let (entry, already) = registry_publish(
                app_path,
                &dir,
                name,
                version,
                description,
                parsed.has("force"),
            )?;
            if already {
                println!(
                    "{} {} is already published in {} with identical content; nothing changed",
                    entry.name,
                    entry.version,
                    dir.display()
                );
            } else {
                println!(
                    "published {} {} to {} ({} bytes, sha256 {})",
                    entry.name,
                    entry.version,
                    dir.join(&entry.file).display(),
                    entry.size,
                    entry.sha256
                );
                println!("index: {}", registry_index_path(&dir).display());
            }
            Ok(0)
        }
        "search" | "list" => {
            let parsed = parse_args(rest, &["registry", "dir"], &["json"], REGISTRY_USAGE)?;
            let dir = registry_dir(&parsed)?;
            if !dir.is_dir() {
                return Err(format!(
                    "registry directory {} does not exist; publish into it first",
                    dir.display()
                ));
            }
            let entries = read_registry_index(&dir)?;
            let query = if sub == "search" {
                let [query] = parsed.positionals.as_slice() else {
                    return Err(format!("search needs one query\n{REGISTRY_USAGE}"));
                };
                query.to_lowercase()
            } else {
                if !parsed.positionals.is_empty() {
                    return Err(format!("list takes no arguments\n{REGISTRY_USAGE}"));
                }
                String::new()
            };
            let matches: Vec<RegistryEntry> = entries
                .into_iter()
                .filter(|entry| {
                    query.is_empty()
                        || entry.name.to_lowercase().contains(&query)
                        || entry.description.to_lowercase().contains(&query)
                })
                .collect();
            if matches.is_empty() {
                if parsed.has("json") {
                    // Empty result set: print nothing, like grep.
                } else if sub == "search" {
                    println!("no packages match `{query}` in {}", dir.display());
                } else {
                    println!("registry {} is empty", dir.display());
                }
            } else {
                print_registry_entries(&matches, parsed.has("json"));
            }
            Ok(0)
        }
        "index" => {
            let parsed = parse_args(rest, &["registry", "dir"], &[], REGISTRY_USAGE)?;
            if !parsed.positionals.is_empty() {
                return Err(format!("index takes no arguments\n{REGISTRY_USAGE}"));
            }
            let dir = registry_dir(&parsed)?;
            let (entries, skipped) = registry_reindex(&dir)?;
            println!(
                "indexed {} package version(s) into {}",
                entries.len(),
                registry_index_path(&dir).display()
            );
            for skipped in &skipped {
                println!("skipped {skipped}");
            }
            Ok(0)
        }
        "verify" => {
            let parsed = parse_args(rest, &["registry", "dir"], &["json"], REGISTRY_USAGE)?;
            if !parsed.positionals.is_empty() {
                return Err(format!("verify takes no arguments\n{REGISTRY_USAGE}"));
            }
            let dir = registry_dir(&parsed)?;
            let entries = read_registry_index(&dir)?;
            let problems = registry_verify(&dir)?;
            if parsed.has("json") {
                let problems_json: Vec<String> = problems
                    .iter()
                    .map(|problem| format!("\"{}\"", json_escape(problem)))
                    .collect();
                println!(
                    "{{\"registry\":\"{}\",\"entries\":{},\"ok\":{},\"problems\":[{}]}}",
                    json_escape(&dir.display().to_string()),
                    entries.len(),
                    problems.is_empty(),
                    problems_json.join(",")
                );
            } else if problems.is_empty() {
                println!(
                    "registry {} verified: {} package version(s) match the index (sha256)",
                    dir.display(),
                    entries.len()
                );
            } else {
                for problem in &problems {
                    println!("MISMATCH {problem}");
                }
                println!(
                    "registry {} has {} problem(s)",
                    dir.display(),
                    problems.len()
                );
            }
            Ok(if problems.is_empty() { 0 } else { 1 })
        }
        other => Err(format!(
            "unknown registry command `{other}`\n{REGISTRY_USAGE}"
        )),
    }
}

// ---------------------------------------------------------------------------
// Phase 9: sync bundles (export / import / verify)
// ---------------------------------------------------------------------------

const SYNC_USAGE: &str = "usage:
  ow sync export <source-dir> <bundle-dir> [--force]
  ow sync import <bundle-dir> <dest-dir> [--force]
  ow sync verify <bundle-dir>
A bundle is a plain copy of the files plus ow-sync-manifest.txt with a
SHA-256 hash per file (v1 bundles with FNV-1a hashes still import).
That detects corruption or tampering relative to the manifest; it is
not a signature and does not prove who made the bundle. Limits: 10000
files, 64 MiB per file, 512 MiB total, 32 levels deep. Symlinks are
never followed. Move the bundle however you like (USB stick, shared
folder, archive).";

#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncEntry {
    /// Relative path with forward slashes, never absolute, never `..`.
    rel: String,
    is_dir: bool,
    size: u64,
    /// SHA-256 hex (manifest v2) or FNV-1a hex (legacy v1).
    hash: String,
}

fn relative_slash_path(base: &Path, path: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(base)
        .map_err(|_| format!("{} is not inside {}", path.display(), base.display()))?;
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => {
                let part = part
                    .to_str()
                    .ok_or_else(|| format!("non-UTF-8 file name under {}", base.display()))?;
                if part.chars().any(char::is_control) {
                    return Err(format!(
                        "file name `{part}` contains a control character, which the sync manifest cannot represent"
                    ));
                }
                parts.push(part.to_owned());
            }
            _ => return Err(format!("unsupported path {}", path.display())),
        }
    }
    let rel = parts.join("/");
    validate_relative_path(&rel)?;
    Ok(rel)
}

/// Validate a manifest path before joining it onto a destination, so a
/// hand-edited or hostile manifest cannot write outside the target
/// dir, alias another entry on a case-insensitive filesystem, or
/// clash with the bundle manifest itself.
fn validate_relative_path(rel: &str) -> Result<(), String> {
    let unsafe_path = || format!("unsafe path in sync manifest: `{rel}`");
    if rel.is_empty()
        || rel.len() > MAX_SYNC_PATH_CHARS
        || rel.starts_with('/')
        || rel.contains('\\')
    {
        return Err(unsafe_path());
    }
    for part in rel.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || part.chars().any(char::is_control)
        {
            return Err(unsafe_path());
        }
    }
    if rel.split('/').count() > MAX_SYNC_DEPTH {
        return Err(format!(
            "path in sync manifest is more than {MAX_SYNC_DEPTH} levels deep: `{rel}`"
        ));
    }
    Ok(())
}

struct CollectState {
    entries: Vec<SyncEntry>,
    skipped_symlinks: Vec<String>,
    files: usize,
    total_bytes: u64,
}

fn collect_tree(
    base: &Path,
    dir: &Path,
    depth: usize,
    state: &mut CollectState,
) -> Result<(), String> {
    if depth > MAX_SYNC_DEPTH {
        return Err(format!(
            "{} is more than {MAX_SYNC_DEPTH} levels deep; refusing to export it",
            dir.display()
        ));
    }
    let mut children: Vec<PathBuf> = Vec::new();
    for item in fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))? {
        let item = item.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        children.push(item.path());
    }
    children.sort();
    for path in children {
        if state.entries.len() + state.skipped_symlinks.len() >= MAX_SYNC_ENTRIES {
            return Err(format!(
                "source holds more than {MAX_SYNC_ENTRIES} entries; refusing to export it"
            ));
        }
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            // Following links could escape the tree or loop forever.
            state
                .skipped_symlinks
                .push(relative_slash_path(base, &path)?);
        } else if meta.is_dir() {
            state.entries.push(SyncEntry {
                rel: relative_slash_path(base, &path)?,
                is_dir: true,
                size: 0,
                hash: String::new(),
            });
            collect_tree(base, &path, depth + 1, state)?;
        } else if meta.is_file() {
            state.files += 1;
            if state.files > MAX_SYNC_FILES {
                return Err(format!(
                    "source holds more than {MAX_SYNC_FILES} files; refusing to export it"
                ));
            }
            if meta.len() > MAX_SYNC_FILE_BYTES {
                return Err(format!(
                    "{} is {} bytes, more than the {MAX_SYNC_FILE_BYTES} byte per-file sync limit",
                    path.display(),
                    meta.len()
                ));
            }
            state.total_bytes = state.total_bytes.saturating_add(meta.len());
            if state.total_bytes > MAX_SYNC_TOTAL_BYTES {
                return Err(format!(
                    "source is more than {MAX_SYNC_TOTAL_BYTES} bytes in total; refusing to export it"
                ));
            }
            let bytes = read_file_limited(&path, MAX_SYNC_FILE_BYTES, "a sync file")?;
            state.entries.push(SyncEntry {
                rel: relative_slash_path(base, &path)?,
                is_dir: false,
                size: bytes.len() as u64,
                hash: sha256_hex(&bytes),
            });
        }
    }
    Ok(())
}

fn manifest_text(entries: &[SyncEntry]) -> String {
    let mut text = format!("# ow-sync-manifest v{SYNC_MANIFEST_FORMAT}\n");
    text.push_str("# sha256 detects corruption or tampering relative to this manifest; it is not a signature\n");
    for entry in entries {
        if entry.is_dir {
            text.push_str(&format!("d {}\n", entry.rel));
        } else {
            text.push_str(&format!("f {} {} {}\n", entry.hash, entry.size, entry.rel));
        }
    }
    text
}

fn parse_manifest(text: &str) -> Result<Vec<SyncEntry>, String> {
    let mut entries = Vec::new();
    let mut version: Option<u32> = None;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut seen_folded: BTreeSet<String> = BTreeSet::new();
    let mut files = 0usize;
    let mut total_bytes: u64 = 0;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            let comment = comment.trim();
            if let Some(rest) = comment.strip_prefix("ow-sync-manifest") {
                let parsed: u32 = rest
                    .trim()
                    .strip_prefix('v')
                    .and_then(|digits| digits.parse().ok())
                    .ok_or_else(|| {
                        format!(
                            "sync manifest line {} has a malformed version header",
                            number + 1
                        )
                    })?;
                if parsed != 1 && parsed != SYNC_MANIFEST_FORMAT {
                    return Err(format!(
                        "sync manifest version v{parsed} is not supported (this ow reads v1 and v{SYNC_MANIFEST_FORMAT})"
                    ));
                }
                version = Some(parsed);
            }
            continue;
        }
        let Some(version) = version else {
            return Err("not an ow sync manifest (missing `# ow-sync-manifest` header)".to_owned());
        };
        let bad = || format!("sync manifest line {} is malformed: `{line}`", number + 1);
        let entry = if let Some(rel) = line.strip_prefix("d ") {
            validate_relative_path(rel)?;
            SyncEntry {
                rel: rel.to_owned(),
                is_dir: true,
                size: 0,
                hash: String::new(),
            }
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut parts = rest.splitn(3, ' ');
            let hash = parts.next().ok_or_else(bad)?;
            let size: u64 = parts.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
            let rel = parts.next().ok_or_else(bad)?;
            // v1 hashes are FNV-1a (16 hex), v2 are SHA-256 (64 hex);
            // a hash of the wrong shape for the declared version is
            // malformed, never guessed at.
            let expected_len = if version == 1 { 16 } else { 64 };
            if !is_hex(hash, expected_len) {
                return Err(bad());
            }
            if size > MAX_SYNC_FILE_BYTES {
                return Err(format!(
                    "sync manifest line {}: `{rel}` is {size} bytes, more than the {MAX_SYNC_FILE_BYTES} byte per-file sync limit",
                    number + 1
                ));
            }
            validate_relative_path(rel)?;
            files += 1;
            total_bytes = total_bytes.saturating_add(size);
            if files > MAX_SYNC_FILES || total_bytes > MAX_SYNC_TOTAL_BYTES {
                return Err(format!(
                    "sync manifest lists more than {MAX_SYNC_FILES} files or {MAX_SYNC_TOTAL_BYTES} bytes in total; refusing it"
                ));
            }
            SyncEntry {
                rel: rel.to_owned(),
                is_dir: false,
                size,
                hash: hash.to_lowercase(),
            }
        } else {
            return Err(bad());
        };
        if entry.rel == SYNC_MANIFEST_FILE {
            return Err(format!(
                "sync manifest line {} lists the manifest file itself",
                number + 1
            ));
        }
        if !seen.insert(entry.rel.clone()) {
            return Err(format!(
                "sync manifest line {} duplicates path `{}`",
                number + 1,
                entry.rel
            ));
        }
        if !seen_folded.insert(entry.rel.to_lowercase()) {
            return Err(format!(
                "sync manifest line {} path `{}` collides with another entry on case-insensitive filesystems",
                number + 1,
                entry.rel
            ));
        }
        entries.push(entry);
        if entries.len() > MAX_SYNC_ENTRIES {
            return Err(format!(
                "sync manifest lists more than {MAX_SYNC_ENTRIES} entries; refusing it"
            ));
        }
    }
    if version.is_none() {
        return Err("not an ow sync manifest (missing `# ow-sync-manifest` header)".to_owned());
    }
    Ok(entries)
}

fn read_manifest(bundle: &Path) -> Result<Vec<SyncEntry>, String> {
    let path = bundle.join(SYNC_MANIFEST_FILE);
    let bytes = read_file_limited(&path, MAX_SYNC_MANIFEST_BYTES, "a sync manifest")
        .map_err(|error| format!("{error} (is {} a sync bundle?)", bundle.display()))?;
    let text =
        String::from_utf8(bytes).map_err(|_| format!("{} is not valid UTF-8", path.display()))?;
    parse_manifest(&text)
}

fn entry_hash_matches(entry: &SyncEntry, bytes: &[u8]) -> bool {
    if entry.hash.len() == 64 {
        sha256_hex(bytes) == entry.hash
    } else {
        fnv_hex(bytes) == entry.hash
    }
}

/// Relative paths of everything inside a bundle, for spotting files
/// the manifest does not mention. Bounded and symlink-aware.
fn bundle_paths(bundle: &Path) -> Result<Vec<String>, String> {
    fn walk(base: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) -> Result<(), String> {
        if depth > MAX_SYNC_DEPTH {
            return Ok(());
        }
        let mut children: Vec<PathBuf> = Vec::new();
        for item in fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))? {
            let item = item.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
            children.push(item.path());
        }
        children.sort();
        for path in children {
            if out.len() >= MAX_SYNC_ENTRIES {
                return Err(format!(
                    "bundle holds more than {MAX_SYNC_ENTRIES} entries; refusing to verify it"
                ));
            }
            let rel = relative_slash_path(base, &path)?;
            out.push(rel);
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
            if meta.is_dir() && !meta.file_type().is_symlink() {
                walk(base, &path, depth + 1, out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(bundle, bundle, 0, &mut out)?;
    Ok(out)
}

/// Problems found in a bundle: missing files, size or hash
/// mismatches, symlinks where files belong, and files the manifest
/// does not mention (stale leftovers of an earlier export). An empty
/// list means the bundle matches its manifest exactly.
fn sync_verify(bundle: &Path) -> Result<Vec<String>, String> {
    let entries = read_manifest(bundle)?;
    let mut problems = Vec::new();
    for entry in &entries {
        let path = bundle.join(&entry.rel);
        if is_symlink(&path) {
            problems.push(format!("{}: is a symlink, not a real file", entry.rel));
            continue;
        }
        if entry.is_dir {
            if !path.is_dir() {
                problems.push(format!("missing directory {}", entry.rel));
            }
            continue;
        }
        match read_file_limited(&path, MAX_SYNC_FILE_BYTES, "a sync file") {
            Ok(bytes) => {
                if bytes.len() as u64 != entry.size {
                    problems.push(format!(
                        "{}: size {} does not match manifest {}",
                        entry.rel,
                        bytes.len(),
                        entry.size
                    ));
                } else if !entry_hash_matches(entry, &bytes) {
                    problems.push(format!(
                        "{}: content does not match manifest hash",
                        entry.rel
                    ));
                }
            }
            Err(error) => problems.push(format!("{}: {error}", entry.rel)),
        }
    }
    let listed: BTreeSet<&str> = entries.iter().map(|entry| entry.rel.as_str()).collect();
    for rel in bundle_paths(bundle)? {
        if rel != SYNC_MANIFEST_FILE && !listed.contains(rel.as_str()) {
            problems.push(format!(
                "{rel}: file is in the bundle but not in its manifest (stale or added by hand)"
            ));
        }
    }
    Ok(problems)
}

fn dir_is_empty(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(mut items) => items.next().is_none(),
        Err(_) => true,
    }
}

/// Export a tree as a bundle. Returns `(files, skipped symlinks,
/// stale extras)`: with `--force` into a non-empty bundle directory,
/// files from an earlier export that are not part of this one are
/// left in place and reported, so `ow sync verify` will flag them
/// until they are removed.
fn sync_export(
    source: &Path,
    bundle: &Path,
    force: bool,
) -> Result<(usize, Vec<String>, Vec<String>), String> {
    if !source.is_dir() || is_symlink(source) {
        return Err(format!("source {} is not a directory", source.display()));
    }
    if paths_overlap(source, bundle) {
        return Err(format!(
            "bundle {} must not be the source {} or nested inside it (or the other way round)",
            bundle.display(),
            source.display()
        ));
    }
    if bundle.exists() && !dir_is_empty(bundle) && !force {
        return Err(format!(
            "bundle directory {} already exists and is not empty; pick another directory or pass --force",
            bundle.display()
        ));
    }
    let mut state = CollectState {
        entries: Vec::new(),
        skipped_symlinks: Vec::new(),
        files: 0,
        total_bytes: 0,
    };
    collect_tree(source, source, 0, &mut state)?;
    let entries = state.entries;
    if entries.iter().any(|entry| entry.rel == SYNC_MANIFEST_FILE) {
        return Err(format!(
            "source contains a top-level {SYNC_MANIFEST_FILE}, which would clash with the bundle manifest; rename it first"
        ));
    }
    create_dir(bundle)?;
    for entry in &entries {
        let from = source.join(&entry.rel);
        let to = bundle.join(&entry.rel);
        if entry.is_dir {
            if is_symlink(&to) {
                return Err(format!(
                    "{} is a symlink; refusing to export through it",
                    to.display()
                ));
            }
            create_dir(&to)?;
        } else {
            if let Some(parent) = to.parent() {
                create_dir(parent)?;
            }
            // Re-read with the cap and write atomically: the bundle
            // copy is exactly the bytes that were hashed, and never
            // lands through a symlink.
            let bytes = read_file_limited(&from, MAX_SYNC_FILE_BYTES, "a sync file")?;
            if !entry_hash_matches(entry, &bytes) {
                return Err(format!(
                    "{} changed while exporting; nothing was written for it, try again",
                    from.display()
                ));
            }
            write_file_atomic(&to, &bytes)?;
        }
    }
    let manifest = bundle.join(SYNC_MANIFEST_FILE);
    write_file_atomic(&manifest, manifest_text(&entries).as_bytes())?;
    let listed: BTreeSet<&str> = entries.iter().map(|entry| entry.rel.as_str()).collect();
    let stale: Vec<String> = bundle_paths(bundle)?
        .into_iter()
        .filter(|rel| rel != SYNC_MANIFEST_FILE && !listed.contains(rel.as_str()))
        .collect();
    Ok((state.files, state.skipped_symlinks, stale))
}

/// Import a verified bundle. Every conflict (different existing file,
/// file where a directory belongs or the reverse, symlink in the way)
/// is collected before anything is copied, so a refused import
/// changes nothing. Returns `(copied, unchanged)`.
fn sync_import(bundle: &Path, dest: &Path, force: bool) -> Result<(usize, usize), String> {
    if paths_overlap(bundle, dest) {
        return Err(format!(
            "destination {} must not be the bundle {} or nested inside it (or the other way round)",
            dest.display(),
            bundle.display()
        ));
    }
    let problems = sync_verify(bundle)?;
    if !problems.is_empty() {
        return Err(format!(
            "bundle {} does not match its manifest, refusing to import:\n  {}",
            bundle.display(),
            problems.join("\n  ")
        ));
    }
    let entries = read_manifest(bundle)?;
    // Preflight: classify every entry against the destination.
    let mut conflicts = Vec::new();
    let mut unchanged = 0usize;
    for entry in &entries {
        let target = dest.join(&entry.rel);
        // No component of the target path inside dest may be a
        // symlink, or the copy would escape the destination.
        let mut cursor = dest.to_path_buf();
        let mut symlink_in_way = false;
        for part in entry.rel.split('/') {
            cursor.push(part);
            if is_symlink(&cursor) {
                symlink_in_way = true;
                break;
            }
        }
        if symlink_in_way {
            conflicts.push(format!(
                "{}: a symlink is in the way; remove it by hand (imports never write through symlinks)",
                entry.rel
            ));
            continue;
        }
        if entry.is_dir {
            if target.exists() && !target.is_dir() {
                conflicts.push(format!(
                    "{}: a file exists where the bundle has a directory",
                    entry.rel
                ));
            }
            continue;
        }
        if target.is_dir() {
            conflicts.push(format!(
                "{}: a directory exists where the bundle has a file",
                entry.rel
            ));
        } else if target.exists() {
            let same = read_file_limited(&target, MAX_SYNC_FILE_BYTES, "a sync file")
                .map(|bytes| bytes.len() as u64 == entry.size && entry_hash_matches(entry, &bytes))
                .unwrap_or(false);
            if same {
                unchanged += 1;
            } else if !force {
                conflicts.push(format!("{}: different file already exists", entry.rel));
            }
        }
    }
    if !conflicts.is_empty() {
        return Err(format!(
            "import would conflict with existing files in {}:\n  {}\npass --force to replace different files (symlinks and file/directory clashes always need a manual fix)",
            dest.display(),
            conflicts.join("\n  ")
        ));
    }
    create_dir(dest)?;
    let mut copied = 0usize;
    for entry in &entries {
        let to = dest.join(&entry.rel);
        if entry.is_dir {
            create_dir(&to)?;
        } else {
            if let Some(parent) = to.parent() {
                create_dir(parent)?;
            }
            let from = bundle.join(&entry.rel);
            let bytes = read_file_limited(&from, MAX_SYNC_FILE_BYTES, "a sync file")?;
            if !entry_hash_matches(entry, &bytes) {
                return Err(format!(
                    "{} changed while importing; the import stopped part-way",
                    from.display()
                ));
            }
            let already_same = to.exists()
                && read_file_limited(&to, MAX_SYNC_FILE_BYTES, "a sync file")
                    .map(|existing| existing == bytes)
                    .unwrap_or(false);
            if !already_same {
                write_file_atomic(&to, &bytes)?;
                copied += 1;
            }
        }
    }
    Ok((copied, unchanged))
}

pub(crate) fn sync_command(args: &[String]) -> Result<i32, String> {
    let Some((sub, rest)) = args.split_first() else {
        println!("{SYNC_USAGE}");
        return Ok(0);
    };
    if is_help(sub) {
        println!("{SYNC_USAGE}");
        return Ok(0);
    }
    match sub.as_str() {
        "export" => {
            let parsed = parse_args(rest, &[], &["force"], SYNC_USAGE)?;
            let [source, bundle] = parsed.positionals.as_slice() else {
                return Err(format!(
                    "export needs <source-dir> and <bundle-dir>\n{SYNC_USAGE}"
                ));
            };
            let (files, skipped, stale) =
                sync_export(Path::new(source), Path::new(bundle), parsed.has("force"))?;
            println!("exported {files} file(s) from {source} to {bundle}");
            for link in &skipped {
                println!("skipped symlink {link} (links are not followed)");
            }
            for extra in &stale {
                println!(
                    "warning: {extra} was already in the bundle and is not part of this export; `ow sync verify` will flag it until it is removed"
                );
            }
            println!(
                "manifest: {}",
                Path::new(bundle).join(SYNC_MANIFEST_FILE).display()
            );
            Ok(0)
        }
        "import" => {
            let parsed = parse_args(rest, &[], &["force"], SYNC_USAGE)?;
            let [bundle, dest] = parsed.positionals.as_slice() else {
                return Err(format!(
                    "import needs <bundle-dir> and <dest-dir>\n{SYNC_USAGE}"
                ));
            };
            let (copied, unchanged) =
                sync_import(Path::new(bundle), Path::new(dest), parsed.has("force"))?;
            println!(
                "imported {copied} file(s) from {bundle} to {dest} ({unchanged} already identical; manifest verified)"
            );
            Ok(0)
        }
        "verify" => {
            let parsed = parse_args(rest, &[], &[], SYNC_USAGE)?;
            let [bundle] = parsed.positionals.as_slice() else {
                return Err(format!("verify needs <bundle-dir>\n{SYNC_USAGE}"));
            };
            let problems = sync_verify(Path::new(bundle))?;
            if problems.is_empty() {
                println!("bundle {bundle} matches its manifest");
                Ok(0)
            } else {
                for problem in &problems {
                    println!("MISMATCH {problem}");
                }
                println!("bundle {bundle} has {} problem(s)", problems.len());
                Ok(1)
            }
        }
        other => Err(format!("unknown sync command `{other}`\n{SYNC_USAGE}")),
    }
}

// ---------------------------------------------------------------------------
// Phase 10: policy files (key=value allow/deny rules)
// ---------------------------------------------------------------------------

const POLICY_USAGE: &str = "usage:
  ow policy check <policy-file> [subject=value ...] [--json]
Policy file format (one rule per line, # starts a comment):
  default = deny
  allow.network = api.example.com, *.example.org
  deny.network = evil.example.org
  allow.publisher = alice
Matching is case-insensitive; `*` matches everything and `*.suffix`
matches subdomains. Deny rules win over allow rules. Without a
`default` line the default is deny. With no subject=value arguments
the file is only validated. Exit code is 1 when any check is denied.";

#[derive(Debug, Clone, PartialEq, Eq)]
struct PolicyRule {
    allow: bool,
    subject: String,
    patterns: Vec<String>,
    line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Policy {
    default_allow: bool,
    rules: Vec<PolicyRule>,
}

fn parse_policy(text: &str) -> Result<Policy, String> {
    let mut default_allow = false;
    let mut saw_default = false;
    let mut rules = Vec::new();
    for (number, raw) in text.lines().enumerate() {
        let line_number = number + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "policy line {line_number}: expected key=value, got `{raw}`"
            ));
        };
        let key = key.trim().to_lowercase();
        let value = value.trim();
        if key == "default" {
            if saw_default {
                return Err(format!("policy line {line_number}: duplicate `default`"));
            }
            saw_default = true;
            default_allow = match value.to_lowercase().as_str() {
                "allow" => true,
                "deny" => false,
                other => {
                    return Err(format!(
                    "policy line {line_number}: default must be `allow` or `deny`, got `{other}`"
                ))
                }
            };
            continue;
        }
        let (allow, subject) = if let Some(subject) = key.strip_prefix("allow.") {
            (true, subject)
        } else if let Some(subject) = key.strip_prefix("deny.") {
            (false, subject)
        } else {
            return Err(format!(
                "policy line {line_number}: unknown key `{key}` (expected `default`, `allow.<subject>` or `deny.<subject>`)"
            ));
        };
        if subject.is_empty()
            || !subject
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(format!(
                "policy line {line_number}: invalid subject in `{key}`"
            ));
        }
        let patterns: Vec<String> = value
            .split(',')
            .map(|pattern| pattern.trim().to_lowercase())
            .filter(|pattern| !pattern.is_empty())
            .collect();
        if patterns.is_empty() {
            return Err(format!(
                "policy line {line_number}: `{key}` lists no values"
            ));
        }
        rules.push(PolicyRule {
            allow,
            subject: subject.to_owned(),
            patterns,
            line: line_number,
        });
    }
    Ok(Policy {
        default_allow,
        rules,
    })
}

fn pattern_matches(pattern: &str, value: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        // `*.example.org` matches `api.example.org`, not `example.org`.
        return value.len() > suffix.len() + 1
            && value.ends_with(suffix)
            && value[..value.len() - suffix.len()].ends_with('.');
    }
    pattern == value
}

/// Returns (allowed, human-readable reason naming the rule that decided).
fn evaluate_policy(policy: &Policy, subject: &str, value: &str) -> (bool, String) {
    let subject = subject.to_lowercase();
    let value = value.to_lowercase();
    let mut allow_reason: Option<String> = None;
    for rule in &policy.rules {
        if rule.subject != subject {
            continue;
        }
        if let Some(pattern) = rule.patterns.iter().find(|p| pattern_matches(p, &value)) {
            if rule.allow {
                if allow_reason.is_none() {
                    allow_reason = Some(format!(
                        "allow.{subject} matches `{pattern}` (line {})",
                        rule.line
                    ));
                }
            } else {
                // Deny wins, wherever it appears in the file.
                return (
                    false,
                    format!("deny.{subject} matches `{pattern}` (line {})", rule.line),
                );
            }
        }
    }
    if let Some(reason) = allow_reason {
        return (true, reason);
    }
    if policy.default_allow {
        (true, "no rule matched; default is allow".to_owned())
    } else {
        (false, "no rule matched; default is deny".to_owned())
    }
}

pub(crate) fn policy_command(args: &[String]) -> Result<i32, String> {
    let Some((sub, rest)) = args.split_first() else {
        println!("{POLICY_USAGE}");
        return Ok(0);
    };
    if is_help(sub) {
        println!("{POLICY_USAGE}");
        return Ok(0);
    }
    if sub != "check" {
        return Err(format!("unknown policy command `{sub}`\n{POLICY_USAGE}"));
    }
    let parsed = parse_args(rest, &[], &["json"], POLICY_USAGE)?;
    let Some((file, checks)) = parsed.positionals.split_first() else {
        return Err(format!("check needs a policy file\n{POLICY_USAGE}"));
    };
    let text =
        fs::read_to_string(file).map_err(|e| format!("cannot read policy file {file}: {e}"))?;
    let policy = parse_policy(&text).map_err(|e| format!("{file}: {e}"))?;
    if checks.is_empty() {
        let allows = policy.rules.iter().filter(|rule| rule.allow).count();
        let denies = policy.rules.len() - allows;
        if parsed.has("json") {
            println!(
                "{{\"file\":\"{}\",\"valid\":true,\"default\":\"{}\",\"allow_rules\":{},\"deny_rules\":{}}}",
                json_escape(file),
                if policy.default_allow { "allow" } else { "deny" },
                allows,
                denies
            );
        } else {
            println!(
                "{file}: valid policy, default {}, {allows} allow rule(s), {denies} deny rule(s)",
                if policy.default_allow {
                    "allow"
                } else {
                    "deny"
                }
            );
        }
        return Ok(0);
    }
    let mut all_allowed = true;
    let mut json_results: Vec<String> = Vec::new();
    for check in checks {
        let Some((subject, value)) = check.split_once('=') else {
            return Err(format!(
                "check `{check}` is not subject=value\n{POLICY_USAGE}"
            ));
        };
        if subject.trim().is_empty() || value.trim().is_empty() {
            return Err(format!(
                "check `{check}` needs a non-empty subject and value"
            ));
        }
        let (allowed, reason) = evaluate_policy(&policy, subject.trim(), value.trim());
        all_allowed &= allowed;
        if parsed.has("json") {
            json_results.push(format!(
                "{{\"subject\":\"{}\",\"value\":\"{}\",\"decision\":\"{}\",\"reason\":\"{}\"}}",
                json_escape(subject.trim()),
                json_escape(value.trim()),
                if allowed { "allow" } else { "deny" },
                json_escape(&reason)
            ));
        } else {
            println!(
                "{} {}={} ({reason})",
                if allowed { "ALLOW" } else { "DENY" },
                subject.trim(),
                value.trim()
            );
        }
    }
    if parsed.has("json") {
        println!("[{}]", json_results.join(","));
    }
    Ok(if all_allowed { 0 } else { 1 })
}

// ---------------------------------------------------------------------------
// Phase 11: plugins (manifest listing only, nothing is executed)
// ---------------------------------------------------------------------------

const PLUGIN_USAGE: &str = "usage:
  ow plugin list [--dir <plugins-dir>] [--json]
Each plugin is a subdirectory containing plugin.toml:
  name = \"my-plugin\"
  version = \"0.1.0\"
  description = \"What it does\"
  entry = \"main.ow\"
The directory defaults to $OW_PLUGIN_DIR, else $OW_HOME/plugins, else
~/.openwork/plugins. Listing only reads manifests; it never runs plugin
code.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginInfo {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) description: String,
    pub(crate) entry: String,
    pub(crate) path: PathBuf,
    /// `Some(reason)` when the directory is not a usable plugin.
    pub(crate) problem: Option<String>,
}

/// Parse the flat `key = "value"` subset used by plugin manifests.
/// Unknown keys are ignored so manifests can grow new fields.
fn parse_plugin_manifest(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut fields = Vec::new();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "manifest line {}: expected key = \"value\", got `{raw}`",
                number + 1
            ));
        };
        let key = key.trim().to_lowercase();
        let mut value = value.trim().to_owned();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_owned();
        }
        fields.push((key, value));
    }
    Ok(fields)
}

fn manifest_field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

pub(crate) fn list_plugins(dir: &Path) -> Result<Vec<PluginInfo>, String> {
    let mut children: Vec<PathBuf> = Vec::new();
    for item in fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))? {
        let item = item.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        if item.path().is_dir() {
            children.push(item.path());
        }
    }
    children.sort();
    let mut plugins = Vec::new();
    for path in children {
        let dir_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let manifest = path.join(PLUGIN_MANIFEST_FILE);
        let mut info = PluginInfo {
            name: dir_name,
            version: String::new(),
            description: String::new(),
            entry: String::new(),
            path: path.clone(),
            problem: None,
        };
        if !manifest.is_file() {
            info.problem = Some(format!("no {PLUGIN_MANIFEST_FILE}"));
            plugins.push(info);
            continue;
        }
        match fs::read_to_string(&manifest) {
            Ok(text) => match parse_plugin_manifest(&text) {
                Ok(fields) => {
                    if let Some(name) = manifest_field(&fields, "name") {
                        if !name.trim().is_empty() {
                            info.name = name.trim().to_owned();
                        }
                    }
                    info.version = manifest_field(&fields, "version")
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    info.description = manifest_field(&fields, "description")
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    info.entry = manifest_field(&fields, "entry")
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    if manifest_field(&fields, "name").is_none() {
                        info.problem = Some("manifest has no `name`".to_owned());
                    } else if info.entry.is_empty() {
                        info.problem = Some("manifest has no `entry`".to_owned());
                    } else if validate_relative_path(&info.entry).is_err() {
                        info.problem = Some(format!(
                            "entry `{}` must be a relative path inside the plugin",
                            info.entry
                        ));
                    } else if !path.join(&info.entry).is_file() {
                        info.problem = Some(format!("entry file `{}` is missing", info.entry));
                    }
                }
                Err(problem) => info.problem = Some(problem),
            },
            Err(e) => info.problem = Some(format!("cannot read manifest: {e}")),
        }
        plugins.push(info);
    }
    plugins.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(plugins)
}

fn default_plugins_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OW_PLUGIN_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(home) = std::env::var("OW_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join("plugins");
        }
    }
    #[cfg(windows)]
    let home = std::env::var("USERPROFILE").ok();
    #[cfg(not(windows))]
    let home = std::env::var("HOME").ok();
    match home {
        Some(home) if !home.trim().is_empty() => PathBuf::from(home).join(".openwork/plugins"),
        _ => PathBuf::from(".openwork/plugins"),
    }
}

pub(crate) fn plugin_command(args: &[String]) -> Result<i32, String> {
    let Some((sub, rest)) = args.split_first() else {
        println!("{PLUGIN_USAGE}");
        return Ok(0);
    };
    if is_help(sub) {
        println!("{PLUGIN_USAGE}");
        return Ok(0);
    }
    if sub != "list" {
        return Err(format!("unknown plugin command `{sub}`\n{PLUGIN_USAGE}"));
    }
    let parsed = parse_args(rest, &["dir"], &["json"], PLUGIN_USAGE)?;
    if !parsed.positionals.is_empty() {
        return Err(format!("list takes no arguments\n{PLUGIN_USAGE}"));
    }
    let explicit = parsed.value("dir").map(PathBuf::from);
    let dir = explicit.clone().unwrap_or_else(default_plugins_dir);
    if !dir.is_dir() {
        if explicit.is_some() {
            return Err(format!(
                "plugins directory {} does not exist",
                dir.display()
            ));
        }
        if parsed.has("json") {
            println!("[]");
        } else {
            println!(
                "no plugins directory at {} yet; create it and add plugin folders with a {PLUGIN_MANIFEST_FILE}",
                dir.display()
            );
        }
        return Ok(0);
    }
    let plugins = list_plugins(&dir)?;
    if parsed.has("json") {
        let items: Vec<String> = plugins
            .iter()
            .map(|plugin| {
                format!(
                    "{{\"name\":\"{}\",\"version\":\"{}\",\"description\":\"{}\",\"entry\":\"{}\",\"path\":\"{}\",\"valid\":{},\"problem\":{}}}",
                    json_escape(&plugin.name),
                    json_escape(&plugin.version),
                    json_escape(&plugin.description),
                    json_escape(&plugin.entry),
                    json_escape(&plugin.path.display().to_string()),
                    plugin.problem.is_none(),
                    match &plugin.problem {
                        Some(problem) => format!("\"{}\"", json_escape(problem)),
                        None => "null".to_owned(),
                    }
                )
            })
            .collect();
        println!("[{}]", items.join(","));
        return Ok(0);
    }
    if plugins.is_empty() {
        println!("no plugins in {}", dir.display());
        return Ok(0);
    }
    for plugin in &plugins {
        match &plugin.problem {
            None => {
                let version = if plugin.version.is_empty() {
                    "unversioned".to_owned()
                } else {
                    plugin.version.clone()
                };
                if plugin.description.is_empty() {
                    println!("{} {} ({})", plugin.name, version, plugin.path.display());
                } else {
                    println!(
                        "{} {} - {} ({})",
                        plugin.name,
                        version,
                        plugin.description,
                        plugin.path.display()
                    );
                }
            }
            Some(problem) => {
                println!(
                    "{} INVALID: {problem} ({})",
                    plugin.name,
                    plugin.path.display()
                )
            }
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Phase 12: stability report
// ---------------------------------------------------------------------------

const STABILITY_USAGE: &str = "usage:
  ow stability [--json]
Reports the runner version, platform API level and on-disk format
versions, plus which platform features are actually active.";

fn runner_version() -> &'static str {
    option_env!("CARGO_PKG_VERSION").unwrap_or("unknown")
}

/// (feature, status) pairs. Statuses are deliberately plain: local-only
/// means no server exists, not-active means the feature does not run.
fn feature_status() -> [(&'static str, &'static str); 6] {
    [
        (
            "registry",
            "local-only (directory + JSONL index, no hosted registry)",
        ),
        (
            "sync",
            "local bundles (file copy + SHA-256 manifest, not signed)",
        ),
        ("policy", "active (allow/deny checks, default deny)"),
        (
            "plugins",
            "manifest listing only (plugin code is not executed)",
        ),
        ("payments", "not active (no provider, no charges)"),
        ("stability", "active (this report)"),
    ]
}

fn stability_json() -> String {
    let features: Vec<String> = feature_status()
        .iter()
        .map(|(name, status)| {
            format!(
                "{{\"name\":\"{}\",\"status\":\"{}\"}}",
                json_escape(name),
                json_escape(status)
            )
        })
        .collect();
    format!(
        "{{\"ow_version\":\"{}\",\"platform_api\":{},\"msrv\":\"{}\",\"os\":\"{}\",\"arch\":\"{}\",\"formats\":{{\"registry_index\":{},\"sync_manifest\":{},\"policy\":{},\"plugin_manifest\":{}}},\"features\":[{}]}}",
        json_escape(runner_version()),
        PLATFORM_API_LEVEL,
        MSRV,
        std::env::consts::OS,
        std::env::consts::ARCH,
        REGISTRY_INDEX_FORMAT,
        SYNC_MANIFEST_FORMAT,
        POLICY_FORMAT,
        PLUGIN_MANIFEST_FORMAT,
        features.join(",")
    )
}

pub(crate) fn stability_command(args: &[String]) -> Result<i32, String> {
    if args.iter().any(|arg| is_help(arg)) {
        println!("{STABILITY_USAGE}");
        return Ok(0);
    }
    let parsed = parse_args(args, &[], &["json"], STABILITY_USAGE)?;
    if !parsed.positionals.is_empty() {
        return Err(format!("stability takes no arguments\n{STABILITY_USAGE}"));
    }
    if parsed.has("json") {
        println!("{}", stability_json());
        return Ok(0);
    }
    println!("OpenWork runner {}", runner_version());
    println!("platform API level: {PLATFORM_API_LEVEL}");
    println!("minimum Rust version (MSRV): {MSRV}");
    println!(
        "platform: {}/{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("on-disk formats:");
    println!("  registry index (JSONL): v{REGISTRY_INDEX_FORMAT}");
    println!("  sync manifest: v{SYNC_MANIFEST_FORMAT}");
    println!("  policy file: v{POLICY_FORMAT}");
    println!("  plugin manifest: v{PLUGIN_MANIFEST_FORMAT}");
    println!("features:");
    for (name, status) in feature_status() {
        println!("  {name}: {status}");
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Payments: honestly not active
// ---------------------------------------------------------------------------

const PAYMENTS_USAGE: &str = "usage:
  ow payments [status]
Payments are not active in OpenWork: there is no payment provider, no
checkout, no account balance and no way to charge or be charged through
the runner. Apps distributed with OpenWork are free to run.";

const PAYMENTS_NOT_ACTIVE: &str = "payments are not active: OpenWork has no payment provider, \
no checkout and no accounts, so nothing can be bought, sold or charged here. \
No charge was made.";

pub(crate) fn payments_command(args: &[String]) -> Result<i32, String> {
    let Some((sub, _rest)) = args.split_first() else {
        println!("{PAYMENTS_NOT_ACTIVE}");
        println!("{PAYMENTS_USAGE}");
        return Ok(0);
    };
    match sub.as_str() {
        "status" => {
            println!("{PAYMENTS_NOT_ACTIVE}");
            Ok(0)
        }
        "help" | "--help" | "-h" => {
            println!("{PAYMENTS_USAGE}");
            Ok(0)
        }
        "buy" | "pay" | "checkout" | "subscribe" | "donate" | "refund" | "sell" => {
            Err(PAYMENTS_NOT_ACTIVE.to_owned())
        }
        other => Err(format!(
            "unknown payments command `{other}`\n{PAYMENTS_USAGE}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ow-platform-c-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn fnv1a64_known_vectors() {
        assert_eq!(fnv_hex(b""), "cbf29ce484222325");
        assert_eq!(fnv_hex(b"a"), "af63dc4c8601ec8c");
        assert_eq!(fnv_hex(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn json_roundtrip_with_escapes() {
        let entry = RegistryEntry {
            name: "my\"app".to_owned(),
            version: "1.0.0".to_owned(),
            file: "packages/my-app-1.0.0.ow".to_owned(),
            size: 42,
            hash: "0123456789abcdef".to_owned(),
            sha256: "a".repeat(64),
            description: "line one\nline \"two\" \\ end".to_owned(),
        };
        let parsed = RegistryEntry::from_json_line(&entry.to_json_line()).expect("parse");
        assert_eq!(parsed, entry);
    }

    #[test]
    fn registry_publish_search_and_reindex() {
        let base = temp_dir("registry");
        let app = base.join("hello.ow");
        fs::write(&app, "print \"hi\"\n").unwrap();
        let registry = base.join("reg");
        let (entry, already) =
            registry_publish(&app, &registry, "hello", "1.0.0", "Says hi", false).unwrap();
        assert!(!already);
        assert_eq!(entry.file, "packages/hello-1.0.0.ow");
        assert_eq!(entry.sha256.len(), 64);
        assert!(registry.join(&entry.file).is_file());
        assert!(registry_verify(&registry).unwrap().is_empty());
        // Identical re-publish is a no-op; a conflicting duplicate
        // (different description here) is refused, --force replaces.
        let (_, already) =
            registry_publish(&app, &registry, "hello", "1.0.0", "Says hi", false).unwrap();
        assert!(already);
        assert!(registry_publish(&app, &registry, "hello", "1.0.0", "", false).is_err());
        assert!(registry_publish(&app, &registry, "hello", "1.0.0", "Says hi", true).is_ok());
        // Search through the command surface.
        let dir = registry.to_string_lossy().into_owned();
        assert_eq!(
            registry_command(&args(&["search", "HI", "--registry", &dir])).unwrap(),
            0
        );
        assert_eq!(
            registry_command(&args(&["list", "--registry", &dir, "--json"])).unwrap(),
            0
        );
        // Reindex rebuilds from packages/ and keeps the description.
        fs::remove_file(registry_index_path(&registry)).unwrap();
        let (entries, skipped) = registry_reindex(&registry).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(skipped.is_empty());
        assert_eq!(read_registry_index(&registry).unwrap()[0].name, "hello");
        // Path traversal in names is rejected.
        assert!(registry_publish(&app, &registry, "../evil", "1.0.0", "", false).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_export_import_verify_and_tamper() {
        let base = temp_dir("sync");
        let source = base.join("src");
        fs::create_dir_all(source.join("sub dir")).unwrap();
        fs::write(source.join("a.txt"), "alpha").unwrap();
        fs::write(source.join("sub dir/b.txt"), "beta").unwrap();
        let bundle = base.join("bundle");
        let (files, skipped, stale) = sync_export(&source, &bundle, false).unwrap();
        assert_eq!(files, 2);
        assert!(skipped.is_empty());
        assert!(stale.is_empty());
        assert!(sync_verify(&bundle).unwrap().is_empty());
        let dest = base.join("dest");
        assert_eq!(sync_import(&bundle, &dest, false).unwrap(), (2, 0));
        assert_eq!(
            fs::read_to_string(dest.join("sub dir/b.txt")).unwrap(),
            "beta"
        );
        // Importing again over identical files is fine; over changed
        // files it needs --force.
        assert!(sync_import(&bundle, &dest, false).is_ok());
        fs::write(dest.join("a.txt"), "changed").unwrap();
        assert!(sync_import(&bundle, &dest, false).is_err());
        assert!(sync_import(&bundle, &dest, true).is_ok());
        // Tampering with the bundle is detected and blocks import.
        fs::write(bundle.join("a.txt"), "tampered!").unwrap();
        assert_eq!(sync_verify(&bundle).unwrap().len(), 1);
        assert!(sync_import(&bundle, &base.join("dest2"), true).is_err());
        // A hostile manifest path is rejected.
        assert!(parse_manifest("# ow-sync-manifest v1\nf 0123456789abcdef 1 ../evil\n").is_err());
        // The exported manifest is v2 with SHA-256 hashes.
        let manifest = fs::read_to_string(bundle.join(SYNC_MANIFEST_FILE)).unwrap();
        assert!(
            manifest.starts_with("# ow-sync-manifest v2\n"),
            "{manifest}"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn registry_verify_detects_tamper_orphans_and_bad_index() {
        let base = temp_dir("registry-verify");
        let app = base.join("hello.ow");
        fs::write(&app, "print \"hi\"\n").unwrap();
        let registry = base.join("reg");
        registry_publish(&app, &registry, "hello", "1.0.0", "", false).unwrap();
        assert!(registry_verify(&registry).unwrap().is_empty());
        // Same-size tamper: size still matches, sha256 does not.
        let package = registry.join("packages/hello-1.0.0.ow");
        fs::write(&package, "print \"yo\"\n").unwrap();
        let problems = registry_verify(&registry).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("sha256"), "{problems:?}");
        // Conflicting content under the same name+version needs --force.
        assert!(registry_publish(&app, &registry, "hello", "1.0.0", "", false).is_err());
        registry_publish(&app, &registry, "hello", "1.0.0", "", true).unwrap();
        assert!(registry_verify(&registry).unwrap().is_empty());
        // Orphan package file not in the index.
        fs::write(registry.join("packages/stray-9.9.9.ow"), "print 1\n").unwrap();
        let problems = registry_verify(&registry).unwrap();
        assert!(
            problems.iter().any(|p| p.contains("not in the index")),
            "{problems:?}"
        );
        fs::remove_file(registry.join("packages/stray-9.9.9.ow")).unwrap();
        // Duplicate entries and path-escaping entries are rejected on read.
        let index = registry_index_path(&registry);
        let good = fs::read_to_string(&index).unwrap();
        fs::write(&index, format!("{good}{good}")).unwrap();
        assert!(read_registry_index(&registry)
            .unwrap_err()
            .contains("duplicate"));
        let escaping = good.replace("packages/hello-1.0.0.ow", "../outside.ow");
        fs::write(&index, escaping).unwrap();
        assert!(read_registry_index(&registry).is_err());
        fs::write(&index, &good).unwrap();
        // Only .ow files publish; descriptions are bounded.
        let text_file = base.join("notes.txt");
        fs::write(&text_file, "hi").unwrap();
        assert!(registry_publish(&text_file, &registry, "notes", "1.0.0", "", false).is_err());
        let long = "x".repeat(MAX_DESCRIPTION_CHARS + 1);
        assert!(registry_publish(&app, &registry, "hello", "2.0.0", &long, false).is_err());
        // The verify command surface reports exit codes.
        let dir = registry.to_string_lossy().into_owned();
        assert_eq!(
            registry_command(&args(&["verify", "--registry", &dir])).unwrap(),
            0
        );
        assert_eq!(
            registry_command(&args(&["verify", "--registry", &dir, "--json"])).unwrap(),
            0
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn registry_refuses_symlinked_package() {
        let base = temp_dir("registry-symlink");
        let app = base.join("hello.ow");
        fs::write(&app, "print \"hi\"\n").unwrap();
        let registry = base.join("reg");
        registry_publish(&app, &registry, "hello", "1.0.0", "", false).unwrap();
        let package = registry.join("packages/hello-1.0.0.ow");
        fs::remove_file(&package).unwrap();
        std::os::unix::fs::symlink(&app, &package).unwrap();
        let problems = registry_verify(&registry).unwrap();
        assert!(
            problems.iter().any(|p| p.contains("symlink")),
            "{problems:?}"
        );
        // Reindex reports the symlink instead of following it.
        let (entries, skipped) = registry_reindex(&registry).unwrap();
        assert!(entries.is_empty());
        assert!(skipped.iter().any(|p| p.contains("symlink")), "{skipped:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_manifest_rejects_duplicates_collisions_and_oversize() {
        let hash = "a".repeat(64);
        let duplicate = format!("# ow-sync-manifest v2\nf {hash} 1 a.txt\nf {hash} 1 a.txt\n");
        assert!(parse_manifest(&duplicate)
            .unwrap_err()
            .contains("duplicates"));
        let collision =
            format!("# ow-sync-manifest v2\nf {hash} 1 Readme.txt\nf {hash} 1 README.txt\n");
        assert!(parse_manifest(&collision).unwrap_err().contains("collides"));
        let oversize = format!(
            "# ow-sync-manifest v2\nf {hash} {} big.bin\n",
            MAX_SYNC_FILE_BYTES + 1
        );
        assert!(parse_manifest(&oversize).unwrap_err().contains("limit"));
        // Hash shape must match the declared version.
        assert!(parse_manifest("# ow-sync-manifest v2\nf 0123456789abcdef 1 a.txt\n").is_err());
        assert!(parse_manifest(&format!("# ow-sync-manifest v1\nf {hash} 1 a.txt\n")).is_err());
        assert!(parse_manifest("# ow-sync-manifest v9\n").is_err());
        // The manifest itself can never be a bundle entry.
        assert!(parse_manifest(&format!(
            "# ow-sync-manifest v2\nf {hash} 1 ow-sync-manifest.txt\n"
        ))
        .is_err());
    }

    #[test]
    fn sync_v1_bundle_still_imports_and_extras_are_flagged() {
        let base = temp_dir("sync-v1");
        let bundle = base.join("bundle");
        fs::create_dir_all(&bundle).unwrap();
        fs::write(bundle.join("a.txt"), "alpha").unwrap();
        fs::write(
            bundle.join(SYNC_MANIFEST_FILE),
            format!("# ow-sync-manifest v1\nf {} 5 a.txt\n", fnv_hex(b"alpha")),
        )
        .unwrap();
        assert!(sync_verify(&bundle).unwrap().is_empty());
        let dest = base.join("dest");
        assert_eq!(sync_import(&bundle, &dest, false).unwrap(), (1, 0));
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "alpha");
        // An extra file in the bundle is a verify problem and blocks import.
        fs::write(bundle.join("extra.txt"), "stale").unwrap();
        let problems = sync_verify(&bundle).unwrap();
        assert!(
            problems.iter().any(|p| p.contains("extra.txt")),
            "{problems:?}"
        );
        assert!(sync_import(&bundle, &base.join("dest2"), true).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_nested_paths_and_stale_export_are_refused_or_reported() {
        let base = temp_dir("sync-nested");
        let source = base.join("src");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("a.txt"), "alpha").unwrap();
        // Bundle inside the source (and vice versa) is refused.
        assert!(sync_export(&source, &source.join("bundle"), false).is_err());
        assert!(sync_export(&source, &source, true).is_err());
        let bundle = base.join("bundle");
        sync_export(&source, &bundle, false).unwrap();
        assert!(sync_import(&bundle, &bundle.join("dest"), false).is_err());
        // Re-export with --force after a file disappears reports the stale copy.
        fs::write(source.join("b.txt"), "beta").unwrap();
        sync_export(&source, &bundle, true).unwrap();
        fs::remove_file(source.join("b.txt")).unwrap();
        let (_, _, stale) = sync_export(&source, &bundle, true).unwrap();
        assert_eq!(stale, ["b.txt"]);
        assert!(!sync_verify(&bundle).unwrap().is_empty());
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn sync_import_never_writes_through_symlinks() {
        let base = temp_dir("sync-symlink");
        let source = base.join("src");
        fs::create_dir_all(source.join("sub")).unwrap();
        fs::write(source.join("sub/a.txt"), "alpha").unwrap();
        let bundle = base.join("bundle");
        sync_export(&source, &bundle, false).unwrap();
        // Destination has a symlinked directory where the bundle
        // writes: import must refuse, even with --force, and the
        // link target must stay untouched.
        let outside = base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        let dest = base.join("dest");
        fs::create_dir_all(&dest).unwrap();
        std::os::unix::fs::symlink(&outside, dest.join("sub")).unwrap();
        let error = sync_import(&bundle, &dest, true).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        assert!(!outside.join("a.txt").exists());
        // A symlinked file inside the bundle fails verification.
        fs::remove_file(bundle.join("sub/a.txt")).unwrap();
        std::os::unix::fs::symlink(source.join("sub/a.txt"), bundle.join("sub/a.txt")).unwrap();
        let problems = sync_verify(&bundle).unwrap();
        assert!(
            problems.iter().any(|p| p.contains("symlink")),
            "{problems:?}"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn policy_allow_deny_default_and_wildcards() {
        let policy = parse_policy(
            "# comment\ndefault = deny\nallow.network = api.example.com, *.example.org\ndeny.network = evil.example.org\nallow.publisher = alice\n",
        )
        .unwrap();
        assert!(evaluate_policy(&policy, "network", "api.example.com").0);
        assert!(evaluate_policy(&policy, "network", "cdn.example.org").0);
        assert!(!evaluate_policy(&policy, "network", "example.org").0);
        // Deny wins over the wildcard allow.
        let (allowed, reason) = evaluate_policy(&policy, "network", "evil.example.org");
        assert!(!allowed);
        assert!(reason.contains("deny.network"));
        assert!(evaluate_policy(&policy, "publisher", "Alice").0);
        assert!(!evaluate_policy(&policy, "exec", "anything").0);
        // Malformed policies fail loudly with line numbers.
        assert!(parse_policy("allow.network\n").is_err());
        assert!(parse_policy("bogus.key = x\n").is_err());
        assert!(parse_policy("default = maybe\n").is_err());
        assert!(parse_policy("default = allow\ndefault = deny\n").is_err());
        // Command exit codes: 0 allow, 1 deny.
        let base = temp_dir("policy");
        let file = base.join("policy.txt");
        fs::write(&file, "allow.network = api.example.com\n").unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(
            policy_command(&args(&["check", &path, "network=api.example.com"])).unwrap(),
            0
        );
        assert_eq!(
            policy_command(&args(&["check", &path, "network=other.example.com"])).unwrap(),
            1
        );
        assert_eq!(policy_command(&args(&["check", &path])).unwrap(), 0);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn plugin_listing_reports_valid_and_invalid() {
        let base = temp_dir("plugins");
        let good = base.join("greeter");
        fs::create_dir_all(&good).unwrap();
        fs::write(
            good.join("plugin.toml"),
            "name = \"greeter\"\nversion = \"0.2.0\"\ndescription = \"Greets\"\nentry = \"main.ow\"\n",
        )
        .unwrap();
        fs::write(good.join("main.ow"), "print \"hi\"\n").unwrap();
        let broken = base.join("broken");
        fs::create_dir_all(&broken).unwrap();
        let escaping = base.join("escaping");
        fs::create_dir_all(&escaping).unwrap();
        fs::write(
            escaping.join("plugin.toml"),
            "name = \"escaping\"\nentry = \"../outside.ow\"\n",
        )
        .unwrap();
        let plugins = list_plugins(&base).unwrap();
        assert_eq!(plugins.len(), 3);
        let greeter = plugins.iter().find(|p| p.name == "greeter").unwrap();
        assert!(greeter.problem.is_none());
        assert_eq!(greeter.version, "0.2.0");
        assert!(plugins
            .iter()
            .find(|p| p.name == "broken")
            .unwrap()
            .problem
            .is_some());
        assert!(plugins
            .iter()
            .find(|p| p.name == "escaping")
            .unwrap()
            .problem
            .is_some());
        let dir = base.to_string_lossy().into_owned();
        assert_eq!(plugin_command(&args(&["list", "--dir", &dir])).unwrap(), 0);
        assert_eq!(
            plugin_command(&args(&["list", "--dir", &dir, "--json"])).unwrap(),
            0
        );
        assert!(plugin_command(&args(&["list", "--dir", "/nonexistent-ow-dir"])).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn stability_and_payments_are_honest() {
        let json = stability_json();
        assert!(json.contains("\"platform_api\":1"));
        assert!(json.contains("\"registry_index\":1"));
        assert!(json.contains("\"sync_manifest\":2"));
        assert!(json.contains("not active"));
        assert_eq!(stability_command(&args(&["--json"])).unwrap(), 0);
        assert!(stability_command(&args(&["--nope"])).is_err());
        assert_eq!(payments_command(&args(&[])).unwrap(), 0);
        assert_eq!(payments_command(&args(&["status"])).unwrap(), 0);
        let error = payments_command(&args(&["buy", "some-app"])).unwrap_err();
        assert!(error.contains("not active"));
        assert!(error.contains("No charge was made"));
    }

    #[test]
    fn unknown_commands_and_options_are_errors() {
        assert!(registry_command(&args(&["frobnicate"])).is_err());
        assert!(sync_command(&args(&["frobnicate"])).is_err());
        assert!(policy_command(&args(&["frobnicate"])).is_err());
        assert!(plugin_command(&args(&["frobnicate"])).is_err());
        assert!(registry_command(&args(&["list", "--bogus"])).is_err());
        assert_eq!(registry_command(&args(&["--help"])).unwrap(), 0);
        assert_eq!(sync_command(&args(&[])).unwrap(), 0);
    }
}
