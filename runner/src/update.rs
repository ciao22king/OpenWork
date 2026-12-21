//! Per-app updates with rollback.
//!
//! An app declares where its updates come from in `openwork.toml`:
//!
//! ```toml
//! version = "1.2.0"
//!
//! [update]
//! url = "https://example.com/myapp/update.json"
//! # or:
//! # github = "owner/repo"
//! # asset = "myapp-{version}.ow"
//! ```
//!
//! `ow compile` records the declaration in the wrapper as
//! `let version = "..."` and `let update = "{...}"`, covered by the
//! certificate. Installed store packages declare the same fields in
//! `package.toml` (`version`, `update_url`, `update_github`,
//! `update_asset`).
//!
//! `ow update <app>` fetches the update manifest (JSON: `version`,
//! `url`, `sha256`, optional `certificate_url`, `notes`) or the latest
//! GitHub release, compares versions with a hand-written semver
//! comparison, downloads the new single file, and only then replaces
//! the app: the SHA-256 must match, a provided certificate must match
//! the download, the new file must pass `ow check`, and changed
//! permissions need fresh consent, never a silent grant. The previous
//! version is kept under `~/.openwork/updates/<app>/previous.ow`
//! (plus its certificate), a failed post-update check restores it
//! automatically, and `ow rollback <app>` restores it by hand.
//! Per-app data and vault secrets live outside the app file and are
//! never touched. Nothing updates itself unless the user opts in
//! with `app_updates = auto` in config (the daemon then checks the
//! registered apps daily; permission changes still block).

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use openwork_framework::Value;

use crate::{json_escape, note, out_line, user_error, user_error_message};

/* ------------------------------------------------------------------ */
/* Versions (semver, hand-written)                                    */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    core: [u64; 3],
    pre: Vec<String>,
    text: String,
}

pub(crate) fn parse_version(text: &str) -> Result<Version, String> {
    let trimmed = text.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return Err("empty version".to_owned());
    }
    let (core_text, pre_text) = match trimmed.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (trimmed, None),
    };
    let core_text = core_text.split('+').next().unwrap_or(core_text);
    let mut core = [0u64; 3];
    let parts: Vec<&str> = core_text.split('.').collect();
    if parts.len() > 3 {
        return Err(format!("`{text}` is not a version like 1.2.3"));
    }
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("`{text}` is not a version like 1.2.3"));
        }
        core[index] = part
            .parse()
            .map_err(|_| format!("`{text}` is not a version like 1.2.3"))?;
    }
    let mut pre = Vec::new();
    if let Some(pre_text) = pre_text {
        let pre_text = pre_text.split('+').next().unwrap_or(pre_text);
        for part in pre_text.split('.') {
            if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(format!("`{text}` has an invalid prerelease part"));
            }
            pre.push(part.to_owned());
        }
    }
    Ok(Version {
        core,
        pre,
        text: trimmed.to_owned(),
    })
}

pub(crate) fn compare_versions(left: &Version, right: &Version) -> Ordering {
    match left.core.cmp(&right.core) {
        Ordering::Equal => {}
        other => return other,
    }
    // A release outranks its prereleases; prerelease identifiers
    // compare numerically when both are numbers, lexically otherwise,
    // and a shorter list is smaller when it is a prefix.
    match (left.pre.is_empty(), right.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for index in 0..left.pre.len().max(right.pre.len()) {
                let (Some(a), Some(b)) = (left.pre.get(index), right.pre.get(index)) else {
                    return left.pre.len().cmp(&right.pre.len());
                };
                let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => a.cmp(b),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            Ordering::Equal
        }
    }
}

/* ------------------------------------------------------------------ */
/* Update metadata declared by the app                                */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct UpdateSource {
    pub(crate) version: String,
    pub(crate) url: String,
    pub(crate) github: String,
    pub(crate) asset: String,
}

impl UpdateSource {
    fn declared(&self) -> bool {
        !self.url.is_empty() || !self.github.is_empty()
    }

    pub(crate) fn to_json(&self) -> String {
        format!(
            "{{\"version\":\"{}\",\"url\":\"{}\",\"github\":\"{}\",\"asset\":\"{}\"}}",
            json_escape(&self.version),
            json_escape(&self.url),
            json_escape(&self.github),
            json_escape(&self.asset)
        )
    }

    fn from_json(text: &str) -> Result<Self, String> {
        let value = openwork_framework::parse_json(text)
            .map_err(|_| "the recorded update metadata is not valid JSON".to_owned())?;
        Ok(Self {
            version: json_text(&value, "version"),
            url: json_text(&value, "url"),
            github: json_text(&value, "github"),
            asset: json_text(&value, "asset"),
        })
    }

    fn describe(&self) -> String {
        if !self.github.is_empty() {
            format!("github.com/{}", self.github)
        } else {
            self.url.clone()
        }
    }
}

