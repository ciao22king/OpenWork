//! The single-file bundle `ow compile` embeds in a wrapper.
//!
//! A compiled app is one `.ow` file that carries its project with it:
//! the entry source, every module or source file, the dependency
//! manifests and the `assets/` folder, as base64 in comment lines at
//! the end of the wrapper. The wrapper stays valid `.ow`, the metadata
//! at the top stays readable, and the payload is inert text until
//! `ow run` decodes it. There is no compression: base64 costs about a
//! third more bytes, and in exchange the format needs no decoder
//! beyond the alphabet below and cannot hide a zip bomb.
//!
//! Integrity is a SHA-256 digest over every embedded file, recorded in
//! the wrapper and checked before anything runs, so editing the
//! payload by hand is refused instead of executed. The digest is not a
//! signature (anyone can recompute it); the `certificate.json` next to
//! a freshly compiled app remains the trust anchor for distribution,
//! and it covers the whole wrapper, payload included.
//!
//! Projects in other languages are extracted to the cache on first
//! run, keyed by the bundle digest, and reused after that. Extraction
//! refuses absolute paths, `..`, duplicates and oversized payloads,
//! writes to a temporary folder and renames it into place, so a
//! half-extracted project is never run.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Largest single embedded file. Matches the other 10 MB text limits.
pub(crate) const MAX_FILE_BYTES: usize = 10_000_000;
/// Largest total payload, before base64. A single file app that needs
/// more than this wants a real installer, not a bigger text file.
pub(crate) const MAX_TOTAL_BYTES: usize = 32_000_000;
/// Most files one bundle may carry.
pub(crate) const MAX_FILES: usize = 2_000;

const SECTION_START: &str = "# --- OpenWork embedded bundle v1 ---";
const SECTION_END: &str = "# --- end of embedded bundle ---";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmbeddedFile {
    /// Relative path with `/` separators, never absolute, never `..`.
    pub(crate) path: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Bundle {
    pub(crate) files: Vec<EmbeddedFile>,
    /// `sha256:<hex>` over the canonical file list.
    pub(crate) digest: String,
    pub(crate) total_bytes: usize,
}

impl Bundle {
    pub(crate) fn get(&self, path: &str) -> Option<&EmbeddedFile> {
        self.files.iter().find(|file| file.path == path)
    }

    /// The `assets/` files as `(name, bytes)` for the `.ow` runtime:
    /// `assets/data/words.txt` is read as `asset_text("data/words.txt")`.
    pub(crate) fn assets(&self) -> Vec<(String, Vec<u8>)> {
        self.files
            .iter()
            .filter_map(|file| {
                file.path
                    .strip_prefix("assets/")
                    .map(|name| (name.to_owned(), file.bytes.clone()))
            })
            .collect()
    }

    /// The `.ow` sources of the bundle, for `compile_embedded`.
    pub(crate) fn ow_sources(&self) -> Vec<(String, String)> {
        self.files
            .iter()
            .filter(|file| file.path.ends_with(".ow"))
            .filter_map(|file| {
                String::from_utf8(file.bytes.clone())
                    .ok()
                    .map(|source| (file.path.clone(), source))
            })
            .collect()
    }
}

fn digest_of(files: &[EmbeddedFile]) -> String {
    let mut canonical = Vec::new();
    for file in files {
        canonical.extend_from_slice(file.path.as_bytes());
        canonical.push(0);
        canonical.push(u8::from(file.executable));
        canonical.extend_from_slice(&(file.bytes.len() as u64).to_be_bytes());
        canonical.extend_from_slice(&file.bytes);
    }
    format!(
        "sha256:{}",
        crate::certificate::hex(&crate::certificate::digest(&canonical))
    )
}

fn file_digest(bytes: &[u8]) -> String {
    crate::certificate::hex(&crate::certificate::digest(bytes))
}

/// Build a bundle from collected files, enforcing the limits. Files
/// are sorted by path so the same project always produces the same
/// wrapper bytes and digest.
pub(crate) fn build(mut files: Vec<EmbeddedFile>) -> Result<Bundle, String> {
    files.sort_by(|left, right| left.path.cmp(&right.path));
    if files.len() > MAX_FILES {
        return Err(format!(
            "the project has {} files to embed, more than the {MAX_FILES} limit: use `ow compile --no-embed` or split the project",
            files.len()
        ));
    }
    let mut seen = HashSet::new();
    let mut total = 0usize;
    for file in &files {
        validate_path(&file.path)?;
        if !seen.insert(file.path.clone()) {
            return Err(format!("embedded file `{}` appears twice", file.path));
        }
        if file.bytes.len() > MAX_FILE_BYTES {
            return Err(format!(
                "`{}` is {} bytes, more than the {MAX_FILE_BYTES} byte limit for one embedded file: keep large data out of the single file or use `ow compile --no-embed`",
                file.path,
                file.bytes.len()
            ));
        }
        total = total.saturating_add(file.bytes.len());
        if total > MAX_TOTAL_BYTES {
            return Err(format!(
                "the embedded files are more than {MAX_TOTAL_BYTES} bytes in total: trim the project or use `ow compile --no-embed`"
            ));
        }
    }
    let digest = digest_of(&files);
    Ok(Bundle {
        files,
        digest,
        total_bytes: total,
    })
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(|character| character.is_control())
        || (path.len() > 2
            && path.as_bytes()[1] == b':'
            && path.as_bytes()[0].is_ascii_alphabetic())
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!(
            "embedded file name `{path}` is not a safe relative path"
        ));
    }
    Ok(())
}

