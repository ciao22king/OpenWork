//! Publisher identity and in-file signatures (roadmap phase 2).
//!
//! `ow keygen` creates a local Ed25519 publisher key, `ow sign app.ow`
//! embeds a signature block in the file itself (comment lines, so the
//! app still runs and can be renamed freely), and `ow verify` reports
//! intact / modified / unsigned / revoked, plus whether the publisher
//! key is one the user explicitly trusted. Signing uses the system
//! `ssh-keygen -Y` (OpenSSH signatures), the same pattern as
//! `sqlite3` and `curl`: real cryptography, no new dependency, and a
//! clear error when the tool is missing. No home-grown crypto.
//!
//! Key rotation (`ow keygen --rotate`) archives the old key pair under
//! `keys/archive/` and generates a fresh one in its place. Signatures
//! made with the old key keep verifying because the publisher public
//! key travels inside each signed file; rotation only changes which
//! key signs *new* files. A rotated-in key is not trusted
//! automatically: trust is a separate, explicit consent recorded by
//! fingerprint in `trusted-publishers.tsv` (`ow trust publisher
//! <fingerprint>`), so `ow verify` can tell a known publisher from a
//! merely well-formed signature by a stranger.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BLOCK_START: &str = "# ow-signature v1";
const BLOCK_END: &str = "# ow-signature end";
const NAMESPACE: &str = "openwork";
const KEYGEN_USAGE: &str = "usage: ow keygen [name] [--rotate]";
const TRUST_PUBLISHER_USAGE: &str = "usage:\n  \
    ow trust publisher <fingerprint> [--label <name>]\n  \
    ow trust publisher list\n  \
    ow trust publisher forget <fingerprint>\n\
    `ow trust key ...` is an alias. The fingerprint is the \
    `SHA256:...` value `ow verify` prints; a full public key line is \
    also accepted and reduced to its fingerprint.";

/// Largest trusted-publisher store accepted, and most entries in it.
/// Both are far above any plausible hand-maintained list; they exist
/// so a corrupt or hostile file cannot make `ow verify` allocate
/// without bound.
const MAX_TRUSTED_BYTES: u64 = 1024 * 1024;
const MAX_TRUSTED_ENTRIES: usize = 1000;
/// Caps for the fields of an embedded signature block.
const MAX_PUBLISHER_CHARS: usize = 4096;
const MAX_SIGNATURE_HEX_CHARS: usize = 128 * 1024;

fn keys_dir() -> PathBuf {
    crate::trust::trust_home().join("keys")
}

fn trusted_path() -> PathBuf {
    crate::trust::trust_home().join("trusted-publishers.tsv")
}

fn revoked_path() -> PathBuf {
    crate::trust::trust_home().join("revoked.tsv")
}

fn ssh_keygen() -> Result<PathBuf, String> {
    if let Ok(path) = std::env::var("OW_SSH_KEYGEN") {
        if !path.trim().is_empty() {
            return Ok(PathBuf::from(path));
        }
    }
    let probe = Command::new("ssh-keygen")
        .arg("-?")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match probe {
        Ok(_) => Ok(PathBuf::from("ssh-keygen")),
        Err(_) => Err(
            "signing needs the system `ssh-keygen` (OpenSSH): install openssh-client and try again"
                .to_owned(),
        ),
    }
}

fn valid_key_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn set_private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

// ---------------------------------------------------------------------------
// Publisher public keys and fingerprints
// ---------------------------------------------------------------------------

const KEY_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// Validate an OpenSSH public key line and return its canonical form
/// (`<type> <base64>`, comment dropped): the comment is free text and
/// must not change the publisher identity, trust or revocation. The
/// base64 must be canonical and the blob inside it must really carry
/// the declared key type, so a relabelled key is rejected instead of
/// being fingerprinted as something it is not.
pub(crate) fn canonical_publisher(text: &str) -> Option<String> {
    let mut fields = text.split_whitespace();
    let key_type = fields.next()?;
    let encoded = fields.next()?;
    if !KEY_TYPES.contains(&key_type) || encoded.len() > MAX_PUBLISHER_CHARS {
        return None;
    }
    let blob = crate::embed::base64_decode(encoded).ok()?;
    if crate::embed::base64_encode(&blob) != encoded {
        return None;
    }
    // SSH wire format: uint32 length + type string, then key material.
    let type_len = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    let embedded_type = blob.get(4..4 + type_len)?;
    if embedded_type != key_type.as_bytes() || blob.len() <= 4 + type_len {
        return None;
    }
    if key_type == "ssh-ed25519" {
        // uint32 length (32) + the 32-byte public key, nothing else.
        let rest = &blob[4 + type_len..];
        if rest.len() != 36 || u32::from_be_bytes(rest[..4].try_into().ok()?) != 32 {
            return None;
        }
    }
    Some(format!("{key_type} {encoded}"))
}

/// OpenSSH fingerprint of a canonical public key: `SHA256:` plus the
/// unpadded base64 SHA-256 of the key blob, exactly what
/// `ssh-keygen -lf` prints.
pub(crate) fn publisher_fingerprint(canonical: &str) -> Option<String> {
    let encoded = canonical.split_whitespace().nth(1)?;
    let blob = crate::embed::base64_decode(encoded).ok()?;
    let digest = crate::certificate::digest(&blob);
    let encoded_digest = crate::embed::base64_encode(&digest);
    Some(format!("SHA256:{}", encoded_digest.trim_end_matches('=')))
}