fn json_text(value: &Value, key: &str) -> String {
    if let Value::Map(entries) = value {
        for (name, item) in entries {
            if name == key {
                if let Value::String(text) = item {
                    return text.clone();
                }
            }
        }
    }
    String::new()
}

fn validate_source(source: &UpdateSource, origin: &str) -> Result<(), String> {
    if !source.version.is_empty() {
        parse_version(&source.version)
            .map_err(|message| format!("{origin}: version: {message}"))?;
    }
    if !source.url.is_empty() && !source.github.is_empty() {
        return Err(format!(
            "{origin}: declare either update url or github, not both"
        ));
    }
    if !source.github.is_empty() {
        let parts: Vec<&str> = source.github.split('/').collect();
        let valid = parts.len() == 2
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            });
        if !valid {
            return Err(format!(
                "{origin}: github must look like `owner/repo`, got `{}`",
                source.github
            ));
        }
    }
    if !source.url.is_empty()
        && !(source.url.starts_with("https://")
            || source.url.starts_with("http://")
            || source.url.starts_with("file://"))
    {
        return Err(format!(
            "{origin}: update url must start with https:// (http:// and file:// work for local testing)"
        ));
    }
    if source.asset.contains('/') || source.asset.contains('\\') || source.asset.contains("..") {
        return Err(format!("{origin}: asset must be a plain file name pattern"));
    }
    Ok(())
}

/// Read `version` and `[update]` from a project's `openwork.toml`.
/// `Ok(None)` when the project declares no update source.
pub(crate) fn load_project_source(directory: &Path) -> Result<Option<UpdateSource>, String> {
    let path = directory.join("openwork.toml");
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    parse_project_source(&text, &path.display().to_string())
}

pub(crate) fn parse_project_source(
    text: &str,
    origin: &str,
) -> Result<Option<UpdateSource>, String> {
    let mut source = UpdateSource::default();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').to_owned();
        match (section.as_str(), key) {
            ("", "version") => source.version = value,
            ("update", "url") => source.url = value,
            ("update", "github") => source.github = value,
            ("update", "asset") => source.asset = value,
            ("update", other) => {
                return Err(format!(
                    "{origin}: unknown [update] key `{other}` (known: url, github, asset)"
                ));
            }
            _ => {}
        }
    }
    if !source.declared() {
        return Ok(None);
    }
    validate_source(&source, origin)?;
    Ok(Some(source))
}

/// The update metadata recorded in a compiled wrapper, if any.
pub(crate) fn wrapper_source(source: &str) -> Result<Option<UpdateSource>, String> {
    for line in source.lines() {
        if let Some(json) = crate::parse_let(line.trim(), "update") {
            let parsed = UpdateSource::from_json(&json)?;
            return Ok(if parsed.declared() {
                Some(parsed)
            } else {
                None
            });
        }
    }
    Ok(None)
}

/// The version recorded in a compiled wrapper, if any.
pub(crate) fn wrapper_version(source: &str) -> Option<String> {
    source
        .lines()
        .find_map(|line| crate::parse_let(line.trim(), "version"))
        .filter(|version| !version.is_empty())
}

/* ------------------------------------------------------------------ */
/* Fetching (curl for http/https, plain read for file://)             */
/* ------------------------------------------------------------------ */

const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        let path = path.strip_prefix("localhost").unwrap_or(path);
        let bytes = fs::read(path).map_err(|error| format!("could not read {url}: {error}"))?;
        if bytes.len() > MAX_DOWNLOAD_BYTES {
            return Err(format!("{url} is larger than 64 MB; refusing"));
        }
        return Ok(bytes);
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!(
            "refusing to download from `{}`: only https:// (and http:// or file:// for local testing)",
            redact_url(url)
        ));
    }
    let program = std::env::var("OW_CURL").unwrap_or_else(|_| "curl".to_owned());
    let output = Command::new(&program)
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "--max-filesize",
            "67108864",
            "-A",
            "OpenWork-Update",
            "--",
            url,
        ])
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "the `curl` command is missing: install curl to download updates (https needs it; there is no hand-written TLS)".to_owned()
            } else {
                format!("could not run curl: {error}")
            }
        })?;
    if !output.status.success() {
        return Err(format!(
            "download failed for {} (curl exited with {}): check the network and try again",
            redact_url(url),
            output.status
        ));
    }
    if output.stdout.len() > MAX_DOWNLOAD_BYTES {
        return Err(format!(
            "{} is larger than 64 MB; refusing",
            redact_url(url)
        ));
    }
    Ok(output.stdout)
}

fn redact_url(url: &str) -> String {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    match without_query.split_once("://") {
        Some((scheme, rest)) => match rest.rsplit_once('@') {
            Some((_, host)) => format!("{scheme}://{host}"),
            None => without_query.to_owned(),
        },
        None => without_query.to_owned(),
    }
}

