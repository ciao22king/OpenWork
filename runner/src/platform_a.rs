//! Roadmap phases 2-4, first honest slices: `ow migrate`, `ow portable`
//! and `ow sandbox`.
//!
//! What these commands really do today, and what they do not:
//!
//! - `migrate` (phase 2) adds or updates a machine-readable metadata
//!   comment block at the top of a `.ow` file. It does not sign anything,
//!   does not invent a publisher and does not grant permissions: unknown
//!   fields stay `unknown`/`none` until a human fills them in.
//! - `portable` (phase 3) writes a JSON bundle *manifest* describing the
//!   app and the runtimes detected on this machine (path, probed
//!   version, parsed version, binary architecture vs this machine),
//!   compares them against the app's runtime requirement (plus any
//!   `--require python>=3.10` given on the command line) with a clear
//!   per-requirement verdict, and can print a doctor-style report. It
//!   does not copy, download or bundle any runtime: the manifest says
//!   so explicitly (`"bundled": false`).
//! - `sandbox` (phase 4) reports the sandbox level `ow run
//!   --quarantine` enforces on this machine. That is `strong` only
//!   when the wired tool (bubblewrap+seccomp on Linux, sandbox-exec
//!   on macOS) passes the live OWSAP probe
//!   (`crate::owsap::probe_strong`, same setup as a real run);
//!   otherwise it is `brokered`, with the probe's reason. Detecting a
//!   tool that is not wired into the runner (`firejail`) never
//!   upgrades the report. Kernel hardening that is only detected
//!   (Landlock) is declared not enforced, with the reason.
//!
//! Zero dependencies, MSRV 1.75.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Metadata block markers written into `.ow` files by `ow migrate`.
const META_BEGIN: &str = "# --- OpenWork metadata (format 2) ---";
const META_END: &str = "# --- end OpenWork metadata ---";
const META_PREFIX: &str = "# ow-meta:";
/// Current metadata format version written by this `ow`.
const META_FORMAT: u32 = 2;

fn ow_version() -> &'static str {
    option_env!("CARGO_PKG_VERSION").unwrap_or("dev")
}

// ---------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------

/// Escape a string for inclusion in a JSON string literal.
fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

/// A metadata/policy value must fit on one comment line.
fn clean_value(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("value must not be empty".to_owned());
    }
    if value.chars().any(|ch| ch.is_control()) {
        return Err(format!("value `{value}` contains control characters"));
    }
    Ok(value.to_owned())
}

/// Find `name` on the given `PATH` value. On Windows the usual
/// executable extensions are tried as well. Presence only: the file is
/// never executed here.
fn find_in_path(name: &str, path_var: Option<OsString>) -> Option<PathBuf> {
    let path_var = path_var?;
    let extensions: &[&str] = if cfg!(windows) {
        &["", ".exe", ".bat", ".cmd"]
    } else {
        &[""]
    };
    for dir in env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for ext in extensions {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Write `contents` to `path` via a sibling temp file + rename, so a
/// crash mid-write cannot leave a half-written app behind.
fn write_atomically(path: &Path, contents: &str) -> Result<(), String> {
    let tmp = path.with_extension("ow-migrate-tmp");
    fs::write(&tmp, contents).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        if let Ok(meta) = fs::metadata(path) {
            let _ = fs::set_permissions(&tmp, meta.permissions());
        }
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("cannot replace {}: {e}", path.display())
    })
}

/// SHA-256 (FIPS 180-4), implemented here to keep zero dependencies.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

// ---------------------------------------------------------------------
// ow migrate (phase 2: identity metadata inside the file)
// ---------------------------------------------------------------------

/// Parsed `# ow-meta: key=value` fields, in file order of first sight.
type Metadata = BTreeMap<String, String>;

/// Split a source into (metadata, body-without-block). Errors on a
/// begin marker without its end marker instead of guessing.
fn split_metadata(source: &str) -> Result<(Option<Metadata>, String), String> {
    let mut fields = Metadata::new();
    let mut body = String::with_capacity(source.len());
    let mut in_block = false;
    let mut saw_block = false;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']).trim();
        if trimmed == META_BEGIN {
            if saw_block {
                return Err(
                    "found two OpenWork metadata blocks; remove one by hand and run `ow migrate` again"
                        .to_owned(),
                );
            }
            in_block = true;
            saw_block = true;
            continue;
        }
        if trimmed == META_END {
            if !in_block {
                return Err(
                    "found the end of an OpenWork metadata block without its beginning; fix the file by hand"
                        .to_owned(),
                );
            }
            in_block = false;
            continue;
        }
        if in_block {
            if let Some(rest) = trimmed.strip_prefix(META_PREFIX) {
                if let Some((key, value)) = rest.trim().split_once('=') {
                    fields.insert(key.trim().to_owned(), value.trim().to_owned());
                }
            }
            // Non ow-meta lines inside the block are dropped on rewrite:
            // the block is machine-owned, the report says it was updated.
            continue;
        }
        body.push_str(line);
    }
    if in_block {
        return Err(
            "the OpenWork metadata block has no end marker; fix the file by hand".to_owned(),
        );
    }
    Ok((if saw_block { Some(fields) } else { None }, body))
}

/// Render the metadata block. Field order is fixed so re-running
/// `ow migrate` on an up-to-date file is a byte-for-byte no-op.
fn render_metadata(fields: &Metadata) -> String {
    let mut out = String::new();
    out.push_str(META_BEGIN);
    out.push('\n');
    for key in [
        "format",
        "name",
        "publisher",
        "version",
        "permissions",
        "sandbox",
        "language",
        "migrated-by",
    ] {
        if let Some(value) = fields.get(key) {
            out.push_str(&format!("{META_PREFIX} {key}={value}\n"));
        }
    }
    // Preserve unknown future fields instead of silently deleting them.
    for (key, value) in fields {
        if ![
            "format",
            "name",
            "publisher",
            "version",
            "permissions",
            "sandbox",
            "language",
            "migrated-by",
        ]
        .contains(&key.as_str())
        {
            out.push_str(&format!("{META_PREFIX} {key}={value}\n"));
        }
    }
    out.push_str(META_END);
    out.push('\n');
    out
}

/// `let project = "demo"` from a generated wrapper, if present.
fn wrapper_let(source: &str, name: &str) -> Option<String> {
    let prefix = format!("let {name} =");
    for line in source.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(&prefix) {
            let rest = rest.trim();
            if let Some(inner) = rest.strip_prefix('"') {
                if let Some(end) = inner.find('"') {
                    let value = &inner[..end];
                    if !value.is_empty() {
                        return Some(value.to_owned());
                    }
                }
            }
        }
    }
    None
}

/// Build the migrated source and a human report of what changed.
fn migrate_source(
    source: &str,
    fallback_name: &str,
    overrides: &Metadata,
) -> Result<(String, Vec<String>), String> {
    let (existing, body) = split_metadata(source)?;
    let mut fields = existing.clone().unwrap_or_default();
    let mut report = Vec::new();
    let mut set = |fields: &mut Metadata, key: &str, value: String, why: &str| {
        if fields.get(key) != Some(&value) {
            report.push(format!("{key}: {} ({why})", value));
            fields.insert(key.to_owned(), value);
        }
    };
    set(
        &mut fields,
        "format",
        META_FORMAT.to_string(),
        "metadata format",
    );
    if !fields.contains_key("name") {
        let name = wrapper_let(&body, "project").unwrap_or_else(|| fallback_name.to_owned());
        set(&mut fields, "name", name, "from wrapper or file name");
    }
    if !fields.contains_key("publisher") {
        // Honest default: migrate must not invent an author.
        set(
            &mut fields,
            "publisher",
            "unknown".to_owned(),
            "not set; pass --publisher to claim authorship",
        );
    }
    if !fields.contains_key("version") {
        set(&mut fields, "version", "0.0.0".to_owned(), "not set yet");
    }
    if !fields.contains_key("permissions") {
        // Permissions are never inferred from code here: declaring more
        // than the app needs, or less, would both be a lie.
        set(
            &mut fields,
            "permissions",
            "none".to_owned(),
            "declared, not inferred; pass --permission to declare",
        );
    }
    if !fields.contains_key("sandbox") {
        set(
            &mut fields,
            "sandbox",
            "brokered".to_owned(),
            "level enforced by the OWSAP worker today",
        );
    }
    if !fields.contains_key("language") {
        if let Some(language) = wrapper_let(&body, "language") {
            set(&mut fields, "language", language, "from wrapper");
        }
    }
    set(
        &mut fields,
        "migrated-by",
        format!("ow {}", ow_version()),
        "tool that wrote this block",
    );
    for (key, value) in overrides {
        set(&mut fields, key, value.clone(), "from command line");
    }
    if existing.is_none() {
        report.insert(0, "added OpenWork metadata block".to_owned());
    } else if report.is_empty() {
        report.push("metadata already up to date".to_owned());
    } else {
        report.insert(0, "updated OpenWork metadata block".to_owned());
    }
    // Keep a shebang first; the block goes right after it.
    let (head, rest) = match body.strip_prefix("#!") {
        Some(after) => match after.find('\n') {
            // `idx` is relative to `after`, which starts past "#!".
            Some(idx) => body.split_at(idx + 1 + 2),
            None => (body.as_str(), ""),
        },
        None => ("", body.as_str()),
    };
    let mut out = String::with_capacity(source.len() + 256);
    out.push_str(head);
    out.push_str(&render_metadata(&fields));
    out.push_str(rest);
    Ok((out, report))
}