/// Normalise a fingerprint as typed by the user (prefix optional,
/// padding optional) to the canonical `SHA256:<43 base64 chars>`.
fn normalize_fingerprint(text: &str) -> Option<String> {
    let text = text.trim();
    let body = text
        .strip_prefix("SHA256:")
        .or_else(|| text.strip_prefix("sha256:"))
        .unwrap_or(text)
        .trim_end_matches('=');
    if body.len() == 43
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
    {
        Some(format!("SHA256:{body}"))
    } else {
        None
    }
}

fn public_key_fingerprint(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    publisher_fingerprint(&canonical_publisher(text.trim())?)
}

// ---------------------------------------------------------------------------
// ow keygen [--rotate]
// ---------------------------------------------------------------------------

fn generate_key(tool: &Path, key: &Path) -> Result<(), String> {
    let status = Command::new(tool)
        .args(["-t", "ed25519", "-N", "", "-C", "openwork-publisher", "-f"])
        .arg(key)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
    if !status.success() {
        return Err("ssh-keygen could not create the key".to_owned());
    }
    set_private_file(key);
    Ok(())
}

struct KeygenOutcome {
    fingerprint: Option<String>,
    /// `(archived private key path, old fingerprint)` after a rotation.
    archived: Option<(PathBuf, Option<String>)>,
}

fn keygen_in(dir: &Path, name: &str, rotate: bool) -> Result<KeygenOutcome, String> {
    if !valid_key_name(name) {
        return Err(format!(
            "invalid key name `{name}`: use letters, digits, `-` and `_`, starting with a letter or digit"
        ));
    }
    create_private_dir(dir)?;
    let key = dir.join(name);
    let public = key.with_extension("pub");
    let tool = ssh_keygen()?;
    if !rotate {
        if key.exists() || public.exists() {
            return Err(format!(
                "key `{name}` already exists at {}; refusing to overwrite it (use `ow keygen {name} --rotate` to archive it and create a fresh key)",
                key.display()
            ));
        }
        generate_key(&tool, &key)?;
        return Ok(KeygenOutcome {
            fingerprint: public_key_fingerprint(&public),
            archived: None,
        });
    }
    if !key.exists() {
        return Err(format!(
            "no key `{name}` to rotate at {}; create one first with `ow keygen {name}`",
            key.display()
        ));
    }
    // Generate the replacement first, under a temporary name, so a
    // failure here leaves the current key untouched.
    let staged = dir.join(format!(".{name}-rotate-{}", std::process::id()));
    let staged_public = staged.with_extension("pub");
    if staged.exists() || staged_public.exists() {
        return Err(format!(
            "stale rotation staging file {} exists; remove it and try again",
            staged.display()
        ));
    }
    if let Err(error) = generate_key(&tool, &staged) {
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_file(&staged_public);
        return Err(error);
    }
    // Archive the old pair under the first free sequence number;
    // archived keys are never overwritten.
    let archive_dir = dir.join("archive");
    let archived = (|| -> Result<PathBuf, String> {
        create_private_dir(&archive_dir)?;
        let mut sequence = 1u32;
        let archived = loop {
            let candidate = archive_dir.join(format!("{name}-{sequence}"));
            if !candidate.exists() && !candidate.with_extension("pub").exists() {
                break candidate;
            }
            sequence += 1;
        };
        fs::rename(&key, &archived)
            .map_err(|e| format!("cannot archive {}: {e}", key.display()))?;
        set_private_file(&archived);
        if public.exists() {
            if let Err(error) = fs::rename(&public, archived.with_extension("pub")) {
                // Roll the private key back rather than split the pair.
                let _ = fs::rename(&archived, &key);
                return Err(format!("cannot archive {}: {error}", public.display()));
            }
        }
        Ok(archived)
    })();
    let archived = match archived {
        Ok(archived) => archived,
        Err(error) => {
            let _ = fs::remove_file(&staged);
            let _ = fs::remove_file(&staged_public);
            return Err(error);
        }
    };
    let old_fingerprint = public_key_fingerprint(&archived.with_extension("pub"));
    // Move the staged key into place; on failure put the old key back
    // so the publisher is never left without a signing key.
    let install = fs::rename(&staged, &key).and_then(|()| fs::rename(&staged_public, &public));
    if let Err(error) = install {
        let _ = fs::remove_file(&key);
        let _ = fs::remove_file(&public);
        let _ = fs::rename(&archived, &key);
        let _ = fs::rename(archived.with_extension("pub"), &public);
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_file(&staged_public);
        return Err(format!("cannot install the rotated key: {error}"));
    }
    set_private_file(&key);
    let fingerprint = public_key_fingerprint(&public);
    // Append-only rotation history next to the key: sequence, old and
    // new fingerprints, archive file name. Best effort: the rotation
    // itself already succeeded, so a history failure only warns.
    let history = dir.join(format!("{name}.rotations.tsv"));
    let line = format!(
        "{}\t{}\t{}\n",
        old_fingerprint.as_deref().unwrap_or("unknown"),
        fingerprint.as_deref().unwrap_or("unknown"),
        archived
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    if let Ok(mut file) = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&history)
    {
        let _ = file.write_all(line.as_bytes());
        set_private_file(&history);
    }
    Ok(KeygenOutcome {
        fingerprint,
        archived: Some((archived, old_fingerprint)),
    })
}

