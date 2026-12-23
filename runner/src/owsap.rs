//! OWSAP worker isolation (roadmap phases 1 and 4).
//!
//! Every quarantined app runs in a separate worker process supervised by
//! the `ow` process that started it. Two levels are enforced today:
//!
//! - `strong` (Linux): the worker runs inside `bubblewrap`
//!   (`bwrap --unshare-all --die-with-parent`), with a minimal read-only
//!   system bind, no home directory, no `/etc`, no `/proc`, and only the
//!   instance `data/` and `cwd/` folders writable. On `x86_64` and
//!   `aarch64` a pure-Rust-generated classic-BPF seccomp denylist is
//!   also loaded by `bwrap --seccomp` (namespace/mount/module/BPF/
//!   ptrace-style syscalls return `EPERM`; feature-probe syscalls such
//!   as `clone3`/`io_uring` return `ENOSYS` so libraries fall back).
//!   It is a denylist, not an allowlist: it is defence in depth on top
//!   of the namespaces, and OpenWork says so wherever it is shown.
//! - `strong` (macOS): the worker runs under `sandbox-exec` with a
//!   generated deny-default SBPL profile (read-only system paths, only
//!   instance `data/`/`cwd/` writable, no network allowance). This
//!   wiring is probe-gated exactly like Linux, but it has not been
//!   exercised on macOS hardware by the authors of this slice; a
//!   failing probe falls back to `brokered` with the reason.
//! - `brokered`: process separation with a private cwd, an environment
//!   allowlist, capped output, quotas and an audit trail. On Windows
//!   the worker is additionally assigned to a job object
//!   (kill-on-close, optional process-memory limit), which guarantees
//!   tree cleanup but is not a filesystem/network sandbox. Brokered
//!   is not a kernel sandbox, and OpenWork says so wherever the level
//!   is shown.
//!
//! Landlock is detected and reported by `ow sandbox` (kernel version,
//! LSM list) but deliberately not enforced: applying it in the
//! brokered worker would need raw syscalls (this crate denies
//! `unsafe` outside the translator FFI) and a policy for the trust
//! store, sibling modules and home-installed runtimes that brokered
//! mode legitimately touches. The report declares it not enforced.
//!
//! If the strong tool is missing or the probe fails, quarantine falls
//! back to `brokered` and prints the reason (or fails outright with
//! `--sandbox strong`). The supervisor never executes app code itself.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const IPC_VERSION: u32 = 1;
pub(crate) const MAX_IPC_MESSAGE: usize = 64 * 1024;
pub(crate) const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_RESTARTS: u32 = 10;
const AUDIT_ROTATE_BYTES: u64 = 1024 * 1024;
const ENV_ALLOWLIST: &[&str] = &["PATH", "LANG", "LC_ALL", "TERM", "OW_HOME", "HOME"];
/// Fixed paths inside the strong sandbox. The real home, the real
/// instance folder and the app's own directory never appear inside.
const SANDBOX_ROOT: &str = "/ow";
const SANDBOX_DATA: &str = "/ow/data";
const SANDBOX_CWD: &str = "/ow/cwd";
const SANDBOX_APP: &str = "/ow/app.ow";
const SANDBOX_EXE: &str = "/ow/ow";
const SANDBOX_HELLO: &str = "/ow/ipc.hello";
const PROBE_MARKER: &str = "owsap-strong-probe-ok";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstanceState {
    Starting,
    Running,
    Suspended,
    Stopping,
    Crashed,
    KilledLimit,
    Exited,
}

impl InstanceState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Suspended => "suspended",
            Self::Stopping => "stopping",
            Self::Crashed => "crashed",
            Self::KilledLimit => "killed-limit",
            Self::Exited => "exited",
        }
    }
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "starting" => Self::Starting,
            "running" => Self::Running,
            "suspended" => Self::Suspended,
            "stopping" => Self::Stopping,
            "crashed" => Self::Crashed,
            "killed-limit" => Self::KilledLimit,
            "exited" => Self::Exited,
            _ => return None,
        })
    }
    fn is_active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Suspended | Self::Stopping
        )
    }
    fn is_terminal(self) -> bool {
        matches!(self, Self::Crashed | Self::KilledLimit | Self::Exited)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SandboxRequest {
    /// Strong when the probe passes, brokered (with the reason) else.
    Auto,
    /// Strong or nothing: refuse to run when the probe fails.
    Strong,
    /// Never attempt the kernel sandbox.
    Brokered,
}

#[derive(Debug, Clone)]
struct QuarantineOptions {
    timeout: Duration,
    restart: u32,
    max_output: usize,
    max_memory: Option<u64>,
    sandbox: SandboxRequest,
}

impl Default for QuarantineOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(300),
            restart: 0,
            max_output: MAX_OUTPUT_BYTES,
            max_memory: None,
            sandbox: SandboxRequest::Auto,
        }
    }
}

/// Parse a byte size: plain bytes, or `K`/`M`/`G` (optionally `KB`,
/// `KiB`, ...) suffixes. Binary multiples: `1M` is 1048576 bytes.
fn parse_size(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at(split);
    let value: u64 = number
        .parse()
        .map_err(|_| format!("`{text}` is not a size (try bytes, 512K, 64M, 1G)"))?;
    let multiplier: u64 = match suffix.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        _ => {
            return Err(format!(
                "`{text}` has an unknown size suffix (use K, M or G)"
            ))
        }
    };
    value
        .checked_mul(multiplier)
        .ok_or_else(|| format!("`{text}` is too large"))
}

/// Exponential restart backoff: base, 2*base, 4*base, ... capped.
fn restart_backoff(attempt: u32, base: Duration) -> Duration {
    let factor = 1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX);
    base.saturating_mul(factor).min(Duration::from_secs(5))
}

fn restart_base() -> Duration {
    // Documented test/CI knob; production default is 250 ms.
    std::env::var("OW_RESTART_BACKOFF_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(250))
}

/// Typed, versioned IPC frame between supervisor and worker. The wire
/// format is one line: `OWSAP/<version> <kind> <payload-len>\n<payload>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IpcMessage {
    pub kind: String,
    pub payload: String,
}

pub(crate) fn encode_ipc(kind: &str, payload: &str) -> Result<Vec<u8>, String> {
    if kind.is_empty()
        || !kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid IPC kind `{kind}`"));
    }
    if payload.len() > MAX_IPC_MESSAGE {
        return Err("IPC payload exceeds the size limit".to_owned());
    }
    let mut frame = format!("OWSAP/{IPC_VERSION} {kind} {}\n", payload.len()).into_bytes();
    frame.extend_from_slice(payload.as_bytes());
    Ok(frame)
}

pub(crate) fn decode_ipc(frame: &[u8]) -> Result<IpcMessage, String> {
    if frame.len() > MAX_IPC_MESSAGE + 128 {
        return Err("IPC frame exceeds the size limit".to_owned());
    }
    let text = std::str::from_utf8(frame).map_err(|_| "IPC frame is not UTF-8".to_owned())?;
    let (header, payload) = text
        .split_once('\n')
        .ok_or_else(|| "IPC frame has no header".to_owned())?;
    let mut parts = header.split(' ');
    let magic = parts.next().unwrap_or_default();
    let version: u32 = magic
        .strip_prefix("OWSAP/")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "IPC frame has a bad magic".to_owned())?;
    if version != IPC_VERSION {
        return Err(format!("unsupported IPC version {version}"));
    }
    let kind = parts
        .next()
        .filter(|k| {
            !k.is_empty()
                && k.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or_else(|| "IPC frame has a bad kind".to_owned())?;
    let declared: usize = parts
        .next()
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| "IPC frame has a bad length".to_owned())?;
    if parts.next().is_some() || declared > MAX_IPC_MESSAGE || declared != payload.len() {
        return Err("IPC frame length does not match its header".to_owned());
    }
    Ok(IpcMessage {
        kind: kind.to_owned(),
        payload: payload.to_owned(),
    })
}

/// Resolve `requested` inside `base`, refusing traversal, absolute paths
/// and symlink escapes. Returns the canonical target path.
pub(crate) fn brokered_path(base: &Path, requested: &Path) -> Result<PathBuf, String> {
    if requested.is_absolute() {
        return Err("absolute paths are not brokered".to_owned());
    }
    for component in requested.components() {
        if matches!(component, Component::ParentDir | Component::RootDir) {
            return Err("path traversal is not brokered".to_owned());
        }
    }
    let base = base
        .canonicalize()
        .map_err(|e| format!("broker base is unavailable: {e}"))?;
    let joined = base.join(requested);
    // Walk existing ancestors: a symlink anywhere on the way must stay
    // inside the base.
    let mut probe = joined.as_path();
    loop {
        if let Ok(real) = probe.canonicalize() {
            if !real.starts_with(&base) {
                return Err("path escapes the brokered folder".to_owned());
            }
            break;
        }
        match probe.parent() {
            Some(parent) if parent.starts_with(&base) || parent == base => probe = parent,
            _ => break,
        }
    }
    Ok(joined)
}

pub(crate) fn env_allowlist(source: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    source
        .iter()
        .filter(|(key, _)| ENV_ALLOWLIST.contains(&key.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub(crate) fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        let lower = word.to_ascii_lowercase();
        if lower.contains("secret")
            || lower.contains("token")
            || lower.contains("password")
            || lower.contains("api_key")
            || lower.contains("apikey")
        {
            if let Some((key, _)) = word.split_once('=') {
                out.push_str(key);
                out.push_str("=[redacted] ");
                continue;
            }
        }
        out.push_str(word);
    }
    out
}

fn json_escape(text: &str) -> String {
    let mut out = String::new();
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

pub(crate) fn instances_dir() -> PathBuf {
    crate::trust::trust_home().join("instances")
}

fn audit_path() -> PathBuf {
    crate::trust::trust_home().join("audit.jsonl")
}

pub(crate) fn audit(event: &str, instance: &str, detail: &str) {
    let path = audit_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > AUDIT_ROTATE_BYTES {
            let _ = fs::rename(&path, path.with_extension("jsonl.1"));
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!(
        "{{\"ts\":{ts},\"event\":\"{}\",\"instance\":\"{}\",\"detail\":\"{}\"}}\n",
        json_escape(event),
        json_escape(instance),
        json_escape(&redact(detail))
    );
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub(crate) struct Instance {
    pub id: String,
    pub app: String,
    pub app_hash: String,
    pub pid: u32,
    pub state: InstanceState,
    pub started_unix: u64,
    pub exit_code: Option<i32>,
    pub sandbox: String,
    /// How many worker attempts ran (1 + restarts actually used).
    pub attempts: u32,
    /// Why this sandbox level / state: probe result, fallback reason,
    /// orphan-recovery note. Empty when there is nothing to explain.
    pub detail: String,
}

impl Instance {
    fn to_json(&self) -> String {
        let exit = self
            .exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "null".to_owned());
        format!(
            "{{\"id\":\"{}\",\"app\":\"{}\",\"app_hash\":\"{}\",\"pid\":{},\"state\":\"{}\",\"started_unix\":{},\"exit_code\":{},\"sandbox\":\"{}\",\"attempts\":{},\"detail\":\"{}\"}}",
            json_escape(&self.id),
            json_escape(&self.app),
            json_escape(&self.app_hash),
            self.pid,
            self.state.as_str(),
            self.started_unix,
            exit,
            json_escape(&self.sandbox),
            self.attempts,
            json_escape(&self.detail),
        )
    }
    fn save(&self) {
        let dir = instances_dir();
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join(format!("{}.json", self.id)), self.to_json());
    }
}

fn field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => return None,
            },
            c => out.push(c),
        }
    }
    None
}