/// `ow migrate [--check|--dry-run] [--name N] [--publisher P]
///             [--version V] [--permission P]... [-o out.ow] <app.ow>`
///
/// Adds or updates the metadata comment block in a `.ow` file and
/// prints a report of the changes. Exit code 1 only for `--check`
/// when the file would change.
#[allow(dead_code)]
pub(crate) fn migrate_command(args: &[String]) -> Result<i32, String> {
    let usage = "usage: ow migrate [--check|--dry-run] [--name <name>] \
                 [--publisher <name>] [--version <x.y.z>] \
                 [--permission <name>]... [-o <out.ow>] <app.ow>";
    let mut check = false;
    let mut dry_run = false;
    let mut output: Option<PathBuf> = None;
    let mut overrides = Metadata::new();
    let mut permissions: Vec<String> = Vec::new();
    let mut app: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs a value\n{usage}"))
        };
        match arg {
            "--check" => check = true,
            "--dry-run" => dry_run = true,
            "--name" => {
                overrides.insert("name".into(), clean_value(&take_value(&mut i)?)?);
            }
            "--publisher" => {
                overrides.insert("publisher".into(), clean_value(&take_value(&mut i)?)?);
            }
            "--version" => {
                overrides.insert("version".into(), clean_value(&take_value(&mut i)?)?);
            }
            "--permission" => permissions.push(clean_value(&take_value(&mut i)?)?),
            "-o" | "--output" => output = Some(PathBuf::from(take_value(&mut i)?)),
            "--help" | "-h" => {
                println!("{usage}");
                println!("Adds/updates the OpenWork metadata block in a .ow file.");
                println!("It does not sign the app and does not grant permissions.");
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}` for `migrate`\n{usage}"));
            }
            other => {
                if app.is_some() {
                    return Err(format!("`migrate` takes one app file\n{usage}"));
                }
                app = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    if !permissions.is_empty() {
        overrides.insert("permissions".into(), permissions.join(","));
    }
    let app = app.ok_or_else(|| format!("`migrate` needs an app file\n{usage}"))?;
    if app.extension().and_then(|e| e.to_str()) != Some("ow") {
        return Err(format!(
            "{} is not a .ow file; `ow migrate` only edits .ow apps",
            app.display()
        ));
    }
    let source =
        fs::read_to_string(&app).map_err(|e| format!("cannot read {}: {e}", app.display()))?;
    let fallback = app
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_owned();
    let (migrated, report) = migrate_source(&source, &fallback, &overrides)
        .map_err(|e| format!("{}: {e}", app.display()))?;
    let changed = migrated != source;
    for line in &report {
        println!("migrate {}: {line}", app.display());
    }
    if check {
        if changed {
            println!(
                "migrate {}: would change; run `ow migrate {}` to apply",
                app.display(),
                app.display()
            );
            return Ok(1);
        }
        return Ok(0);
    }
    if dry_run {
        println!("migrate {}: dry run, nothing written", app.display());
        return Ok(0);
    }
    if !changed && output.is_none() {
        return Ok(0);
    }
    let target = output.unwrap_or_else(|| app.clone());
    write_atomically(&target, &migrated)?;
    println!("migrate {}: written", target.display());
    if target == app {
        println!(
            "note: the file changed, so any certificate.json/signature for it no longer matches; recompile or re-sign"
        );
    }
    Ok(0)
}

// ---------------------------------------------------------------------
// ow portable (phase 3: bundle manifest + runtime doctor)
// ---------------------------------------------------------------------

/// One external runtime OpenWork may need on the target machine.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RuntimeInfo {
    /// Stable id: `python`, `node`, `sqlite3`, `curl`.
    id: &'static str,
    /// Command names tried on PATH, in order.
    commands: &'static [&'static str],
    found: Option<PathBuf>,
    /// First line of `<tool> --version`, when the probe ran.
    version: Option<String>,
    /// Parsed numeric version from that line, when recognisable.
    version_parsed: Option<(u64, u64, u64)>,
    /// `native`, `script` (shebang) or `unknown` executable kind.
    kind: &'static str,
    /// Architecture from the executable header (ELF/Mach-O/PE), when
    /// it is a native binary with a recognised machine type.
    binary_arch: Option<String>,
}

const RUNTIMES: &[(&str, &[&str])] = &[
    ("python", &["python3", "python"]),
    ("node", &["node"]),
    ("sqlite3", &["sqlite3"]),
    ("curl", &["curl"]),
];

/// Parse the first dotted version number in a `--version` line:
/// `Python 3.12.4` -> (3,12,4), `v20.11.0` -> (20,11,0),
/// `3.45.1 2024-...` -> (3,45,1). A bare major (`21`) parses too.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            // Read up to three dot-separated numeric components.
            let mut parts: Vec<u64> = Vec::new();
            let mut j = i;
            while parts.len() < 3 {
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if start == j {
                    break;
                }
                parts.push(text[start..j].parse().ok()?);
                if j < bytes.len() && bytes[j] == b'.' {
                    // Only consume the dot when a digit follows, so
                    // `3.` at end of sentence is not a component.
                    if j + 1 < bytes.len() && bytes[j + 1].is_ascii_digit() {
                        j += 1;
                        continue;
                    }
                }
                break;
            }
            if !parts.is_empty() {
                return Some((
                    parts[0],
                    parts.get(1).copied().unwrap_or(0),
                    parts.get(2).copied().unwrap_or(0),
                ));
            }
        }
        i += 1;
    }
    None
}

fn format_version(version: (u64, u64, u64)) -> String {
    format!("{}.{}.{}", version.0, version.1, version.2)
}

/// Architecture named by an executable header, pure and unit-tested
/// on synthetic headers: ELF `e_machine`, Mach-O `cputype` (incl.
/// fat binaries, first slice), PE `Machine`. Returns the same names
/// as `std::env::consts::ARCH` where they overlap.
fn binary_arch(bytes: &[u8]) -> Option<&'static str> {
    // ELF: magic, class, data encoding; e_machine at offset 18.
    if bytes.len() >= 20 && &bytes[0..4] == b"\x7fELF" {
        let machine = match bytes[5] {
            1 => u16::from_le_bytes([bytes[18], bytes[19]]),
            2 => u16::from_be_bytes([bytes[18], bytes[19]]),
            _ => return None,
        };
        return match machine {
            62 => Some("x86_64"),
            183 => Some("aarch64"),
            3 => Some("x86"),
            40 => Some("arm"),
            243 => Some("riscv64"),
            _ => None,
        };
    }
    // Mach-O 64/32, both endiannesses; cputype at offset 4.
    if bytes.len() >= 8 {
        let magic = &bytes[0..4];
        let cputype = match magic {
            b"\xcf\xfa\xed\xfe" | b"\xce\xfa\xed\xfe" => {
                Some(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
            }
            b"\xfe\xed\xfa\xcf" | b"\xfe\xed\xfa\xce" => {
                Some(u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
            }
            // Fat binary: big-endian header, first slice cputype at 8.
            b"\xca\xfe\xba\xbe" if bytes.len() >= 12 => Some(u32::from_be_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11],
            ])),
            _ => None,
        };
        if let Some(cputype) = cputype {
            return match cputype {
                0x0100_0007 => Some("x86_64"),
                0x0100_000C => Some("aarch64"),
                7 => Some("x86"),
                12 => Some("arm"),
                _ => None,
            };
        }
    }
    // PE: MZ, e_lfanew at 0x3c, "PE\0\0", Machine right after.
    if bytes.len() >= 0x40 && &bytes[0..2] == b"MZ" {
        let pe = u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
        if pe + 6 <= bytes.len() && &bytes[pe..pe + 4] == b"PE\0\0" {
            let machine = u16::from_le_bytes([bytes[pe + 4], bytes[pe + 5]]);
            return match machine {
                0x8664 => Some("x86_64"),
                0xAA64 => Some("aarch64"),
                0x014c => Some("x86"),
                0x01c0 | 0x01c4 => Some("arm"),
                _ => None,
            };
        }
    }
    None
}

/// (kind, arch) of a detected runtime executable, from its first
/// bytes. A shebang script's arch is its interpreter's, which this
/// does not guess: kind `script`, arch `None`.
fn executable_kind_arch(path: &Path) -> (&'static str, Option<String>) {
    use std::io::Read;
    let mut buf = vec![0u8; 64 * 1024];
    let read = fs::File::open(path)
        .and_then(|mut file| file.read(&mut buf))
        .unwrap_or(0);
    let bytes = &buf[..read];
    if bytes.starts_with(b"#!") {
        return ("script", None);
    }
    match binary_arch(bytes) {
        Some(arch) => ("native", Some(arch.to_owned())),
        None => ("unknown", None),
    }
}

/// First line of `<tool> --version`, best effort with a 2s cap so a
/// hanging tool cannot hang the doctor. Only ever run on a tool the
/// user already has installed, never downloaded.
fn probe_version(path: &Path) -> Option<String> {
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > std::time::Duration::from_secs(2) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
    let output = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = text
        .lines()
        .chain(stderr.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    Some(line.chars().take(120).collect())
}

/// Detect the known runtimes on this machine (doctor data).
fn detect_runtimes(probe: bool) -> Vec<RuntimeInfo> {
    let path_var = env::var_os("PATH");
    RUNTIMES
        .iter()
        .map(|(id, commands)| {
            let found = commands
                .iter()
                .find_map(|name| find_in_path(name, path_var.clone()));
            let version = if probe {
                found.as_deref().and_then(probe_version)
            } else {
                None
            };
            let version_parsed = version.as_deref().and_then(parse_version);
            let (kind, binary_arch) = match &found {
                Some(path) => executable_kind_arch(path),
                None => ("unknown", None),
            };
            RuntimeInfo {
                id,
                commands,
                found,
                version,
                version_parsed,
                kind,
                binary_arch,
            }
        })
        .collect()
}

/// Runtime a `.ow` app needs, from its wrapper/metadata language.
/// Native `.ow` needs none; unknown languages are reported as-is.
fn required_runtime(source: &str) -> Option<String> {
    let language = split_metadata(source)
        .ok()
        .and_then(|(meta, _)| meta.and_then(|m| m.get("language").cloned()))
        .or_else(|| wrapper_let(source, "language"))?;
    normalize_runtime_id(&language)
}

/// Canonical runtime id for a language/requirement name; `None` for
/// native `.ow` (no external runtime).
fn normalize_runtime_id(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ow" | "openwork" | "native" | "" => None,
        "python" | "python3" => Some("python".to_owned()),
        "javascript" | "js" | "node" | "typescript" | "ts" => Some("node".to_owned()),
        other => Some(other.to_owned()),
    }
}

/// A runtime requirement with an optional version constraint, from
/// the app (`language` + `runtime-min-version` metadata, or wrapper
/// `let runtime_min_version = "3.10"`) or `--require python>=3.10`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RuntimeRequirement {
    id: String,
    /// `>=` (minimum) or `==` (same given components); None = any.
    op: Option<&'static str>,
    version: Option<(u64, u64, u64)>,
    /// How many version components were given (for `==3.12`).
    components: usize,
    source: String,
}

impl RuntimeRequirement {
    fn label(&self) -> String {
        match (self.op, self.version) {
            (Some(op), Some(version)) => {
                let parts = [version.0, version.1, version.2];
                let shown: Vec<String> = parts[..self.components.max(1)]
                    .iter()
                    .map(u64::to_string)
                    .collect();
                format!("{}{}{}", self.id, op, shown.join("."))
            }
            _ => self.id.clone(),
        }
    }
}

/// Parse `python`, `python>=3.10` or `node==20` requirement specs.
fn parse_requirement_spec(spec: &str, source: &str) -> Result<RuntimeRequirement, String> {
    let spec = spec.trim();
    let (name, op, version_text) = if let Some((name, version)) = spec.split_once(">=") {
        (name, Some(">="), Some(version))
    } else if let Some((name, version)) = spec.split_once("==") {
        (name, Some("=="), Some(version))
    } else {
        (spec, None, None)
    };
    let id = normalize_runtime_id(name)
        .ok_or_else(|| format!("`{spec}` does not name an external runtime"))?;
    let (version, components) = match version_text {
        Some(text) => {
            let text = text.trim();
            let components = text.split('.').count();
            let parsed = parse_version(text)
                .filter(|_| text.chars().all(|ch| ch.is_ascii_digit() || ch == '.'))
                .ok_or_else(|| format!("`{spec}` has no valid version"))?;
            (Some(parsed), components.min(3))
        }
        None => (None, 0),
    };
    Ok(RuntimeRequirement {
        id,
        op,
        version,
        components,
        source: source.to_owned(),
    })
}

/// The app's own runtime requirement, if it needs an external one.
fn app_requirement(source: &str) -> Option<RuntimeRequirement> {
    let id = required_runtime(source)?;
    let min_version = split_metadata(source)
        .ok()
        .and_then(|(meta, _)| meta.and_then(|m| m.get("runtime-min-version").cloned()))
        .or_else(|| wrapper_let(source, "runtime_min_version"));
    let mut source = "app".to_owned();
    let (op, version, components) = match min_version {
        Some(text) => match parse_requirement_spec(&format!("{id}>={}", text.trim()), "app") {
            Ok(req) => (req.op, req.version, req.components),
            // An unparsable declared minimum is not guessed; the
            // requirement still shows, with the problem named.
            Err(_) => {
                source = format!(
                    "app (invalid runtime-min-version `{}` ignored)",
                    text.trim()
                );
                (None, None, 0)
            }
        },
        None => (None, None, 0),
    };
    Some(RuntimeRequirement {
        id,
        op,
        version,
        components,
        source,
    })
}

/// Verdict for one requirement against the detected runtimes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RequirementVerdict {
    /// satisfied | missing | too-old | wrong-version |
    /// version-unknown | arch-mismatch | unknown-runtime
    status: &'static str,
    satisfied: bool,
    detail: String,
}

fn evaluate_requirement(
    requirement: &RuntimeRequirement,
    runtimes: &[RuntimeInfo],
    host_arch: &str,
) -> RequirementVerdict {
    let verdict = |status: &'static str, satisfied: bool, detail: String| RequirementVerdict {
        status,
        satisfied,
        detail,
    };
    let Some(runtime) = runtimes.iter().find(|rt| rt.id == requirement.id) else {
        return verdict(
            "unknown-runtime",
            false,
            format!(
                "OpenWork does not know how to detect the `{}` runtime yet",
                requirement.id
            ),
        );
    };
    let Some(path) = &runtime.found else {
        return verdict(
            "missing",
            false,
            format!(
                "not on PATH (tried: {}); install {} on this machine",
                runtime.commands.join(", "),
                requirement.id
            ),
        );
    };
    let arch_mismatch = runtime
        .binary_arch
        .as_deref()
        .is_some_and(|arch| arch != host_arch);
    // A binary whose --version probe failed and whose arch differs
    // almost certainly cannot run here at all. When the probe did
    // run, the binary demonstrably executes (emulation/Rosetta), so
    // the arch difference is a note, not a failure.
    if arch_mismatch && runtime.version.is_none() {
        return verdict(
            "arch-mismatch",
            false,
            format!(
                "{} is a {} binary, this machine is {host_arch}, and `--version` did not run",
                path.display(),
                runtime.binary_arch.as_deref().unwrap_or("?")
            ),
        );
    }
    if let (Some(op), Some(wanted)) = (requirement.op, requirement.version) {
        let Some(detected) = runtime.version_parsed else {
            return verdict(
                "version-unknown",
                false,
                format!(
                    "{} found at {} but its version could not be determined, so {} cannot be verified",
                    requirement.id,
                    path.display(),
                    requirement.label()
                ),
            );
        };
        let matches = match op {
            ">=" => detected >= wanted,
            "==" => {
                let have = [detected.0, detected.1, detected.2];
                let want = [wanted.0, wanted.1, wanted.2];
                have[..requirement.components.max(1)] == want[..requirement.components.max(1)]
            }
            _ => false,
        };
        if !matches {
            return verdict(
                if op == ">=" {
                    "too-old"
                } else {
                    "wrong-version"
                },
                false,
                format!(
                    "detected {} {} at {}, requirement is {}",
                    requirement.id,
                    format_version(detected),
                    path.display(),
                    requirement.label()
                ),
            );
        }
    }
    let mut detail = format!(
        "{} {} at {}",
        requirement.id,
        runtime
            .version_parsed
            .map(format_version)
            .unwrap_or_else(|| "version unknown".to_owned()),
        path.display()
    );
    if arch_mismatch {
        detail.push_str(&format!(
            " ({} binary on {host_arch}; it ran, so emulation is in play)",
            runtime.binary_arch.as_deref().unwrap_or("?")
        ));
    }
    verdict("satisfied", true, detail)
}

/// The portable bundle manifest as JSON (format_version 2: adds
/// os/arch, per-runtime parsed version + binary arch, and
/// per-requirement verdicts; `required_runtime` kept from v1).
/// Honest by construction: `bundled`/`offline` are false until a
/// real bundler exists.
fn portable_manifest(
    app_name: &str,
    app_bytes: &[u8],
    required: Option<&str>,
    requirements: &[RuntimeRequirement],
    runtimes: &[RuntimeInfo],
) -> String {
    let mut runtime_json = String::new();
    for (idx, rt) in runtimes.iter().enumerate() {
        if idx > 0 {
            runtime_json.push_str(",\n");
        }
        let (found, path, version) = match &rt.found {
            Some(path) => (
                "true",
                format!("\"{}\"", json_escape(&path.display().to_string())),
                match &rt.version {
                    Some(v) => format!("\"{}\"", json_escape(v)),
                    None => "null".to_owned(),
                },
            ),
            None => ("false", "null".to_owned(), "null".to_owned()),
        };
        let version_parsed = rt
            .version_parsed
            .map(|v| format!("\"{}\"", format_version(v)))
            .unwrap_or_else(|| "null".to_owned());
        let binary_arch = rt
            .binary_arch
            .as_deref()
            .map(|arch| format!("\"{}\"", json_escape(arch)))
            .unwrap_or_else(|| "null".to_owned());
        let arch_match = match &rt.binary_arch {
            Some(arch) => (arch == env::consts::ARCH).to_string(),
            None => "null".to_owned(),
        };
        runtime_json.push_str(&format!(
            "    {{\"id\": \"{}\", \"commands\": [{}], \"found\": {}, \"path\": {}, \"version\": {}, \"version_parsed\": {}, \"kind\": \"{}\", \"binary_arch\": {}, \"arch_match\": {}}}",
            rt.id,
            rt.commands
                .iter()
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", "),
            found,
            path,
            version,
            version_parsed,
            rt.kind,
            binary_arch,
            arch_match
        ));
    }
    let mut requirement_json = String::new();
    for (idx, requirement) in requirements.iter().enumerate() {
        if idx > 0 {
            requirement_json.push_str(",\n");
        }
        let verdict = evaluate_requirement(requirement, runtimes, env::consts::ARCH);
        requirement_json.push_str(&format!(
            "    {{\"requirement\": \"{}\", \"runtime\": \"{}\", \"source\": \"{}\", \"status\": \"{}\", \"satisfied\": {}, \"detail\": \"{}\"}}",
            json_escape(&requirement.label()),
            json_escape(&requirement.id),
            json_escape(&requirement.source),
            verdict.status,
            verdict.satisfied,
            json_escape(&verdict.detail)
        ));
    }
    let required_json = match required {
        Some(id) => format!("\"{}\"", json_escape(id)),
        None => "null".to_owned(),
    };
    format!(
        "{{\n  \"format\": \"openwork-portable-manifest\",\n  \"format_version\": 2,\n  \"generated_by\": \"ow {}\",\n  \"platform\": \"{}-{}\",\n  \"os\": \"{}\",\n  \"arch\": \"{}\",\n  \"app\": {{\"file\": \"{}\", \"size\": {}, \"sha256\": \"{}\"}},\n  \"required_runtime\": {},\n  \"requirements\": [\n{}\n  ],\n  \"runtimes_detected\": [\n{}\n  ],\n  \"bundled\": false,\n  \"offline\": false,\n  \"notes\": \"Manifest only: no runtime was copied or downloaded. The target machine still needs every requirement above satisfied; run `ow portable --doctor` there to check.\"\n}}\n",
        ow_version(),
        env::consts::OS,
        env::consts::ARCH,
        env::consts::OS,
        env::consts::ARCH,
        json_escape(app_name),
        app_bytes.len(),
        sha256_hex(app_bytes),
        required_json,
        requirement_json,
        runtime_json
    )
}

fn print_doctor(runtimes: &[RuntimeInfo], requirements: &[RuntimeRequirement]) -> i32 {
    println!("platform: {}-{}", env::consts::OS, env::consts::ARCH);
    for rt in runtimes {
        let required_mark = if requirements.iter().any(|req| req.id == rt.id) {
            " (required)"
        } else {
            ""
        };
        match &rt.found {
            Some(path) => {
                let arch_note = match (&rt.binary_arch, rt.kind) {
                    (Some(arch), _) if arch == env::consts::ARCH => {
                        format!("{arch}, matches this machine")
                    }
                    (Some(arch), _) => {
                        format!("{arch}, this machine is {}", env::consts::ARCH)
                    }
                    (None, "script") => "script, interpreter arch not guessed".to_owned(),
                    _ => "arch unknown".to_owned(),
                };
                println!(
                    "{:<8} found    {} [{}; {}] ({}){}",
                    rt.id,
                    rt.version.as_deref().unwrap_or("version unknown"),
                    rt.version_parsed
                        .map(format_version)
                        .unwrap_or_else(|| "unparsed".to_owned()),
                    arch_note,
                    path.display(),
                    required_mark
                );
            }
            None => println!(
                "{:<8} missing  not on PATH (tried: {}){}",
                rt.id,
                rt.commands.join(", "),
                required_mark
            ),
        }
    }
    let mut all_satisfied = true;
    for requirement in requirements {
        let verdict = evaluate_requirement(requirement, runtimes, env::consts::ARCH);
        if !verdict.satisfied {
            all_satisfied = false;
        }
        println!(
            "requirement {} (from {}): {} - {}",
            requirement.label(),
            requirement.source,
            verdict.status,
            verdict.detail
        );
    }
    if requirements.is_empty() {
        println!("doctor: no external runtime required (detection only, nothing was installed)");
        0
    } else if all_satisfied {
        println!(
            "doctor: every requirement is satisfied on this machine (detection only, nothing was installed)"
        );
        0
    } else {
        println!("doctor: at least one requirement is NOT satisfied on this machine (see above)");
        1
    }
}

/// `ow portable [--doctor] [--json] [--strict] [--force]
///              [--require <runtime[>=x.y|==x.y]>]...
///              [-o <manifest.json>] [app.ow]`
///
/// With an app: writes `<app>.portable.json` (or `-o` path) describing
/// the app, detected runtimes and requirement verdicts. With
/// `--doctor` (or no app): prints the runtime report; exit 1 when a
/// requirement is not satisfied. `--strict` also fails manifest
/// creation in that case.
#[allow(dead_code)]
pub(crate) fn portable_command(args: &[String]) -> Result<i32, String> {
    let usage = "usage: ow portable [--doctor] [--json] [--strict] [--force] \
                 [--require <runtime[>=x.y|==x.y]>]... \
                 [-o <manifest.json>] [app.ow]";
    let mut doctor = false;
    let mut json = false;
    let mut strict = false;
    let mut force = false;
    let mut output: Option<PathBuf> = None;
    let mut app: Option<PathBuf> = None;
    let mut cli_requirements: Vec<RuntimeRequirement> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--doctor" => doctor = true,
            "--json" => json = true,
            "--strict" => strict = true,
            "--force" => force = true,
            "--require" => {
                i += 1;
                let spec = args
                    .get(i)
                    .ok_or_else(|| format!("`--require` needs a runtime spec\n{usage}"))?;
                cli_requirements.push(parse_requirement_spec(spec, "command line")?);
            }
            "-o" | "--output" => {
                i += 1;
                output = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| format!("`-o` needs a path\n{usage}"))?,
                ));
            }
            "--help" | "-h" => {
                println!("{usage}");
                println!("Writes a portable bundle manifest and/or reports detected runtimes.");
                println!(
                    "Requirements come from the app and --require, e.g. --require python>=3.10."
                );
                println!("No runtime is copied or downloaded yet; the manifest says so.");
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}` for `portable`\n{usage}"));
            }
            other => {
                if app.is_some() {
                    return Err(format!("`portable` takes at most one app file\n{usage}"));
                }
                app = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    let runtimes = detect_runtimes(true);
    let (required, mut requirements, app_data) = match &app {
        Some(path) => {
            let bytes =
                fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let source = String::from_utf8_lossy(&bytes);
            let requirement = app_requirement(&source);
            let required = requirement.as_ref().map(|req| req.id.clone());
            let requirements: Vec<RuntimeRequirement> = requirement.into_iter().collect();
            (required, requirements, Some((path.clone(), bytes)))
        }
        None => (None, Vec::new(), None),
    };
    requirements.extend(cli_requirements);
    if doctor || app_data.is_none() {
        if json {
            // Doctor as JSON reuses the manifest shape without an app.
            println!(
                "{}",
                portable_manifest("", &[], required.as_deref(), &requirements, &runtimes)
                    .trim_end()
            );
            let satisfied = requirements
                .iter()
                .all(|req| evaluate_requirement(req, &runtimes, env::consts::ARCH).satisfied);
            return Ok(if satisfied { 0 } else { 1 });
        }
        return Ok(print_doctor(&runtimes, &requirements));
    }
    let (path, bytes) = app_data.expect("checked above");
    let app_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app.ow")
        .to_owned();
    let manifest = portable_manifest(
        &app_name,
        &bytes,
        required.as_deref(),
        &requirements,
        &runtimes,
    );
    if json {
        print!("{manifest}");
    } else {
        let target = output.unwrap_or_else(|| {
            let mut name = path.as_os_str().to_owned();
            name.push(".portable.json");
            PathBuf::from(name)
        });
        if target.exists() && !force {
            return Err(format!(
                "{} already exists; pass --force to overwrite it",
                target.display()
            ));
        }
        write_atomically(&target, &manifest)?;
        println!("portable: wrote {}", target.display());
        println!(
            "portable: app {} ({} bytes, sha256 {})",
            app_name,
            bytes.len(),
            sha256_hex(&bytes)
        );
        if requirements.is_empty() {
            println!("portable: native .ow app, no external runtime required");
        }
        for requirement in &requirements {
            let verdict = evaluate_requirement(requirement, &runtimes, env::consts::ARCH);
            println!(
                "portable: requirement {} (from {}): {} - {}",
                requirement.label(),
                requirement.source,
                verdict.status,
                verdict.detail
            );
        }
        println!("portable: manifest only - no runtime was bundled or downloaded");
    }
    if strict {
        return Ok(print_doctor(&runtimes, &requirements));
    }
    Ok(0)
}

// ---------------------------------------------------------------------
// ow sandbox (phase 4: honest sandbox levels + policy file)
// ---------------------------------------------------------------------

/// Sandbox levels, weakest to strongest. Ordering matters for policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SandboxLevel {
    None,
    Brokered,
    Strong,
}

impl SandboxLevel {
    fn as_str(self) -> &'static str {
        match self {
            SandboxLevel::None => "none",
            SandboxLevel::Brokered => "brokered",
            SandboxLevel::Strong => "strong",
        }
    }
    fn parse(raw: &str) -> Option<SandboxLevel> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(SandboxLevel::None),
            "brokered" => Some(SandboxLevel::Brokered),
            "strong" => Some(SandboxLevel::Strong),
            _ => None,
        }
    }
}

/// A simple `key=value` policy file (`#` comments). Unknown keys are
/// kept so the report can warn about them instead of ignoring typos.
#[derive(Debug, Default, PartialEq, Eq)]
struct SandboxPolicy {
    /// Minimum level the admin/user demands (`minimum=strong`).
    minimum: Option<SandboxLevel>,
    /// Explicitly disable sandboxing (`sandbox=none`).
    disabled: bool,
    network: Option<String>,
    filesystem: Option<String>,
    subprocess: Option<String>,
    unknown_keys: Vec<String>,
}