pub(crate) fn keygen_command(args: &[String]) -> Result<i32, String> {
    let mut name: Option<String> = None;
    let mut rotate = false;
    for arg in args {
        match arg.as_str() {
            "--rotate" => {
                if rotate {
                    return Err(format!("--rotate given twice\n{KEYGEN_USAGE}"));
                }
                rotate = true;
            }
            "-h" | "--help" => {
                println!("{KEYGEN_USAGE}");
                println!(
                    "create a publisher key; --rotate archives the old key under keys/archive/ and creates a fresh one"
                );
                return Ok(0);
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option `{flag}`\n{KEYGEN_USAGE}"));
            }
            candidate => {
                if name.is_some() {
                    return Err(format!("keygen takes one key name\n{KEYGEN_USAGE}"));
                }
                name = Some(candidate.to_owned());
            }
        }
    }
    let name = name.unwrap_or_else(|| "publisher".to_owned());
    let dir = keys_dir();
    let outcome = keygen_in(&dir, &name, rotate)?;
    let key = dir.join(&name);
    if let Some((archived, old_fingerprint)) = &outcome.archived {
        println!(
            "archived previous key `{name}`{} at {}",
            old_fingerprint
                .as_ref()
                .map(|fingerprint| format!(" ({fingerprint})"))
                .unwrap_or_default(),
            archived.display()
        );
        println!(
            "apps signed with the old key still verify: the publisher key travels inside each signed file"
        );
    }
    println!("publisher key created: {}", key.display());
    if let Ok(public) = fs::read_to_string(key.with_extension("pub")) {
        println!("public key: {}", public.trim());
    }
    if let Some(fingerprint) = &outcome.fingerprint {
        println!("fingerprint: {fingerprint}");
        println!(
            "trust this key explicitly with `ow trust publisher {fingerprint}`; rotation never trusts a new key automatically"
        );
    }
    println!("back up the private key file; losing it means a new publisher identity");
    Ok(0)
}

// ---------------------------------------------------------------------------
// Trusted publishers (explicit consent, persisted by fingerprint)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrustedPublisher {
    fingerprint: String,
    label: String,
    /// Canonical public key when the user trusted by key line rather
    /// than by fingerprint alone; empty otherwise.
    public_key: String,
}

fn read_trusted(path: &Path) -> Result<Vec<TrustedPublisher>, String> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => return Ok(Vec::new()),
    };
    if metadata.len() > MAX_TRUSTED_BYTES {
        return Err(format!(
            "{} is {} bytes, more than the {MAX_TRUSTED_BYTES} byte limit for the trusted publisher list; refusing to read it",
            path.display(),
            metadata.len()
        ));
    }
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |why: &str| {
            format!(
                "{} line {} is not a valid trusted publisher ({why}); fix it or remove the line",
                path.display(),
                number + 1
            )
        };
        let mut fields = line.splitn(3, '\t');
        let fingerprint = fields
            .next()
            .and_then(normalize_fingerprint)
            .ok_or_else(|| bad("bad fingerprint"))?;
        let label = fields.next().unwrap_or_default().to_owned();
        let public_key = fields.next().unwrap_or_default().to_owned();
        if label.chars().count() > 64 || label.chars().any(char::is_control) {
            return Err(bad("bad label"));
        }
        if !public_key.is_empty() {
            match canonical_publisher(&public_key) {
                Some(canonical)
                    if publisher_fingerprint(&canonical).as_deref()
                        == Some(fingerprint.as_str()) =>
                {
                    // Stored key agrees with the trusted fingerprint.
                }
                _ => return Err(bad("public key does not match the fingerprint")),
            }
        }
        if !seen.insert(fingerprint.clone()) {
            return Err(bad("duplicate fingerprint"));
        }
        entries.push(TrustedPublisher {
            fingerprint,
            label,
            public_key,
        });
        if entries.len() > MAX_TRUSTED_ENTRIES {
            return Err(format!(
                "{} lists more than {MAX_TRUSTED_ENTRIES} trusted publishers; refusing to read it",
                path.display()
            ));
        }
    }
    Ok(entries)
}

fn write_trusted(path: &Path, entries: &[TrustedPublisher]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let mut text = String::from("# ow trusted publishers: fingerprint, label, public key\n");
    for entry in entries {
        text.push_str(&format!(
            "{}\t{}\t{}\n",
            entry.fingerprint, entry.label, entry.public_key
        ));
    }
    // Write-then-rename in the same directory, so a crash cannot leave
    // a half-written trust list behind.
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&temporary, text)
        .map_err(|e| format!("cannot write {}: {e}", temporary.display()))?;
    set_private_file(&temporary);
    fs::rename(&temporary, path).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("cannot write {}: {e}", path.display())
    })
}

/// Resolve what the user typed (fingerprint or full public key line)
/// to `(fingerprint, canonical public key if known)`.
fn resolve_publisher_argument(text: &str) -> Result<(String, String), String> {
    if let Some(fingerprint) = normalize_fingerprint(text) {
        return Ok((fingerprint, String::new()));
    }
    if let Some(canonical) = canonical_publisher(text) {
        if let Some(fingerprint) = publisher_fingerprint(&canonical) {
            return Ok((fingerprint, canonical));
        }
    }
    Err(format!(
        "`{text}` is neither a publisher fingerprint (`SHA256:...`, as printed by `ow verify`) nor an OpenSSH public key line\n{TRUST_PUBLISHER_USAGE}"
    ))
}