/// Render the bundle as the comment section appended to a wrapper.
pub(crate) fn render(bundle: &Bundle) -> String {
    let mut out = String::new();
    out.push_str(SECTION_START);
    out.push('\n');
    out.push_str(
        "# This app is a single file: the project below travels inside it.\n\
         # Payload lines are base64 in comments, checked against the digest\n\
         # before anything runs. Do not edit them by hand; recompile instead.\n",
    );
    out.push_str("let embedded_format = \"1\"\n");
    out.push_str(&format!(
        "let embedded_files = \"{}\"\n",
        bundle.files.len()
    ));
    out.push_str(&format!(
        "let embedded_bytes = \"{}\"\n",
        bundle.total_bytes
    ));
    out.push_str(&format!(
        "let embedded_digest = {}\n",
        crate::quote_wrapper(&bundle.digest)
    ));
    for file in &bundle.files {
        out.push_str(&format!(
            "# embedded-file: path={} bytes={} sha256={} executable={}\n",
            crate::quote_wrapper(&file.path),
            file.bytes.len(),
            file_digest(&file.bytes),
            u8::from(file.executable)
        ));
        let encoded = base64_encode(&file.bytes);
        if encoded.is_empty() {
            out.push_str("# embedded-data:\n");
        }
        for chunk in encoded.as_bytes().chunks(100) {
            out.push_str("# embedded-data: ");
            out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            out.push('\n');
        }
    }
    out.push_str(SECTION_END);
    out.push('\n');
    out
}