/* ------------------------------------------------------------------ */
/* Remote manifest                                                    */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone)]
struct Remote {
    version: Version,
    url: String,
    sha256: String,
    certificate_url: String,
    notes: String,
}

fn remote_from_manifest(source: &UpdateSource) -> Result<Remote, String> {
    let bytes = fetch(&source.url)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("{} is not UTF-8 JSON", redact_url(&source.url)))?;
    let value = openwork_framework::parse_json(&text)
        .map_err(|_| format!("{} is not valid JSON", redact_url(&source.url)))?;
    let version_text = json_text(&value, "version");
    let version = parse_version(&version_text)
        .map_err(|message| format!("update manifest: version: {message}"))?;
    let url = json_text(&value, "url");
    if url.is_empty() {
        return Err("update manifest has no `url` for the new app file".to_owned());
    }
    // A relative download URL resolves against the manifest URL.
    let url = resolve_relative(&source.url, &url);
    let sha256 = json_text(&value, "sha256").to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(
            "update manifest has no valid `sha256`: updates are only installed with a checksum to verify"
                .to_owned(),
        );
    }
    let certificate_url = json_text(&value, "certificate_url");
    let certificate_url = if certificate_url.is_empty() {
        String::new()
    } else {
        resolve_relative(&source.url, &certificate_url)
    };
    Ok(Remote {
        version,
        url,
        sha256,
        certificate_url,
        notes: json_text(&value, "notes"),
    })
}

fn resolve_relative(base: &str, reference: &str) -> String {
    if reference.contains("://") {
        return reference.to_owned();
    }
    match base.rfind('/') {
        Some(index) => format!("{}/{}", &base[..index], reference),
        None => reference.to_owned(),
    }
}

fn remote_from_github(source: &UpdateSource, app: &str) -> Result<Remote, String> {
    let api = format!(
        "https://api.github.com/repos/{}/releases/latest",
        source.github
    );
    let bytes = fetch(&api)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("GitHub release answer for {} is not UTF-8", source.github))?;
    let value = openwork_framework::parse_json(&text).map_err(|_| {
        format!(
            "GitHub release answer for {} is not valid JSON",
            source.github
        )
    })?;
    let tag = json_text(&value, "tag_name");
    let version = parse_version(&tag)
        .map_err(|message| format!("latest release of {}: {message}", source.github))?;
    let pattern = if source.asset.is_empty() {
        format!("{app}.ow")
    } else {
        source
            .asset
            .replace("{version}", &version.text)
            .replace("{app}", app)
    };
    let mut download = String::new();
    let mut digest = String::new();
    let mut sums_url = String::new();
    if let Value::Map(entries) = &value {
        for (name, item) in entries {
            if name != "assets" {
                continue;
            }
            if let Value::List(assets) = item {
                for asset in assets {
                    let asset_name = json_text(asset, "name");
                    if asset_name == "SHA256SUMS" || asset_name == "SHA256SUMS.txt" {
                        sums_url = json_text(asset, "browser_download_url");
                    }
                    if asset_name == pattern {
                        download = json_text(asset, "browser_download_url");
                        digest = json_text(asset, "digest")
                            .strip_prefix("sha256:")
                            .unwrap_or("")
                            .to_ascii_lowercase();
                    }
                }
            }
        }
    }
    if download.is_empty() {
        return Err(format!(
            "release {} of {} has no asset named `{pattern}`",
            version.text, source.github
        ));
    }
    if digest.len() != 64 && !sums_url.is_empty() {
        let sums = fetch(&sums_url)?;
        let sums = String::from_utf8_lossy(&sums);
        for line in sums.lines() {
            let mut fields = line.split_whitespace();
            if let (Some(hash), Some(name)) = (fields.next(), fields.next()) {
                if name.trim_start_matches('*') == pattern {
                    digest = hash.to_ascii_lowercase();
                }
            }
        }
    }
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!(
            "release {} of {} publishes no SHA-256 for `{pattern}` (no asset digest, no SHA256SUMS): refusing an unverifiable update",
            version.text, source.github
        ));
    }
    Ok(Remote {
        version,
        url: download,
        sha256: digest,
        certificate_url: String::new(),
        notes: json_text(&value, "name"),
    })
}

/* ------------------------------------------------------------------ */
/* Targets: a compiled .ow file, or an installed store package        */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone)]
struct Target {
    /// Display/identity name (data folder and vault use it too).
    name: String,
    /// The file an update replaces.
    file: PathBuf,
    /// Installed package folder, when the target is a store package.
    package_dir: Option<PathBuf>,
    source: UpdateSource,
}

fn packages_dir() -> PathBuf {
    crate::trust::trust_home().join("packages")
}