/// `ow trust publisher|key ...`, dispatched from `main` before the
/// permission-consent `ow trust list|forget <app>` surface.
pub(crate) fn trust_publisher_command(args: &[String]) -> Result<i32, String> {
    let Some((_, rest)) = args.split_first() else {
        return Err(TRUST_PUBLISHER_USAGE.to_owned());
    };
    let path = trusted_path();
    match rest {
        [sub] if sub == "list" => {
            let entries = read_trusted(&path)?;
            if entries.is_empty() {
                println!(
                    "no trusted publishers; `ow verify` reports every signed app as untrusted"
                );
                println!("trust one with `ow trust publisher <fingerprint>`");
                return Ok(0);
            }
            for entry in &entries {
                if entry.label.is_empty() {
                    println!("trusted {}", entry.fingerprint);
                } else {
                    println!("trusted {} ({})", entry.fingerprint, entry.label);
                }
            }
            Ok(0)
        }
        [sub, target] if sub == "forget" || sub == "remove" => {
            let (fingerprint, _) = resolve_publisher_argument(target)?;
            let entries = read_trusted(&path)?;
            let kept: Vec<TrustedPublisher> = entries
                .iter()
                .filter(|entry| entry.fingerprint != fingerprint)
                .cloned()
                .collect();
            if kept.len() == entries.len() {
                return Err(format!(
                    "publisher {fingerprint} is not trusted (see `ow trust publisher list`)"
                ));
            }
            write_trusted(&path, &kept)?;
            println!("forgot trusted publisher {fingerprint}; its apps verify as untrusted again");
            Ok(0)
        }
        _ => {
            // Add: optional `add`, then fingerprint or key line (which
            // may arrive as several shell words), optional --label.
            let mut words: Vec<String> = Vec::new();
            let mut label = String::new();
            let mut iter = rest.iter().peekable();
            if iter.peek().is_some_and(|first| first.as_str() == "add") {
                iter.next();
            }
            while let Some(arg) = iter.next() {
                if arg == "--label" {
                    let Some(value) = iter.next() else {
                        return Err(format!("--label needs a value\n{TRUST_PUBLISHER_USAGE}"));
                    };
                    label = value.clone();
                } else if let Some(value) = arg.strip_prefix("--label=") {
                    label = value.to_owned();
                } else if arg.starts_with("--") {
                    return Err(format!("unknown option `{arg}`\n{TRUST_PUBLISHER_USAGE}"));
                } else {
                    words.push(arg.clone());
                }
            }
            if words.is_empty() {
                return Err(TRUST_PUBLISHER_USAGE.to_owned());
            }
            if label.chars().count() > 64 || label.chars().any(char::is_control) {
                return Err(
                    "label must be at most 64 characters with no control characters".to_owned(),
                );
            }
            let (fingerprint, public_key) = resolve_publisher_argument(&words.join(" "))?;
            let mut entries = read_trusted(&path)?;
            if let Some(existing) = entries
                .iter_mut()
                .find(|entry| entry.fingerprint == fingerprint)
            {
                let mut changed = false;
                if !label.is_empty() && existing.label != label {
                    existing.label = label;
                    changed = true;
                }
                if existing.public_key.is_empty() && !public_key.is_empty() {
                    existing.public_key = public_key;
                    changed = true;
                }
                if changed {
                    write_trusted(&path, &entries)?;
                    println!(
                        "publisher {fingerprint} was already trusted; details updated in {}",
                        path.display()
                    );
                } else {
                    println!("publisher {fingerprint} is already trusted");
                }
                return Ok(0);
            }
            entries.push(TrustedPublisher {
                fingerprint: fingerprint.clone(),
                label: label.clone(),
                public_key,
            });
            write_trusted(&path, &entries)?;
            if label.is_empty() {
                println!(
                    "trusted publisher {fingerprint} (saved in {})",
                    path.display()
                );
            } else {
                println!(
                    "trusted publisher {fingerprint} ({label}) (saved in {})",
                    path.display()
                );
            }
            println!("`ow verify` now reports apps signed by this key as trusted");
            Ok(0)
        }
    }
}

// ---------------------------------------------------------------------------
// ow sign
// ---------------------------------------------------------------------------

enum Split {
    Unsigned(String),
    Signed {
        canonical: String,
        fields: Vec<(String, String)>,
    },
    /// A signature block is present but malformed: wrong place, junk
    /// after it, missing fields. Verification must fail, not fall back
    /// to "unsigned" — appending code after the block is tampering.
    Malformed,
}

/// Split a signed file into canonical content and signature fields.
/// The block must be the last thing in the file (blank lines aside):
/// anything after `# ow-signature end` is not covered by the
/// signature, so it is treated as modification, never ignored.
fn split_signature(text: &str) -> Split {
    let start = if text.starts_with(BLOCK_START) {
        Some(0)
    } else {
        text.rfind(&format!("\n{BLOCK_START}")).map(|at| at + 1)
    };
    let Some(start) = start else {
        return Split::Unsigned(text.to_owned());
    };
    let block = &text[start..];
    let mut lines = block.lines();
    if lines.next() != Some(BLOCK_START) {
        return Split::Malformed;
    }
    let mut fields = Vec::new();
    let mut ended = false;
    for line in lines {
        if ended {
            if !line.trim().is_empty() {
                return Split::Malformed;
            }
            continue;
        }
        if line == BLOCK_END {
            ended = true;
            continue;
        }
        let Some(rest) = line.strip_prefix("# ow-") else {
            return Split::Malformed;
        };
        let Some((key, value)) = rest.split_once(": ") else {
            return Split::Malformed;
        };
        if fields.iter().any(|(existing, _)| existing == key) {
            return Split::Malformed;
        }
        fields.push((key.to_owned(), value.trim().to_owned()));
    }
    if !ended {
        return Split::Malformed;
    }
    Split::Signed {
        canonical: text[..start].to_owned(),
        fields,
    }
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// A fresh private staging directory for sign/verify scratch files:
/// unique per call and created with `create_dir`, so a pre-planted
/// symlink at a predictable path is never followed.
fn staging_dir(tag: &str) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    for attempt in 0..16u32 {
        let dir =
            std::env::temp_dir().join(format!("ow-{tag}-{}-{nanos}-{attempt}", std::process::id()));
        match fs::create_dir(&dir) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
                }
                return Ok(dir);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("cannot stage {tag}: {error}")),
        }
    }
    Err(format!("cannot stage {tag}: no free staging directory"))
}