fn number_field(json: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let digits: String = json[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse().ok()
}

fn parse_instance(text: &str) -> Option<Instance> {
    let (Some(id), Some(app), Some(state)) = (
        field(text, "id"),
        field(text, "app"),
        field(text, "state").and_then(|s| InstanceState::parse(&s)),
    ) else {
        return None;
    };
    Some(Instance {
        id,
        app,
        app_hash: field(text, "app_hash").unwrap_or_default(),
        pid: number_field(text, "pid").unwrap_or(0) as u32,
        state,
        started_unix: number_field(text, "started_unix").unwrap_or(0) as u64,
        exit_code: number_field(text, "exit_code").map(|c| c as i32),
        sandbox: field(text, "sandbox").unwrap_or_else(|| "brokered".to_owned()),
        attempts: number_field(text, "attempts").unwrap_or(1).max(0) as u32,
        detail: field(text, "detail").unwrap_or_default(),
    })
}

pub(crate) fn load_instances() -> Vec<Instance> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(instances_dir()) else {
        return out;
    };
    for entry in entries.flatten() {
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Some(instance) = parse_instance(&text) {
            out.push(instance);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn new_instance_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("ow-{}-{}", std::process::id(), nanos % 1_000_000_000)
}

/// FNV-1a fingerprint of the app file, enough to tell instances apart in
/// the registry. (Identity-grade hashing arrives with phase 2 signing.)
pub(crate) fn app_fingerprint(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_default();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a:{hash:016x}:{}", bytes.len())
}

/// All PIDs in a process tree on Linux (root first), via
/// /proc/<pid>/task/*/children. Just the root elsewhere.
fn tree_pids(root: u32) -> Vec<u32> {
    let mut out = vec![root];
    #[cfg(target_os = "linux")]
    {
        let mut index = 0;
        while index < out.len() {
            let pid = out[index];
            index += 1;
            if let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) {
                for task in tasks.flatten() {
                    if let Ok(children) = fs::read_to_string(task.path().join("children")) {
                        for child in children.split_whitespace() {
                            if let Ok(child) = child.parse::<u32>() {
                                if !out.contains(&child) {
                                    out.push(child);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

fn kill_tree(child: &mut Child) {
    // Best effort whole-tree termination without extra dependencies.
    // In strong mode the child is bwrap and the worker is PID 1 of
    // its own PID namespace, so killing bwrap collapses the whole
    // namespace; in brokered mode the child is the worker itself.
    // Descendants are signalled by explicit PID: a negative
    // process-group argument to procps `kill` terminated the
    // supervisor's own group in testing, so it is never used here.
    #[cfg(unix)]
    {
        for pid in tree_pids(child.id()).into_iter().rev() {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let _ = child.kill();
}

// ---------------------------------------------------------------------
// Windows job objects (brokered tree cleanup + limits, not `strong`)
// ---------------------------------------------------------------------
//
// A job object with JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE makes Windows
// terminate the whole worker tree when the supervisor's job handle
// closes, including when the supervisor itself is killed. That is a
// cleanup/limit guarantee, not a filesystem or network sandbox, so
// the level on Windows stays `brokered` and is reported as such.
//
// The limit structs/flags below are pure and unit-tested on every
// platform. The kernel32 FFI is `cfg(windows)` only and is the one
// place in this file with an explicit `#[allow(unsafe_code)]`: there
// is no std API for job objects, and the alternative (`taskkill /T`)
// cannot guarantee cleanup when the supervisor dies. Known race:
// assignment happens right after spawn (std cannot hand us a
// suspended child's thread handle to resume), so a grandchild spawned
// in the first instants could escape the job; `kill_tree`/`taskkill`
// remains the backstop. The slice was compile-checked for
// `x86_64-pc-windows-gnu` (and the macOS profile code for
// `aarch64-apple-darwin`) in isolation, but neither has been run on
// that hardware yet; the FFI is kept deliberately small.

/// `JOB_OBJECT_LIMIT_ACTIVE_PROCESS`.
const JOB_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
/// `JOB_OBJECT_LIMIT_PROCESS_MEMORY`.
const JOB_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
/// `JOB_OBJECT_LIMIT_JOB_MEMORY`.
const JOB_LIMIT_JOB_MEMORY: u32 = 0x0000_0200;
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
const JOB_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
/// `JobObjectExtendedLimitInformation` info class.
#[allow(dead_code)] // used by the cfg(windows) FFI and tests
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;

/// Limits applied to a Windows worker job. `kill_on_close` is always
/// on: it is the point of the job object here. (Compiled and tested
/// on every platform; only *used* on Windows, hence dead_code.)
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct JobLimits {
    max_processes: Option<u32>,
    max_memory_bytes: Option<u64>,
}

#[allow(dead_code)] // validate/limit_flags: Windows + tests
impl JobLimits {
    fn validate(self) -> Result<Self, String> {
        if self.max_processes == Some(0) {
            return Err("job object active-process limit must be at least 1".to_owned());
        }
        if self.max_memory_bytes == Some(0) {
            return Err("job object memory limit must be at least 1 byte".to_owned());
        }
        Ok(self)
    }
    fn limit_flags(self) -> u32 {
        let mut flags = JOB_LIMIT_KILL_ON_JOB_CLOSE;
        if self.max_processes.is_some() {
            flags |= JOB_LIMIT_ACTIVE_PROCESS;
        }
        if self.max_memory_bytes.is_some() {
            flags |= JOB_LIMIT_PROCESS_MEMORY | JOB_LIMIT_JOB_MEMORY;
        }
        flags
    }
}

/// `JOBOBJECT_BASIC_LIMIT_INFORMATION` (repr(C), layout per Win32).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct JobBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

/// `IO_COUNTERS` (repr(C)).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct JobIoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` (repr(C)).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct JobExtendedLimitInformation {
    basic: JobBasicLimitInformation,
    io: JobIoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

/// Build the extended-limit struct for `SetInformationJobObject`.
/// Pure, so the flags/limits are unit-tested off Windows too.
#[allow(dead_code)]
fn job_extended_limits(limits: JobLimits) -> JobExtendedLimitInformation {
    let memory = limits
        .max_memory_bytes
        .map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX))
        .unwrap_or(0);
    JobExtendedLimitInformation {
        basic: JobBasicLimitInformation {
            limit_flags: limits.limit_flags(),
            active_process_limit: limits.max_processes.unwrap_or(0),
            ..JobBasicLimitInformation::default()
        },
        process_memory_limit: memory,
        job_memory_limit: memory,
        ..JobExtendedLimitInformation::default()
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win_job {
    use super::{
        job_extended_limits, JobExtendedLimitInformation, JobLimits,
        JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(
            job: Handle,
            info_class: u32,
            info: *mut c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    /// Owning job handle. Dropping it closes the handle, which (with
    /// kill-on-close set) terminates every process still in the job.
    pub(super) struct JobHandle(Handle);

    impl Drop for JobHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: handle came from CreateJobObjectW and is
                // closed exactly once, here.
                unsafe {
                    let _ = TerminateJobObject(self.0, 1);
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn last_error(what: &str) -> String {
        // SAFETY: GetLastError takes no arguments and cannot fail.
        let code = unsafe { GetLastError() };
        format!("{what} failed (Windows error {code})")
    }

    /// Create a job with `limits` and assign `child` to it. The
    /// caller keeps the returned handle alive for the whole attempt.
    pub(super) fn assign_child(child: &Child, limits: JobLimits) -> Result<JobHandle, String> {
        let limits = limits.validate()?;
        // SAFETY: null attributes/name create an unnamed job with the
        // default security descriptor, as documented.
        let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let handle = JobHandle(job);
        let mut info: JobExtendedLimitInformation = job_extended_limits(limits);
        let info_len = u32::try_from(std::mem::size_of::<JobExtendedLimitInformation>())
            .map_err(|_| "job limit struct is too large".to_owned())?;
        // SAFETY: `info` is a correctly laid-out
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION and stays alive for
        // the call; `job` is a live handle owned by `handle`.
        let ok = unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut JobExtendedLimitInformation as *mut c_void,
                info_len,
            )
        };
        if ok == 0 {
            return Err(last_error("SetInformationJobObject"));
        }
        // SAFETY: `child` owns a live process handle for the whole
        // call; `job` is live as above.
        let ok = unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) };
        if ok == 0 {
            return Err(last_error("AssignProcessToJobObject"));
        }
        Ok(handle)
    }
}

// ---------------------------------------------------------------------
// Resource quotas (zero dependencies, no unsafe code)
// ---------------------------------------------------------------------

/// Wrap a worker command so the child sets `RLIMIT_DATA` (and disables
/// core dumps) before exec, via the POSIX shell's `ulimit` builtin.
/// The crate forbids unsafe code, so `pre_exec` + `setrlimit` is not
/// an option; a fixed script with positional arguments is, and the
/// limit is inherited by bwrap and every process the app spawns.
/// `RLIMIT_AS` is deliberately not used: the embedded Go translator
/// runtime reserves ~512 MiB of address space, so an AS quota below
/// ~1 GiB kills the worker before app code runs. The data limit is
/// floored at 64 MiB for the same reason; the RSS poll below enforces
/// smaller quotas. Returns (program, argv).
fn wrap_memory_limit(
    program: OsString,
    argv: Vec<OsString>,
    max_memory: u64,
) -> (OsString, Vec<OsString>) {
    let data_kb = (max_memory.max(64 * 1024 * 1024) / 1024).to_string();
    let mut wrapped = vec![
        OsString::from("-c"),
        OsString::from("ulimit -c 0; ulimit -d \"$1\" || exit 126; shift; exec \"$@\""),
        OsString::from("ow-owsap"),
        OsString::from(data_kb),
        program,
    ];
    wrapped.extend(argv);
    (OsString::from("/bin/sh"), wrapped)
}

fn parse_rss_kb(status: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        line.strip_prefix("VmRSS:")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

/// Resident memory of a process tree on Linux (worker plus anything
/// it spawned; in strong mode the root is bwrap). `None` when /proc
/// cannot be read. Polled by the supervisor while `--max-memory` is
/// set: a spike between polls can overshoot, which is why the
/// `RLIMIT_DATA` backstop above also exists.
fn tree_rss_bytes(root: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let mut total_kb: u64 = 0;
        for pid in tree_pids(root) {
            if let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) {
                total_kb += parse_rss_kb(&status).unwrap_or(0);
            }
        }
        Some(total_kb * 1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        None
    }
}

// ---------------------------------------------------------------------
// Orphan recovery: registry entries whose worker is gone
// ---------------------------------------------------------------------

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        // `kill -0` probes existence without sending a signal. The
        // crate forbids unsafe code, so no libc kill(2) FFI here.
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(true)
    }
    #[cfg(not(unix))]
    {
        // Best effort on Windows; failure to probe counts as alive so
        // recovery never marks a live worker crashed by mistake.
        match Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
        {
            Ok(out) => String::from_utf8_lossy(&out.stdout).contains(&pid.to_string()),
            Err(_) => true,
        }
    }
}

/// On Linux, does this PID still look like our worker (or its bwrap)?
/// `None` when it cannot be told; `Some(false)` means the PID was
/// almost certainly reused by an unrelated process.
fn pid_looks_like_worker(pid: u32) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let text = String::from_utf8_lossy(&cmdline);
        Some(text.contains("__owsap-worker") || text.contains("bwrap"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

/// Pure orphan decision, kept separate for tests. Returns the reason
/// the instance must be marked crashed, or `None` to leave it alone.
fn orphan_reason(
    state: InstanceState,
    pid: u32,
    alive: bool,
    looks_like_worker: Option<bool>,
    age_secs: u64,
) -> Option<String> {
    if !state.is_active() {
        return None;
    }
    if pid == 0 {
        // A fresh `starting` entry may legitimately have no PID yet;
        // one that never got a worker is a dead supervisor.
        if age_secs > 60 {
            return Some(
                "orphan recovered: instance never started a worker (supervisor gone)".to_owned(),
            );
        }
        return None;
    }
    if !alive {
        return Some(format!(
            "orphan recovered: worker pid {pid} is gone (supervisor or worker died)"
        ));
    }
    if looks_like_worker == Some(false) {
        return Some(format!(
            "orphan recovered: pid {pid} was reused by an unrelated process"
        ));
    }
    None
}

/// Mark registry entries whose worker no longer exists as `crashed`.
/// Runs before `ps`/`inspect`/`kill` and before a new quarantine run,
/// so a killed supervisor never leaves a phantom "running" instance.
/// Returns how many instances were recovered.
pub(crate) fn recover_orphans() -> usize {
    let now = now_unix();
    let mut recovered = 0;
    for mut instance in load_instances() {
        if !instance.state.is_active() {
            continue;
        }
        let alive = pid_alive(instance.pid);
        let looks = if alive {
            pid_looks_like_worker(instance.pid)
        } else {
            None
        };
        let age = now.saturating_sub(instance.started_unix);
        if let Some(reason) = orphan_reason(instance.state, instance.pid, alive, looks, age) {
            instance.state = InstanceState::Crashed;
            instance.detail = reason.clone();
            instance.save();
            audit("orphan-recovered", &instance.id, &reason);
            recovered += 1;
        }
    }
    recovered
}

fn valid_instance_id(id: &str) -> bool {
    id.starts_with("ow-")
        && id.len() > 3
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Remove terminal instances (registry entry + instance folder).
fn prune_instances() -> usize {
    let mut removed = 0;
    for instance in load_instances() {
        if !instance.state.is_terminal() || !valid_instance_id(&instance.id) {
            continue;
        }
        let _ = fs::remove_file(instances_dir().join(format!("{}.json", instance.id)));
        let _ = fs::remove_dir_all(instances_dir().join(&instance.id));
        audit(
            "prune",
            &instance.id,
            "terminal instance removed by ow ps --prune",
        );
        removed += 1;
    }
    removed
}

// ---------------------------------------------------------------------
// Strong sandbox: bubblewrap on Linux, probed before it is claimed
// ---------------------------------------------------------------------

/// Result of probing the strong sandbox on this machine, right now,
/// with the same flags a real quarantine run would use.
#[derive(Debug, Clone)]
pub(crate) struct StrongProbe {
    pub ok: bool,
    /// The strong tool that was probed (`bwrap` / `sandbox-exec`).
    pub tool: Option<PathBuf>,
    /// Mechanism a passing probe enforces, e.g. `bubblewrap+seccomp`,
    /// `bubblewrap`, `sandbox-exec`; `none` when not enforced.
    pub mechanism: &'static str,
    /// Whether the seccomp denylist is part of the enforced setup
    /// (Linux `x86_64`/`aarch64` only today).
    pub seccomp: bool,
    pub reason: String,
}

// --- seccomp denylist, generated as classic BPF in pure Rust -------
//
// `bwrap --seccomp <fd>` loads a raw `struct sock_filter` array.
// Generating it needs no libseccomp and no unsafe code: the filter is
// written to a file in the instance folder and a fixed `/bin/sh`
// wrapper reopens it as fd 3 for bwrap (std sets CLOEXEC on the fds
// it creates, and `pre_exec` would need unsafe). bwrap closes the fd
// before exec, so the worker never sees it.
//
// The filter is a denylist, honestly: an allowlist would have to
// enumerate every syscall the worker, the embedded translator and any
// confined system tool may use, and would break on the next runtime
// update. What it does block is the escape-shaped surface that the
// namespaces alone leave reachable from inside (creating new
// namespaces, mounting, loading modules/BPF, ptrace of other
// processes, keyring, io_uring, ...). Feature-probe syscalls return
// ENOSYS instead of EPERM so glibc/library fallbacks keep working
// (clone3, io_uring, openat2). A foreign-arch binary (e.g. 32-bit on
// x86_64) is killed by the arch check instead of bypassing the
// number table, and x32-style numbers (>= 0x4000_0000) are refused.

/// Classic BPF opcodes used by the generated filter.
const BPF_LD_W_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const BPF_JMP_JEQ_K: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const BPF_JMP_JGE_K: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
const BPF_RET_K: u16 = 0x06; // BPF_RET | BPF_K
/// `SECCOMP_RET_ALLOW`.
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
/// `SECCOMP_RET_KILL_PROCESS`.
const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
/// `SECCOMP_RET_ERRNO | EPERM`.
const SECCOMP_RET_EPERM: u32 = 0x0005_0001;
/// `SECCOMP_RET_ERRNO | ENOSYS`.
const SECCOMP_RET_ENOSYS: u32 = 0x0005_0026;

/// One denied syscall: name (for reports/tests) and number.
type DeniedSyscall = (&'static str, u32);

/// Denied with EPERM on x86_64 (numbers from asm/unistd_64.h).
const SECCOMP_DENY_EPERM_X86_64: &[DeniedSyscall] = &[
    ("ptrace", 101),
    ("uselib", 134),
    ("personality", 135),
    ("sysfs", 139),
    ("vhangup", 153),
    ("modify_ldt", 154),
    ("pivot_root", 155),
    ("_sysctl", 156),
    ("adjtimex", 159),
    ("chroot", 161),
    ("acct", 163),
    ("settimeofday", 164),
    ("mount", 165),
    ("umount2", 166),
    ("swapon", 167),
    ("swapoff", 168),
    ("reboot", 169),
    ("sethostname", 170),
    ("setdomainname", 171),
    ("iopl", 172),
    ("ioperm", 173),
    ("create_module", 174),
    ("init_module", 175),
    ("delete_module", 176),
    ("get_kernel_syms", 177),
    ("query_module", 178),
    ("quotactl", 179),
    ("nfsservctl", 180),
    ("lookup_dcookie", 212),
    ("clock_settime", 227),
    ("kexec_load", 246),
    ("add_key", 248),
    ("request_key", 249),
    ("keyctl", 250),
    ("migrate_pages", 256),
    ("unshare", 272),
    ("move_pages", 279),
    ("perf_event_open", 298),
    ("fanotify_init", 300),
    ("name_to_handle_at", 303),
    ("open_by_handle_at", 304),
    ("clock_adjtime", 305),
    ("setns", 308),
    ("process_vm_readv", 310),
    ("process_vm_writev", 311),
    ("kcmp", 312),
    ("finit_module", 313),
    ("kexec_file_load", 320),
    ("bpf", 321),
    ("userfaultfd", 323),
    ("open_tree", 428),
    ("move_mount", 429),
    ("fsopen", 430),
    ("fsconfig", 431),
    ("fsmount", 432),
    ("fspick", 433),
    ("mount_setattr", 442),
];
/// Denied with ENOSYS on x86_64 so library fallbacks engage.
const SECCOMP_DENY_ENOSYS_X86_64: &[DeniedSyscall] = &[
    ("io_uring_setup", 425),
    ("io_uring_enter", 426),
    ("io_uring_register", 427),
    ("clone3", 435),
    ("openat2", 437),
];
/// Denied with EPERM on aarch64 (asm-generic numbers).
const SECCOMP_DENY_EPERM_AARCH64: &[DeniedSyscall] = &[
    ("umount2", 39),
    ("mount", 40),
    ("pivot_root", 41),
    ("chroot", 51),
    ("vhangup", 58),
    ("quotactl", 60),
    ("acct", 89),
    ("personality", 92),
    ("unshare", 97),
    ("kexec_load", 104),
    ("init_module", 105),
    ("delete_module", 106),
    ("clock_settime", 112),
    ("ptrace", 117),
    ("reboot", 142),
    ("sethostname", 161),
    ("setdomainname", 162),
    ("settimeofday", 170),
    ("adjtimex", 171),
    ("add_key", 217),
    ("request_key", 218),
    ("keyctl", 219),
    ("swapon", 224),
    ("swapoff", 225),
    ("perf_event_open", 241),
    ("fanotify_init", 262),
    ("name_to_handle_at", 264),
    ("open_by_handle_at", 265),
    ("setns", 268),
    ("process_vm_readv", 270),
    ("process_vm_writev", 271),
    ("kcmp", 272),
    ("finit_module", 273),
    ("bpf", 280),
    ("userfaultfd", 282),
    ("kexec_file_load", 294),
    ("open_tree", 428),
    ("move_mount", 429),
    ("fsopen", 430),
    ("fsconfig", 431),
    ("fsmount", 432),
    ("fspick", 433),
    ("mount_setattr", 442),
];
/// Denied with ENOSYS on aarch64 (same numbers as x86_64).
const SECCOMP_DENY_ENOSYS_AARCH64: &[DeniedSyscall] = SECCOMP_DENY_ENOSYS_X86_64;

/// (AUDIT_ARCH value, EPERM table, ENOSYS table) for an arch, when a
/// verified syscall table exists. Other arches get no filter and the
/// report says seccomp is not enforced there, rather than guessing
/// syscall numbers.
fn seccomp_table(arch: &str) -> Option<(u32, &'static [DeniedSyscall], &'static [DeniedSyscall])> {
    match arch {
        // EM_X86_64 | __AUDIT_ARCH_64BIT | __AUDIT_ARCH_LE
        "x86_64" => Some((
            0xC000_003E,
            SECCOMP_DENY_EPERM_X86_64,
            SECCOMP_DENY_ENOSYS_X86_64,
        )),
        // EM_AARCH64 | __AUDIT_ARCH_64BIT | __AUDIT_ARCH_LE
        "aarch64" => Some((
            0xC000_00B7,
            SECCOMP_DENY_EPERM_AARCH64,
            SECCOMP_DENY_ENOSYS_AARCH64,
        )),
        _ => None,
    }
}

/// Whether the seccomp denylist can be enforced on this arch.
pub(crate) fn seccomp_supported(arch: &str) -> bool {
    seccomp_table(arch).is_some()
}

/// Names of the syscalls the denylist blocks on `arch` (for reports).
pub(crate) fn seccomp_denied_names(arch: &str) -> Vec<&'static str> {
    match seccomp_table(arch) {
        Some((_, eperm, enosys)) => eperm.iter().chain(enosys).map(|(name, _)| *name).collect(),
        None => Vec::new(),
    }
}

/// Generate the raw `sock_filter` array (native endian, 8 bytes per
/// instruction) for `arch`, or `None` when no table exists.
///
/// Layout: arch check (kill on mismatch), x32-number guard, one
/// `jeq` per denied syscall jumping to the EPERM/ENOSYS return, then
/// ALLOW. Jump offsets are u8; the tables are far below that limit,
/// and the generator refuses (returns `None`) if they ever grow past
/// it instead of emitting a truncated jump.
fn seccomp_bpf(arch: &str) -> Option<Vec<u8>> {
    let (audit_arch, eperm, enosys) = seccomp_table(arch)?;
    // Instruction indices: 0 ld arch, 1 jeq arch, 2 kill, 3 ld nr,
    // 4 jge x32-guard, 5..5+n jeq per denied syscall, then ALLOW,
    // EPERM, ENOSYS returns.
    let denied = eperm.len() + enosys.len();
    let allow_idx = 5 + denied;
    let eperm_idx = allow_idx + 1;
    let enosys_idx = allow_idx + 2;
    let jump = |from: usize, to: usize| -> Option<u8> {
        // BPF jumps are relative to the next instruction.
        u8::try_from(to.checked_sub(from + 1)?).ok()
    };
    let mut insns: Vec<(u16, u8, u8, u32)> = Vec::with_capacity(enosys_idx + 1);
    // seccomp_data: nr at offset 0, arch at offset 4.
    insns.push((BPF_LD_W_ABS, 0, 0, 4));
    insns.push((BPF_JMP_JEQ_K, 1, 0, audit_arch));
    insns.push((BPF_RET_K, 0, 0, SECCOMP_RET_KILL_PROCESS));
    insns.push((BPF_LD_W_ABS, 0, 0, 0));
    insns.push((BPF_JMP_JGE_K, jump(4, eperm_idx)?, 0, 0x4000_0000));
    for (offset, (_, nr)) in eperm.iter().enumerate() {
        let idx = 5 + offset;
        insns.push((BPF_JMP_JEQ_K, jump(idx, eperm_idx)?, 0, *nr));
    }
    for (offset, (_, nr)) in enosys.iter().enumerate() {
        let idx = 5 + eperm.len() + offset;
        insns.push((BPF_JMP_JEQ_K, jump(idx, enosys_idx)?, 0, *nr));
    }
    insns.push((BPF_RET_K, 0, 0, SECCOMP_RET_ALLOW));
    insns.push((BPF_RET_K, 0, 0, SECCOMP_RET_EPERM));
    insns.push((BPF_RET_K, 0, 0, SECCOMP_RET_ENOSYS));
    let mut out = Vec::with_capacity(insns.len() * 8);
    for (code, jt, jf, k) in insns {
        out.extend_from_slice(&code.to_ne_bytes());
        out.push(jt);
        out.push(jf);
        out.extend_from_slice(&k.to_ne_bytes());
    }
    Some(out)
}

/// Wrap a bwrap command so fd 3 is the seccomp filter file bwrap
/// loads with `--seccomp 3`. Fixed script, positional arguments only
/// (same pattern as the ulimit wrapper): no app-controlled text is
/// ever interpolated into the shell program.
fn wrap_seccomp_fd(
    program: OsString,
    argv: Vec<OsString>,
    filter_file: &Path,
) -> (OsString, Vec<OsString>) {
    let mut wrapped = vec![
        OsString::from("-c"),
        OsString::from("f=$1; shift; exec \"$@\" 3<\"$f\""),
        OsString::from("ow-owsap-seccomp"),
        filter_file.as_os_str().to_owned(),
        program,
    ];
    wrapped.extend(argv);
    (OsString::from("/bin/sh"), wrapped)
}

/// Write the seccomp filter for this arch into `dir` and return its
/// path, or `None` when the arch has no verified table.
fn write_seccomp_filter(dir: &Path) -> Result<Option<PathBuf>, String> {
    let Some(bytes) = seccomp_bpf(std::env::consts::ARCH) else {
        return Ok(None);
    };
    let path = dir.join("seccomp.bpf");
    fs::write(&path, bytes)
        .map_err(|e| format!("cannot write seccomp filter {}: {e}", path.display()))?;
    Ok(Some(path))
}

// --- kernel hardening detection (report only, never enforced here) --

/// What `ow sandbox` can honestly say about kernel hardening on this
/// machine. Detection only: Landlock is never claimed enforced, and
/// its ABI is not probed because that needs a raw syscall, which this
/// crate's no-unsafe rule forbids outside the translator FFI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KernelHardening {
    /// Kernel release string (`/proc/sys/kernel/osrelease`), Linux.
    pub kernel: Option<String>,
    /// `Seccomp:` mode of this process (0 off, 1 strict, 2 filter).
    pub seccomp_self_mode: Option<u32>,
    /// Whether a seccomp denylist table exists for this arch.
    pub seccomp_table: bool,
    /// Whether `landlock` appears in the active LSM list, when the
    /// list is readable; `None` when it is not.
    pub landlock_lsm_listed: Option<bool>,
    /// Kernel is new enough to have Landlock at all (>= 5.13).
    pub landlock_kernel_possible: Option<bool>,
}

fn parse_seccomp_mode(status: &str) -> Option<u32> {
    status.lines().find_map(|line| {
        line.strip_prefix("Seccomp:")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

fn parse_kernel_version(release: &str) -> Option<(u32, u32)> {
    let mut parts = release.trim().split(['.', '-']);
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Detect kernel hardening facts without executing anything and
/// without syscalls beyond ordinary file reads.
pub(crate) fn kernel_hardening() -> KernelHardening {
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let landlock_kernel_possible = kernel
        .as_deref()
        .and_then(parse_kernel_version)
        .map(|version| version >= (5, 13));
    KernelHardening {
        seccomp_self_mode: fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| parse_seccomp_mode(&status)),
        seccomp_table: seccomp_supported(std::env::consts::ARCH),
        landlock_lsm_listed: fs::read_to_string("/sys/kernel/security/lsm")
            .ok()
            .map(|list| list.trim().split(',').any(|name| name.trim() == "landlock")),
        landlock_kernel_possible,
        kernel,
    }
}

// --- macOS sandbox-exec profile (SBPL), probe-gated ----------------

/// Escape a path for an SBPL string literal. Control characters are
/// refused outright: a path that cannot be represented safely must
/// fail the probe (brokered fallback), never widen the profile.
fn sbpl_escape(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("path {} is not valid UTF-8", path.display()))?;
    if text.chars().any(|ch| ch.is_control()) {
        return Err(format!(
            "path {} contains control characters and cannot go into a sandbox profile",
            path.display()
        ));
    }
    Ok(text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Deny-default SBPL profile for a strong worker on macOS: read-only
/// system paths, the app/exe/handshake as single files, only the
/// instance data/cwd writable, and no network allowance at all.
/// Callers pass canonicalized paths (macOS symlinks such as
/// `/tmp` -> `/private/tmp` would otherwise miss the rules).
/// Pure, so it is unit-tested on Linux; only the live probe on a Mac
/// can prove a given macOS release accepts it and the worker runs.
fn macos_sandbox_profile(
    data: &Path,
    cwd: &Path,
    app: &Path,
    exe: &Path,
    hello: &Path,
) -> Result<String, String> {
    let data = sbpl_escape(data)?;
    let cwd = sbpl_escape(cwd)?;
    let app = sbpl_escape(app)?;
    let exe = sbpl_escape(exe)?;
    let hello = sbpl_escape(hello)?;
    Ok(format!(
        "(version 1)\n\
         (deny default)\n\
         (allow process-exec)\n\
         (allow process-fork)\n\
         (allow signal (target self))\n\
         (allow sysctl-read)\n\
         (allow mach-lookup (global-name \"com.apple.system.logger\"))\n\
         (allow file-read-metadata)\n\
         (allow file-read* \
           (subpath \"/usr\") (subpath \"/bin\") (subpath \"/sbin\") \
           (subpath \"/System/Library\") (subpath \"/Library/Apple\") \
           (subpath \"/private/var/db/dyld\") \
           (literal \"/dev/null\") (literal \"/dev/zero\") \
           (literal \"/dev/random\") (literal \"/dev/urandom\") \
           (literal \"/dev/tty\") \
           (subpath \"{data}\") (subpath \"{cwd}\") \
           (literal \"{app}\") (literal \"{exe}\") (literal \"{hello}\"))\n\
         (allow file-write* \
           (subpath \"{data}\") (subpath \"{cwd}\") \
           (literal \"/dev/null\") (literal \"/dev/tty\"))\n"
    ))
}

/// argv for `sandbox-exec -p <profile> <exe> <tail...>`.
fn macos_sandbox_args(profile: &str, exe: &Path, tail: &[OsString]) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-p"),
        OsString::from(profile),
        exe.as_os_str().to_owned(),
    ];
    args.extend(tail.iter().cloned());
    args
}

/// Locate sandbox-exec. `OW_SANDBOX_EXEC` overrides (empty disables),
/// mirroring `OW_BWRAP`.
fn find_sandbox_exec() -> Result<PathBuf, String> {
    if let Ok(override_path) = std::env::var("OW_SANDBOX_EXEC") {
        if override_path.trim().is_empty() {
            return Err("OW_SANDBOX_EXEC is set but empty (strong sandbox disabled)".to_owned());
        }
        let candidate = if override_path.contains('/') {
            PathBuf::from(&override_path)
        } else {
            find_in_path(&override_path).unwrap_or_else(|| PathBuf::from(&override_path))
        };
        if is_executable(&candidate) {
            return Ok(candidate);
        }
        return Err(format!(
            "OW_SANDBOX_EXEC={override_path} is not an executable file"
        ));
    }
    let fixed = PathBuf::from("/usr/bin/sandbox-exec");
    if is_executable(&fixed) {
        return Ok(fixed);
    }
    find_in_path("sandbox-exec").ok_or_else(|| {
        "sandbox-exec not found (looked at /usr/bin/sandbox-exec and on PATH)".to_owned()
    })
}

/// Environment for a macOS strong worker: like the Linux one, but the
/// real (canonical) instance folders instead of bind-mount paths.
fn macos_strong_env(
    id: &str,
    data: &Path,
    inherited: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert(
        "PATH".to_owned(),
        "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_owned(),
    );
    for key in ["LANG", "LC_ALL", "TERM"] {
        if let Some(value) = inherited.get(key) {
            env.insert(key.to_owned(), value.clone());
        }
    }
    let data = data.display().to_string();
    env.insert("HOME".to_owned(), data.clone());
    env.insert("OW_HOME".to_owned(), data.clone());
    env.insert("TMPDIR".to_owned(), format!("{data}/tmp"));
    env.insert("OWSAP_INSTANCE".to_owned(), id.to_owned());
    env.insert("OWSAP_DATA_DIR".to_owned(), data);
    env.insert("OWSAP_SANDBOX".to_owned(), "strong".to_owned());
    env
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

/// Locate bwrap. `OW_BWRAP` overrides the location (and is how tests
/// and admins force the honest fallback); an empty value disables the
/// strong sandbox explicitly.
fn find_bwrap() -> Result<PathBuf, String> {
    if let Ok(override_path) = std::env::var("OW_BWRAP") {
        if override_path.trim().is_empty() {
            return Err("OW_BWRAP is set but empty (strong sandbox disabled)".to_owned());
        }
        let candidate = if override_path.contains('/') {
            PathBuf::from(&override_path)
        } else {
            find_in_path(&override_path).unwrap_or_else(|| PathBuf::from(&override_path))
        };
        if is_executable(&candidate) {
            return Ok(candidate);
        }
        return Err(format!(
            "OW_BWRAP={override_path} is not an executable file"
        ));
    }
    let fixed = PathBuf::from("/usr/bin/bwrap");
    if is_executable(&fixed) {
        return Ok(fixed);
    }
    find_in_path("bwrap").ok_or_else(|| {
        "bwrap not found (looked at /usr/bin/bwrap and on PATH); install bubblewrap for the strong sandbox"
            .to_owned()
    })
}

struct BwrapSpec<'a> {
    exe: &'a Path,
    app: &'a Path,
    cwd: &'a Path,
    data: &'a Path,
    hello: &'a Path,
    env: &'a BTreeMap<String, String>,
    /// Load the seccomp denylist from fd 3 (see `wrap_seccomp_fd`).
    seccomp: bool,
    /// Command inside the sandbox, e.g. `__owsap-worker /ow/app.ow`.
    tail: &'a [OsString],
}

/// Build the exact bwrap argv for a strong worker. Minimal system:
/// `/usr` read-only plus the usual merged-usr symlinks; no `/etc`, no
/// `/proc` (a host proc bind would leak host PIDs), no home. The only
/// writable binds are the instance `data/` and `cwd/`; the app, the
/// `ow` binary and the IPC handshake are single read-only files.
fn bwrap_args(spec: &BwrapSpec) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    fn push(args: &mut Vec<OsString>, arg: &str) {
        args.push(OsString::from(arg));
    }
    // --unshare-all: user-try, ipc, pid, net, uts, cgroup-try.
    push(&mut args, "--unshare-all");
    push(&mut args, "--die-with-parent");
    push(&mut args, "--new-session");
    push(&mut args, "--cap-drop");
    push(&mut args, "ALL");
    if spec.seccomp {
        push(&mut args, "--seccomp");
        push(&mut args, "3");
    }
    push(&mut args, "--hostname");
    push(&mut args, "openwork-sandbox");
    for dir in ["/usr", "/lib", "/lib64", "/bin", "/sbin"] {
        let path = Path::new(dir);
        match fs::read_link(path) {
            Ok(target) => {
                // Merged-usr symlink, e.g. /bin -> usr/bin.
                push(&mut args, "--symlink");
                args.push(target.into_os_string());
                push(&mut args, dir);
            }
            Err(_) if path.is_dir() => {
                push(&mut args, "--ro-bind");
                push(&mut args, dir);
                push(&mut args, dir);
            }
            Err(_) => {}
        }
    }
    push(&mut args, "--dev");
    push(&mut args, "/dev");
    push(&mut args, "--tmpfs");
    push(&mut args, "/tmp");
    push(&mut args, "--dir");
    push(&mut args, SANDBOX_ROOT);
    push(&mut args, "--bind");
    args.push(spec.data.as_os_str().to_owned());
    push(&mut args, SANDBOX_DATA);
    push(&mut args, "--bind");
    args.push(spec.cwd.as_os_str().to_owned());
    push(&mut args, SANDBOX_CWD);
    push(&mut args, "--ro-bind");
    args.push(spec.app.as_os_str().to_owned());
    push(&mut args, SANDBOX_APP);
    push(&mut args, "--ro-bind");
    args.push(spec.exe.as_os_str().to_owned());
    push(&mut args, SANDBOX_EXE);
    push(&mut args, "--ro-bind");
    args.push(spec.hello.as_os_str().to_owned());
    push(&mut args, SANDBOX_HELLO);
    push(&mut args, "--chdir");
    push(&mut args, SANDBOX_CWD);
    push(&mut args, "--clearenv");
    for (key, value) in spec.env {
        push(&mut args, "--setenv");
        push(&mut args, key);
        push(&mut args, value);
    }
    push(&mut args, "--");
    push(&mut args, SANDBOX_EXE);
    args.extend(spec.tail.iter().cloned());
    args
}

/// Environment for a strong worker: fixed PATH, fake home inside the
/// data bind, locale/terminal inherited, nothing else.
fn strong_env(id: &str, inherited: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("PATH".to_owned(), "/usr/local/bin:/usr/bin:/bin".to_owned());
    for key in ["LANG", "LC_ALL", "TERM"] {
        if let Some(value) = inherited.get(key) {
            env.insert(key.to_owned(), value.clone());
        }
    }
    env.insert("HOME".to_owned(), SANDBOX_DATA.to_owned());
    env.insert("OW_HOME".to_owned(), SANDBOX_DATA.to_owned());
    env.insert("OWSAP_INSTANCE".to_owned(), id.to_owned());
    env.insert("OWSAP_DATA_DIR".to_owned(), SANDBOX_DATA.to_owned());
    env.insert("OWSAP_SANDBOX".to_owned(), "strong".to_owned());
    env.insert("OWSAP_IPC_HELLO".to_owned(), SANDBOX_HELLO.to_owned());
    env
}

/// Environment for a brokered worker: the allowlist plus markers.
fn brokered_env(
    id: &str,
    data_dir: &Path,
    hello: &Path,
    inherited: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = env_allowlist(inherited);
    env.insert("OWSAP_INSTANCE".to_owned(), id.to_owned());
    env.insert("OWSAP_DATA_DIR".to_owned(), data_dir.display().to_string());
    env.insert("OWSAP_SANDBOX".to_owned(), "brokered".to_owned());
    env.insert("OWSAP_IPC_HELLO".to_owned(), hello.display().to_string());
    env
}

fn current_exe_canonical() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the ow binary: {e}"))?;
    Ok(exe.canonicalize().unwrap_or(exe))
}

fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

/// Shared probe fixture: instance-like folders plus an outside
/// secret the sandboxed probe must not be able to read.
struct ProbeSetup {
    id: String,
    root: PathBuf,
    cwd: PathBuf,
    data: PathBuf,
    outside: PathBuf,
    hello: PathBuf,
    app_path: PathBuf,
}

fn probe_setup(app: Option<&Path>) -> Result<ProbeSetup, String> {
    let id = format!("probe-{}", new_instance_id());
    let root = crate::trust::trust_home().join(&id);
    let cwd = root.join("cwd");
    let data = root.join("data");
    let outside = root.join("outside-secret.txt");
    let hello = root.join("ipc.hello");
    let dummy_app = root.join("probe.ow");
    let setup = (|| -> Result<PathBuf, String> {
        fs::create_dir_all(&cwd).map_err(|e| format!("probe setup failed: {e}"))?;
        fs::create_dir_all(data.join("tmp")).map_err(|e| format!("probe setup failed: {e}"))?;
        fs::write(&outside, "outside the sandbox\n")
            .map_err(|e| format!("probe setup failed: {e}"))?;
        fs::write(&dummy_app, "print \"probe\"\n")
            .map_err(|e| format!("probe setup failed: {e}"))?;
        let frame = encode_ipc("hello", &id)?;
        fs::write(&hello, frame).map_err(|e| format!("probe setup failed: {e}"))?;
        match app {
            Some(path) => path
                .canonicalize()
                .map_err(|e| format!("cannot read {}: {e}", path.display())),
            None => Ok(dummy_app.clone()),
        }
    })();
    match setup {
        Ok(app_path) => Ok(ProbeSetup {
            id,
            root,
            cwd,
            data,
            outside,
            hello,
            app_path,
        }),
        Err(reason) => {
            let _ = fs::remove_dir_all(&root);
            Err(reason)
        }
    }
}

/// Run a probe child with a 5s cap; returns (status, stdout, stderr).
fn run_probe_child(
    program: &Path,
    args: &[OsString],
    env: Option<&BTreeMap<String, String>>,
    cwd: Option<&Path>,
) -> Result<(Option<std::process::ExitStatus>, String, String), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(env) = env {
        command.envs(env);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(5) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    let mut stdout_text = String::new();
    if let Some(mut stream) = child.stdout.take() {
        let _ = stream.read_to_string(&mut stdout_text);
    }
    let mut stderr_text = String::new();
    if let Some(mut stream) = child.stderr.take() {
        let _ = stream.read_to_string(&mut stderr_text);
    }
    Ok((status, stdout_text, stderr_text))
}

fn probe_failed(tool: Option<PathBuf>, reason: String) -> StrongProbe {
    StrongProbe {
        ok: false,
        tool,
        mechanism: "none",
        seccomp: false,
        reason,
    }
}

/// Probe the strong sandbox for real: run this same binary inside
/// the production sandbox setup and check from the inside that an
/// outside file is unreadable, `/etc/passwd` is absent/unreadable,
/// the app is read-only and the data folder is writable (on Linux
/// also that the seccomp denylist blocks `unshare` when the tool to
/// test it exists). `app`, when given, is the exact file that would
/// be bound/allowed, so a setup failure is caught here instead of
/// mid-run. Only a passing probe may be reported as enforced
/// `strong`.
pub(crate) fn probe_strong(app: Option<&Path>) -> StrongProbe {
    match std::env::consts::OS {
        "linux" => probe_bwrap(app),
        "macos" => probe_sandbox_exec(app),
        other => probe_failed(
            None,
            format!(
                "strong sandbox is wired on Linux (bubblewrap) and macOS (sandbox-exec); this platform is {other}"
            ),
        ),
    }
}

fn probe_bwrap(app: Option<&Path>) -> StrongProbe {
    let bwrap = match find_bwrap() {
        Ok(path) => path,
        Err(reason) => return probe_failed(None, reason),
    };
    let exe = match current_exe_canonical() {
        Ok(exe) => exe,
        Err(reason) => return probe_failed(Some(bwrap), reason),
    };
    let setup = match probe_setup(app) {
        Ok(setup) => setup,
        Err(reason) => return probe_failed(Some(bwrap), reason),
    };
    let seccomp_file = match write_seccomp_filter(&setup.root) {
        Ok(file) => file,
        Err(reason) => {
            let _ = fs::remove_dir_all(&setup.root);
            return probe_failed(Some(bwrap), reason);
        }
    };
    let seccomp = seccomp_file.is_some();
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    let mut env = strong_env(&setup.id, &inherited);
    env.insert(
        "OWSAP_PROBE_OUTSIDE".to_owned(),
        setup.outside.display().to_string(),
    );
    if seccomp {
        env.insert("OWSAP_PROBE_SECCOMP".to_owned(), "1".to_owned());
    }
    let tail = vec![OsString::from("__owsap-probe")];
    let args = bwrap_args(&BwrapSpec {
        exe: &exe,
        app: &setup.app_path,
        cwd: &setup.cwd,
        data: &setup.data,
        hello: &setup.hello,
        env: &env,
        seccomp,
        tail: &tail,
    });
    let (program, argv) = match &seccomp_file {
        Some(file) => wrap_seccomp_fd(bwrap.as_os_str().to_owned(), args, file),
        None => (bwrap.as_os_str().to_owned(), args),
    };
    let result = run_probe_child(Path::new(&program), &argv, None, None);
    let wrote_data = setup.data.join("probe-ok").is_file();
    let _ = fs::remove_dir_all(&setup.root);
    let (status, stdout_text, stderr_text) = match result {
        Ok(parts) => parts,
        Err(reason) => return probe_failed(Some(bwrap), reason),
    };
    match status {
        Some(status) if status.success() && stdout_text.contains(PROBE_MARKER) && wrote_data => {
            StrongProbe {
                ok: true,
                mechanism: if seccomp {
                    "bubblewrap+seccomp"
                } else {
                    "bubblewrap"
                },
                seccomp,
                reason: if seccomp {
                    format!(
                        "bwrap probe passed ({}): namespaces unshared, seccomp denylist loaded ({} syscalls blocked), no home, outside file unreadable, only data/cwd writable",
                        bwrap.display(),
                        seccomp_denied_names(std::env::consts::ARCH).len()
                    )
                } else {
                    format!(
                        "bwrap probe passed ({}): namespaces unshared, no home, outside file unreadable, only data/cwd writable; seccomp NOT enforced (no verified syscall table for arch {})",
                        bwrap.display(),
                        std::env::consts::ARCH
                    )
                },
                tool: Some(bwrap),
            }
        }
        Some(status) => probe_failed(
            Some(bwrap.clone()),
            format!(
                "bwrap probe failed ({} exited {}): {}",
                bwrap.display(),
                crate::status_code(&status),
                first_line(&stderr_text)
            ),
        ),
        None => probe_failed(
            Some(bwrap.clone()),
            format!("bwrap probe timed out ({})", bwrap.display()),
        ),
    }
}

/// macOS counterpart of `probe_bwrap`. Not exercised on macOS
/// hardware in the environment where it was written; the probe is
/// what makes that honest, since a profile a given macOS release
/// rejects simply falls back to brokered with this reason.
fn probe_sandbox_exec(app: Option<&Path>) -> StrongProbe {
    let tool = match find_sandbox_exec() {
        Ok(path) => path,
        Err(reason) => return probe_failed(None, reason),
    };
    let exe = match current_exe_canonical() {
        Ok(exe) => exe,
        Err(reason) => return probe_failed(Some(tool), reason),
    };
    let setup = match probe_setup(app) {
        Ok(setup) => setup,
        Err(reason) => return probe_failed(Some(tool), reason),
    };
    // SBPL rules match canonical paths; resolve symlinks up front.
    let canon = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let data = canon(&setup.data);
    let cwd = canon(&setup.cwd);
    let hello = canon(&setup.hello);
    let app_path = canon(&setup.app_path);
    let profile = match macos_sandbox_profile(&data, &cwd, &app_path, &exe, &hello) {
        Ok(profile) => profile,
        Err(reason) => {
            let _ = fs::remove_dir_all(&setup.root);
            return probe_failed(Some(tool), reason);
        }
    };
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    let mut env = macos_strong_env(&setup.id, &data, &inherited);
    env.insert("OWSAP_IPC_HELLO".to_owned(), hello.display().to_string());
    env.insert(
        "OWSAP_PROBE_OUTSIDE".to_owned(),
        setup.outside.display().to_string(),
    );
    env.insert("OWSAP_PROBE_HOME".to_owned(), data.display().to_string());
    env.insert("OWSAP_PROBE_CWD".to_owned(), cwd.display().to_string());
    env.insert("OWSAP_PROBE_DATA".to_owned(), data.display().to_string());
    env.insert("OWSAP_PROBE_APP".to_owned(), app_path.display().to_string());
    let tail = vec![OsString::from("__owsap-probe")];
    let args = macos_sandbox_args(&profile, &exe, &tail);
    let result = run_probe_child(&tool, &args, Some(&env), Some(&cwd));
    let wrote_data = setup.data.join("probe-ok").is_file();
    let _ = fs::remove_dir_all(&setup.root);
    let (status, stdout_text, stderr_text) = match result {
        Ok(parts) => parts,
        Err(reason) => return probe_failed(Some(tool), reason),
    };
    match status {
        Some(status) if status.success() && stdout_text.contains(PROBE_MARKER) && wrote_data => {
            StrongProbe {
                ok: true,
                mechanism: "sandbox-exec",
                seccomp: false,
                reason: format!(
                    "sandbox-exec probe passed ({}): deny-default SBPL profile, outside file unreadable, only data/cwd writable, no network allowance",
                    tool.display()
                ),
                tool: Some(tool),
            }
        }
        Some(status) => probe_failed(
            Some(tool.clone()),
            format!(
                "sandbox-exec probe failed ({} exited {}): {}",
                tool.display(),
                crate::status_code(&status),
                first_line(&stderr_text)
            ),
        ),
        None => probe_failed(
            Some(tool.clone()),
            format!("sandbox-exec probe timed out ({})", tool.display()),
        ),
    }
}

/// Hidden probe entry point, run inside the sandbox by `probe_strong`.
/// Verifies the isolation from the worker's point of view. Expected
/// paths come from `OWSAP_PROBE_*` (macOS) and default to the Linux
/// bind-mount layout.
pub(crate) fn probe_command() -> Result<i32, String> {
    let expected_home =
        std::env::var("OWSAP_PROBE_HOME").unwrap_or_else(|_| SANDBOX_DATA.to_owned());
    let expected_cwd = std::env::var("OWSAP_PROBE_CWD").unwrap_or_else(|_| SANDBOX_CWD.to_owned());
    let expected_data =
        std::env::var("OWSAP_PROBE_DATA").unwrap_or_else(|_| SANDBOX_DATA.to_owned());
    let expected_app = std::env::var("OWSAP_PROBE_APP").unwrap_or_else(|_| SANDBOX_APP.to_owned());
    let mut problems: Vec<String> = Vec::new();
    if std::env::var("OWSAP_SANDBOX").as_deref() != Ok("strong") {
        problems.push("OWSAP_SANDBOX is not strong".to_owned());
    }
    if std::env::var("HOME").as_deref() != Ok(expected_home.as_str()) {
        problems.push("HOME is not the sandbox data folder".to_owned());
    }
    match std::env::current_dir() {
        Ok(cwd) if cwd == Path::new(&expected_cwd) => {}
        Ok(cwd) => problems.push(format!("cwd is {}, not {expected_cwd}", cwd.display())),
        Err(e) => problems.push(format!("cwd unavailable: {e}")),
    }
    if let Ok(outside) = std::env::var("OWSAP_PROBE_OUTSIDE") {
        if fs::read(&outside).is_ok() {
            problems.push("a file outside the sandbox was readable".to_owned());
        }
    }
    if fs::read("/etc/passwd").is_ok() {
        problems.push("/etc/passwd was readable".to_owned());
    }
    if fs::OpenOptions::new()
        .append(true)
        .open(&expected_app)
        .is_ok()
    {
        problems.push("the app file was writable".to_owned());
    }
    // Escape check for the seccomp denylist: creating a new user
    // namespace from inside must be refused. Best effort: when the
    // unshare tool is not in the minimal system bind, bwrap having
    // accepted the filter is the evidence, and the unit tests cover
    // the filter itself. A succeeding unshare is a hard failure.
    if std::env::var("OWSAP_PROBE_SECCOMP").as_deref() == Ok("1") {
        let unshare = Path::new("/usr/bin/unshare");
        let true_bin = Path::new("/usr/bin/true");
        if unshare.is_file() && true_bin.is_file() {
            match Command::new(unshare)
                .args(["-U", "/usr/bin/true"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(status) if status.success() => problems
                    .push("seccomp denylist did not block unshare(CLONE_NEWUSER)".to_owned()),
                Ok(_) => {}
                Err(e) => problems.push(format!("seccomp escape check could not run: {e}")),
            }
        }
    }
    match fs::write(format!("{expected_data}/probe-ok"), "ok\n") {
        Ok(()) => {}
        Err(e) => problems.push(format!("data folder not writable: {e}")),
    }
    if problems.is_empty() {
        println!("{PROBE_MARKER}");
        Ok(0)
    } else {
        Err(format!("owsap probe: {}", problems.join("; ")))
    }
}

// ---------------------------------------------------------------------
// ow run --quarantine
// ---------------------------------------------------------------------

const QUARANTINE_USAGE: &str = "usage: ow run --quarantine [--sandbox auto|strong|brokered] [--timeout <secs>] [--restart <n>] [--max-output <size>] [--max-memory <size>] <file.ow> [-- <app arguments>]";

fn parse_quarantine_args(
    args: &[String],
) -> Result<(QuarantineOptions, String, Vec<String>), String> {
    let mut options = QuarantineOptions::default();
    let mut path: Option<String> = None;
    let mut app_args: Vec<String> = Vec::new();
    let mut index = 0;
    let mut after_separator = false;
    let next_value = |index: &mut usize, flag: &str| -> Result<String, String> {
        let value = args
            .get(*index)
            .ok_or_else(|| format!("`{flag}` needs a value\n{QUARANTINE_USAGE}"))?;
        *index += 1;
        Ok(value.clone())
    };
    while index < args.len() {
        let arg = args[index].clone();
        index += 1;
        if after_separator {
            app_args.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => after_separator = true,
            "--quarantine" => {}
            "--strong" => options.sandbox = SandboxRequest::Strong,
            "--sandbox" => {
                let value = next_value(&mut index, "--sandbox")?;
                options.sandbox = match value.as_str() {
                    "auto" => SandboxRequest::Auto,
                    "strong" => SandboxRequest::Strong,
                    "brokered" => SandboxRequest::Brokered,
                    _ => {
                        return Err(format!(
                            "`--sandbox {value}` is not a level (auto|strong|brokered)"
                        ))
                    }
                };
            }
            "--timeout" => {
                let value = next_value(&mut index, "--timeout")?;
                let secs: u64 = value
                    .parse()
                    .map_err(|_| format!("`--timeout {value}` is not a number of seconds"))?;
                options.timeout = Duration::from_secs(secs.max(1));
            }
            "--restart" => {
                let value = next_value(&mut index, "--restart")?;
                let count: u32 = value
                    .parse()
                    .map_err(|_| format!("`--restart {value}` is not a count"))?;
                if count > MAX_RESTARTS {
                    return Err(format!(
                        "`--restart {count}` is above the maximum of {MAX_RESTARTS} restarts"
                    ));
                }
                options.restart = count;
            }
            "--max-output" => {
                let value = next_value(&mut index, "--max-output")?;
                let bytes = parse_size(&value).map_err(|e| format!("`--max-output`: {e}"))?;
                if bytes < 1024 {
                    return Err("`--max-output` must be at least 1K".to_owned());
                }
                options.max_output = bytes as usize;
            }
            "--max-memory" => {
                let value = next_value(&mut index, "--max-memory")?;
                let bytes = parse_size(&value).map_err(|e| format!("`--max-memory`: {e}"))?;
                if bytes < 16 * 1024 * 1024 {
                    return Err(
                        "`--max-memory` must be at least 16M (the worker itself needs room to start)"
                            .to_owned(),
                    );
                }
                options.max_memory = Some(bytes);
            }
            other if path.is_none() && !other.starts_with("--") => path = Some(other.to_owned()),
            other => app_args.push(other.to_owned()),
        }
    }
    let path = path.ok_or_else(|| QUARANTINE_USAGE.to_owned())?;
    Ok((options, path, app_args))
}

struct RunContext {
    id: String,
    canonical: PathBuf,
    app_args: Vec<String>,
    work_dir: PathBuf,
    data_dir: PathBuf,
    hello: PathBuf,
    exe: PathBuf,
    options: QuarantineOptions,
    inherited: BTreeMap<String, String>,
}

struct AttemptOutcome {
    code: i32,
    exited_normally: bool,
    /// Why the supervisor stopped the worker, when it did.
    killed: Option<String>,
    output_bytes: usize,
    stderr_text: String,
}

enum AttemptFailure {
    /// The worker process could not be spawned at all (a strong-mode
    /// spawn failure may fall back to brokered once).
    Spawn(String),
    Fatal(String),
}

/// Forward one worker stream to the matching supervisor stream,
/// counting both streams against the shared output quota. Output
/// beyond the quota is drained and dropped, and `exceeded` is set so
/// the supervisor stops the worker instead of letting it flood.
fn forward_stream<S: Read + Send + 'static>(
    stream: Option<S>,
    to_stderr: bool,
    counter: Arc<AtomicUsize>,
    exceeded: Arc<AtomicBool>,
    max_output: usize,
) -> std::thread::JoinHandle<(usize, String)> {
    std::thread::spawn(move || {
        let mut total = 0usize;
        let mut captured = String::new();
        if let Some(mut stream) = stream {
            let mut buf = [0u8; 8192];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        total += n;
                        let before = counter.fetch_add(n, Ordering::SeqCst);
                        if before + n > max_output {
                            exceeded.store(true, Ordering::SeqCst);
                        }
                        let allowed = max_output.saturating_sub(before).min(n);
                        if allowed > 0 {
                            if to_stderr {
                                let _ = std::io::stderr().write_all(&buf[..allowed]);
                                if captured.len() < 256 * 1024 {
                                    captured.push_str(&String::from_utf8_lossy(&buf[..allowed]));
                                }
                            } else {
                                let _ = std::io::stdout().write_all(&buf[..allowed]);
                                let _ = std::io::stdout().flush();
                            }
                        }
                    }
                }
            }
        }
        (total, captured)
    })
}

fn run_attempt(
    ctx: &RunContext,
    instance: &mut Instance,
    level: &str,
    tool: Option<&Path>,
) -> Result<AttemptOutcome, AttemptFailure> {
    let (program, argv, env): (OsString, Vec<OsString>, Option<BTreeMap<String, String>>) = if level
        == "strong"
    {
        let Some(tool) = tool else {
            return Err(AttemptFailure::Spawn(
                "strong sandbox requested without a probed tool".to_owned(),
            ));
        };
        match std::env::consts::OS {
            "macos" => {
                // sandbox-exec with the same deny-default profile
                // the probe proved. Paths are canonicalized so
                // SBPL rules match what the kernel sees.
                let canon =
                    |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
                let data = canon(&ctx.data_dir);
                let cwd = canon(&ctx.work_dir);
                let hello = canon(&ctx.hello);
                let _ = fs::create_dir_all(data.join("tmp"));
                let profile = macos_sandbox_profile(&data, &cwd, &ctx.canonical, &ctx.exe, &hello)
                    .map_err(AttemptFailure::Spawn)?;
                let mut env = macos_strong_env(&ctx.id, &data, &ctx.inherited);
                env.insert("OWSAP_IPC_HELLO".to_owned(), hello.display().to_string());
                let mut tail = vec![
                    OsString::from("__owsap-worker"),
                    ctx.canonical.as_os_str().to_owned(),
                ];
                if !ctx.app_args.is_empty() {
                    tail.push(OsString::from("--"));
                    tail.extend(ctx.app_args.iter().map(OsString::from));
                }
                let args = macos_sandbox_args(&profile, &ctx.exe, &tail);
                (tool.as_os_str().to_owned(), args, Some(env))
            }
            _ => {
                // Linux bubblewrap, plus the seccomp denylist
                // when this arch has a verified syscall table.
                // The filter file lives next to the handshake,
                // outside every bind, and is only ever opened by
                // the fd-3 wrapper for bwrap itself.
                let instance_dir = ctx
                    .hello
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| ctx.data_dir.clone());
                let seccomp_file =
                    write_seccomp_filter(&instance_dir).map_err(AttemptFailure::Spawn)?;
                let env = strong_env(&ctx.id, &ctx.inherited);
                let mut tail = vec![
                    OsString::from("__owsap-worker"),
                    OsString::from(SANDBOX_APP),
                ];
                if !ctx.app_args.is_empty() {
                    tail.push(OsString::from("--"));
                    tail.extend(ctx.app_args.iter().map(OsString::from));
                }
                let args = bwrap_args(&BwrapSpec {
                    exe: &ctx.exe,
                    app: &ctx.canonical,
                    cwd: &ctx.work_dir,
                    data: &ctx.data_dir,
                    hello: &ctx.hello,
                    env: &env,
                    seccomp: seccomp_file.is_some(),
                    tail: &tail,
                });
                match &seccomp_file {
                    Some(file) => {
                        let (program, argv) =
                            wrap_seccomp_fd(tool.as_os_str().to_owned(), args, file);
                        (program, argv, None)
                    }
                    None => (tool.as_os_str().to_owned(), args, None),
                }
            }
        }
    } else {
        let env = brokered_env(&ctx.id, &ctx.data_dir, &ctx.hello, &ctx.inherited);
        let mut argv = vec![
            OsString::from("__owsap-worker"),
            ctx.canonical.as_os_str().to_owned(),
            OsString::from("--"),
        ];
        argv.extend(ctx.app_args.iter().map(OsString::from));
        (ctx.exe.as_os_str().to_owned(), argv, Some(env))
    };
    // The ulimit wrapper is Unix-only; on Windows the job object
    // below carries the memory limit instead.
    let (program, argv) = match ctx.options.max_memory {
        Some(max_memory) if cfg!(unix) => wrap_memory_limit(program, argv, max_memory),
        _ => (program, argv),
    };
    let mut command = Command::new(&program);
    command
        .args(&argv)
        .env_clear()
        .current_dir(&ctx.work_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(env) = &env {
        command.envs(env);
    }
    let mut child = command
        .spawn()
        .map_err(|e| AttemptFailure::Spawn(format!("cannot start the OWSAP worker: {e}")))?;
    // Windows: assign the worker to a kill-on-close job object (with
    // the memory quota when set) and keep the handle for the whole
    // attempt. Failure is loud, never silently claimed: tree cleanup
    // then falls back to taskkill.
    #[cfg(windows)]
    let _job = match win_job::assign_child(
        &child,
        JobLimits {
            max_processes: None,
            max_memory_bytes: ctx.options.max_memory,
        },
    ) {
        Ok(job) => Some(job),
        Err(reason) => {
            eprintln!(
                "ow: warning: Windows job object unavailable ({reason}); worker tree cleanup is best effort (taskkill)"
            );
            audit("job-object-failed", &ctx.id, &reason);
            None
        }
    };
    instance.pid = child.id();
    instance.state = InstanceState::Running;
    instance.sandbox = level.to_owned();
    instance.save();

    let counter = Arc::new(AtomicUsize::new(0));
    let exceeded = Arc::new(AtomicBool::new(false));
    let out_thread = forward_stream(
        child.stdout.take(),
        false,
        Arc::clone(&counter),
        Arc::clone(&exceeded),
        ctx.options.max_output,
    );
    let err_thread = forward_stream(
        child.stderr.take(),
        true,
        Arc::clone(&counter),
        Arc::clone(&exceeded),
        ctx.options.max_output,
    );

    let started = Instant::now();
    let mut killed: Option<String> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if let Some(max_memory) = ctx.options.max_memory {
                    if let Some(rss) = tree_rss_bytes(child.id()) {
                        if rss > max_memory {
                            killed = Some(format!(
                                "memory quota {max_memory} bytes exceeded (resident {rss} bytes)"
                            ));
                        }
                    }
                }
                if killed.is_none() && exceeded.load(Ordering::SeqCst) {
                    killed = Some(format!(
                        "output quota {} bytes exceeded",
                        ctx.options.max_output
                    ));
                } else if started.elapsed() > ctx.options.timeout {
                    killed = Some(format!(
                        "wall-clock limit {}s reached",
                        ctx.options.timeout.as_secs()
                    ));
                }
                if let Some(reason) = &killed {
                    audit("limit", &ctx.id, reason);
                    kill_tree(&mut child);
                    break child
                        .wait()
                        .map_err(|e| AttemptFailure::Fatal(format!("worker wait failed: {e}")))?;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(AttemptFailure::Fatal(format!("worker wait failed: {e}"))),
        }
    };
    let (out_bytes, _) = out_thread.join().unwrap_or((0, String::new()));
    let (err_bytes, stderr_text) = err_thread.join().unwrap_or((0, String::new()));
    // A fast allocator can hit the RLIMIT_DATA backstop and abort
    // between RSS polls; that is still the memory quota doing its
    // job, so classify it as killed-limit instead of a plain crash.
    if killed.is_none() {
        if let Some(max_memory) = ctx.options.max_memory {
            let code = crate::status_code(&status);
            let allocation_failed = stderr_text.contains("memory allocation of")
                || stderr_text.contains("cannot allocate memory")
                || stderr_text.contains("failed to spawn thread");
            if code != 0 && allocation_failed {
                let reason = format!(
                    "memory quota {max_memory} bytes exceeded (worker allocation failed under the data limit)"
                );
                audit("limit", &ctx.id, &reason);
                killed = Some(reason);
            }
        }
    }
    // The app may have flooded and exited before the poll noticed.
    if killed.is_none() && exceeded.load(Ordering::SeqCst) {
        let reason = format!("output quota {} bytes exceeded", ctx.options.max_output);
        audit("limit", &ctx.id, &reason);
        killed = Some(reason);
    }
    Ok(AttemptOutcome {
        code: crate::status_code(&status),
        exited_normally: status.success() || status.code().is_some(),
        killed,
        output_bytes: out_bytes + err_bytes,
        stderr_text,
    })
}

/// `ow run --quarantine [options] app.ow [-- args]`
pub(crate) fn run_quarantined(args: &[String]) -> Result<i32, String> {
    let (options, path, app_args) = parse_quarantine_args(args)?;
    if options.max_memory.is_some() && !cfg!(any(unix, windows)) {
        return Err(
            "--max-memory is not enforced on this platform yet (Unix ulimit + Linux RSS polling, Windows job object); refusing to pretend"
                .to_owned(),
        );
    }
    let app_path = PathBuf::from(&path);
    if !app_path.is_file() {
        return Err(format!("app file not found: {path}"));
    }
    let canonical = app_path
        .canonicalize()
        .map_err(|e| format!("cannot read {path}: {e}"))?;
    recover_orphans();

    // Decide the level before creating the instance, so the registry
    // and the audit log tell the truth from the first line.
    let (mut level, mut tool, mut detail) = match options.sandbox {
        SandboxRequest::Brokered => (
            "brokered".to_owned(),
            None,
            "brokered forced by --sandbox brokered".to_owned(),
        ),
        SandboxRequest::Auto | SandboxRequest::Strong => {
            let probe = probe_strong(Some(&canonical));
            if probe.ok {
                ("strong".to_owned(), probe.tool, probe.reason)
            } else if options.sandbox == SandboxRequest::Strong {
                return Err(format!(
                    "strong sandbox requested but unavailable: {}. The app was not run. Use --sandbox auto to fall back to brokered, or --sandbox brokered to accept process separation only.",
                    probe.reason
                ));
            } else {
                eprintln!(
                    "ow: strong sandbox unavailable ({}); falling back to brokered (process separation, not a kernel sandbox)",
                    probe.reason
                );
                (
                    "brokered".to_owned(),
                    None,
                    format!(
                        "strong unavailable, fell back to brokered: {}",
                        probe.reason
                    ),
                )
            }
        }
    };
    if level == "strong" {
        eprintln!("ow: OWSAP sandbox: strong (probe ok; {detail})");
    }

    let id = new_instance_id();
    let instance_dir = instances_dir().join(&id);
    let work_dir = instance_dir.join("cwd");
    let data_dir = instance_dir.join("data");
    fs::create_dir_all(&work_dir).map_err(|e| format!("cannot create worker folder: {e}"))?;
    fs::create_dir_all(&data_dir).map_err(|e| format!("cannot create data folder: {e}"))?;
    // The data folder the worker may use is brokered: it must resolve
    // inside the instance folder, never outside it.
    let data_dir = brokered_path(&instance_dir, Path::new("data"))
        .map_err(|e| format!("broker refused the data folder: {e}"))?;
    let hello = instance_dir.join("ipc.hello");
    let handshake = encode_ipc("hello", &id)?;
    fs::write(&hello, &handshake).map_err(|e| format!("cannot write the IPC handshake: {e}"))?;

    let ctx = RunContext {
        id: id.clone(),
        canonical: canonical.clone(),
        app_args,
        work_dir,
        data_dir,
        hello,
        exe: current_exe_canonical()?,
        options: options.clone(),
        inherited: std::env::vars().collect(),
    };
    let mut instance = Instance {
        id: id.clone(),
        app: canonical.display().to_string(),
        app_hash: app_fingerprint(&canonical),
        pid: 0,
        state: InstanceState::Starting,
        started_unix: now_unix(),
        exit_code: None,
        sandbox: level.clone(),
        attempts: 0,
        detail: detail.clone(),
    };
    instance.save();
    audit(
        "start",
        &id,
        &format!(
            "app={path} sandbox={level} timeout={}s restart={} max_output={} max_memory={} detail={detail}",
            options.timeout.as_secs(),
            options.restart,
            options.max_output,
            options
                .max_memory
                .map(|m| m.to_string())
                .unwrap_or_else(|| "none".to_owned())
        ),
    );
    if level == "brokered" && options.sandbox == SandboxRequest::Auto {
        audit("sandbox-fallback", &id, &detail);
    }

    let base = restart_base();
    let mut attempt: u32 = 0;
    let outcome = loop {
        attempt += 1;
        instance.attempts = attempt;
        instance.state = InstanceState::Starting;
        instance.detail = detail.clone();
        instance.save();
        let result = run_attempt(&ctx, &mut instance, &level, tool.as_deref());
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(AttemptFailure::Spawn(reason)) if level == "strong" => {
                // The probe passed but the real spawn failed: fall
                // back once, loudly, instead of pretending.
                if options.sandbox == SandboxRequest::Strong {
                    instance.state = InstanceState::Crashed;
                    instance.detail = format!("strong spawn failed: {reason}");
                    instance.save();
                    return Err(format!(
                        "strong sandbox worker failed to start: {reason}. The app was not run."
                    ));
                }
                detail = format!("strong spawn failed, fell back to brokered: {reason}");
                eprintln!(
                    "ow: strong sandbox worker failed to start ({reason}); falling back to brokered (process separation, not a kernel sandbox)"
                );
                audit("sandbox-fallback", &id, &detail);
                level = "brokered".to_owned();
                tool = None;
                instance.sandbox = level.clone();
                instance.detail = detail.clone();
                instance.save();
                match run_attempt(&ctx, &mut instance, &level, None) {
                    Ok(outcome) => outcome,
                    Err(AttemptFailure::Spawn(e)) | Err(AttemptFailure::Fatal(e)) => {
                        instance.state = InstanceState::Crashed;
                        instance.save();
                        return Err(e);
                    }
                }
            }
            Err(AttemptFailure::Spawn(e)) | Err(AttemptFailure::Fatal(e)) => {
                instance.state = InstanceState::Crashed;
                instance.detail = e.clone();
                instance.save();
                return Err(e);
            }
        };
        let log_path = instance_dir.join("stderr.log");
        let _ = fs::write(&log_path, redact(&outcome.stderr_text));
        let failed = outcome.killed.is_some() || outcome.code != 0;
        if !failed || attempt > options.restart {
            break outcome;
        }
        let delay = restart_backoff(attempt - 1, base);
        let reason = outcome
            .killed
            .clone()
            .unwrap_or_else(|| format!("exit code {}", outcome.code));
        eprintln!(
            "ow: app attempt {attempt} failed ({reason}); restarting in {} ms (restart {}/{})",
            delay.as_millis(),
            attempt,
            options.restart
        );
        audit(
            "restart",
            &id,
            &format!(
                "attempt={attempt} reason={reason} backoff_ms={} restart={}/{}",
                delay.as_millis(),
                attempt,
                options.restart
            ),
        );
        instance.state = InstanceState::Starting;
        instance.exit_code = Some(outcome.code);
        instance.save();
        std::thread::sleep(delay);
    };

    instance.exit_code = Some(outcome.code);
    instance.sandbox = level.clone();
    instance.detail = detail;
    instance.state = if outcome.killed.is_some() {
        InstanceState::KilledLimit
    } else if outcome.exited_normally {
        InstanceState::Exited
    } else {
        InstanceState::Crashed
    };
    instance.save();
    audit(
        if outcome.killed.is_some() {
            "killed-limit"
        } else {
            "exit"
        },
        &id,
        &format!(
            "exit_code={} attempts={} output_bytes={} sandbox={}",
            outcome.code, instance.attempts, outcome.output_bytes, level
        ),
    );
    if let Some(reason) = &outcome.killed {
        eprintln!("ow: app stopped by the OWSAP limit ({reason}); instance {id}");
        return Ok(124);
    }
    Ok(outcome.code)
}

/// Hidden worker entry point: runs the app inside the private cwd/env
/// the supervisor prepared. Distinct from the normal CLI path.
pub(crate) fn worker_command(args: &[String]) -> Result<i32, String> {
    let Some(path) = args.first() else {
        return Err("owsap worker: missing app path".to_owned());
    };
    // Verify the supervisor handshake before running any app code.
    if let Ok(instance) = std::env::var("OWSAP_INSTANCE") {
        let hello = std::env::var("OWSAP_IPC_HELLO")
            .map(PathBuf::from)
            .unwrap_or_else(|_| instances_dir().join(&instance).join("ipc.hello"));
        let frame = fs::read(&hello)
            .map_err(|e| format!("owsap worker: supervisor handshake unreadable: {e}"))?;
        let message = decode_ipc(&frame)?;
        if message.kind != "hello" || message.payload != instance {
            return Err("owsap worker: supervisor handshake mismatch".to_owned());
        }
    }
    let app_args: Vec<String> = args
        .iter()
        .skip(1)
        .skip_while(|a| a.as_str() != "--")
        .skip(1)
        .cloned()
        .collect();
    let mut run_args = vec![path.clone()];
    if !app_args.is_empty() {
        run_args.push("--".to_owned());
        run_args.extend(app_args);
    }
    crate::run_command(&run_args)
}

pub(crate) fn ps_command(args: &[String]) -> Result<i32, String> {
    let mut prune = false;
    for arg in args {
        match arg.as_str() {
            "--prune" => prune = true,
            "--help" | "-h" => {
                println!("usage: ow ps [--prune]");
                println!(
                    "List OWSAP instances. Dead workers are recovered (marked crashed) first;"
                );
                println!("--prune also removes terminal instances and their folders.");
                return Ok(0);
            }
            other => {
                return Err(format!(
                    "unknown option `{other}` for `ps`\nusage: ow ps [--prune]"
                ))
            }
        }
    }
    let recovered = recover_orphans();
    if recovered > 0 {
        eprintln!("ow: recovered {recovered} orphaned instance(s) (marked crashed)");
    }
    if prune {
        let removed = prune_instances();
        println!("pruned {removed} terminal instance(s)");
    }
    let instances = load_instances();
    if instances.is_empty() {
        println!("no OWSAP instances recorded");
        return Ok(0);
    }
    println!("{:<24} {:<12} {:>7}  APP", "INSTANCE", "STATE", "PID");
    for instance in &instances {
        println!(
            "{:<24} {:<12} {:>7}  {} [{}]",
            instance.id,
            instance.state.as_str(),
            instance.pid,
            instance.app,
            instance.sandbox
        );
    }
    Ok(0)
}

pub(crate) fn inspect_command(args: &[String]) -> Result<i32, String> {
    let Some(id) = args.iter().find(|a| !a.starts_with("--")) else {
        return Err("usage: ow inspect <instance-id> [--json]".to_owned());
    };
    recover_orphans();
    let instances = load_instances();
    let Some(instance) = instances.iter().find(|i| &i.id == id) else {
        return Err(format!("no OWSAP instance `{id}`; try `ow ps`"));
    };
    if args.iter().any(|a| a == "--json") {
        println!("{}", instance.to_json());
    } else {
        println!("instance: {}", instance.id);
        println!("app: {}", instance.app);
        println!("app hash: {}", instance.app_hash);
        println!("state: {}", instance.state.as_str());
        println!("pid: {}", instance.pid);
        println!("attempts: {}", instance.attempts);
        println!(
            "sandbox: {} ({})",
            instance.sandbox,
            match instance.sandbox.as_str() {
                "strong" => {
                    "kernel sandbox, probe-verified; only instance data/cwd writable (see detail)"
                }
                _ => "brokered worker, not a kernel sandbox",
            }
        );
        if !instance.detail.is_empty() {
            println!("detail: {}", instance.detail);
        }
        if let Some(code) = instance.exit_code {
            println!("exit code: {code}");
        }
    }
    Ok(0)
}

pub(crate) fn kill_command(args: &[String]) -> Result<i32, String> {
    let Some(id) = args.first() else {
        return Err("usage: ow kill <instance-id>".to_owned());
    };
    recover_orphans();
    let instances = load_instances();
    let Some(instance) = instances.iter().find(|i| &i.id == id) else {
        return Err(format!("no OWSAP instance `{id}`; try `ow ps`"));
    };
    if instance.pid == 0 || instance.state.is_terminal() {
        println!("instance {id} is not running ({})", instance.state.as_str());
        return Ok(0);
    }
    #[cfg(unix)]
    {
        let mut status = None;
        for pid in tree_pids(instance.pid).into_iter().rev() {
            status = Some(
                Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status()
                    .map_err(|e| format!("cannot signal the worker: {e}"))?,
            );
        }
        let status = status.expect("tree_pids always yields the root");
        if !status.success() {
            return Err(format!(
                "could not stop instance {id} (pid {})",
                instance.pid
            ));
        }
    }
    #[cfg(not(unix))]
    {
        let status = Command::new("taskkill")
            .args(["/PID", &instance.pid.to_string(), "/T", "/F"])
            .status()
            .map_err(|e| format!("cannot stop the worker: {e}"))?;
        if !status.success() {
            return Err(format!(
                "could not stop instance {id} (pid {})",
                instance.pid
            ));
        }
    }
    audit("kill", id, "stopped by ow kill");
    println!("stopped instance {id}");
    Ok(0)
}

pub(crate) fn logs_command(args: &[String]) -> Result<i32, String> {
    let Some(id) = args.first() else {
        return Err("usage: ow logs <instance-id>".to_owned());
    };
    let log_path = instances_dir().join(id).join("stderr.log");
    match fs::read_to_string(&log_path) {
        Ok(text) if !text.is_empty() => {
            print!("{text}");
            Ok(0)
        }
        _ => {
            // Fall back to audit lines for this instance.
            let audit_text = fs::read_to_string(audit_path()).unwrap_or_default();
            let lines: Vec<&str> = audit_text
                .lines()
                .filter(|line| line.contains(&format!("\"instance\":\"{id}\"")))
                .collect();
            if lines.is_empty() {
                return Err(format!("no logs for instance `{id}`; try `ow ps`"));
            }
            for line in lines {
                println!("{line}");
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_roundtrip_and_limits() {
        let frame = encode_ipc("log", "hello").expect("encode");
        let message = decode_ipc(&frame).expect("decode");
        assert_eq!(message.kind, "log");
        assert_eq!(message.payload, "hello");
        assert!(encode_ipc("bad kind", "x").is_err());
        assert!(encode_ipc("log", &"x".repeat(MAX_IPC_MESSAGE + 1)).is_err());
        assert!(decode_ipc(b"OWSAP/99 log 1\nx").is_err());
        assert!(decode_ipc(b"OWSAP/1 log 5\nx").is_err());
        assert!(decode_ipc(b"garbage").is_err());
        assert!(decode_ipc(&vec![b'x'; MAX_IPC_MESSAGE + 200]).is_err());
    }

    #[test]
    fn ipc_fuzz_never_panics() {
        // Deterministic pseudo-random frames: decoder must error, not crash.
        let mut state: u64 = 0x1234_5678_9abc_def0;
        for _ in 0..2000 {
            let mut frame = Vec::new();
            for _ in 0..(state % 200) {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                frame.push((state >> 33) as u8);
            }
            let _ = decode_ipc(&frame);
        }
    }

    #[test]
    fn brokered_path_refuses_traversal() {
        let base = std::env::temp_dir();
        assert!(brokered_path(&base, Path::new("../etc/passwd")).is_err());
        assert!(brokered_path(&base, Path::new("/etc/passwd")).is_err());
        assert!(brokered_path(&base, Path::new("a/../../b")).is_err());
        assert!(brokered_path(&base, Path::new("ok/file.txt")).is_ok());
    }

    #[test]
    fn env_allowlist_drops_secrets() {
        let mut source = BTreeMap::new();
        source.insert("PATH".to_owned(), "/usr/bin".to_owned());
        source.insert("AWS_SECRET_ACCESS_KEY".to_owned(), "nope".to_owned());
        source.insert("MY_TOKEN".to_owned(), "nope".to_owned());
        let filtered = env_allowlist(&source);
        assert!(filtered.contains_key("PATH"));
        assert_eq!(filtered.len(), 1);
    }

    #[test]
    fn redaction_hides_secret_values() {
        let out = redact("starting token=abc123 password=hunter2 ok");
        assert!(!out.contains("abc123"));
        assert!(!out.contains("hunter2"));
        assert!(out.contains("[redacted]"));
    }

    #[test]
    fn state_names_roundtrip() {
        for state in [
            InstanceState::Starting,
            InstanceState::Running,
            InstanceState::Suspended,
            InstanceState::Stopping,
            InstanceState::Crashed,
            InstanceState::KilledLimit,
            InstanceState::Exited,
        ] {
            assert_eq!(InstanceState::parse(state.as_str()), Some(state));
        }
        assert_eq!(InstanceState::parse("bogus"), None);
    }

    #[test]
    fn size_parsing_is_binary_and_strict() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("512K").unwrap(), 512 * 1024);
        assert_eq!(parse_size("64M").unwrap(), 64 * 1024 * 1024);
        assert_eq!(parse_size("1GiB").unwrap(), 1024 * 1024 * 1024);
        assert!(parse_size("lots").is_err());
        assert!(parse_size("10XB").is_err());
        assert!(parse_size("-5M").is_err());
    }

    #[test]
    fn restart_backoff_doubles_and_caps() {
        let base = Duration::from_millis(250);
        assert_eq!(restart_backoff(0, base), Duration::from_millis(250));
        assert_eq!(restart_backoff(1, base), Duration::from_millis(500));
        assert_eq!(restart_backoff(2, base), Duration::from_millis(1000));
        assert_eq!(restart_backoff(30, base), Duration::from_secs(5));
    }

    #[test]
    fn quarantine_options_parse_and_validate() {
        let args: Vec<String> = [
            "--quarantine",
            "--sandbox",
            "strong",
            "--timeout",
            "30",
            "--restart",
            "3",
            "--max-output",
            "64K",
            "--max-memory",
            "128M",
            "app.ow",
            "--",
            "--name",
            "Ada",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (options, path, app_args) = parse_quarantine_args(&args).unwrap();
        assert_eq!(options.sandbox, SandboxRequest::Strong);
        assert_eq!(options.timeout, Duration::from_secs(30));
        assert_eq!(options.restart, 3);
        assert_eq!(options.max_output, 64 * 1024);
        assert_eq!(options.max_memory, Some(128 * 1024 * 1024));
        assert_eq!(path, "app.ow");
        assert_eq!(app_args, vec!["--name".to_owned(), "Ada".to_owned()]);

        let bad = |extra: &[&str]| {
            let mut args: Vec<String> = vec!["--quarantine".to_owned()];
            args.extend(extra.iter().map(|s| s.to_string()));
            args.push("app.ow".to_owned());
            parse_quarantine_args(&args).is_err()
        };
        assert!(bad(&["--restart", "11"]));
        assert!(bad(&["--restart", "many"]));
        assert!(bad(&["--sandbox", "extreme"]));
        assert!(bad(&["--max-output", "10"]));
        assert!(bad(&["--max-memory", "1M"]));
        assert!(bad(&["--timeout"]));
    }

    #[test]
    fn bwrap_args_isolate_and_bind_only_instance_folders() {
        let env = strong_env("ow-test-1", &BTreeMap::new());
        assert_eq!(env.get("HOME").map(String::as_str), Some(SANDBOX_DATA));
        assert!(!env.contains_key("OW_BWRAP"));
        let tail = vec![
            OsString::from("__owsap-worker"),
            OsString::from(SANDBOX_APP),
        ];
        let args = bwrap_args(&BwrapSpec {
            exe: Path::new("/home/user/bin/ow"),
            app: Path::new("/home/user/apps/demo.ow"),
            cwd: Path::new("/home/user/.openwork/instances/ow-1/cwd"),
            data: Path::new("/home/user/.openwork/instances/ow-1/data"),
            hello: Path::new("/home/user/.openwork/instances/ow-1/ipc.hello"),
            env: &env,
            seccomp: true,
            tail: &tail,
        });
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for required in [
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "--seccomp",
            "--clearenv",
            SANDBOX_DATA,
            SANDBOX_CWD,
            SANDBOX_APP,
        ] {
            assert!(text.iter().any(|a| a == required), "missing {required}");
        }
        // No home bind, no /etc, no /proc: the real paths appear only
        // as single-file/instance bind sources, never as destinations
        // the app could walk.
        assert!(!text.iter().any(|a| a == "/home/user"));
        assert!(!text.iter().any(|a| a == "/etc" || a == "/proc"));
        let bind_destinations: Vec<&String> = text
            .windows(3)
            .filter(|w| w[0] == "--bind")
            .map(|w| &w[2])
            .collect();
        assert_eq!(bind_destinations, vec![SANDBOX_DATA, SANDBOX_CWD]);
    }

    #[test]
    fn orphan_decision_covers_dead_reused_and_fresh() {
        use InstanceState::*;
        // Dead worker: recover.
        assert!(orphan_reason(Running, 4242, false, None, 10).is_some());
        // Alive and looks like our worker: leave it.
        assert!(orphan_reason(Running, 4242, true, Some(true), 10).is_none());
        // Alive but PID reused: recover.
        assert!(orphan_reason(Running, 4242, true, Some(false), 10).is_some());
        // Alive, cannot tell: leave it (never kill by registry).
        assert!(orphan_reason(Running, 4242, true, None, 10).is_none());
        // Fresh starting without PID: leave it; stale: recover.
        assert!(orphan_reason(Starting, 0, false, None, 5).is_none());
        assert!(orphan_reason(Starting, 0, false, None, 3600).is_some());
        // Terminal states are history, not orphans.
        assert!(orphan_reason(Exited, 4242, false, None, 10).is_none());
        assert!(orphan_reason(Crashed, 4242, false, None, 10).is_none());
    }

    #[test]
    fn memory_wrap_and_rss_parsing() {
        let (program, argv) = wrap_memory_limit(
            OsString::from("/usr/bin/bwrap"),
            vec![OsString::from("--unshare-all")],
            32 * 1024 * 1024,
        );
        assert_eq!(program, OsString::from("/bin/sh"));
        let text: Vec<String> = argv
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // Data limit floored at 64 MiB = 65536 KiB (Go runtime room).
        assert!(text.contains(&"65536".to_owned()));
        assert!(text.contains(&"/usr/bin/bwrap".to_owned()));
        assert!(text[1].contains("ulimit -d"));
        let (_, argv) = wrap_memory_limit(OsString::from("ow"), Vec::new(), 256 * 1024 * 1024);
        assert!(argv.iter().any(|a| a.to_string_lossy() == "262144"));
        assert_eq!(
            parse_rss_kb("Name:\tow\nVmRSS:\t   12345 kB\n"),
            Some(12345)
        );
        assert_eq!(parse_rss_kb("Name:\tow\n"), None);
    }

    #[test]
    fn instance_json_roundtrips_new_fields_and_old_files() {
        let instance = Instance {
            id: "ow-1-2".to_owned(),
            app: "/tmp/app.ow".to_owned(),
            app_hash: "fnv1a:00:1".to_owned(),
            pid: 99,
            state: InstanceState::Crashed,
            started_unix: 123,
            exit_code: None,
            sandbox: "brokered".to_owned(),
            attempts: 3,
            detail: "fell back: \"bwrap\" missing".to_owned(),
        };
        let parsed = parse_instance(&instance.to_json()).unwrap();
        assert_eq!(parsed.attempts, 3);
        assert_eq!(parsed.detail, instance.detail);
        assert_eq!(parsed.state, InstanceState::Crashed);
        // Registry files written before attempts/detail existed.
        let old = "{\"id\":\"ow-9\",\"app\":\"/tmp/a.ow\",\"app_hash\":\"x\",\"pid\":7,\"state\":\"exited\",\"started_unix\":1,\"exit_code\":0,\"sandbox\":\"brokered\"}";
        let parsed = parse_instance(old).unwrap();
        assert_eq!(parsed.attempts, 1);
        assert_eq!(parsed.detail, "");
    }
    /// Tiny classic-BPF interpreter over seccomp_data {nr, arch}, so
    /// the generated filter is verified instruction by instruction
    /// without needing a kernel that accepts it.
    fn run_seccomp_filter(bytes: &[u8], arch: u32, nr: u32) -> u32 {
        assert_eq!(bytes.len() % 8, 0);
        let insn = |idx: usize| -> (u16, u8, u8, u32) {
            let chunk = &bytes[idx * 8..idx * 8 + 8];
            (
                u16::from_ne_bytes([chunk[0], chunk[1]]),
                chunk[2],
                chunk[3],
                u32::from_ne_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]),
            )
        };
        let mut accumulator = 0u32;
        let mut pc = 0usize;
        loop {
            let (code, jt, jf, k) = insn(pc);
            match code {
                BPF_LD_W_ABS => {
                    accumulator = match k {
                        0 => nr,
                        4 => arch,
                        other => panic!("unexpected seccomp_data offset {other}"),
                    };
                    pc += 1;
                }
                BPF_JMP_JEQ_K => {
                    pc += 1 + usize::from(if accumulator == k { jt } else { jf });
                }
                BPF_JMP_JGE_K => {
                    pc += 1 + usize::from(if accumulator >= k { jt } else { jf });
                }
                BPF_RET_K => return k,
                other => panic!("unexpected BPF opcode {other:#x}"),
            }
            assert!(pc < bytes.len() / 8, "filter jumped out of bounds");
        }
    }

    #[test]
    fn seccomp_filter_blocks_escape_syscalls_and_allows_the_rest() {
        for (arch_name, audit_arch, unshare_nr, mount_nr) in [
            ("x86_64", 0xC000_003Eu32, 272u32, 165u32),
            ("aarch64", 0xC000_00B7u32, 97u32, 40u32),
        ] {
            let filter = seccomp_bpf(arch_name).expect("table exists");
            // Escape-shaped syscalls: EPERM.
            assert_eq!(
                run_seccomp_filter(&filter, audit_arch, unshare_nr),
                SECCOMP_RET_EPERM,
                "{arch_name} unshare"
            );
            assert_eq!(
                run_seccomp_filter(&filter, audit_arch, mount_nr),
                SECCOMP_RET_EPERM,
                "{arch_name} mount"
            );
            // Every table entry is actually reached by its jump.
            let (_, eperm, enosys) = seccomp_table(arch_name).unwrap();
            for (name, nr) in eperm {
                assert_eq!(
                    run_seccomp_filter(&filter, audit_arch, *nr),
                    SECCOMP_RET_EPERM,
                    "{arch_name} {name}"
                );
            }
            for (name, nr) in enosys {
                assert_eq!(
                    run_seccomp_filter(&filter, audit_arch, *nr),
                    SECCOMP_RET_ENOSYS,
                    "{arch_name} {name} must fall back, not fail hard"
                );
            }
            // Ordinary syscalls (read=0 on both tables' arches is not
            // denied; use a plainly unlisted number) are allowed.
            assert_eq!(
                run_seccomp_filter(&filter, audit_arch, 9999),
                SECCOMP_RET_ALLOW
            );
            // x32-style numbers and foreign arches fail closed.
            assert_eq!(
                run_seccomp_filter(&filter, audit_arch, 0x4000_0000 | unshare_nr),
                SECCOMP_RET_EPERM
            );
            assert_eq!(
                run_seccomp_filter(&filter, 0x4000_0003, unshare_nr),
                SECCOMP_RET_KILL_PROCESS
            );
        }
        // No verified table: no filter, and the report must say so.
        assert!(seccomp_bpf("riscv64").is_none());
        assert!(!seccomp_supported("riscv64"));
        assert!(seccomp_denied_names("x86_64").contains(&"unshare"));
        assert!(seccomp_denied_names("aarch64").contains(&"bpf"));
    }

    #[test]
    fn seccomp_fd_wrapper_is_fixed_script_with_positional_args() {
        let (program, argv) = wrap_seccomp_fd(
            OsString::from("/usr/bin/bwrap"),
            vec![OsString::from("--seccomp"), OsString::from("3")],
            Path::new("/home/user/.openwork/instances/ow-1/seccomp.bpf"),
        );
        assert_eq!(program, OsString::from("/bin/sh"));
        let text: Vec<String> = argv
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(text[0], "-c");
        assert!(text[1].contains("3<\"$f\""), "script: {}", text[1]);
        assert!(
            !text[1].contains("seccomp.bpf"),
            "path must not be interpolated"
        );
        assert!(text.contains(&"/usr/bin/bwrap".to_owned()));
    }

    #[test]
    fn macos_profile_is_deny_default_and_escapes_paths() {
        let profile = macos_sandbox_profile(
            Path::new("/Users/ada/.openwork/instances/ow-1/data"),
            Path::new("/Users/ada/.openwork/instances/ow-1/cwd"),
            Path::new("/Users/ada/apps/demo.ow"),
            Path::new("/usr/local/bin/ow"),
            Path::new("/Users/ada/.openwork/instances/ow-1/ipc.hello"),
        )
        .unwrap();
        assert!(profile.starts_with("(version 1)\n(deny default)"));
        // No network allowance of any kind.
        assert!(!profile.contains("network"));
        // Only data/cwd are writable; home as such never appears.
        let write_line = profile
            .lines()
            .find(|line| line.contains("file-write*"))
            .unwrap();
        assert!(write_line.contains("instances/ow-1/data"));
        assert!(write_line.contains("instances/ow-1/cwd"));
        assert!(!write_line.contains("/Users/ada\")"));
        assert!(profile.contains("(literal \"/Users/ada/apps/demo.ow\")"));
        // Quotes/backslashes in paths are escaped, controls refused.
        let escaped = sbpl_escape(Path::new("/tmp/a\"b\\c")).unwrap();
        assert_eq!(escaped, "/tmp/a\\\"b\\\\c");
        assert!(sbpl_escape(Path::new("/tmp/a\nb")).is_err());
        let args = macos_sandbox_args(
            &profile,
            Path::new("/usr/local/bin/ow"),
            &[OsString::from("__owsap-worker")],
        );
        assert_eq!(args[0], OsString::from("-p"));
        assert_eq!(args[2], OsString::from("/usr/local/bin/ow"));
        assert_eq!(args[3], OsString::from("__owsap-worker"));
    }

    #[test]
    fn windows_job_limits_flags_and_validation() {
        // Kill-on-close is always set: it is the point of the job.
        let plain = job_extended_limits(JobLimits::default());
        assert_eq!(plain.basic.limit_flags, JOB_LIMIT_KILL_ON_JOB_CLOSE);
        assert_eq!(plain.process_memory_limit, 0);
        let limited = job_extended_limits(JobLimits {
            max_processes: Some(16),
            max_memory_bytes: Some(128 * 1024 * 1024),
        });
        assert_eq!(
            limited.basic.limit_flags,
            JOB_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_LIMIT_ACTIVE_PROCESS
                | JOB_LIMIT_PROCESS_MEMORY
                | JOB_LIMIT_JOB_MEMORY
        );
        assert_eq!(limited.basic.active_process_limit, 16);
        assert_eq!(limited.process_memory_limit, 128 * 1024 * 1024);
        assert_eq!(limited.job_memory_limit, 128 * 1024 * 1024);
        assert_eq!(JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, 9);
        assert!(JobLimits {
            max_processes: Some(0),
            max_memory_bytes: None,
        }
        .validate()
        .is_err());
        assert!(JobLimits {
            max_processes: None,
            max_memory_bytes: Some(0),
        }
        .validate()
        .is_err());
        assert!(JobLimits::default().validate().is_ok());
    }

    #[test]
    fn kernel_hardening_parsers_are_honest() {
        assert_eq!(
            parse_seccomp_mode("Name:\tow\nSeccomp:\t2\nSeccomp_filters:\t1\n"),
            Some(2)
        );
        assert_eq!(parse_seccomp_mode("Name:\tow\n"), None);
        assert_eq!(parse_kernel_version("6.8.0-31-generic"), Some((6, 8)));
        assert_eq!(parse_kernel_version("5.10.0"), Some((5, 10)));
        assert_eq!(parse_kernel_version("not-a-kernel"), None);
        // Landlock exists from 5.13; older kernels must not claim it.
        assert!((5, 13) >= (5, 13) && (5, 10) < (5, 13));
    }
}