/// Parse and verify the bundle section of a wrapper. `Ok(None)` means
/// a legacy wrapper that references an external project folder.
/// Any malformed or tampered payload is an error, never a fallback to
/// running something else.
pub(crate) fn parse(source: &str) -> Result<Option<Bundle>, String> {
    let Some(start) = source.find(SECTION_START) else {
        if source.contains("let embedded_format =") {
            return Err(
                "the embedded bundle header is damaged: recompile the app with `ow compile --force`"
                    .to_owned(),
            );
        }
        return Ok(None);
    };
    let section = &source[start..];
    let mut format = None;
    let mut declared_files = None;
    let mut declared_bytes = None;
    let mut declared_digest = None;
    let mut files: Vec<EmbeddedFile> = Vec::new();
    let mut current: Option<(String, usize, String, bool, String)> = None;
    let mut ended = false;

    let finish_current = |current: &mut Option<(String, usize, String, bool, String)>,
                          files: &mut Vec<EmbeddedFile>|
     -> Result<(), String> {
        if let Some((path, bytes, sha256, executable, encoded)) = current.take() {
            let decoded = base64_decode(&encoded).map_err(|message| {
                format!("embedded file `{path}` is damaged ({message}): recompile the app")
            })?;
            if decoded.len() != bytes {
                return Err(format!(
                    "embedded file `{path}` has {} bytes, not the recorded {bytes}: the app was edited after compiling; recompile it",
                    decoded.len()
                ));
            }
            if file_digest(&decoded) != sha256 {
                return Err(format!(
                    "embedded file `{path}` does not match its recorded sha256: the app was edited after compiling; recompile it"
                ));
            }
            files.push(EmbeddedFile {
                path,
                bytes: decoded,
                executable,
            });
        }
        Ok(())
    };

    for line in section.lines() {
        let line = line.trim_end();
        if line == SECTION_END {
            ended = true;
            break;
        }
        if let Some(value) = crate::parse_let(line.trim(), "embedded_format") {
            format = Some(value);
        } else if let Some(value) = crate::parse_let(line.trim(), "embedded_files") {
            declared_files = value.parse::<usize>().ok();
        } else if let Some(value) = crate::parse_let(line.trim(), "embedded_bytes") {
            declared_bytes = value.parse::<usize>().ok();
        } else if let Some(value) = crate::parse_let(line.trim(), "embedded_digest") {
            declared_digest = Some(value);
        } else if let Some(rest) = line.strip_prefix("# embedded-file: ") {
            finish_current(&mut current, &mut files)?;
            current = Some(parse_file_header(rest)?);
        } else if let Some(rest) = line.strip_prefix("# embedded-data:") {
            let Some((_, _, _, _, encoded)) = &mut current else {
                return Err("embedded data without a file header: recompile the app".to_owned());
            };
            let chunk = rest.trim();
            if encoded.len().saturating_add(chunk.len()) > MAX_FILE_BYTES * 2 {
                return Err(
                    "an embedded file is larger than the limit: refusing to load it".to_owned(),
                );
            }
            encoded.push_str(chunk);
        }
        // Other lines inside the section are comments for humans.
    }
    if !ended {
        return Err(
            "the embedded bundle is cut short (no end marker): recompile the app".to_owned(),
        );
    }
    finish_current(&mut current, &mut files)?;

    match format.as_deref() {
        Some("1") => {}
        Some(other) => {
            return Err(format!(
                "embedded bundle format {other} needs a newer ow: update OpenWork and run again"
            ))
        }
        None => return Err("the embedded bundle has no format line: recompile the app".to_owned()),
    }
    let bundle = build(files)?;
    if declared_files != Some(bundle.files.len()) || declared_bytes != Some(bundle.total_bytes) {
        return Err(
            "the embedded bundle counts do not match its contents: the app was edited after compiling; recompile it"
                .to_owned(),
        );
    }
    if declared_digest.as_deref() != Some(bundle.digest.as_str()) {
        return Err(
            "the embedded bundle does not match its digest: the app was edited after compiling; recompile it"
                .to_owned(),
        );
    }
    Ok(Some(bundle))
}

fn parse_file_header(rest: &str) -> Result<(String, usize, String, bool, String), String> {
    // path="..." bytes=N sha256=HEX executable=0|1
    let rest = rest
        .strip_prefix("path=")
        .ok_or_else(|| "embedded file header is damaged: recompile the app".to_owned())?;
    let path = crate::parse_let(&format!("let path = {rest}"), "path")
        .ok_or_else(|| "embedded file header is damaged: recompile the app".to_owned())?;
    let mut bytes = None;
    let mut sha256 = None;
    let mut executable = false;
    for field in rest.split_whitespace() {
        if let Some(value) = field.strip_prefix("bytes=") {
            bytes = value.parse::<usize>().ok();
        } else if let Some(value) = field.strip_prefix("sha256=") {
            sha256 = Some(value.to_owned());
        } else if let Some(value) = field.strip_prefix("executable=") {
            executable = value == "1";
        }
    }
    match (bytes, sha256) {
        (Some(bytes), Some(sha256)) => Ok((path, bytes, sha256, executable, String::new())),
        _ => Err("embedded file header is damaged: recompile the app".to_owned()),
    }
}