pub(crate) fn sign_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut key_name = "publisher".to_owned();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--key" {
            let Some(value) = iter.next() else {
                return Err("usage: ow sign <file.ow> [--key <name>]".to_owned());
            };
            key_name = value.clone();
        } else if let Some(value) = arg.strip_prefix("--key=") {
            key_name = value.to_owned();
        } else if arg.starts_with("--") {
            return Err(format!(
                "unknown option `{arg}`\nusage: ow sign <file.ow> [--key <name>]"
            ));
        } else if path.is_none() {
            path = Some(arg.clone());
        } else {
            return Err("usage: ow sign <file.ow> [--key <name>]".to_owned());
        }
    }
    let Some(path) = path else {
        return Err("usage: ow sign <file.ow> [--key <name>]".to_owned());
    };
    if !valid_key_name(&key_name) {
        return Err(format!(
            "invalid key name `{key_name}`: use letters, digits, `-` and `_`"
        ));
    }
    let key = keys_dir().join(&key_name);
    if !key.exists() {
        return Err(format!(
            "no publisher key `{key_name}`: create one with `ow keygen`"
        ));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let canonical = match split_signature(&text) {
        Split::Unsigned(text) => text,
        Split::Signed { canonical, .. } => canonical,
        Split::Malformed => {
            return Err(format!(
                "{path} carries a malformed signature block; remove it by hand before re-signing"
            ));
        }
    };
    let public = fs::read_to_string(key.with_extension("pub"))
        .map_err(|e| format!("cannot read the public key: {e}"))?;
    let Some(publisher) = canonical_publisher(public.trim()) else {
        return Err(format!(
            "the public key {} is not a valid OpenSSH public key line",
            key.with_extension("pub").display()
        ));
    };

    let tool = ssh_keygen()?;
    let dir = staging_dir("sign")?;
    let staged = dir.join("app.ow");
    let signed_result = (|| -> Result<String, String> {
        fs::write(&staged, &canonical).map_err(|e| format!("cannot stage signing: {e}"))?;
        let status = Command::new(&tool)
            .args(["-Y", "sign", "-f"])
            .arg(&key)
            .args(["-n", NAMESPACE])
            .arg(&staged)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
        let signature = fs::read_to_string(dir.join("app.ow.sig")).unwrap_or_default();
        if !status.success() || signature.is_empty() {
            return Err("ssh-keygen could not sign the app".to_owned());
        }
        Ok(signature)
    })();
    let _ = fs::remove_dir_all(&dir);
    let signature = signed_result?;
    let encoded: String = signature
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join("");
    let mut signed = canonical;
    if !signed.ends_with('\n') {
        signed.push('\n');
    }
    signed.push_str(&format!(
        "{BLOCK_START}\n# ow-publisher: {publisher}\n# ow-signature-hex: {encoded}\n{BLOCK_END}\n"
    ));
    fs::write(&path, &signed).map_err(|e| format!("cannot write {path}: {e}"))?;
    let fingerprint = publisher_fingerprint(&publisher).unwrap_or_default();
    println!("signed {path} with key `{key_name}` ({fingerprint}; signature embedded in the file)");
    crate::owsap::audit("sign", "-", &format!("app={path} key={key_name}"));
    Ok(0)
}

// ---------------------------------------------------------------------------
// Verification
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VerifyOutcome {
    Unsigned,
    Intact {
        /// Canonical publisher public key from the signature block.
        publisher: String,
        fingerprint: String,
        /// The user recorded explicit consent for this fingerprint
        /// with `ow trust publisher`. Intact but untrusted means the
        /// signature is real and the publisher is a stranger.
        trusted: bool,
        label: Option<String>,
    },
    Modified,
    Revoked {
        publisher: String,
        fingerprint: String,
    },
}

/// Revoked publishers from `revoked.tsv`: one entry per line, either a
/// full public key line or a `SHA256:` fingerprint. Revocation wins
/// over trust.
fn is_revoked(path: &Path, canonical: &str, fingerprint: &str) -> bool {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines().map(str::trim).any(|line| {
        !line.is_empty()
            && !line.starts_with('#')
            && (normalize_fingerprint(line).as_deref() == Some(fingerprint)
                || canonical_publisher(line).as_deref() == Some(canonical))
    })
}

pub(crate) fn verify_signed(path: &Path) -> Result<VerifyOutcome, String> {
    verify_signed_with(path, &trusted_path(), &revoked_path())
}