fn target_from_file(path: &Path) -> Result<Target, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let name = crate::parse_wrapper_meta(&text)
        .map(|(project, ..)| project)
        .unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    let mut source = wrapper_source(&text)?.unwrap_or_default();
    if source.version.is_empty() {
        source.version = wrapper_version(&text).unwrap_or_default();
    }
    // A plain .ow next to its project can declare updates in the
    // project's openwork.toml even before compiling.
    if !source.declared() {
        if let Some(parent) = path.parent() {
            if let Some(project_source) = load_project_source(parent)? {
                source = project_source;
            }
        }
    }
    Ok(Target {
        name,
        file: path.to_path_buf(),
        package_dir: None,
        source,
    })
}

fn target_from_package(name: &str) -> Result<Option<Target>, String> {
    let dir = packages_dir().join(name);
    let manifest_path = dir.join("package.toml");
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let manifest = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("could not read {}: {error}", manifest_path.display()))?;
    let field = |key: &str| crate::manifest_field(&manifest, key);
    let entry = field("entry");
    if entry.is_empty() {
        return Err(format!(
            "package `{name}` has no entry point in its manifest"
        ));
    }
    let source = UpdateSource {
        version: field("version"),
        url: field("update_url"),
        github: field("update_github"),
        asset: field("update_asset"),
    };
    validate_source(&source, &manifest_path.display().to_string())?;
    Ok(Some(Target {
        name: name.to_owned(),
        file: dir.join(entry),
        package_dir: Some(dir),
        source,
    }))
}

fn resolve_target(app: &str) -> Result<Target, String> {
    let path = Path::new(app);
    if path.is_file() {
        return target_from_file(path);
    }
    if path.is_dir() {
        let wrapper = path.with_extension("ow");
        if wrapper.is_file() {
            return target_from_file(&wrapper);
        }
    }
    if crate::trust::valid_app_name(app) {
        if let Some(target) = target_from_package(app)? {
            return Ok(target);
        }
    }
    Err(user_error(
        "update",
        &format!("could not find app `{app}`"),
        "pass a compiled .ow file or an installed package name (`ow installed`)",
    ))
}

/* ------------------------------------------------------------------ */
/* Registry of compiled apps, for --all and the daemon opt-in         */
/* ------------------------------------------------------------------ */

fn registry_path() -> PathBuf {
    crate::trust::trust_home().join("apps.tsv")
}

fn registered_apps() -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(registry_path()) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .collect()
}

/// Remember a compiled app so `ow update --all` (and the daemon's
/// opt-in auto-update) can find it. Called by `ow compile` and by
/// any `ow update`/`ow rollback` on a file.
pub(crate) fn register_app(path: &Path) {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut apps = registered_apps();
    if apps.contains(&absolute) {
        return;
    }
    apps.push(absolute);
    let text: String = apps
        .iter()
        .map(|app| format!("{}\n", app.display()))
        .collect();
    let registry = registry_path();
    if let Some(parent) = registry.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&registry, text);
}

fn all_targets() -> Vec<Target> {
    let mut targets = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for path in registered_apps() {
        if seen.contains(&path) {
            continue;
        }
        seen.push(path.clone());
        if let Ok(target) = target_from_file(&path) {
            if target.source.declared() {
                targets.push(target);
            }
        }
    }
    if let Ok(entries) = fs::read_dir(packages_dir()) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            if let Ok(Some(target)) = target_from_package(&name) {
                if target.source.declared() && !seen.contains(&target.file) {
                    seen.push(target.file.clone());
                    targets.push(target);
                }
            }
        }
    }
    targets
}

/* ------------------------------------------------------------------ */
/* Backup, swap, rollback                                             */
/* ------------------------------------------------------------------ */

fn backup_dir(name: &str) -> PathBuf {
    crate::trust::trust_home()
        .join("updates")
        .join(crate::appdata::data_app_name(name))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("ow-update-tmp");
    fs::write(&temporary, bytes)
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let _ = fs::set_permissions(
                &temporary,
                fs::Permissions::from_mode(metadata.permissions().mode()),
            );
        }
    }
    fs::rename(&temporary, path)
        .map_err(|error| format!("could not replace {}: {error}", path.display()))
}

fn save_backup(target: &Target) -> Result<(), String> {
    let dir = backup_dir(&target.name);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let current = fs::read(&target.file)
        .map_err(|error| format!("could not read {}: {error}", target.file.display()))?;
    write_atomic(&dir.join("previous.ow"), &current)?;
    let certificate = crate::certificate::path_for(&target.file);
    if certificate.is_file() {
        let bytes = fs::read(&certificate).unwrap_or_default();
        write_atomic(&dir.join("previous-certificate.json"), &bytes)?;
    } else {
        let _ = fs::remove_file(dir.join("previous-certificate.json"));
    }
    if let Some(package_dir) = &target.package_dir {
        let manifest = fs::read(package_dir.join("package.toml")).unwrap_or_default();
        write_atomic(&dir.join("previous-package.toml"), &manifest)?;
    }
    let meta = format!(
        "{{\"app\":\"{}\",\"version\":\"{}\",\"file\":\"{}\",\"saved\":{}}}\n",
        json_escape(&target.name),
        json_escape(&target.source.version),
        json_escape(&target.file.display().to_string()),
        now_epoch()
    );
    write_atomic(&dir.join("previous.json"), meta.as_bytes())
}