fn parse_policy(text: &str) -> Result<SandboxPolicy, String> {
    let mut policy = SandboxPolicy::default();
    for (idx, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("policy line {} is not key=value: `{line}`", idx + 1))?;
        let key = key.trim().to_ascii_lowercase();
        let value = clean_value(value).map_err(|e| format!("policy line {}: {e}", idx + 1))?;
        match key.as_str() {
            "minimum" | "min_level" | "level" => {
                policy.minimum = Some(SandboxLevel::parse(&value).ok_or_else(|| {
                    format!(
                        "policy line {}: `{value}` is not a sandbox level (strong|brokered|none)",
                        idx + 1
                    )
                })?);
            }
            "sandbox" => match SandboxLevel::parse(&value) {
                Some(SandboxLevel::None) => policy.disabled = true,
                Some(level) => policy.minimum = Some(level),
                None => {
                    return Err(format!(
                        "policy line {}: `{value}` is not a sandbox level (strong|brokered|none)",
                        idx + 1
                    ))
                }
            },
            "network" => policy.network = Some(value),
            "filesystem" => policy.filesystem = Some(value),
            "subprocess" => policy.subprocess = Some(value),
            _ => policy.unknown_keys.push(key),
        }
    }
    Ok(policy)
}

/// Strong-sandbox tools worth detecting per OS, in preference order.
fn strong_tools_for(os: &str) -> &'static [&'static str] {
    match os {
        "linux" => &["bwrap", "firejail"],
        "macos" => &["sandbox-exec"],
        _ => &[],
    }
}