fn verify_signed_with(
    path: &Path,
    trusted_file: &Path,
    revoked_file: &Path,
) -> Result<VerifyOutcome, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let (canonical, fields) = match split_signature(&text) {
        Split::Unsigned(_) => return Ok(VerifyOutcome::Unsigned),
        Split::Malformed => return Ok(VerifyOutcome::Modified),
        Split::Signed { canonical, fields } => (canonical, fields),
    };
    let (Some(publisher_field), Some(encoded)) =
        (field(&fields, "publisher"), field(&fields, "signature-hex"))
    else {
        return Ok(VerifyOutcome::Modified);
    };
    let Some(publisher) = canonical_publisher(publisher_field) else {
        return Ok(VerifyOutcome::Modified);
    };
    let Some(fingerprint) = publisher_fingerprint(&publisher) else {
        return Ok(VerifyOutcome::Modified);
    };
    if is_revoked(revoked_file, &publisher, &fingerprint) {
        return Ok(VerifyOutcome::Revoked {
            publisher,
            fingerprint,
        });
    }
    if encoded.len() > MAX_SIGNATURE_HEX_CHARS || encoded.len() % 2 != 0 {
        return Ok(VerifyOutcome::Modified);
    }
    let mut signature = Vec::with_capacity(encoded.len() / 2);
    for pair in encoded.as_bytes().chunks(2) {
        let hex = std::str::from_utf8(pair).unwrap_or("");
        match u8::from_str_radix(hex, 16) {
            Ok(byte) => signature.push(byte),
            Err(_) => return Ok(VerifyOutcome::Modified),
        }
    }
    let tool = ssh_keygen()?;
    let dir = staging_dir("verify")?;
    let verified = (|| -> Result<bool, String> {
        let allowed = dir.join("allowed_signers");
        let sig = dir.join("app.sig");
        fs::write(&allowed, format!("openwork {publisher}\n"))
            .map_err(|e| format!("cannot stage verification: {e}"))?;
        fs::write(&sig, &signature).map_err(|e| format!("cannot stage verification: {e}"))?;
        let mut child = Command::new(&tool)
            .args(["-Y", "verify", "-f"])
            .arg(&allowed)
            .args(["-I", "openwork", "-n", NAMESPACE, "-s"])
            .arg(&sig)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(canonical.as_bytes());
        }
        let status = child
            .wait()
            .map_err(|e| format!("verification failed to run: {e}"))?;
        Ok(status.success())
    })();
    let _ = fs::remove_dir_all(&dir);
    if !verified? {
        return Ok(VerifyOutcome::Modified);
    }
    // Consent is checked only for a signature that actually verifies:
    // a tampered file is MODIFIED whether or not its publisher was
    // trusted. A corrupt trust list fails closed with an error.
    let trusted_entries = read_trusted(trusted_file)?;
    let consent = trusted_entries
        .iter()
        .find(|entry| entry.fingerprint == fingerprint);
    Ok(VerifyOutcome::Intact {
        publisher,
        fingerprint,
        trusted: consent.is_some(),
        label: consent
            .map(|entry| entry.label.clone())
            .filter(|label| !label.is_empty()),
    })
}