/// What collecting a project found: the files to embed and a short
/// report of what was left out, so `ow compile` can say it out loud.
pub(crate) struct Collected {
    pub(crate) files: Vec<EmbeddedFile>,
    pub(crate) excluded: Vec<String>,
}

const SKIPPED_DIRECTORIES: &[&str] = &[
    ".git",
    "target",
    "build",
    "dist",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".idea",
    ".vscode",
    ".next",
    ".nuxt",
    "coverage",
];

/// Collect the files of a project folder for embedding.
///
/// An `.ow` project embeds its entry, the modules it imports and its
/// `assets/` folder; anything else in the folder stays behind and is
/// reported. Other languages embed the whole project except build
/// output, dependency folders, hidden files (secrets such as `.env`
/// never travel), symlinks, certificates and the wrapper itself.
pub(crate) fn collect(
    directory: &Path,
    language: &str,
    entry: &str,
    output: &Path,
) -> Result<Collected, String> {
    let output_absolute = absolute(output);
    let mut files = Vec::new();
    let mut excluded: Vec<String> = Vec::new();
    if language == "openwork" {
        let entry_path = directory.join(entry);
        let program = openwork_framework::compile_file(&entry_path)
            .map_err(|error| format!("could not compile the .ow project: {error}"))?;
        let root = absolute(directory);
        for source in program.source_files() {
            let relative = relative_inside(&root, &absolute(&source)).ok_or_else(|| {
                format!(
                    "module {} is outside the project folder, so it cannot be embedded: move it inside {} or use `ow compile --no-embed`",
                    source.display(),
                    directory.display()
                )
            })?;
            files.push(read_embedded(&source, &relative)?);
        }
        let assets = directory.join("assets");
        if assets.is_dir() {
            collect_tree(
                &assets,
                "assets",
                &output_absolute,
                &mut files,
                &mut excluded,
            )?;
        }
        // Report what stays behind, without listing every file.
        if let Ok(entries) = fs::read_dir(directory) {
            let mut left: Vec<String> = entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| {
                    name != "assets"
                        && !name.starts_with('.')
                        && !files.iter().any(|file| {
                            file.path == *name
                                || file
                                    .path
                                    .strip_prefix(name.as_str())
                                    .is_some_and(|rest| rest.starts_with('/'))
                        })
                })
                .collect();
            left.sort();
            if !left.is_empty() {
                excluded.push(format!(
                    "not embedded (only modules and assets/ travel): {}",
                    left.join(", ")
                ));
            }
        }
    } else {
        collect_tree(directory, "", &output_absolute, &mut files, &mut excluded)?;
        if !files.iter().any(|file| file.path == entry) {
            return Err(format!(
                "the entry file `{entry}` would not be embedded; check the project folder"
            ));
        }
    }
    Ok(Collected { files, excluded })
}