fn find_backup_dir(target: &Target) -> PathBuf {
    // The backup is keyed by the app name at update time; the new
    // version may declare a different project name, so fall back to
    // matching the recorded file path.
    let direct = backup_dir(&target.name);
    if direct.join("previous.ow").is_file() {
        return direct;
    }
    let root = crate::trust::trust_home().join("updates");
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.join("previous.ow").is_file() {
                continue;
            }
            let meta = fs::read_to_string(dir.join("previous.json")).unwrap_or_default();
            let recorded = openwork_framework::parse_json(&meta)
                .map(|value| json_text(&value, "file"))
                .unwrap_or_default();
            if Path::new(&recorded) == target.file
                || fs::canonicalize(&recorded).ok() == fs::canonicalize(&target.file).ok()
            {
                return dir;
            }
        }
    }
    direct
}

fn restore_backup(target: &Target) -> Result<String, String> {
    let dir = find_backup_dir(target);
    let previous = dir.join("previous.ow");
    if !previous.is_file() {
        return Err(user_error(
            "rollback",
            &format!("no previous version of `{}` is kept", target.name),
            "a backup is saved by the first `ow update`",
        ));
    }
    let bytes = fs::read(&previous)
        .map_err(|error| format!("could not read {}: {error}", previous.display()))?;
    // Keep the version being replaced as the new backup, so a second
    // rollback goes forward again instead of losing it.
    let replaced = fs::read(&target.file).unwrap_or_default();
    write_atomic(&target.file, &bytes)?;
    let certificate = crate::certificate::path_for(&target.file);
    let saved_certificate = dir.join("previous-certificate.json");
    if saved_certificate.is_file() {
        let cert_bytes = fs::read(&saved_certificate).unwrap_or_default();
        let _ = write_atomic(&certificate, &cert_bytes);
    }
    if let Some(package_dir) = &target.package_dir {
        let saved_manifest = dir.join("previous-package.toml");
        if saved_manifest.is_file() {
            let manifest = fs::read(&saved_manifest).unwrap_or_default();
            let _ = write_atomic(&package_dir.join("package.toml"), &manifest);
        }
    }
    if !replaced.is_empty() {
        let _ = write_atomic(&previous, &replaced);
    }
    let meta = fs::read_to_string(dir.join("previous.json")).unwrap_or_default();
    let version = openwork_framework::parse_json(&meta)
        .map(|value| json_text(&value, "version"))
        .unwrap_or_default();
    Ok(version)
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/* ------------------------------------------------------------------ */
/* The update itself                                                  */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Check,
    Apply,
}

fn remote_for(target: &Target) -> Result<Remote, String> {
    if !target.source.github.is_empty() {
        remote_from_github(&target.source, &target.name)
    } else {
        remote_from_manifest(&target.source)
    }
}