pub(crate) fn describe_outcome(outcome: &VerifyOutcome) -> String {
    match outcome {
        VerifyOutcome::Unsigned => "unsigned (no embedded signature)".to_owned(),
        VerifyOutcome::Intact {
            fingerprint,
            trusted: true,
            label,
            ..
        } => match label {
            Some(label) => {
                format!("signed and intact, publisher {fingerprint} (trusted publisher: {label})")
            }
            None => format!("signed and intact, publisher {fingerprint} (trusted publisher)"),
        },
        VerifyOutcome::Intact {
            fingerprint,
            trusted: false,
            ..
        } => format!(
            "signed and intact, publisher {fingerprint} (untrusted publisher; \
             run `ow trust publisher {fingerprint}` to trust this key)"
        ),
        VerifyOutcome::Modified => "MODIFIED after signing: signature does not match".to_owned(),
        VerifyOutcome::Revoked { fingerprint, .. } => {
            format!("publisher key REVOKED: {fingerprint}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("ow-identity-{tag}-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn ssh_available() -> bool {
        ssh_keygen().is_ok()
    }

    /// A syntactically valid Ed25519 public key line built by hand.
    fn sample_publisher(key_byte: u8) -> String {
        let mut blob = Vec::new();
        blob.extend_from_slice(&11u32.to_be_bytes());
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32u32.to_be_bytes());
        blob.extend_from_slice(&[key_byte; 32]);
        format!("ssh-ed25519 {}", crate::embed::base64_encode(&blob))
    }

    #[test]
    fn split_signature_requires_the_block_last() {
        let signed = "print 1\n# ow-signature v1\n# ow-publisher: ssh-ed25519 AAAA x\n# ow-signature-hex: ab12\n# ow-signature end\n";
        match split_signature(signed) {
            Split::Signed { canonical, fields } => {
                assert_eq!(canonical, "print 1\n");
                assert_eq!(field(&fields, "publisher"), Some("ssh-ed25519 AAAA x"));
                assert_eq!(field(&fields, "signature-hex"), Some("ab12"));
            }
            _ => panic!("expected a signed split"),
        }
        assert!(matches!(split_signature("print 1\n"), Split::Unsigned(_)));
        // Code appended after the block is tampering, not "unsigned".
        let appended = format!("{signed}print \"pwned\"\n");
        assert!(matches!(split_signature(&appended), Split::Malformed));
        // Missing end, duplicate fields and junk lines are malformed.
        assert!(matches!(
            split_signature("print 1\n# ow-signature v1\n# ow-publisher: x\n"),
            Split::Malformed
        ));
        assert!(matches!(
            split_signature(
                "print 1\n# ow-signature v1\n# ow-publisher: a\n# ow-publisher: b\n# ow-signature end\n"
            ),
            Split::Malformed
        ));
        assert!(matches!(
            split_signature("print 1\n# ow-signature v1\nprint 2\n# ow-signature end\n"),
            Split::Malformed
        ));
        // Trailing blank lines stay fine.
        assert!(matches!(
            split_signature(&format!("{signed}\n\n")),
            Split::Signed { .. }
        ));
    }

    #[test]
    fn canonical_publisher_drops_the_comment_and_rejects_relabels() {
        let key = sample_publisher(7);
        assert_eq!(
            canonical_publisher(&format!("{key} alice@laptop")).as_deref(),
            Some(key.as_str())
        );
        // Same blob relabelled as RSA, non-canonical base64, garbage.
        let blob = key.split_whitespace().nth(1).unwrap();
        assert!(canonical_publisher(&format!("ssh-rsa {blob}")).is_none());
        assert!(canonical_publisher("ssh-ed25519 not!base64").is_none());
        assert!(canonical_publisher("ssh-ed25519 AAAA").is_none());
        assert!(canonical_publisher("").is_none());
        // Fingerprint shape and normalisation round-trip.
        let fingerprint = publisher_fingerprint(&key).expect("fingerprint");
        assert!(fingerprint.starts_with("SHA256:"));
        assert_eq!(fingerprint.len(), "SHA256:".len() + 43);
        assert_eq!(
            normalize_fingerprint(&fingerprint).as_deref(),
            Some(fingerprint.as_str())
        );
        assert_eq!(
            normalize_fingerprint(&format!("{}=", &fingerprint["SHA256:".len()..])).as_deref(),
            Some(fingerprint.as_str())
        );
        assert!(normalize_fingerprint("SHA256:too-short").is_none());
        assert!(normalize_fingerprint("SHA256:!!!!").is_none());
        assert_ne!(
            publisher_fingerprint(&sample_publisher(8)).unwrap(),
            fingerprint
        );
    }

    #[test]
    fn trusted_store_roundtrip_and_corruption_fails_closed() {
        let dir = temp_dir("trusted");
        let path = dir.join("trusted-publishers.tsv");
        assert!(read_trusted(&path).unwrap().is_empty());
        let key = sample_publisher(3);
        let fingerprint = publisher_fingerprint(&key).unwrap();
        let entries = vec![TrustedPublisher {
            fingerprint: fingerprint.clone(),
            label: "Alice".to_owned(),
            public_key: key.clone(),
        }];
        write_trusted(&path, &entries).unwrap();
        assert_eq!(read_trusted(&path).unwrap(), entries);
        // Duplicate fingerprints and key/fingerprint mismatches error.
        let other = publisher_fingerprint(&sample_publisher(4)).unwrap();
        fs::write(
            &path,
            format!("{fingerprint}\t\t{key}\n{fingerprint}\t\t\n"),
        )
        .unwrap();
        assert!(read_trusted(&path).unwrap_err().contains("duplicate"));
        fs::write(&path, format!("{other}\t\t{key}\n")).unwrap();
        assert!(read_trusted(&path).unwrap_err().contains("does not match"));
        fs::write(&path, "not-a-fingerprint\n").unwrap();
        assert!(read_trusted(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_publisher_argument_accepts_fingerprint_or_key() {
        let key = sample_publisher(9);
        let fingerprint = publisher_fingerprint(&key).unwrap();
        assert_eq!(
            resolve_publisher_argument(&fingerprint).unwrap(),
            (fingerprint.clone(), String::new())
        );
        assert_eq!(
            resolve_publisher_argument(&format!("{key} bob")).unwrap(),
            (fingerprint, key)
        );
        assert!(resolve_publisher_argument("hello").is_err());
    }

    #[test]
    fn describe_outcome_names_trust_state() {
        let fingerprint = "SHA256:abc".to_owned();
        let untrusted = VerifyOutcome::Intact {
            publisher: "ssh-ed25519 AAAA".to_owned(),
            fingerprint: fingerprint.clone(),
            trusted: false,
            label: None,
        };
        let text = describe_outcome(&untrusted);
        assert!(text.contains("signed and intact"), "{text}");
        assert!(text.contains("untrusted publisher"), "{text}");
        assert!(text.contains("ow trust publisher SHA256:abc"), "{text}");
        let trusted = VerifyOutcome::Intact {
            publisher: "ssh-ed25519 AAAA".to_owned(),
            fingerprint,
            trusted: true,
            label: Some("Alice".to_owned()),
        };
        assert!(describe_outcome(&trusted).contains("trusted publisher: Alice"));
    }

    #[test]
    fn keygen_refuses_overwrite_and_bad_names() {
        let dir = temp_dir("keygen");
        assert!(keygen_in(&dir, "../evil", false).is_err());
        assert!(keygen_in(&dir, "-dash", false).is_err());
        if !ssh_available() {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let outcome = keygen_in(&dir, "publisher", false).unwrap();
        assert!(outcome.fingerprint.is_some());
        assert!(outcome.archived.is_none());
        assert!(keygen_in(&dir, "publisher", false).is_err());
        // Rotating a key that does not exist is an error, not a create.
        assert!(keygen_in(&dir, "missing", true).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_archives_old_key_and_old_signatures_still_verify() {
        if !ssh_available() {
            return;
        }
        let dir = temp_dir("rotate");
        let keys = dir.join("keys");
        let first = keygen_in(&keys, "publisher", false).unwrap();
        let old_fingerprint = first.fingerprint.clone().expect("old fingerprint");
        // Cross-check our fingerprint against ssh-keygen itself.
        let tool = ssh_keygen().unwrap();
        let output = Command::new(&tool)
            .arg("-lf")
            .arg(keys.join("publisher.pub"))
            .output()
            .unwrap();
        let listed = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            listed.split_whitespace().nth(1) == Some(old_fingerprint.as_str()),
            "ssh-keygen says {listed}, we computed {old_fingerprint}"
        );
        // Sign an app with the old key through the real command path
        // pieces: stage the signature exactly as sign_command does by
        // calling it with OW_HOME pointed at the temp dir is racy in
        // parallel tests, so sign via ssh-keygen directly here and
        // verify through verify_signed_with.
        let app = dir.join("app.ow");
        fs::write(&app, "print \"hi\"\n").unwrap();
        let sign_with = |key: &Path, target: &Path| {
            let staged = dir.join("stage.ow");
            let canonical = match split_signature(&fs::read_to_string(target).unwrap()) {
                Split::Unsigned(text) => text,
                Split::Signed { canonical, .. } => canonical,
                Split::Malformed => panic!("malformed"),
            };
            fs::write(&staged, &canonical).unwrap();
            let _ = fs::remove_file(dir.join("stage.ow.sig"));
            let status = Command::new(&tool)
                .args(["-Y", "sign", "-f"])
                .arg(key)
                .args(["-n", NAMESPACE])
                .arg(&staged)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            let signature = fs::read_to_string(dir.join("stage.ow.sig")).unwrap();
            let encoded: String = signature.bytes().map(|b| format!("{b:02x}")).collect();
            let publisher = canonical_publisher(
                fs::read_to_string(key.with_extension("pub"))
                    .unwrap()
                    .trim(),
            )
            .unwrap();
            fs::write(
                target,
                format!(
                    "{canonical}{BLOCK_START}\n# ow-publisher: {publisher}\n# ow-signature-hex: {encoded}\n{BLOCK_END}\n"
                ),
            )
            .unwrap();
        };
        sign_with(&keys.join("publisher"), &app);
        let trusted = dir.join("trusted.tsv");
        let revoked = dir.join("revoked.tsv");
        // Intact but untrusted before consent.
        match verify_signed_with(&app, &trusted, &revoked).unwrap() {
            VerifyOutcome::Intact {
                fingerprint,
                trusted,
                ..
            } => {
                assert_eq!(fingerprint, old_fingerprint);
                assert!(!trusted);
            }
            other => panic!("expected intact, got {other:?}"),
        }
        // Record consent for the old key, then rotate.
        write_trusted(
            &trusted,
            &[TrustedPublisher {
                fingerprint: old_fingerprint.clone(),
                label: "Me".to_owned(),
                public_key: String::new(),
            }],
        )
        .unwrap();
        let rotated = keygen_in(&keys, "publisher", true).unwrap();
        let new_fingerprint = rotated.fingerprint.clone().expect("new fingerprint");
        assert_ne!(new_fingerprint, old_fingerprint);
        let (archived, archived_fingerprint) = rotated.archived.clone().expect("archived");
        assert_eq!(archived, keys.join("archive").join("publisher-1"));
        assert_eq!(
            archived_fingerprint.as_deref(),
            Some(old_fingerprint.as_str())
        );
        assert!(archived.is_file());
        assert!(archived.with_extension("pub").is_file());
        assert!(keys.join("publisher").is_file());
        let history = fs::read_to_string(keys.join("publisher.rotations.tsv")).unwrap();
        assert!(history.contains(&old_fingerprint) && history.contains(&new_fingerprint));
        // The old signature still verifies, and stays trusted.
        match verify_signed_with(&app, &trusted, &revoked).unwrap() {
            VerifyOutcome::Intact {
                fingerprint,
                trusted,
                label,
                ..
            } => {
                assert_eq!(fingerprint, old_fingerprint);
                assert!(trusted);
                assert_eq!(label.as_deref(), Some("Me"));
            }
            other => panic!("expected intact after rotation, got {other:?}"),
        }
        // A new signature uses the new key and is untrusted until the
        // user consents to the new fingerprint explicitly.
        let app2 = dir.join("app2.ow");
        fs::write(&app2, "print \"new\"\n").unwrap();
        sign_with(&keys.join("publisher"), &app2);
        match verify_signed_with(&app2, &trusted, &revoked).unwrap() {
            VerifyOutcome::Intact {
                fingerprint,
                trusted,
                ..
            } => {
                assert_eq!(fingerprint, new_fingerprint);
                assert!(!trusted);
            }
            other => panic!("expected intact, got {other:?}"),
        }
        // Tampering and appending after the block both fail; revoking
        // the old fingerprint wins over the recorded trust.
        let text = fs::read_to_string(&app).unwrap();
        fs::write(&app, format!("{text}print \"pwned\"\n")).unwrap();
        assert_eq!(
            verify_signed_with(&app, &trusted, &revoked).unwrap(),
            VerifyOutcome::Modified
        );
        fs::write(&app, &text).unwrap();
        fs::write(&revoked, format!("{old_fingerprint}\n")).unwrap();
        assert!(matches!(
            verify_signed_with(&app, &trusted, &revoked).unwrap(),
            VerifyOutcome::Revoked { .. }
        ));
        // A second rotation archives as publisher-2, never overwriting.
        let again = keygen_in(&keys, "publisher", true).unwrap();
        assert_eq!(
            again.archived.expect("archived").0,
            keys.join("archive").join("publisher-2")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