fn collect_tree(
    directory: &Path,
    prefix: &str,
    output_absolute: &Path,
    files: &mut Vec<EmbeddedFile>,
    excluded: &mut Vec<String>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .map_err(|error| format!("could not read {}: {error}", directory.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
        if file_type.is_symlink() {
            excluded.push(format!("{relative} (symlink)"));
            continue;
        }
        if name.starts_with('.') {
            excluded.push(format!("{relative} (hidden)"));
            continue;
        }
        if file_type.is_dir() {
            if SKIPPED_DIRECTORIES.contains(&name.as_str()) {
                excluded.push(format!("{relative}/ (build or dependency folder)"));
                continue;
            }
            collect_tree(&path, &relative, output_absolute, files, excluded)?;
            continue;
        }
        if !file_type.is_file() {
            excluded.push(format!("{relative} (not a regular file)"));
            continue;
        }
        if name == "certificate.json"
            || name == "Cargo.lock"
            || name.ends_with(".stamp")
            || name.ends_with(".pyc")
            || name == ".DS_Store"
            || name == "Thumbs.db"
            || absolute(&path) == *output_absolute
        {
            excluded.push(format!("{relative} (generated)"));
            continue;
        }
        if name.ends_with(".ow") && is_generated_wrapper(&path) {
            excluded.push(format!("{relative} (generated wrapper)"));
            continue;
        }
        files.push(read_embedded(&path, &relative)?);
    }
    Ok(())
}

fn read_embedded(path: &Path, relative: &str) -> Result<EmbeddedFile, String> {
    validate_path(relative)?;
    let metadata = fs::metadata(path)
        .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(format!(
            "`{relative}` is {} bytes, more than the {MAX_FILE_BYTES} byte limit for one embedded file: keep large data out of the single file or use `ow compile --no-embed`",
            metadata.len()
        ));
    }
    let bytes =
        fs::read(path).map_err(|error| format!("could not read {}: {error}", path.display()))?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Ok(EmbeddedFile {
        path: relative.to_owned(),
        bytes,
        executable,
    })
}

fn is_generated_wrapper(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|text| text.starts_with("# OpenWork wrapper for the project in "))
        .unwrap_or(false)
}