fn update_one(target: &Target, mode: Mode, yes: bool) -> Result<i32, String> {
    if !target.source.declared() {
        return Err(user_error(
            "update",
            &format!("`{}` declares no update source", target.name),
            "add [update] url or github to openwork.toml and recompile (see docs/updates.md)",
        ));
    }
    if target.source.version.is_empty() {
        return Err(user_error(
            "update",
            &format!("`{}` declares no version to compare against", target.name),
            "add version = \"1.0.0\" to openwork.toml and recompile",
        ));
    }
    let current = parse_version(&target.source.version)
        .map_err(|message| format!("installed version of `{}`: {message}", target.name))?;
    let remote = remote_for(target).map_err(|message| {
        user_error(
            "update",
            &format!("could not check {} for updates: {message}", target.name),
            "nothing was changed; check the network and try again",
        )
    })?;
    if compare_versions(&remote.version, &current) != Ordering::Greater {
        out_line(format_args!(
            "{} {} is up to date ({} offers {})",
            target.name,
            current.text,
            target.source.describe(),
            remote.version.text
        ));
        return Ok(0);
    }
    out_line(format_args!(
        "{}: update available {} -> {} (from {})",
        target.name,
        current.text,
        remote.version.text,
        target.source.describe()
    ));
    if !remote.notes.is_empty() {
        out_line(format_args!("  {}", remote.notes));
    }
    if mode == Mode::Check {
        out_line(format_args!(
            "  run `ow update {}` to install it",
            target.file.display()
        ));
        return Ok(0);
    }

    let bytes = fetch(&remote.url).map_err(|message| {
        user_error(
            "update",
            &format!("download failed: {message}"),
            "nothing was changed",
        )
    })?;
    let actual = crate::certificate::hex(&crate::certificate::digest(&bytes));
    if actual != remote.sha256 {
        crate::automation::record_event(
            &target.name,
            &target.file,
            "update",
            1,
            "rejected-checksum",
            &format!(
                "update {} -> {} refused: sha256 {actual}, manifest says {}",
                current.text, remote.version.text, remote.sha256
            ),
        );
        return Err(user_error(
            "update",
            &format!(
                "checksum mismatch for {} {}: downloaded sha256 {actual}, manifest says {}",
                target.name, remote.version.text, remote.sha256
            ),
            "nothing was changed; the download may be corrupted or tampered with",
        ));
    }
    let new_source = String::from_utf8(bytes.clone()).map_err(|_| {
        user_error(
            "update",
            "the downloaded update is not a UTF-8 .ow file",
            "nothing was changed",
        )
    })?;

    // Certificate, when the publisher provides one: it must describe
    // exactly these bytes before anything is replaced.
    let mut new_certificate: Option<Vec<u8>> = None;
    if !remote.certificate_url.is_empty() {
        let cert_bytes = fetch(&remote.certificate_url)?;
        let staging = backup_dir(&target.name).join("staging");
        fs::create_dir_all(&staging)
            .map_err(|error| format!("could not create {}: {error}", staging.display()))?;
        let staged_app = staging.join(
            target
                .file
                .file_name()
                .map(|name| name.to_owned())
                .unwrap_or_else(|| "app.ow".into()),
        );
        fs::write(&staged_app, &bytes)
            .map_err(|error| format!("could not write {}: {error}", staged_app.display()))?;
        fs::write(crate::certificate::path_for(&staged_app), &cert_bytes)
            .map_err(|error| format!("could not write the staged certificate: {error}"))?;
        crate::certificate::check(&staged_app).map_err(|message| {
            user_error(
                "update",
                &format!("the publisher certificate does not match the download: {message}"),
                "nothing was changed",
            )
        })?;
        new_certificate = Some(cert_bytes);
    }

    // The new version must at least parse and check as an app, in a
    // staging folder, before it replaces anything.
    let staging = backup_dir(&target.name).join("staging");
    fs::create_dir_all(&staging)
        .map_err(|error| format!("could not create {}: {error}", staging.display()))?;
    let staged = staging.join("candidate.ow");
    fs::write(&staged, &bytes)
        .map_err(|error| format!("could not write {}: {error}", staged.display()))?;
    if let Err(message) = crate::check_one(&staged.display().to_string()) {
        return Err(user_error(
            "update",
            &format!(
                "the downloaded {} {} does not pass `ow check`: {message}",
                target.name, remote.version.text
            ),
            "nothing was changed",
        ));
    }

    // Permission changes need fresh consent, never a silent grant:
    // same set (or none declared) proceeds, a different set asks
    // through the normal consent gate, which also records it.
    let old_source = fs::read_to_string(&target.file).unwrap_or_default();
    let old_permissions = crate::trust::wrapper_permissions(&old_source)
        .ok()
        .flatten();
    let new_permissions = crate::trust::wrapper_permissions(&new_source)
        .map_err(|message| user_error("update", &message, "nothing was changed"))?;
    if let Some(permissions) = &new_permissions {
        if old_permissions.as_ref() != Some(permissions) {
            note(format_args!(
                "ow: {} {} asks for different permissions than {}:",
                target.name, remote.version.text, current.text
            ));
            for line in crate::trust::describe_permissions(permissions) {
                note(format_args!("  {line}"));
            }
            crate::trust::set_run_flags(yes, false);
            let language = crate::parse_wrapper_meta(&new_source)
                .map(|(_, language, ..)| language)
                .unwrap_or_else(|| "openwork".to_owned());
            crate::trust::ensure_consent(&target.name, &language, &new_source, permissions)
                .map_err(|message| {
                    user_error_message(format!("update blocked: {message} (nothing was changed)"))
                })?;
        }
    }

    save_backup(target)?;
    write_atomic(&target.file, &bytes)?;
    // Certificate next to the app: the publisher's when provided,
    // otherwise regenerated for the new bytes so `ow verify` stays
    // truthful instead of pointing at the old version.
    let certificate_path = crate::certificate::path_for(&target.file);
    if certificate_path.exists() || new_certificate.is_some() {
        let cert_bytes = match new_certificate {
            Some(bytes) => bytes,
            None => {
                let app = target
                    .file
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                crate::certificate::Certificate::new(&app, &target.name, &bytes)
                    .to_json()
                    .into_bytes()
            }
        };
        if let Err(error) = write_atomic(&certificate_path, &cert_bytes) {
            let _ = restore_backup(target);
            return Err(user_error(
                "update",
                &format!("could not write the certificate: {error}"),
                "the previous version was restored",
            ));
        }
    }
    // Store packages record the new version in package.toml.
    if let Some(package_dir) = &target.package_dir {
        let manifest_path = package_dir.join("package.toml");
        if let Ok(manifest) = fs::read_to_string(&manifest_path) {
            let updated: Vec<String> = manifest
                .lines()
                .map(|line| {
                    if line.trim_start().starts_with("version") && line.contains('=') {
                        format!("version = \"{}\"", remote.version.text)
                    } else {
                        line.to_owned()
                    }
                })
                .collect();
            let _ = write_atomic(&manifest_path, (updated.join("\n") + "\n").as_bytes());
        }
    }

    // Post-update check on the installed file: a failure restores
    // the previous version automatically.
    if let Err(message) = crate::check_one(&target.file.display().to_string()) {
        let restored = restore_backup(target);
        crate::automation::record_event(
            &target.name,
            &target.file,
            "update",
            1,
            "rolled-back",
            &format!(
                "update {} -> {} failed its post-update check ({message}); previous version restored",
                current.text, remote.version.text
            ),
        );
        return Err(user_error(
            "update",
            &format!(
                "{} {} failed its post-update check: {message}",
                target.name, remote.version.text
            ),
            match restored {
                Ok(_) => "the previous version was restored automatically",
                Err(_) => "automatic restore failed too; see `ow rollback`",
            },
        ));
    }

    register_app(&target.file);
    crate::automation::record_event(
        &target.name,
        &target.file,
        "update",
        0,
        "updated",
        &format!("updated {} -> {}", current.text, remote.version.text),
    );
    out_line(format_args!(
        "Updated {} {} -> {}. Previous version kept: `ow rollback {}` restores it. Data and secrets were not touched.",
        target.name,
        current.text,
        remote.version.text,
        target.name
    ));
    Ok(0)
}