/// Decide (enforced, available, tool) from facts, kept pure for tests.
///
/// Enforced is `strong` only when the wired sandbox for the OS
/// (bubblewrap on Linux, sandbox-exec on macOS) passed its live
/// probe (`probe_ok`); a detected but unwired tool (firejail), a
/// Windows job object, or a failed probe stays `brokered`.
/// Available is what a quarantine run can actually get today, so it
/// never promises more than enforced. Policy can disable both.
fn classify_sandbox(
    os: &str,
    detected_tool: Option<&str>,
    policy: &SandboxPolicy,
    probe_ok: bool,
) -> (SandboxLevel, SandboxLevel, Option<String>) {
    if policy.disabled {
        return (SandboxLevel::None, SandboxLevel::None, None);
    }
    let tool = detected_tool
        .filter(|name| strong_tools_for(os).contains(name))
        .map(str::to_owned);
    let wired = matches!(
        (os, tool.as_deref()),
        ("linux", Some("bwrap")) | ("macos", Some("sandbox-exec"))
    );
    if wired && probe_ok {
        return (SandboxLevel::Strong, SandboxLevel::Strong, tool);
    }
    (SandboxLevel::Brokered, SandboxLevel::Brokered, tool)
}

/// Detect the first strong-sandbox tool for this OS on PATH.
/// `sandbox-exec` also lives at a fixed system path on macOS.
fn detect_strong_tool(os: &str) -> Option<(String, PathBuf)> {
    let path_var = env::var_os("PATH");
    for name in strong_tools_for(os) {
        if let Some(path) = find_in_path(name, path_var.clone()) {
            return Some(((*name).to_owned(), path));
        }
        if *name == "sandbox-exec" {
            let fixed = PathBuf::from("/usr/bin/sandbox-exec");
            if fixed.is_file() {
                return Some(((*name).to_owned(), fixed));
            }
        }
    }
    None
}