fn absolute(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    // Lexical normalization: the file may not exist yet (the wrapper).
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn relative_inside(root: &Path, path: &Path) -> Option<String> {
    // Canonicalize both when possible so symlinked folders (macOS /tmp)
    // still compare equal.
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let relative = path.strip_prefix(&root).ok()?;
    let text = relative.to_string_lossy().replace('\\', "/");
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Extract a bundle into the cache and return the project folder.
/// Keyed by digest: the same app extracts once, a recompiled app gets
/// a fresh folder, and the folder is complete or absent.
pub(crate) fn extract(bundle: &Bundle, cache_root: &Path) -> Result<PathBuf, String> {
    let key = bundle
        .digest
        .strip_prefix("sha256:")
        .unwrap_or(&bundle.digest);
    let parent = cache_root.join("embedded");
    let destination = parent.join(&key[..key.len().min(32)]);
    let marker = destination.join(".ow-embedded-complete");
    if fs::read_to_string(&marker)
        .map(|text| text.trim() == bundle.digest)
        .unwrap_or(false)
    {
        // A Cargo.lock generated by a newer Cargo in the extracted
        // folder would stop an older Cargo from building the app; it
        // is regenerable and never part of the bundle, so drop it.
        if bundle.get("Cargo.lock").is_none() {
            let _ = fs::remove_file(destination.join("Cargo.lock"));
        }
        return Ok(destination);
    }
    fs::create_dir_all(&parent).map_err(|error| {
        format!(
            "could not create the build cache folder {}: {error}",
            parent.display()
        )
    })?;
    let temporary = parent.join(format!(
        ".extract-{}-{}",
        std::process::id(),
        &key[..key.len().min(8)]
    ));
    let _ = fs::remove_dir_all(&temporary);
    let write_all = |temporary: &Path| -> Result<(), String> {
        for file in &bundle.files {
            validate_path(&file.path)?;
            let target = temporary.join(&file.path);
            if let Some(folder) = target.parent() {
                fs::create_dir_all(folder)
                    .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
            }
            fs::write(&target, &file.bytes)
                .map_err(|error| format!("could not write {}: {error}", target.display()))?;
            #[cfg(unix)]
            if file.executable {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
            }
        }
        fs::write(temporary.join(".ow-embedded-complete"), &bundle.digest)
            .map_err(|error| format!("could not finish extracting the embedded app: {error}"))?;
        Ok(())
    };
    if let Err(error) = write_all(&temporary) {
        let _ = fs::remove_dir_all(&temporary);
        return Err(error);
    }
    // Another run may have extracted the same bundle meanwhile; its
    // complete folder wins and ours is discarded.
    if fs::read_to_string(&marker)
        .map(|text| text.trim() == bundle.digest)
        .unwrap_or(false)
    {
        let _ = fs::remove_dir_all(&temporary);
        return Ok(destination);
    }
    if destination.exists() {
        // An incomplete folder from an interrupted extraction. It is
        // inside our own cache and named by digest, so replacing it
        // cannot touch user files.
        let _ = fs::remove_dir_all(&destination);
    }
    match fs::rename(&temporary, &destination) {
        Ok(()) => Ok(destination),
        Err(_) if marker.exists() => {
            let _ = fs::remove_dir_all(&temporary);
            Ok(destination)
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&temporary);
            Err(format!(
                "could not extract the embedded app into {}: {error}",
                destination.display()
            ))
        }
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let value = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[(value >> 18) as usize & 63] as char);
        out.push(ALPHABET[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(value >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[value as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err("base64 length is not a multiple of 4".to_owned());
    }
    let value_of = |byte: u8| -> Result<u32, String> {
        match byte {
            b'A'..=b'Z' => Ok(u32::from(byte - b'A')),
            b'a'..=b'z' => Ok(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Ok(u32::from(byte - b'0') + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 character `{}`", byte as char)),
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index == bytes.len() / 4 - 1;
        let padding = chunk.iter().filter(|byte| **byte == b'=').count();
        if padding > 0 && (!last || padding > 2 || chunk[..4 - padding].contains(&b'=')) {
            return Err("base64 padding is misplaced".to_owned());
        }
        let mut value = 0u32;
        for byte in chunk {
            value = (value << 6) | if *byte == b'=' { 0 } else { value_of(*byte)? };
        }
        out.push((value >> 16) as u8);
        if padding < 2 {
            out.push((value >> 8) as u8);
        }
        if padding < 1 {
            out.push(value as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, bytes: &[u8]) -> EmbeddedFile {
        EmbeddedFile {
            path: path.to_owned(),
            bytes: bytes.to_vec(),
            executable: false,
        }
    }

    #[test]
    fn base64_round_trips_every_length() {
        for length in 0..64 {
            let bytes: Vec<u8> = (0..length).map(|index| (index * 37 % 256) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&bytes)).unwrap(), bytes);
        }
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("ab=c").is_err());
        assert!(base64_decode("ab*d").is_err());
    }

    #[test]
    fn render_and_parse_round_trip_and_detect_tampering() {
        let bundle = build(vec![
            file("main.ow", b"print asset_text(\"a.txt\")\n"),
            file("assets/a.txt", b"hello"),
            file("assets/blob.bin", &[0, 159, 255, 10]),
        ])
        .unwrap();
        let wrapper = format!("let project = \"demo\"\n{}", render(&bundle));
        let parsed = parse(&wrapper).unwrap().unwrap();
        assert_eq!(parsed.digest, bundle.digest);
        assert_eq!(parsed.files, bundle.files);
        assert_eq!(parsed.assets().len(), 2);

        // Flip one payload character: the per-file digest refuses it.
        let tampered = wrapper.replacen("aGVsbG8=", "bGVsbG8=", 1);
        assert!(parse(&tampered).is_err());
        // A legacy wrapper has no bundle.
        assert!(parse("let project = \"demo\"\n").unwrap().is_none());
    }

    #[test]
    fn build_refuses_unsafe_paths_and_oversized_files() {
        assert!(build(vec![file("../evil.txt", b"x")]).is_err());
        assert!(build(vec![file("/etc/passwd", b"x")]).is_err());
        assert!(build(vec![file("a.txt", b"x"), file("a.txt", b"y")]).is_err());
        let big = vec![0u8; MAX_FILE_BYTES + 1];
        assert!(build(vec![file("big.bin", &big)]).is_err());
    }
}