pub(crate) fn update_command(args: &[String]) -> Result<i32, String> {
    let mut app: Option<String> = None;
    let mut all = false;
    let mut check = false;
    let mut yes = false;
    for arg in args {
        match arg.as_str() {
            "--all" => all = true,
            "--check" => check = true,
            "--yes" => yes = true,
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "update",
                    &format!("unknown option `{flag}`"),
                    "usage: ow update <app>|--all [--check] [--yes]",
                ));
            }
            other => {
                if app.is_some() {
                    return Err(user_error(
                        "update",
                        "one app at a time, or --all",
                        "usage: ow update <app>|--all [--check] [--yes]",
                    ));
                }
                app = Some(other.to_owned());
            }
        }
    }
    let mode = if check { Mode::Check } else { Mode::Apply };
    if all {
        let targets = all_targets();
        if targets.is_empty() {
            out_line(
                "No apps declare an update source yet. Compile an app with [update] in openwork.toml, or install a package that declares one.",
            );
            return Ok(0);
        }
        let mut failures = 0;
        for target in &targets {
            match update_one(target, mode, yes) {
                Ok(_) => {}
                Err(message) => {
                    failures += 1;
                    note(format_args!(
                        "ow: {}",
                        message.strip_prefix("ow: ").unwrap_or(&message)
                    ));
                }
            }
        }
        return Ok(if failures == 0 { 0 } else { 1 });
    }
    let Some(app) = app else {
        return Err(user_error(
            "update",
            "usage",
            "ow update <app>|--all [--check] [--yes]",
        ));
    };
    let target = resolve_target(&app)?;
    if target.package_dir.is_none() {
        register_app(&target.file);
    }
    update_one(&target, mode, yes)
}

pub(crate) fn rollback_command(args: &[String]) -> Result<i32, String> {
    let [app] = args else {
        return Err(user_error("rollback", "usage", "ow rollback <app>"));
    };
    let target = resolve_target(app)?;
    let version = restore_backup(&target)?;
    crate::automation::record_event(
        &target.name,
        &target.file,
        "update",
        0,
        "rolled-back",
        &format!(
            "rolled back to {}",
            if version.is_empty() {
                "the previous version"
            } else {
                &version
            }
        ),
    );
    out_line(format_args!(
        "Rolled back {}{}. Run `ow rollback {}` again to go forward.",
        target.name,
        if version.is_empty() {
            String::new()
        } else {
            format!(" to {version}")
        },
        target.name
    ));
    Ok(0)
}