/// `ow sandbox [--json] [--policy <file>] [app.ow]`
///
/// Reports enforced vs available sandbox level, the detected OS tool,
/// the live probe result, kernel hardening that is only detected
/// (seccomp table, Landlock: declared not enforced), the app's
/// declared metadata (if given) and policy compliance. Exit 1 when
/// a policy minimum is above the *enforced* level.
#[allow(dead_code)]
pub(crate) fn sandbox_command(args: &[String]) -> Result<i32, String> {
    let usage = "usage: ow sandbox [--json] [--policy <file>] [app.ow]";
    let mut json = false;
    let mut policy_path: Option<PathBuf> = None;
    let mut app: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--policy" => {
                i += 1;
                policy_path =
                    Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        format!("`--policy` needs a file\n{usage}")
                    })?));
            }
            "--help" | "-h" => {
                println!("{usage}");
                println!("Reports the enforced sandbox level and what this machine could offer.");
                println!("Policy file: key=value lines, e.g. minimum=strong, network=deny.");
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}` for `sandbox`\n{usage}"));
            }
            other => {
                if app.is_some() {
                    return Err(format!("`sandbox` takes at most one app file\n{usage}"));
                }
                app = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    let policy = match &policy_path {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|e| format!("cannot read policy {}: {e}", path.display()))?;
            parse_policy(&text).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => SandboxPolicy::default(),
    };
    let declared = match &app {
        Some(path) => {
            let source = fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            split_metadata(&source)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .0
        }
        None => None,
    };
    let os = env::consts::OS;
    let detected = detect_strong_tool(os);
    // The probe is the only thing that may upgrade enforced to
    // strong: it runs this binary inside the production sandbox
    // setup (and with the given app bound/allowed, when named).
    let probe = if policy.disabled {
        crate::owsap::StrongProbe {
            ok: false,
            tool: None,
            mechanism: "none",
            seccomp: false,
            reason: "sandbox disabled by policy (sandbox=none)".to_owned(),
        }
    } else {
        crate::owsap::probe_strong(app.as_deref())
    };
    // When the probe found the tool (possibly via OW_BWRAP /
    // OW_SANDBOX_EXEC), report it even if PATH detection missed it.
    let detected = match (&detected, &probe.tool) {
        (None, Some(path)) => {
            let name = match os {
                "macos" => "sandbox-exec",
                _ => "bwrap",
            };
            Some((name.to_owned(), path.clone()))
        }
        _ => detected,
    };
    let (enforced, available, tool) = classify_sandbox(
        os,
        detected.as_ref().map(|(name, _)| name.as_str()),
        &policy,
        probe.ok,
    );
    let minimum = policy.minimum;
    // `is_none_or` needs Rust 1.82; MSRV is 1.75.
    let policy_ok = minimum.map_or(true, |min| enforced >= min);
    let kernel = crate::owsap::kernel_hardening();
    let seccomp_enforced = enforced == SandboxLevel::Strong && probe.seccomp;
    let seccomp_denied = if os == "linux" {
        crate::owsap::seccomp_denied_names(env::consts::ARCH).len()
    } else {
        0
    };
    if json {
        let declared_json = match &declared {
            Some(meta) => format!(
                "{{\"sandbox\": {}, \"permissions\": {}}}",
                meta.get("sandbox")
                    .map(|v| format!("\"{}\"", json_escape(v)))
                    .unwrap_or_else(|| "null".into()),
                meta.get("permissions")
                    .map(|v| format!("\"{}\"", json_escape(v)))
                    .unwrap_or_else(|| "null".into())
            ),
            None => "null".to_owned(),
        };
        let opt_bool = |value: Option<bool>| match value {
            Some(value) => value.to_string(),
            None => "null".to_owned(),
        };
        println!(
            "{{\"platform\": \"{}-{}\", \"sandbox\": \"{}\", \"enforced\": \"{}\", \"available\": \"{}\", \"tool\": {}, \"tool_path\": {}, \"wired\": {}, \"probe_ok\": {}, \"mechanism\": \"{}\", \"reason\": \"{}\", \"kernel\": {}, \"seccomp_enforced\": {}, \"seccomp_denied_syscalls\": {}, \"seccomp_table_for_arch\": {}, \"landlock_enforced\": false, \"landlock_lsm_listed\": {}, \"landlock_kernel_possible\": {}, \"windows_job_object\": {}, \"policy_minimum\": {}, \"policy_ok\": {}, \"declared\": {}}}",
            os,
            env::consts::ARCH,
            enforced.as_str(),
            enforced.as_str(),
            available.as_str(),
            tool.as_deref()
                .map(|t| format!("\"{}\"", json_escape(t)))
                .unwrap_or_else(|| "null".into()),
            detected
                .as_ref()
                .map(|(_, p)| format!("\"{}\"", json_escape(&p.display().to_string())))
                .unwrap_or_else(|| "null".into()),
            enforced == SandboxLevel::Strong,
            probe.ok,
            probe.mechanism,
            json_escape(&probe.reason),
            kernel
                .kernel
                .as_deref()
                .map(|v| format!("\"{}\"", json_escape(v)))
                .unwrap_or_else(|| "null".into()),
            seccomp_enforced,
            seccomp_denied,
            os == "linux" && kernel.seccomp_table,
            opt_bool(kernel.landlock_lsm_listed),
            opt_bool(kernel.landlock_kernel_possible),
            os == "windows" && !policy.disabled,
            minimum
                .map(|m| format!("\"{}\"", m.as_str()))
                .unwrap_or_else(|| "null".into()),
            policy_ok,
            declared_json
        );
        return Ok(if policy_ok { 0 } else { 1 });
    }
    println!("platform: {os}-{}", env::consts::ARCH);
    println!(
        "sandbox: {} (enforced today{})",
        enforced.as_str(),
        match enforced {
            SandboxLevel::Brokered => " by the OWSAP worker; not a kernel sandbox",
            SandboxLevel::None => " because the policy disables it",
            SandboxLevel::Strong => " in `ow run --quarantine` (probe passed)",
        }
    );
    println!("mechanism: {}", probe.mechanism);
    println!("reason: {}", probe.reason);
    match (&tool, &detected) {
        (Some(name), Some((_, path))) if enforced == SandboxLevel::Strong => println!(
            "available: strong via {name} ({}) - wired into `ow run --quarantine` and probed above",
            path.display()
        ),
        (Some(name), Some((_, path))) => println!(
            "available: brokered ({name} detected at {}, but the strong sandbox is not enforced: {})",
            path.display(),
            probe.reason
        ),
        _ => {
            println!("available: brokered ({})", probe.reason);
        }
    }
    if os == "linux" {
        if let Some(release) = &kernel.kernel {
            println!("kernel: {release}");
        }
        if seccomp_enforced {
            println!(
                "seccomp: enforced denylist ({seccomp_denied} syscalls blocked with EPERM/ENOSYS; denylist, not an allowlist)"
            );
        } else if kernel.seccomp_table {
            println!(
                "seccomp: not enforced here (denylist table exists for {}, but the strong sandbox is not enforced)",
                env::consts::ARCH
            );
        } else {
            println!(
                "seccomp: not enforced (no verified syscall table for arch {})",
                env::consts::ARCH
            );
        }
        let lsm = match kernel.landlock_lsm_listed {
            Some(true) => "landlock is in the active LSM list",
            Some(false) => "landlock is not in the active LSM list",
            None => "active LSM list not readable",
        };
        let possible = match kernel.landlock_kernel_possible {
            Some(true) => "kernel >= 5.13",
            Some(false) => "kernel < 5.13, Landlock does not exist there",
            None => "kernel version unknown",
        };
        println!(
            "landlock: not enforced (detection only: {lsm}; {possible}; ABI not probed because that needs a raw syscall, which this crate's no-unsafe rule forbids)"
        );
    }
    if os == "windows" {
        println!(
            "windows job object: wired into the quarantine worker (kill-on-close tree cleanup, optional memory limit); not a filesystem/network sandbox, so the level stays brokered"
        );
    }
    if let Some(meta) = &declared {
        println!(
            "declared by app: sandbox={} permissions={}",
            meta.get("sandbox").map(String::as_str).unwrap_or("unknown"),
            meta.get("permissions")
                .map(String::as_str)
                .unwrap_or("unknown")
        );
    } else if app.is_some() {
        println!("declared by app: no metadata block (run `ow migrate` to add one)");
    }
    for (key, value) in [
        ("network", &policy.network),
        ("filesystem", &policy.filesystem),
        ("subprocess", &policy.subprocess),
    ] {
        if let Some(value) = value {
            println!("policy {key}={value} (declared; enforcement depends on the level above)");
        }
    }
    for key in &policy.unknown_keys {
        println!("warning: unknown policy key `{key}` ignored");
    }
    if let Some(min) = minimum {
        if policy_ok {
            println!("policy: minimum {} satisfied", min.as_str());
        } else {
            println!(
                "policy: minimum {} NOT satisfied by enforced level {}",
                min.as_str(),
                enforced.as_str()
            );
            return Ok(1);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            env::temp_dir().join(format!("openwork-platform-a-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn migrate_adds_block_and_is_idempotent() {
        let source = "# hello\nprint \"hi\"\n";
        let (once, report) = migrate_source(source, "hello", &Metadata::new()).unwrap();
        assert!(once.starts_with(META_BEGIN));
        assert!(once.contains("# ow-meta: name=hello"));
        assert!(once.contains("# ow-meta: publisher=unknown"));
        assert!(once.contains("# ow-meta: permissions=none"));
        assert!(once.ends_with(source));
        assert!(report[0].contains("added"));
        let (twice, report2) = migrate_source(&once, "hello", &Metadata::new()).unwrap();
        assert_eq!(once, twice);
        assert!(report2[0].contains("already up to date"));
    }

    #[test]
    fn migrate_updates_and_preserves_unknown_fields() {
        let source = format!(
            "{META_BEGIN}\n# ow-meta: format=1\n# ow-meta: publisher=ada\n# ow-meta: future-field=keep-me\n{META_END}\nprint 1\n"
        );
        let mut overrides = Metadata::new();
        overrides.insert("version".into(), "1.2.3".into());
        let (out, _) = migrate_source(&source, "app", &overrides).unwrap();
        assert!(out.contains("# ow-meta: format=2"));
        assert!(out.contains("# ow-meta: publisher=ada"));
        assert!(out.contains("# ow-meta: version=1.2.3"));
        assert!(out.contains("# ow-meta: future-field=keep-me"));
        assert!(out.ends_with("print 1\n"));
    }

    #[test]
    fn migrate_keeps_shebang_first_and_rejects_broken_block() {
        let (out, _) =
            migrate_source("#!/usr/bin/env ow\nprint 1\n", "app", &Metadata::new()).unwrap();
        assert!(out.starts_with("#!/usr/bin/env ow\n"));
        assert_eq!(out.find(META_BEGIN), Some("#!/usr/bin/env ow\n".len()));
        let broken = format!("{META_BEGIN}\n# ow-meta: format=2\nprint 1\n");
        assert!(migrate_source(&broken, "app", &Metadata::new()).is_err());
    }

    #[test]
    fn migrate_command_check_then_write() {
        let dir = temp_dir("migrate");
        let app = dir.join("demo.ow");
        fs::write(&app, "print 1\n").unwrap();
        let arg = app.display().to_string();
        assert_eq!(
            migrate_command(&["--check".into(), arg.clone()]).unwrap(),
            1
        );
        assert_eq!(
            migrate_command(&[
                "--publisher".into(),
                "ada".into(),
                "--permission".into(),
                "network".into(),
                arg.clone()
            ])
            .unwrap(),
            0
        );
        let written = fs::read_to_string(&app).unwrap();
        assert!(written.contains("# ow-meta: publisher=ada"));
        assert!(written.contains("# ow-meta: permissions=network"));
        assert_eq!(migrate_command(&["--check".into(), arg]).unwrap(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn required_runtime_reads_wrapper_and_metadata() {
        assert_eq!(required_runtime("print 1\n"), None);
        assert_eq!(
            required_runtime("let language = \"python\"\n").as_deref(),
            Some("python")
        );
        let meta = format!("{META_BEGIN}\n# ow-meta: language=javascript\n{META_END}\n");
        assert_eq!(required_runtime(&meta).as_deref(), Some("node"));
    }

    #[test]
    fn portable_manifest_is_honest_and_escaped() {
        let runtimes = vec![runtime_fixture(
            "python",
            Some("/usr/bin/python3"),
            Some("Python 3.12.4"),
            Some("x86_64"),
        )];
        let requirements = vec![parse_requirement_spec("python>=3.10", "app").unwrap()];
        let json = portable_manifest("a\"b.ow", b"abc", Some("python"), &requirements, &runtimes);
        assert!(json.contains("\"format_version\": 2"));
        assert!(json.contains("\"bundled\": false"));
        assert!(json.contains("\"offline\": false"));
        assert!(json.contains("\"required_runtime\": \"python\""));
        assert!(json.contains("\"version_parsed\": \"3.12.4\""));
        assert!(json.contains("\"binary_arch\": \"x86_64\""));
        assert!(json.contains("\"requirement\": \"python>=3.10\""));
        assert!(json.contains("\"status\": \"satisfied\""));
        assert!(json.contains("a\\\"b.ow"));
        assert!(json.contains(&sha256_hex(b"abc")));
    }

    #[test]
    fn portable_command_writes_manifest_once() {
        let dir = temp_dir("portable");
        let app = dir.join("demo.ow");
        fs::write(&app, "print 1\n").unwrap();
        let arg = app.display().to_string();
        assert_eq!(portable_command(std::slice::from_ref(&arg)).unwrap(), 0);
        let manifest = dir.join("demo.ow.portable.json");
        assert!(fs::read_to_string(&manifest)
            .unwrap()
            .contains("\"required_runtime\": null"));
        // Second run refuses to clobber without --force.
        assert!(portable_command(std::slice::from_ref(&arg)).is_err());
        assert_eq!(portable_command(&["--force".into(), arg]).unwrap(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sandbox_classification_claims_strong_only_when_wired_and_probed() {
        let policy = SandboxPolicy::default();
        // Wired (linux + bwrap) and probe passed: strong is enforced.
        let (enforced, available, tool) = classify_sandbox("linux", Some("bwrap"), &policy, true);
        assert_eq!(enforced, SandboxLevel::Strong);
        assert_eq!(available, SandboxLevel::Strong);
        assert_eq!(tool.as_deref(), Some("bwrap"));
        // bwrap present but probe failed: honest brokered.
        let (enforced, available, _) = classify_sandbox("linux", Some("bwrap"), &policy, false);
        assert_eq!(enforced, SandboxLevel::Brokered);
        assert_eq!(available, SandboxLevel::Brokered);
        // Detected but unwired tools never upgrade the level.
        let (enforced, _, _) = classify_sandbox("linux", Some("firejail"), &policy, true);
        assert_eq!(enforced, SandboxLevel::Brokered);
        // macOS sandbox-exec is wired, but only a passing probe
        // (probe_ok) may claim strong there too.
        let (enforced, available, tool) =
            classify_sandbox("macos", Some("sandbox-exec"), &policy, true);
        assert_eq!(enforced, SandboxLevel::Strong);
        assert_eq!(available, SandboxLevel::Strong);
        assert_eq!(tool.as_deref(), Some("sandbox-exec"));
        let (enforced, _, _) = classify_sandbox("macos", Some("sandbox-exec"), &policy, false);
        assert_eq!(enforced, SandboxLevel::Brokered);
        // Wrong-OS tool does not count.
        let (_, available, _) = classify_sandbox("linux", Some("sandbox-exec"), &policy, true);
        assert_eq!(available, SandboxLevel::Brokered);
        let (_, available, _) = classify_sandbox("windows", None, &policy, false);
        assert_eq!(available, SandboxLevel::Brokered);
        let disabled = parse_policy("sandbox=none\n").unwrap();
        let (enforced, available, _) = classify_sandbox("linux", Some("bwrap"), &disabled, true);
        assert_eq!(enforced, SandboxLevel::None);
        assert_eq!(available, SandboxLevel::None);
    }

    #[test]
    fn policy_parsing_is_strict_but_reports_unknown_keys() {
        let policy = parse_policy("# school\nminimum=strong\nnetwork=deny\ntypo_key=1\n").unwrap();
        assert_eq!(policy.minimum, Some(SandboxLevel::Strong));
        assert_eq!(policy.network.as_deref(), Some("deny"));
        assert_eq!(policy.unknown_keys, vec!["typo_key".to_owned()]);
        assert!(parse_policy("minimum=extreme\n").is_err());
        assert!(parse_policy("not-a-pair\n").is_err());
    }

    #[test]
    fn sandbox_command_enforces_policy_minimum() {
        let dir = temp_dir("sandbox");
        let policy = dir.join("policy.txt");
        fs::write(&policy, "minimum=brokered\n").unwrap();
        assert_eq!(
            sandbox_command(&["--policy".into(), policy.display().to_string()]).unwrap(),
            0
        );
        fs::write(&policy, "minimum=strong\n").unwrap();
        // A strong minimum passes exactly when the live probe passes
        // on this machine; detection alone is never enough. (Under
        // `cargo test` the probe runs the test binary, which has no
        // __owsap-probe entry point, so it honestly fails there.)
        let probe = crate::owsap::probe_strong(None);
        assert_eq!(
            sandbox_command(&["--policy".into(), policy.display().to_string()]).unwrap(),
            if probe.ok { 0 } else { 1 }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_in_path_uses_given_path_only() {
        let dir = temp_dir("path");
        let tool = dir.join("bwrap");
        fs::write(&tool, "#!/bin/sh\n").unwrap();
        assert_eq!(
            find_in_path("bwrap", Some(dir.clone().into_os_string())),
            Some(tool)
        );
        assert_eq!(find_in_path("firejail", Some(dir.into_os_string())), None);
        assert_eq!(find_in_path("bwrap", None), None);
    }
    fn runtime_fixture(
        id: &'static str,
        path: Option<&str>,
        version: Option<&str>,
        binary_arch: Option<&str>,
    ) -> RuntimeInfo {
        RuntimeInfo {
            id,
            commands: &["python3", "python"],
            found: path.map(PathBuf::from),
            version: version.map(str::to_owned),
            version_parsed: version.and_then(parse_version),
            kind: if binary_arch.is_some() {
                "native"
            } else {
                "unknown"
            },
            binary_arch: binary_arch.map(str::to_owned),
        }
    }

    #[test]
    fn version_parsing_reads_real_version_lines() {
        assert_eq!(parse_version("Python 3.12.4"), Some((3, 12, 4)));
        assert_eq!(parse_version("v20.11.0"), Some((20, 11, 0)));
        assert_eq!(
            parse_version("3.45.1 2024-01-30 16:01:20"),
            Some((3, 45, 1))
        );
        assert_eq!(
            parse_version("curl 8.5.0 (x86_64-pc-linux-gnu)"),
            Some((8, 5, 0))
        );
        assert_eq!(parse_version("openjdk 21"), Some((21, 0, 0)));
        assert_eq!(parse_version("no numbers here"), None);
    }

    #[test]
    fn binary_arch_reads_elf_macho_and_pe_headers() {
        // ELF64 little-endian, e_machine=62 (x86_64) / 183 (aarch64).
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[18..20].copy_from_slice(&62u16.to_le_bytes());
        assert_eq!(binary_arch(&elf), Some("x86_64"));
        elf[18..20].copy_from_slice(&183u16.to_le_bytes());
        assert_eq!(binary_arch(&elf), Some("aarch64"));
        // Mach-O 64 little-endian, cputype aarch64.
        let mut macho = vec![0u8; 32];
        macho[0..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
        macho[4..8].copy_from_slice(&0x0100_000Cu32.to_le_bytes());
        assert_eq!(binary_arch(&macho), Some("aarch64"));
        // PE with e_lfanew=0x80, Machine=0x8664.
        let mut pe = vec![0u8; 0x100];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        assert_eq!(binary_arch(&pe), Some("x86_64"));
        assert_eq!(binary_arch(b"#!/bin/sh\necho hi\n"), None);
        assert_eq!(binary_arch(b""), None);
    }

    #[test]
    fn requirement_verdicts_are_clear() {
        let runtimes = vec![
            runtime_fixture(
                "python",
                Some("/usr/bin/python3"),
                Some("Python 3.9.18"),
                Some("x86_64"),
            ),
            runtime_fixture("node", None, None, None),
        ];
        let check = |spec: &str| {
            let req = parse_requirement_spec(spec, "test").unwrap();
            evaluate_requirement(&req, &runtimes, "x86_64")
        };
        assert_eq!(check("python").status, "satisfied");
        assert_eq!(check("python>=3.9").status, "satisfied");
        let too_old = check("python>=3.10");
        assert_eq!(too_old.status, "too-old");
        assert!(!too_old.satisfied);
        assert!(too_old.detail.contains("3.9.18"));
        assert_eq!(check("python==3.9").status, "satisfied");
        assert_eq!(check("python==3.12").status, "wrong-version");
        assert_eq!(check("node>=20").status, "missing");
        assert_eq!(check("ruby>=3.0").status, "unknown-runtime");
        assert!(parse_requirement_spec("python>=banana", "test").is_err());
        assert!(parse_requirement_spec("native", "test").is_err());
        assert_eq!(
            parse_requirement_spec("javascript>=20", "test").unwrap().id,
            "node"
        );
        // Arch mismatch with a working --version probe is a note
        // (emulation); without one it is a failure with the cause.
        let emulated = vec![runtime_fixture(
            "python",
            Some("/usr/local/bin/python3"),
            Some("Python 3.12.4"),
            Some("x86_64"),
        )];
        let req = parse_requirement_spec("python>=3.10", "test").unwrap();
        let verdict = evaluate_requirement(&req, &emulated, "aarch64");
        assert_eq!(verdict.status, "satisfied");
        assert!(verdict.detail.contains("emulation"));
        let broken = vec![runtime_fixture(
            "python",
            Some("/usr/local/bin/python3"),
            None,
            Some("x86_64"),
        )];
        assert_eq!(
            evaluate_requirement(&req, &broken, "aarch64").status,
            "arch-mismatch"
        );
        // Found but version unknowable: a constrained requirement
        // cannot be verified and must not pass silently.
        let unknown = vec![runtime_fixture(
            "python",
            Some("/usr/bin/python3"),
            Some("Python (custom build)"),
            Some("x86_64"),
        )];
        assert_eq!(
            evaluate_requirement(&req, &unknown, "x86_64").status,
            "version-unknown"
        );
    }

    #[test]
    fn app_requirement_reads_min_version() {
        let meta = format!(
            "{META_BEGIN}\n# ow-meta: language=python\n# ow-meta: runtime-min-version=3.10\n{META_END}\n"
        );
        let req = app_requirement(&meta).unwrap();
        assert_eq!(req.label(), "python>=3.10");
        assert_eq!(req.source, "app");
        let wrapper = "let language = \"javascript\"\nlet runtime_min_version = \"20\"\n";
        assert_eq!(app_requirement(wrapper).unwrap().label(), "node>=20");
        assert!(app_requirement("print 1\n").is_none());
    }
}