/// Daemon opt-in: when `app_updates = auto` (or `OW_APP_UPDATES=auto`),
/// check registered apps at most once a day and apply updates whose
/// permissions did not change. Default is off: nothing updates
/// itself silently. Called from the scheduler loop.
pub(crate) fn auto_update_tick() {
    let setting = std::env::var("OW_APP_UPDATES").ok().or_else(|| {
        crate::read_config()
            .ok()
            .and_then(|map| map.get("app_updates").cloned())
    });
    if setting.as_deref() != Some("auto") {
        return;
    }
    let stamp = crate::trust::trust_home()
        .join("updates")
        .join("last-auto-check");
    let last: i64 = fs::read_to_string(&stamp)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    if now_epoch() - last < 86_400 {
        return;
    }
    if let Some(parent) = stamp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&stamp, now_epoch().to_string());
    for target in all_targets() {
        // yes=false: a permission change needs a human, so the
        // consent gate refuses in the daemon and the update waits.
        match update_one(&target, Mode::Apply, false) {
            Ok(_) => {}
            Err(message) => crate::daemon_log(&format!(
                "auto-update {}: {}",
                target.name,
                message.strip_prefix("ow: ").unwrap_or(&message)
            )),
        }
    }
}

/* ------------------------------------------------------------------ */
/* SHA256SUMS verification for downloaded release assets              */
/* ------------------------------------------------------------------ */

/// `ow verify` extension: when a `SHA256SUMS` file sits next to a
/// downloaded asset (any file, not only .ow), check the asset
/// against it. Returns `None` when no sums file lists the asset.
/// This verifies integrity against the sums file; the sums file
/// itself is trusted only as far as its own signature (see
/// scripts/verify-release.sh and docs/release.md) — said plainly in
/// the returned message.
pub(crate) fn verify_sums(path: &Path) -> Option<Result<String, String>> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    for sums_name in ["SHA256SUMS", "SHA256SUMS.txt"] {
        let sums_path = parent.join(sums_name);
        let Ok(text) = fs::read_to_string(&sums_path) else {
            continue;
        };
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let (Some(hash), Some(listed)) = (fields.next(), fields.next()) else {
                continue;
            };
            if listed.trim_start_matches('*') != name {
                continue;
            }
            let bytes = match fs::read(path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return Some(Err(format!("could not read {}: {error}", path.display())))
                }
            };
            let actual = crate::certificate::hex(&crate::certificate::digest(&bytes));
            if actual.eq_ignore_ascii_case(hash) {
                return Some(Ok(format!(
                    "{} matches {} (sha256 {actual}); the sums file itself is only as trustworthy as its signature",
                    path.display(),
                    sums_name
                )));
            }
            return Some(Err(format!(
                "{} does not match {}: sha256 {actual}, listed {hash}",
                path.display(),
                sums_name
            )));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        parse_version(text).unwrap()
    }

    #[test]
    fn semver_orders_releases_and_prereleases() {
        assert_eq!(
            compare_versions(&version("1.2.3"), &version("1.2.3")),
            Ordering::Equal
        );
        assert_eq!(
            compare_versions(&version("v1.10.0"), &version("1.9.9")),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions(&version("2.0.0"), &version("2.0.0-rc.1")),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions(&version("1.0.0-alpha"), &version("1.0.0-alpha.1")),
            Ordering::Less
        );
        assert_eq!(
            compare_versions(&version("1.0.0-alpha.1"), &version("1.0.0-alpha.beta")),
            Ordering::Less
        );
        assert_eq!(
            compare_versions(&version("1.0.0-beta.2"), &version("1.0.0-beta.11")),
            Ordering::Less
        );
        assert_eq!(
            compare_versions(&version("1.0"), &version("1.0.0")),
            Ordering::Equal
        );
        assert!(parse_version("1.x").is_err());
        assert!(parse_version("").is_err());
        assert!(parse_version("1.2.3.4").is_err());
    }

    #[test]
    fn project_source_parses_and_validates() {
        let text = "kind = \"cli\"\nversion = \"1.2.0\"\n\n[update]\ngithub = \"owner/repo\"\nasset = \"app-{version}.ow\"\n";
        let source = parse_project_source(text, "openwork.toml")
            .unwrap()
            .unwrap();
        assert_eq!(source.version, "1.2.0");
        assert_eq!(source.github, "owner/repo");
        assert!(parse_project_source("kind = \"cli\"\n", "x")
            .unwrap()
            .is_none());
        assert!(parse_project_source(
            "[update]\nurl = \"https://e.com/u.json\"\ngithub = \"o/r\"\n",
            "x"
        )
        .is_err());
        assert!(parse_project_source("[update]\ngithub = \"not-a-repo\"\n", "x").is_err());
        assert!(parse_project_source("[update]\nbogus = \"x\"\n", "x").is_err());
        let json = source.to_json();
        assert_eq!(UpdateSource::from_json(&json).unwrap(), source);
    }

    #[test]
    fn relative_urls_resolve_against_the_manifest() {
        assert_eq!(
            resolve_relative("file:///tmp/up/update.json", "app.ow"),
            "file:///tmp/up/app.ow"
        );
        assert_eq!(
            resolve_relative("https://e.com/u.json", "https://cdn.e.com/app.ow"),
            "https://cdn.e.com/app.ow"
        );
        assert_eq!(
            redact_url("https://user:pw@e.com/a?token=x"),
            "https://e.com/a"
        );
    }
}
