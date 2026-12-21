//! Automations: scheduling, notifications, run history, run reports,
//! dry runs and opt-in crash reports.
//!
//! The background daemon (`ow service run`) is the scheduler engine:
//! it wakes once a second, runs due schedules as child `ow run`
//! processes, and records every run under `~/.openwork/runs/`.
//! `ow schedule install` installs that daemon through the operating
//! system's own mechanism (systemd user unit, launchd LaunchAgent,
//! Windows autostart/scheduled task), so schedules survive reboots
//! exactly as far as the daemon does. Without the daemon nothing
//! runs in the background, and `ow schedule add` says so instead of
//! pretending otherwise.
//!
//! Consent is never bypassed: adding a compiled app that declares
//! permissions asks the same consent question as its first run, and
//! a scheduled run whose app changed since consent fails in the
//! history (and notifies, if configured) instead of prompting at
//! 3 a.m. Declared secrets come from the vault as usual and are
//! redacted from every log, report and crash file written here.
//!
//! Crash reporting is off by default and local even when on: a
//! redacted JSON report under `~/.openwork/crashes/`, sent only to
//! an endpoint the user configured themselves. There is no
//! OpenWork endpoint.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{json_escape, note, out_line, user_error, user_error_message};

/// Captured output kept per stream in the run history. The app's own
/// terminal output is never truncated; only the stored copy is.
const MAX_CAPTURE: usize = 256 * 1024;
/// A run that starts later than this after its scheduled time counts
/// as missed (the machine was asleep or the daemon was down).
const MISSED_GRACE_SECS: i64 = 300;

pub(crate) fn automation_home() -> PathBuf {
    crate::trust::trust_home()
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|error| format!("could not create {}: {error}", dir.display()))
}

fn write_private(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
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
/* Local time (no date crate: civil math + the OS offset)              */
/* ------------------------------------------------------------------ */

/// Days since 1970-01-01 for a civil date (Howard Hinnant's
/// algorithm), and back. Exact for every year we will ever print.
#[cfg(test)]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocalTime {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    /// 0 = Sunday, as in cron.
    weekday: u32,
}

fn local_from_naive(naive: i64) -> LocalTime {
    let days = naive.div_euclid(86_400);
    let secs = naive.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    LocalTime {
        year,
        month,
        day,
        hour: (secs / 3600) as u32,
        minute: ((secs % 3600) / 60) as u32,
        second: (secs % 60) as u32,
        // 1970-01-01 was a Thursday (4).
        weekday: (days + 4).rem_euclid(7) as u32,
    }
}

/// The local UTC offset in seconds at `epoch`, asked from the
/// operating system (`date` on Unix, PowerShell on Windows) so DST
/// rules are the system's, not a table we ship. `OW_TZ_OFFSET_MINUTES`
/// pins it, which is what the tests use. Falls back to UTC when the
/// system cannot answer, and the docs say so.
fn local_offset_at(epoch: i64) -> i64 {
    if let Ok(value) = std::env::var("OW_TZ_OFFSET_MINUTES") {
        if let Ok(minutes) = value.trim().parse::<i64>() {
            return minutes * 60;
        }
    }
    #[cfg(unix)]
    {
        for args in [
            vec!["-d".to_owned(), format!("@{epoch}"), "+%z".to_owned()],
            vec!["-r".to_owned(), epoch.to_string(), "+%z".to_owned()],
        ] {
            if let Ok(output) = Command::new("date").args(&args).output() {
                if output.status.success() {
                    if let Some(offset) = parse_utc_offset(&String::from_utf8_lossy(&output.stdout))
                    {
                        return offset;
                    }
                }
            }
        }
        0
    }
    #[cfg(windows)]
    {
        let script = format!(
            "[TimeZoneInfo]::Local.GetUtcOffset([DateTimeOffset]::FromUnixTimeSeconds({epoch})).TotalMinutes"
        );
        if let Ok(output) = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
        {
            if let Ok(minutes) = String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<i64>()
            {
                return minutes * 60;
            }
        }
        0
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = epoch;
        0
    }
}

fn parse_utc_offset(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() != 5 || !(bytes[0] == b'+' || bytes[0] == b'-') {
        return None;
    }
    let hours: i64 = text[1..3].parse().ok()?;
    let minutes: i64 = text[3..5].parse().ok()?;
    let sign = if bytes[0] == b'-' { -1 } else { 1 };
    Some(sign * (hours * 3600 + minutes * 60))
}

fn format_local(epoch: i64) -> String {
    format_local_with_offset(epoch, local_offset_at(epoch))
}

fn format_local_with_offset(epoch: i64, offset: i64) -> String {
    let time = local_from_naive(epoch + offset);
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.abs();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC{}{:02}:{:02}",
        time.year,
        time.month,
        time.day,
        time.hour,
        time.minute,
        time.second,
        sign,
        abs / 3600,
        (abs % 3600) / 60
    )
}

fn format_duration(secs: u64) -> String {
    if secs % 86_400 == 0 && secs >= 86_400 {
        format!("{}d", secs / 86_400)
    } else if secs % 3600 == 0 && secs >= 3600 {
        format!("{}h", secs / 3600)
    } else if secs % 60 == 0 && secs >= 60 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn parse_duration(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let (number, unit) = text.split_at(
        text.find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len()),
    );
    let value: u64 = number
        .parse()
        .map_err(|_| format!("`{text}` is not a duration: use 30s, 5m, 1h or 1d"))?;
    let multiplier = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => return Err(format!("`{text}` is not a duration: use 30s, 5m, 1h or 1d")),
    };
    let secs = value.saturating_mul(multiplier);
    if secs == 0 {
        return Err("a duration of zero makes no sense here".to_owned());
    }
    Ok(secs)
}

/* ------------------------------------------------------------------ */
/* Cron (5 fields, hand-written)                                       */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, PartialEq, Eq)]
struct CronExpr {
    minute: Vec<bool>,
    hour: Vec<bool>,
    day_of_month: Vec<bool>,
    month: Vec<bool>,
    day_of_week: Vec<bool>,
    dom_restricted: bool,
    dow_restricted: bool,
}

fn parse_cron_field(
    field: &str,
    min: u32,
    max: u32,
    names: &[&str],
    label: &str,
) -> Result<Vec<bool>, String> {
    let mut values = vec![false; (max + 1) as usize];
    let value_of = |token: &str| -> Result<u32, String> {
        let lower = token.to_ascii_lowercase();
        if let Some(index) = names.iter().position(|name| *name == lower) {
            return Ok(min + index as u32);
        }
        token
            .parse::<u32>()
            .ok()
            .filter(|value| (min..=max).contains(value))
            .ok_or_else(|| format!("cron {label} value `{token}` is outside {min}-{max}"))
    };
    for part in field.split(',') {
        if part.is_empty() {
            return Err(format!("cron {label} field `{field}` has an empty item"));
        }
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step: u32 = step
                    .parse()
                    .ok()
                    .filter(|step| *step > 0)
                    .ok_or_else(|| format!("cron {label} step `{step}` must be positive"))?;
                (range, step)
            }
            None => (part, 1),
        };
        let (start, end) = if range == "*" {
            (min, max)
        } else if let Some((start, end)) = range.split_once('-') {
            (value_of(start)?, value_of(end)?)
        } else {
            let value = value_of(range)?;
            // `2/5` means 2-max step 5 in classic cron.
            if part.contains('/') {
                (value, max)
            } else {
                (value, value)
            }
        };
        if start > end {
            return Err(format!("cron {label} range `{range}` starts after it ends"));
        }
        let mut value = start;
        while value <= end {
            values[value as usize] = true;
            value += step;
        }
    }
    Ok(values)
}

fn parse_cron(text: &str) -> Result<CronExpr, String> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "a cron expression has 5 fields (minute hour day-of-month month day-of-week), got {} in `{text}`",
            fields.len()
        ));
    }
    let minute = parse_cron_field(fields[0], 0, 59, &[], "minute")?;
    let hour = parse_cron_field(fields[1], 0, 23, &[], "hour")?;
    let day_of_month = parse_cron_field(fields[2], 1, 31, &[], "day-of-month")?;
    let month = parse_cron_field(
        fields[3],
        1,
        12,
        &[
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ],
        "month",
    )?;
    let mut day_of_week = parse_cron_field(
        fields[4],
        0,
        7,
        &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
        "day-of-week",
    )?;
    // Cron accepts both 0 and 7 for Sunday.
    if day_of_week[7] {
        day_of_week[0] = true;
    }
    day_of_week.truncate(7);
    Ok(CronExpr {
        minute,
        hour,
        day_of_month,
        month,
        day_of_week,
        dom_restricted: fields[2] != "*",
        dow_restricted: fields[4] != "*",
    })
}

impl CronExpr {
    fn matches(&self, time: &LocalTime) -> bool {
        if !self.minute[time.minute as usize]
            || !self.hour[time.hour as usize]
            || !self.month[time.month as usize]
        {
            return false;
        }
        let dom = self.day_of_month[time.day as usize];
        let dow = self.day_of_week[time.weekday as usize];
        // Classic cron: when both day fields are restricted, either
        // one matching is enough.
        match (self.dom_restricted, self.dow_restricted) {
            (true, true) => dom || dow,
            (true, false) => dom,
            (false, true) => dow,
            (false, false) => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Spec {
    Every(u64),
    Cron(CronExpr, String),
}

impl Spec {
    fn describe(&self) -> String {
        match self {
            Spec::Every(secs) => format!("every {}", format_duration(*secs)),
            Spec::Cron(_, text) => format!("cron \"{text}\""),
        }
    }

    fn stored(&self) -> String {
        match self {
            Spec::Every(secs) => format!("every:{secs}"),
            Spec::Cron(_, text) => format!("cron:{text}"),
        }
    }

    fn parse_stored(text: &str) -> Option<Spec> {
        if let Some(secs) = text.strip_prefix("every:") {
            return secs.parse().ok().map(Spec::Every);
        }
        if let Some(cron) = text.strip_prefix("cron:") {
            return parse_cron(cron)
                .ok()
                .map(|expr| Spec::Cron(expr, cron.to_owned()));
        }
        None
    }
}

/// The next run strictly after `after` (epoch seconds). Local time
/// comes from `offset_at`, so tests pin a zone and the daemon asks
/// the OS. A wall-clock time inside a DST spring-forward gap does
/// not exist and is skipped; an ambiguous fall-back time runs at
/// its first occurrence.
fn next_after_with_offset(spec: &Spec, after: i64, offset_at: &dyn Fn(i64) -> i64) -> Option<i64> {
    match spec {
        Spec::Every(secs) => Some(after + *secs as i64),
        Spec::Cron(expr, _) => {
            // Walk local wall-clock minutes; convert a matching one
            // back to epoch and keep it only if it really is that
            // wall-clock time (gap times fail this check).
            let start_naive = after + offset_at(after);
            let mut naive = (start_naive.div_euclid(60) + 1) * 60;
            // Five years of minutes covers Feb 29 schedules.
            for _ in 0..(5 * 366 * 24 * 60) {
                let time = local_from_naive(naive);
                if expr.matches(&time) {
                    let offset = offset_at(naive);
                    let epoch = naive - offset;
                    if epoch > after && local_from_naive(epoch + offset_at(epoch)) == time {
                        return Some(epoch);
                    }
                    // Ambiguous or shifted: try the offset in force
                    // just before, for the first occurrence.
                    let earlier_offset = offset_at(naive - 3600);
                    let epoch = naive - earlier_offset;
                    if epoch > after && local_from_naive(epoch + offset_at(epoch)) == time {
                        return Some(epoch);
                    }
                }
                naive += 60;
            }
            None
        }
    }
}

fn next_after(spec: &Spec, after: i64) -> Option<i64> {
    next_after_with_offset(spec, after, &local_offset_at)
}

/* ------------------------------------------------------------------ */
/* Schedules                                                           */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone)]
struct Schedule {
    id: String,
    app_path: String,
    app_name: String,
    spec: Spec,
    enabled: bool,
    missed: String, // "skip" | "run-once"
    notify: String, // "never" | "always" | "success" | "failure"
    timeout_secs: u64,
    arguments: Vec<String>,
    created: i64,
    last_run: i64,
    next_run: i64,
    last_status: String,
}

fn schedules_path() -> PathBuf {
    automation_home().join("schedules.tsv")
}

fn encode_field(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode_field(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && std::str::from_utf8(&bytes[index + 1..index + 3])
                .map(|hex| u8::from_str_radix(hex, 16).is_ok())
                .unwrap_or(false)
        {
            out.push(u8::from_str_radix(&text[index + 1..index + 3], 16).unwrap_or(b'%'));
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn load_schedules() -> Vec<Schedule> {
    let Ok(text) = fs::read_to_string(schedules_path()) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let fields: Vec<String> = line.split('\t').map(decode_field).collect();
            if fields.len() < 13 {
                return None;
            }
            Some(Schedule {
                id: fields[0].clone(),
                app_path: fields[1].clone(),
                app_name: fields[2].clone(),
                spec: Spec::parse_stored(&fields[3])?,
                enabled: fields[4] == "1",
                missed: fields[5].clone(),
                notify: fields[6].clone(),
                timeout_secs: fields[7].parse().unwrap_or(3600),
                arguments: if fields[8].is_empty() {
                    Vec::new()
                } else {
                    fields[8].split('\u{1f}').map(str::to_owned).collect()
                },
                created: fields[9].parse().unwrap_or(0),
                last_run: fields[10].parse().unwrap_or(0),
                next_run: fields[11].parse().unwrap_or(0),
                last_status: fields[12].clone(),
            })
        })
        .collect()
}

fn save_schedules(schedules: &[Schedule]) -> Result<(), String> {
    let mut text = String::new();
    for schedule in schedules {
        let fields = [
            schedule.id.clone(),
            schedule.app_path.clone(),
            schedule.app_name.clone(),
            schedule.spec.stored(),
            if schedule.enabled { "1" } else { "0" }.to_owned(),
            schedule.missed.clone(),
            schedule.notify.clone(),
            schedule.timeout_secs.to_string(),
            schedule.arguments.join("\u{1f}"),
            schedule.created.to_string(),
            schedule.last_run.to_string(),
            schedule.next_run.to_string(),
            schedule.last_status.clone(),
        ];
        text.push_str(
            &fields
                .iter()
                .map(|field| encode_field(field))
                .collect::<Vec<_>>()
                .join("\t"),
        );
        text.push('\n');
    }
    write_private(&schedules_path(), text.as_bytes())
}

fn daemon_running() -> bool {
    match crate::read_pid_file() {
        Some((pid, _)) => crate::process_alive(pid),
        None => false,
    }
}

/// What a run target is, for history, reports and dry runs.
struct AppInfo {
    name: String,
    path: String,
    hash: String,
    language: String,
    permissions: Option<openwork_framework::Permissions>,
    embedded_files: usize,
    embedded_bytes: u64,
    dependencies: String,
}

fn app_info(path: &Path) -> AppInfo {
    let source = fs::read_to_string(path).unwrap_or_default();
    let bytes = fs::read(path).unwrap_or_default();
    let meta = crate::parse_wrapper_meta(&source);
    let (name, language) = match &meta {
        Some((project, language, ..)) => (project.clone(), language.clone()),
        None => (
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "openwork".to_owned(),
        ),
    };
    let permissions = match &meta {
        Some(_) => crate::trust::wrapper_permissions(&source).ok().flatten(),
        None => path
            .parent()
            .and_then(|parent| crate::trust::load_manifest(parent).ok().flatten()),
    };
    let bundle = crate::embed::parse(&source).ok().flatten();
    AppInfo {
        name,
        path: path.display().to_string(),
        hash: crate::certificate::hex(&crate::certificate::digest(&bytes)),
        language,
        permissions,
        embedded_files: bundle.as_ref().map(|b| b.files.len()).unwrap_or(0),
        embedded_bytes: bundle.as_ref().map(|b| b.total_bytes as u64).unwrap_or(0),
        dependencies: crate::parse_wrapper_dependencies(&source).unwrap_or_default(),
    }
}

fn resolve_app_path(app: &str) -> Result<PathBuf, String> {
    let path = Path::new(app);
    let resolved = if path.is_dir() {
        let wrapper = path.with_extension("ow");
        if wrapper.is_file() {
            wrapper
        } else {
            return Err(user_error(
                "schedule",
                &format!("`{app}` is a folder with no compiled app next to it"),
                &format!("compile it first with `ow compile {app}`, then schedule the .ow file"),
            ));
        }
    } else if path.is_file() {
        path.to_path_buf()
    } else {
        return Err(user_error(
            "schedule",
            &format!("could not find `{app}`"),
            "check the path and try again",
        ));
    };
    let absolute = if resolved.is_absolute() {
        resolved
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&resolved))
            .unwrap_or(resolved)
    };
    Ok(absolute)
}

fn schedule_add(args: &[String]) -> Result<i32, String> {
    let mut app: Option<String> = None;
    let mut spec: Option<Spec> = None;
    let mut name: Option<String> = None;
    let mut missed = "skip".to_owned();
    let mut notify = "failure".to_owned();
    let mut timeout_secs = 3600u64;
    let mut yes = false;
    let mut enabled = true;
    let mut arguments: Vec<String> = Vec::new();
    let mut index = 0;
    let usage = "usage: ow schedule add <app.ow> (--every 1h | --daily 09:00 | --weekly mon 09:00 | --cron \"0 9 * * 1\") [--name <id>] [--missed skip|run-once] [--notify never|always|success|failure] [--timeout 10m] [--yes] [--disabled] [-- <app arguments>]";
    while index < args.len() {
        let arg = &args[index];
        let take = |index: &mut usize, what: &str| -> Result<String, String> {
            *index += 1;
            args.get(*index)
                .cloned()
                .ok_or_else(|| format!("`{what}` needs a value. {usage}"))
        };
        match arg.as_str() {
            "--" => {
                arguments.extend_from_slice(&args[index + 1..]);
                break;
            }
            "--every" => {
                let value = take(&mut index, "--every")?;
                let secs = parse_duration(&value).map_err(user_error_message)?;
                if secs < 10 {
                    return Err(user_error_message(
                        "the shortest interval is 10s; use --watch for tighter loops",
                    ));
                }
                spec = Some(Spec::Every(secs));
            }
            "--daily" => {
                let value = take(&mut index, "--daily")?;
                let (hour, minute) = parse_clock(&value)?;
                let cron = format!("{minute} {hour} * * *");
                spec = Some(Spec::Cron(
                    parse_cron(&cron).map_err(user_error_message)?,
                    cron,
                ));
            }
            "--weekly" => {
                let day = take(&mut index, "--weekly")?;
                let value = take(&mut index, "--weekly")?;
                let (hour, minute) = parse_clock(&value)?;
                let cron = format!("{minute} {hour} * * {}", day.to_ascii_lowercase());
                spec = Some(Spec::Cron(
                    parse_cron(&cron).map_err(user_error_message)?,
                    cron,
                ));
            }
            "--cron" => {
                let value = take(&mut index, "--cron")?;
                spec = Some(Spec::Cron(
                    parse_cron(&value).map_err(user_error_message)?,
                    value,
                ));
            }
            "--name" => name = Some(take(&mut index, "--name")?),
            "--missed" => {
                missed = take(&mut index, "--missed")?;
                if !matches!(missed.as_str(), "skip" | "run-once") {
                    return Err(user_error_message("--missed is skip or run-once"));
                }
            }
            "--notify" => {
                notify = take(&mut index, "--notify")?;
                if !matches!(notify.as_str(), "never" | "always" | "success" | "failure") {
                    return Err(user_error_message(
                        "--notify is never, always, success or failure",
                    ));
                }
            }
            "--timeout" => {
                timeout_secs =
                    parse_duration(&take(&mut index, "--timeout")?).map_err(user_error_message)?;
            }
            "--yes" => yes = true,
            "--disabled" => enabled = false,
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "schedule",
                    &format!("unknown option `{flag}`"),
                    usage,
                ));
            }
            other => {
                if app.is_some() {
                    return Err(user_error_message(usage));
                }
                app = Some(other.to_owned());
            }
        }
        index += 1;
    }
    let (Some(app), Some(spec)) = (app, spec) else {
        return Err(user_error_message(usage));
    };
    let path = resolve_app_path(&app)?;
    // Validate the app now, not at the first scheduled run.
    crate::check_one(&path.display().to_string())?;
    let info = app_info(&path);
    // Consent belongs here, at add time: a scheduled run must never
    // prompt, and must never bypass a decision either.
    if let Some(permissions) = &info.permissions {
        let source = fs::read_to_string(&path).unwrap_or_default();
        if crate::parse_wrapper_meta(&source).is_some() {
            crate::trust::set_run_flags(yes, false);
            crate::trust::ensure_consent(&info.name, &info.language, &source, permissions)?;
            crate::trust::set_run_flags(false, false);
        }
        for secret in &permissions.secrets {
            if secret != "*" && crate::trust::secret_get(&info.name, secret).is_none() {
                note(format_args!(
                    "ow: warning: secret `{secret}` is declared but not set; scheduled runs will fail until you run `ow secret set {} {secret}`",
                    info.name
                ));
            }
        }
    }
    let now = now_epoch();
    let next_run = next_after(&spec, now).ok_or_else(|| {
        user_error_message("that schedule never runs in the next five years; check the cron fields")
    })?;
    let mut schedules = load_schedules();
    let base_id = name.unwrap_or_else(|| {
        let slug: String = info
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        format!("{slug}-{}", &info.hash[..info.hash.len().min(8)])
    });
    if !crate::trust::valid_app_name(&base_id) {
        return Err(user_error_message(format!(
            "`{base_id}` is not a valid schedule name: use letters, digits, `-`, `_` and `.`"
        )));
    }
    let mut id = base_id.clone();
    let mut suffix = 2;
    while schedules.iter().any(|schedule| schedule.id == id) {
        id = format!("{base_id}-{suffix}");
        suffix += 1;
    }
    schedules.push(Schedule {
        id: id.clone(),
        app_path: path.display().to_string(),
        app_name: info.name.clone(),
        spec: spec.clone(),
        enabled,
        missed,
        notify,
        timeout_secs,
        arguments,
        created: now,
        last_run: 0,
        next_run,
        last_status: "never run".to_owned(),
    });
    save_schedules(&schedules)?;
    out_line(format_args!(
        "Scheduled `{id}`: {} {} (next run {})",
        info.name,
        spec.describe(),
        format_local(next_run)
    ));
    if !daemon_running() {
        note("ow: warning: the OpenWork daemon is not running, so nothing will run on schedule yet. Install it with `ow schedule install` (or `ow service install`).");
    }
    Ok(0)
}

fn parse_clock(value: &str) -> Result<(u32, u32), String> {
    let (hour, minute) = value
        .split_once(':')
        .ok_or_else(|| user_error_message(format!("`{value}` is not a time: use HH:MM")))?;
    let hour: u32 = hour
        .parse()
        .ok()
        .filter(|hour| *hour < 24)
        .ok_or_else(|| user_error_message(format!("`{value}` is not a time: use HH:MM")))?;
    let minute: u32 = minute
        .parse()
        .ok()
        .filter(|minute| *minute < 60)
        .ok_or_else(|| user_error_message(format!("`{value}` is not a time: use HH:MM")))?;
    Ok((hour, minute))
}

fn find_schedule<'a>(schedules: &'a [Schedule], key: &str) -> Option<&'a Schedule> {
    schedules
        .iter()
        .find(|schedule| schedule.id == key)
        .or_else(|| {
            let matches: Vec<&Schedule> = schedules
                .iter()
                .filter(|schedule| schedule.app_name == key)
                .collect();
            if matches.len() == 1 {
                matches.first().copied()
            } else {
                None
            }
        })
}

pub(crate) fn schedule_command(args: &[String]) -> Result<i32, String> {
    match args {
        [sub, rest @ ..] if sub == "add" => schedule_add(rest),
        [sub] if sub == "install" => crate::service_install(),
        [sub, rest @ ..] if sub == "list" => {
            let json = rest.iter().any(|arg| arg == "--json");
            let schedules = load_schedules();
            if json {
                let items: Vec<String> = schedules
                    .iter()
                    .map(|schedule| {
                        format!(
                            "{{\"id\":\"{}\",\"app\":\"{}\",\"path\":\"{}\",\"spec\":\"{}\",\"enabled\":{},\"missed\":\"{}\",\"notify\":\"{}\",\"timeout_secs\":{},\"next_run\":{},\"next_run_local\":\"{}\",\"last_run\":{},\"last_status\":\"{}\"}}",
                            json_escape(&schedule.id),
                            json_escape(&schedule.app_name),
                            json_escape(&schedule.app_path),
                            json_escape(&schedule.spec.describe()),
                            schedule.enabled,
                            schedule.missed,
                            schedule.notify,
                            schedule.timeout_secs,
                            schedule.next_run,
                            json_escape(&format_local(schedule.next_run)),
                            schedule.last_run,
                            json_escape(&schedule.last_status)
                        )
                    })
                    .collect();
                out_line(format!("{{\"schedules\":[{}]}}", items.join(",")));
                return Ok(0);
            }
            if schedules.is_empty() {
                out_line("No schedules. Add one with `ow schedule add app.ow --daily 09:00`.");
                return Ok(0);
            }
            for schedule in &schedules {
                out_line(format_args!(
                    "{} {} {} {} next {} last {}",
                    if schedule.enabled { "on " } else { "off" },
                    schedule.id,
                    schedule.app_name,
                    schedule.spec.describe(),
                    format_local(schedule.next_run),
                    schedule.last_status
                ));
            }
            if !daemon_running() {
                note("ow: warning: the OpenWork daemon is not running; schedules will not fire. Install it with `ow schedule install`.");
            }
            Ok(0)
        }
        [sub, key] if matches!(sub.as_str(), "remove" | "enable" | "disable" | "run-now") => {
            let mut schedules = load_schedules();
            let Some(found) = find_schedule(&schedules, key).map(|s| s.id.clone()) else {
                return Err(user_error(
                    "schedule",
                    &format!("no schedule `{key}`"),
                    "see `ow schedule list`",
                ));
            };
            match sub.as_str() {
                "remove" => {
                    schedules.retain(|schedule| schedule.id != found);
                    save_schedules(&schedules)?;
                    out_line(format_args!("Removed schedule `{found}`."));
                    Ok(0)
                }
                "enable" | "disable" => {
                    for schedule in schedules.iter_mut().filter(|s| s.id == found) {
                        schedule.enabled = sub == "enable";
                        if schedule.enabled && schedule.next_run <= now_epoch() {
                            schedule.next_run =
                                next_after(&schedule.spec, now_epoch()).unwrap_or(0);
                        }
                    }
                    save_schedules(&schedules)?;
                    out_line(format_args!(
                        "Schedule `{found}` {}.",
                        if sub == "enable" { "enabled" } else { "disabled" }
                    ));
                    Ok(0)
                }
                _ => {
                    let schedule = schedules
                        .iter()
                        .find(|schedule| schedule.id == found)
                        .cloned()
                        .ok_or_else(|| user_error_message("schedule vanished"))?;
                    let code = execute_job(&schedule, "manual-schedule");
                    update_after_run(&found, code, false);
                    Ok(code)
                }
            }
        }
        _ => Err(user_error_message(
            "usage: ow schedule add <app.ow> (--every 1h | --daily 09:00 | --weekly mon 09:00 | --cron \"0 9 * * 1\") [-- <args>]\n       ow schedule list [--json]\n       ow schedule remove|enable|disable|run-now <id>\n       ow schedule install",
        )),
    }
}

fn update_after_run(id: &str, code: i32, advance: bool) {
    let mut schedules = load_schedules();
    for schedule in schedules.iter_mut().filter(|s| s.id == id) {
        schedule.last_run = now_epoch();
        schedule.last_status = if code == 0 {
            "ok".to_owned()
        } else {
            format!("exit {code}")
        };
        if advance {
            schedule.next_run =
                next_after(&schedule.spec, now_epoch().max(schedule.next_run)).unwrap_or(0);
        }
    }
    let _ = save_schedules(&schedules);
}

/* ------------------------------------------------------------------ */
/* Run history, logs, reports, crash reports                           */
/* ------------------------------------------------------------------ */

fn config_map() -> BTreeMap<String, String> {
    crate::read_config().unwrap_or_default()
}

fn config_flag(map: &BTreeMap<String, String>, key: &str, env: &str, default: bool) -> bool {
    if let Ok(value) = std::env::var(env) {
        return matches!(value.as_str(), "1" | "true" | "yes" | "on");
    }
    match map.get(key).map(|value| value.as_str()) {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

fn history_enabled() -> bool {
    if std::env::var_os("OW_NO_HISTORY").is_some() {
        return false;
    }
    config_flag(&config_map(), "history", "OW_HISTORY", true)
}

fn crash_reporting_enabled() -> bool {
    config_flag(
        &config_map(),
        "crash_reporting",
        "OW_CRASH_REPORTING",
        false,
    )
}

fn runs_dir() -> PathBuf {
    automation_home().join("runs")
}

fn redact(text: &str, secrets: &[(String, String)]) -> String {
    let mut out = text.to_owned();
    for (_, value) in secrets {
        if value.len() >= 4 {
            out = out.replace(value.as_str(), "[redacted]");
        }
    }
    if let Some(home) = crate::dirs_home() {
        let home = home.display().to_string();
        if home.len() > 1 {
            out = out.replace(&home, "~");
        }
    }
    out
}

fn declared_secret_values(info: &AppInfo) -> Vec<(String, String)> {
    let mut values = Vec::new();
    if let Some(permissions) = &info.permissions {
        for name in &permissions.secrets {
            if name != "*" {
                if let Some(value) = crate::trust::secret_get(&info.name, name) {
                    values.push((name.clone(), value));
                }
            }
        }
    }
    values
}

#[derive(Clone)]
struct RunRecord {
    id: String,
    app: String,
    path: String,
    hash: String,
    trigger: String,
    started: i64,
    duration_ms: u64,
    exit_code: i32,
    status: String,
}

fn new_run_id(app: &str, started: i64) -> String {
    let slug: String = app
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("{started}-{}-{slug}", std::process::id())
}

fn record_history(record: &RunRecord, stdout: &[u8], stderr: &[u8], secrets: &[(String, String)]) {
    if !history_enabled() {
        return;
    }
    let dir = runs_dir();
    if ensure_dir(&dir).is_err() {
        return;
    }
    let stdout_text = redact(&String::from_utf8_lossy(stdout), secrets);
    let stderr_text = redact(&String::from_utf8_lossy(stderr), secrets);
    let _ = write_private(
        &dir.join(format!("{}.stdout.log", record.id)),
        stdout_text.as_bytes(),
    );
    let _ = write_private(
        &dir.join(format!("{}.stderr.log", record.id)),
        stderr_text.as_bytes(),
    );
    let json = format!(
        "{{\"id\":\"{}\",\"app\":\"{}\",\"path\":\"{}\",\"hash\":\"{}\",\"trigger\":\"{}\",\"started\":{},\"started_local\":\"{}\",\"duration_ms\":{},\"exit_code\":{},\"status\":\"{}\"}}\n",
        json_escape(&record.id),
        json_escape(&record.app),
        json_escape(&redact(&record.path, secrets)),
        json_escape(&record.hash),
        json_escape(&record.trigger),
        record.started,
        json_escape(&format_local(record.started)),
        record.duration_ms,
        record.exit_code,
        json_escape(&record.status)
    );
    let _ = write_private(&dir.join(format!("{}.json", record.id)), json.as_bytes());
    prune_history();
}

/// Record a non-run event (app update, rollback) in the same
/// history `ow history` shows, with trigger `update`.
pub(crate) fn record_event(
    app: &str,
    path: &Path,
    trigger: &str,
    exit_code: i32,
    status: &str,
    message: &str,
) {
    let started = now_epoch();
    let bytes = fs::read(path).unwrap_or_default();
    let record = RunRecord {
        id: new_run_id(app, started),
        app: app.to_owned(),
        path: path.display().to_string(),
        hash: crate::certificate::hex(&crate::certificate::digest(&bytes)),
        trigger: trigger.to_owned(),
        started,
        duration_ms: 0,
        exit_code,
        status: status.to_owned(),
    };
    record_history(&record, message.as_bytes(), b"", &[]);
}

fn prune_history() {
    let map = config_map();
    let days: i64 = map
        .get("history_days")
        .and_then(|value| value.parse().ok())
        .unwrap_or(90);
    let max: usize = map
        .get("history_max")
        .and_then(|value| value.parse().ok())
        .unwrap_or(500);
    let mut records = load_history();
    records.sort_by_key(|record| record.started);
    let cutoff = now_epoch() - days.max(0) * 86_400;
    let mut remove: Vec<String> = records
        .iter()
        .filter(|record| record.started < cutoff)
        .map(|record| record.id.clone())
        .collect();
    if records.len() > max {
        for record in records.iter().take(records.len() - max) {
            if !remove.contains(&record.id) {
                remove.push(record.id.clone());
            }
        }
    }
    for id in remove {
        for suffix in ["json", "stdout.log", "stderr.log"] {
            let _ = fs::remove_file(runs_dir().join(format!("{id}.{suffix}")));
        }
    }
}

fn json_field(text: &str, key: &str) -> String {
    let needle = format!("\"{key}\":\"");
    let Some(start) = text.find(&needle) else {
        return String::new();
    };
    let rest = &text[start + needle.len()..];
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('r') => value.push('\r'),
                Some(other) => value.push(other),
                None => break,
            },
            '"' => break,
            other => value.push(other),
        }
    }
    value
}

fn json_number(text: &str, key: &str) -> i64 {
    let needle = format!("\"{key}\":");
    let Some(start) = text.find(&needle) else {
        return 0;
    };
    let rest = text[start + needle.len()..].trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse().unwrap_or(0)
}

fn load_history() -> Vec<RunRecord> {
    let Ok(entries) = fs::read_dir(runs_dir()) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().map(|ext| ext == "json").unwrap_or(false) {
            if let Ok(text) = fs::read_to_string(&path) {
                records.push(RunRecord {
                    id: json_field(&text, "id"),
                    app: json_field(&text, "app"),
                    path: json_field(&text, "path"),
                    hash: json_field(&text, "hash"),
                    trigger: json_field(&text, "trigger"),
                    started: json_number(&text, "started"),
                    duration_ms: json_number(&text, "duration_ms").max(0) as u64,
                    exit_code: json_number(&text, "exit_code") as i32,
                    status: json_field(&text, "status"),
                });
            }
        }
    }
    records.sort_by(|a, b| b.started.cmp(&a.started).then(b.id.cmp(&a.id)));
    records
}

pub(crate) fn history_command(args: &[String]) -> Result<i32, String> {
    let mut app: Option<String> = None;
    let mut limit = 20usize;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => json = true,
            "--prune" => {
                prune_history();
                out_line("Pruned run history to the configured retention.");
                return Ok(0);
            }
            "--limit" => {
                index += 1;
                limit = args
                    .get(index)
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| user_error_message("--limit needs a number"))?;
            }
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "history",
                    &format!("unknown option `{flag}`"),
                    "usage: ow history [app] [--limit N] [--json] [--prune]",
                ));
            }
            other => app = Some(other.to_owned()),
        }
        index += 1;
    }
    let records: Vec<RunRecord> = load_history()
        .into_iter()
        .filter(|record| {
            app.as_ref()
                .map(|app| &record.app == app || record.path.contains(app.as_str()))
                .unwrap_or(true)
        })
        .take(limit)
        .collect();
    if json {
        let items: Vec<String> = records
            .iter()
            .map(|record| {
                format!(
                    "{{\"id\":\"{}\",\"app\":\"{}\",\"trigger\":\"{}\",\"started\":{},\"started_local\":\"{}\",\"duration_ms\":{},\"exit_code\":{},\"status\":\"{}\",\"hash\":\"{}\"}}",
                    json_escape(&record.id),
                    json_escape(&record.app),
                    json_escape(&record.trigger),
                    record.started,
                    json_escape(&format_local(record.started)),
                    record.duration_ms,
                    record.exit_code,
                    json_escape(&record.status),
                    json_escape(&record.hash)
                )
            })
            .collect();
        out_line(format!("{{\"runs\":[{}]}}", items.join(",")));
        return Ok(0);
    }
    if records.is_empty() {
        out_line("No recorded runs yet. Runs are recorded under ~/.openwork/runs (disable with OW_NO_HISTORY=1 or history = off in config).");
        return Ok(0);
    }
    for record in &records {
        out_line(format_args!(
            "{} {} {} {} exit {} {}ms [{}]",
            record.id,
            format_local(record.started),
            record.app,
            record.trigger,
            record.exit_code,
            record.duration_ms,
            record.status
        ));
    }
    Ok(0)
}

pub(crate) fn logs_command(args: &[String]) -> Result<i32, String> {
    let mut id: Option<String> = None;
    let mut only: Option<&str> = None;
    for arg in args {
        match arg.as_str() {
            "--stdout" => only = Some("stdout"),
            "--stderr" => only = Some("stderr"),
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "logs",
                    &format!("unknown option `{flag}`"),
                    "usage: ow logs <run-id> [--stdout|--stderr]",
                ));
            }
            other => id = Some(other.to_owned()),
        }
    }
    let Some(id) = id else {
        return Err(user_error_message(
            "usage: ow logs <run-id> [--stdout|--stderr] (ids from `ow history`)",
        ));
    };
    if id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(user_error_message("that is not a run id"));
    }
    let mut found = false;
    for stream in ["stdout", "stderr"] {
        if only.map(|only| only != stream).unwrap_or(false) {
            continue;
        }
        let path = runs_dir().join(format!("{id}.{stream}.log"));
        if let Ok(text) = fs::read_to_string(&path) {
            found = true;
            if only.is_none() {
                out_line(format_args!("--- {stream} ---"));
            }
            crate::out_text(&text);
            if !text.is_empty() && !text.ends_with('\n') {
                out_line("");
            }
        }
    }
    if found {
        Ok(0)
    } else {
        Err(user_error(
            "logs",
            &format!("no logs for run `{id}`"),
            "see `ow history` for run ids",
        ))
    }
}

fn report_json(
    info: &AppInfo,
    record: &RunRecord,
    permissions_json: &str,
    dry_run: bool,
) -> String {
    format!(
        "{{\"app\":\"{}\",\"path\":\"{}\",\"hash\":\"{}\",\"language\":\"{}\",\"trigger\":\"{}\",\"dry_run\":{},\"started\":{},\"started_local\":\"{}\",\"duration_ms\":{},\"exit_code\":{},\"status\":\"{}\",\"embedded_files\":{},\"embedded_bytes\":{},\"dependencies\":\"{}\",\"permissions\":{}}}\n",
        json_escape(&info.name),
        json_escape(&redact(&info.path, &[])),
        json_escape(&info.hash),
        json_escape(&info.language),
        json_escape(&record.trigger),
        dry_run,
        record.started,
        json_escape(&format_local(record.started)),
        record.duration_ms,
        record.exit_code,
        json_escape(&record.status),
        info.embedded_files,
        info.embedded_bytes,
        json_escape(&info.dependencies),
        permissions_json
    )
}

fn write_report(
    info: &AppInfo,
    record: &RunRecord,
    report_file: Option<&str>,
    dry_run: bool,
) -> Option<PathBuf> {
    let permissions_json = info
        .permissions
        .as_ref()
        .map(crate::trust::permissions_to_json)
        .unwrap_or_else(|| "null".to_owned());
    let text = report_json(info, record, &permissions_json, dry_run);
    let path = match report_file {
        Some(path) => PathBuf::from(path),
        None => automation_home()
            .join("reports")
            .join(format!("{}.json", record.id)),
    };
    match write_private(&path, text.as_bytes()) {
        Ok(()) => Some(path),
        Err(error) => {
            note(format_args!(
                "ow: warning: could not write run report: {error}"
            ));
            None
        }
    }
}

fn maybe_crash_report(
    info: &AppInfo,
    record: &RunRecord,
    stderr: &[u8],
    secrets: &[(String, String)],
) {
    if record.exit_code == 0 || !crash_reporting_enabled() {
        return;
    }
    let tail: String = String::from_utf8_lossy(stderr)
        .chars()
        .rev()
        .take(4000)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let version = include_str!("../../go/cmd/ow-translate/VERSION").trim();
    // Deliberately small: no source, no secret values, no full paths,
    // no environment. The app is named, not located.
    let text = format!(
        "{{\"kind\":\"openwork-crash-report\",\"ow_version\":\"{}\",\"os\":\"{}\",\"arch\":\"{}\",\"app\":\"{}\",\"app_hash\":\"{}\",\"language\":\"{}\",\"trigger\":\"{}\",\"started\":{},\"duration_ms\":{},\"exit_code\":{},\"error_tail\":\"{}\"}}\n",
        json_escape(version),
        std::env::consts::OS,
        std::env::consts::ARCH,
        json_escape(&info.name),
        json_escape(&info.hash),
        json_escape(&info.language),
        json_escape(&record.trigger),
        record.started,
        record.duration_ms,
        record.exit_code,
        json_escape(&redact(&tail, secrets))
    );
    let path = automation_home()
        .join("crashes")
        .join(format!("{}.json", record.id));
    if let Err(error) = write_private(&path, text.as_bytes()) {
        note(format_args!(
            "ow: warning: could not write crash report: {error}"
        ));
        return;
    }
    note(format_args!(
        "ow: crash report written to {} (crash reporting is opt-in; disable with `ow config crash-reporting off`)",
        path.display()
    ));
    let endpoint = std::env::var("OW_CRASH_ENDPOINT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| config_map().get("crash_endpoint").cloned())
        .unwrap_or_default();
    if !endpoint.is_empty() {
        // The user's own endpoint, through curl like the rest of ow.
        let sent = Command::new("curl")
            .args([
                "-fsS",
                "--max-time",
                "10",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                &format!("@{}", path.display()),
                &endpoint,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if sent {
            note("ow: crash report sent to the configured endpoint.");
        } else {
            note("ow: warning: crash report could not be sent; the local copy is kept.");
        }
    }
}

/* ------------------------------------------------------------------ */
/* Captured execution                                                  */
/* ------------------------------------------------------------------ */

struct Captured {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    timed_out: bool,
}

fn read_capped(
    mut reader: impl Read + Send + 'static,
    tee: Option<fn(&[u8])>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if let Some(tee) = tee {
                        tee(&buffer[..count]);
                    }
                    if kept.len() < MAX_CAPTURE {
                        let take = (MAX_CAPTURE - kept.len()).min(count);
                        kept.extend_from_slice(&buffer[..take]);
                    }
                }
            }
        }
        kept
    })
}

fn tee_stdout(bytes: &[u8]) {
    let _ = io::stdout().write_all(bytes);
    let _ = io::stdout().flush();
}

fn tee_stderr(bytes: &[u8]) {
    let _ = io::stderr().write_all(bytes);
    let _ = io::stderr().flush();
}

fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        // Children first, then the process itself.
        if let Ok(output) = Command::new("pgrep")
            .args(["-P", &pid.to_string()])
            .output()
        {
            for child in String::from_utf8_lossy(&output.stdout).split_whitespace() {
                if let Ok(child) = child.parse::<u32>() {
                    kill_tree(child);
                }
            }
        }
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

fn wait_captured(
    mut child: Child,
    tee: bool,
    timeout: Option<Duration>,
) -> Result<Captured, String> {
    let stdout = child.stdout.take().map(|reader| {
        read_capped(
            reader,
            if tee {
                Some(tee_stdout as fn(&[u8]))
            } else {
                None
            },
        )
    });
    let stderr = child.stderr.take().map(|reader| {
        read_capped(
            reader,
            if tee {
                Some(tee_stderr as fn(&[u8]))
            } else {
                None
            },
        )
    });
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if let Some(timeout) = timeout {
                    if started.elapsed() >= timeout {
                        timed_out = true;
                        kill_tree(child.id());
                        std::thread::sleep(Duration::from_millis(200));
                        let _ = child.kill();
                        break child
                            .wait()
                            .map_err(|error| format!("could not wait for the app: {error}"))?;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(format!("could not wait for the app: {error}")),
        }
    };
    let stdout = stdout
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = stderr
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    Ok(Captured {
        code: if timed_out {
            124
        } else {
            crate::status_code(&status)
        },
        stdout,
        stderr,
        timed_out,
    })
}

/// Record a manual `ow run` by re-running ourselves as a child with
/// output captured and teed back to the terminal, so history covers
/// every language the same way. Returns `None` when recording does
/// not apply (already the child, history off, watch/list/stdin).
pub(crate) fn record_run(
    original_args: &[String],
    path: &str,
    report: bool,
    report_file: Option<&str>,
) -> Option<Result<i32, String>> {
    if std::env::var_os("OW_AUTOMATION_CHILD").is_some() || !history_enabled() && !report {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let trigger = std::env::var("OW_RUN_TRIGGER").unwrap_or_else(|_| "manual".to_owned());
    let info = app_info(Path::new(path));
    let started = now_epoch();
    let started_instant = Instant::now();
    let mut command = Command::new(&exe);
    command
        .arg("run")
        .args(original_args)
        .env("OW_AUTOMATION_CHILD", "1")
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let timeout = std::env::var("OW_RUN_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map(Duration::from_secs);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return None, // fall back to running directly
    };
    let captured = match wait_captured(child, true, timeout) {
        Ok(captured) => captured,
        Err(error) => return Some(Err(error)),
    };
    let record = RunRecord {
        id: new_run_id(&info.name, started),
        app: info.name.clone(),
        path: info.path.clone(),
        hash: info.hash.clone(),
        trigger,
        started,
        duration_ms: started_instant.elapsed().as_millis() as u64,
        exit_code: captured.code,
        status: if captured.timed_out {
            "timeout".to_owned()
        } else if captured.code == 0 {
            "ok".to_owned()
        } else {
            "failed".to_owned()
        },
    };
    let secrets = declared_secret_values(&info);
    record_history(&record, &captured.stdout, &captured.stderr, &secrets);
    if report {
        if let Some(path) = write_report(&info, &record, report_file, false) {
            note(format_args!("ow: run report written to {}", path.display()));
        }
    }
    maybe_crash_report(&info, &record, &captured.stderr, &secrets);
    Some(Ok(captured.code))
}

/* ------------------------------------------------------------------ */
/* Scheduled execution and the daemon scheduler                        */
/* ------------------------------------------------------------------ */

fn running_marker(id: &str) -> PathBuf {
    automation_home()
        .join("run")
        .join(format!("schedule-{id}.running"))
}

/// Claim the overlap marker. A marker whose process is gone is stale
/// and taken over; a live one means the previous run is still going.
fn claim_marker(id: &str) -> bool {
    let path = running_marker(id);
    if let Some(parent) = path.parent() {
        let _ = ensure_dir(parent);
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => {
            let _ = writeln!(file, "{}", std::process::id());
            true
        }
        Err(_) => {
            let stale = fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
                .map(|pid| !crate::process_alive(pid))
                .unwrap_or(true);
            if stale {
                let _ = fs::remove_file(&path);
                claim_marker(id)
            } else {
                false
            }
        }
    }
}

fn release_marker(id: &str) {
    let _ = fs::remove_file(running_marker(id));
}

pub(crate) fn notify_user(title: &str, body: &str) -> bool {
    if openwork_framework::notify_desktop(title, body) {
        return true;
    }
    // Fallback: the daemon log and the notification log, so a
    // headless box still leaves a trace instead of failing silently.
    let dir = automation_home().join("logs");
    if ensure_dir(&dir).is_ok() {
        use std::io::Write as _;
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("notifications.log"))
        {
            let _ = writeln!(file, "[{}] {title}: {body}", now_epoch());
        }
    }
    crate::daemon_log(&format!("notification: {title}: {body}"));
    false
}

fn execute_job(schedule: &Schedule, trigger: &str) -> i32 {
    let info = app_info(Path::new(&schedule.app_path));
    let started = now_epoch();
    let started_instant = Instant::now();
    if !claim_marker(&schedule.id) {
        let record = RunRecord {
            id: new_run_id(&info.name, started),
            app: info.name.clone(),
            path: info.path.clone(),
            hash: info.hash.clone(),
            trigger: trigger.to_owned(),
            started,
            duration_ms: 0,
            exit_code: -1,
            status: "skipped-overlap".to_owned(),
        };
        record_history(
            &record,
            b"",
            b"skipped: the previous run of this schedule is still running\n",
            &[],
        );
        crate::daemon_log(&format!(
            "schedule {} skipped: previous run still active",
            schedule.id
        ));
        return 0;
    }
    let result = (|| -> Captured {
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                return Captured {
                    code: 1,
                    stdout: Vec::new(),
                    stderr: format!("could not find the ow binary: {error}\n").into_bytes(),
                    timed_out: false,
                }
            }
        };
        let mut command = Command::new(&exe);
        command
            .arg("run")
            .arg(&schedule.app_path)
            .env("OW_AUTOMATION_CHILD", "1")
            .env("OW_RUN_TRIGGER", trigger)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !schedule.arguments.is_empty() {
            command.arg("--").args(&schedule.arguments);
        }
        match command.spawn() {
            Ok(child) => wait_captured(
                child,
                trigger == "manual-schedule",
                Some(Duration::from_secs(schedule.timeout_secs.max(1))),
            )
            .unwrap_or_else(|error| Captured {
                code: 1,
                stdout: Vec::new(),
                stderr: format!("{error}\n").into_bytes(),
                timed_out: false,
            }),
            Err(error) => Captured {
                code: 1,
                stdout: Vec::new(),
                stderr: format!("could not start the app: {error}\n").into_bytes(),
                timed_out: false,
            },
        }
    })();
    release_marker(&schedule.id);
    let record = RunRecord {
        id: new_run_id(&info.name, started),
        app: info.name.clone(),
        path: info.path.clone(),
        hash: info.hash.clone(),
        trigger: trigger.to_owned(),
        started,
        duration_ms: started_instant.elapsed().as_millis() as u64,
        exit_code: result.code,
        status: if result.timed_out {
            "timeout".to_owned()
        } else if result.code == 0 {
            "ok".to_owned()
        } else {
            "failed".to_owned()
        },
    };
    let secrets = declared_secret_values(&info);
    record_history(&record, &result.stdout, &result.stderr, &secrets);
    maybe_crash_report(&info, &record, &result.stderr, &secrets);
    let should_notify = match schedule.notify.as_str() {
        "always" => true,
        "success" => result.code == 0,
        "failure" => result.code != 0,
        _ => false,
    };
    if should_notify {
        let (title, body) = if result.code == 0 {
            (
                format!("{} finished", info.name),
                format!(
                    "Scheduled run {} completed in {} ms.",
                    schedule.id, record.duration_ms
                ),
            )
        } else if result.timed_out {
            (
                format!("{} timed out", info.name),
                format!(
                    "Scheduled run {} exceeded {} and was stopped. See `ow history`.",
                    schedule.id,
                    format_duration(schedule.timeout_secs)
                ),
            )
        } else {
            (
                format!("{} failed", info.name),
                format!(
                    "Scheduled run {} exited with code {}. See `ow logs {}`.",
                    schedule.id, result.code, record.id
                ),
            )
        };
        notify_user(&title, &body);
    }
    crate::daemon_log(&format!(
        "schedule {} ran {} -> exit {}",
        schedule.id, info.name, result.code
    ));
    result.code
}

static SCHEDULER_STARTED: AtomicBool = AtomicBool::new(false);

/// Start the scheduler thread inside the daemon. Safe to call once;
/// later calls do nothing.
pub(crate) fn start_scheduler() {
    if SCHEDULER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(scheduler_loop);
}

fn scheduler_loop() {
    let tick_ms: u64 = std::env::var("OW_SCHEDULER_TICK_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value| *value >= 50)
        .unwrap_or(1000);
    let running = std::sync::Arc::new(Mutex::new(std::collections::HashSet::<String>::new()));
    let mut ticks: u64 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(tick_ms));
        ticks += 1;
        if ticks % 60 == 0 {
            // Opt-in only (app_updates = auto, default off), at most
            // once a day inside; permission changes still block.
            crate::update::auto_update_tick();
        }
        let now = now_epoch();
        let schedules = load_schedules();
        for schedule in schedules
            .iter()
            .filter(|s| s.enabled && s.next_run > 0 && s.next_run <= now)
        {
            let missed = now - schedule.next_run > MISSED_GRACE_SECS;
            if missed && schedule.missed == "skip" {
                let info = app_info(Path::new(&schedule.app_path));
                let record = RunRecord {
                    id: new_run_id(&info.name, now),
                    app: info.name.clone(),
                    path: info.path.clone(),
                    hash: info.hash.clone(),
                    trigger: "scheduled".to_owned(),
                    started: now,
                    duration_ms: 0,
                    exit_code: -1,
                    status: "skipped-missed".to_owned(),
                };
                record_history(
                    &record,
                    b"",
                    format!(
                        "skipped: scheduled for {} but the daemon was not running (missed policy: skip)\n",
                        format_local(schedule.next_run)
                    )
                    .as_bytes(),
                    &[],
                );
                crate::daemon_log(&format!(
                    "schedule {} missed its {} run; skipped by policy",
                    schedule.id,
                    format_local(schedule.next_run)
                ));
                advance_schedule(&schedule.id, "skipped-missed");
                continue;
            }
            {
                let mut guard = match running.lock() {
                    Ok(guard) => guard,
                    Err(_) => continue,
                };
                if guard.contains(&schedule.id) {
                    continue; // overlap: previous run still active
                }
                guard.insert(schedule.id.clone());
            }
            // Advance before running so a long run cannot fire twice
            // and a crash mid-run does not replay the same slot.
            advance_schedule(&schedule.id, "running");
            let job = schedule.clone();
            let running = std::sync::Arc::clone(&running);
            std::thread::spawn(move || {
                let code = execute_job(&job, "scheduled");
                update_after_run(&job.id, code, false);
                if let Ok(mut guard) = running.lock() {
                    guard.remove(&job.id);
                }
            });
        }
    }
}

fn advance_schedule(id: &str, status: &str) {
    let mut schedules = load_schedules();
    for schedule in schedules.iter_mut().filter(|s| s.id == id) {
        schedule.next_run =
            next_after(&schedule.spec, now_epoch().max(schedule.next_run)).unwrap_or(0);
        schedule.last_status = status.to_owned();
    }
    let _ = save_schedules(&schedules);
}

/* ------------------------------------------------------------------ */
/* Dry run                                                             */
/* ------------------------------------------------------------------ */

pub(crate) fn dry_run(
    path: &str,
    yes: bool,
    deny: bool,
    no_deps: bool,
    offline: bool,
    report: bool,
    report_file: Option<&str>,
) -> Result<i32, String> {
    let resolved = resolve_app_path(path).map_err(|error| {
        // resolve_app_path speaks schedule; rephrase for run.
        user_error_message(error.replace("schedule:", "run:"))
    })?;
    let info = app_info(&resolved);
    let mut problems: Vec<String> = Vec::new();
    out_line(format_args!(
        "Dry run: {} ({}) would run; nothing was executed.",
        info.name, info.language
    ));
    out_line(format_args!("  app:        {}", info.path));
    out_line(format_args!(
        "  hash:       {}",
        &info.hash[..info.hash.len().min(16)]
    ));
    match crate::check_one(&resolved.display().to_string()) {
        Ok(()) => out_line("  check:      OK (syntax, imports, embedded bundle)"),
        Err(message) => {
            out_line(format_args!("  check:      FAILED: {}", message.trim()));
            problems.push("check failed".to_owned());
        }
    }
    if info.embedded_files > 0 {
        out_line(format_args!(
            "  embedded:   {} files, {} bytes (extracted to cache if needed)",
            info.embedded_files, info.embedded_bytes
        ));
    }
    match &info.permissions {
        Some(permissions) => {
            for line in crate::trust::describe_permissions(permissions) {
                out_line(format_args!("  permission: {line}"));
            }
            let source = fs::read_to_string(&resolved).unwrap_or_default();
            if crate::parse_wrapper_meta(&source).is_some() {
                let status = if deny {
                    "refused by --deny"
                } else if yes {
                    "would be granted by --yes and remembered"
                } else {
                    match crate::trust::consent_status(&source, permissions) {
                        crate::trust::ConsentStatus::Granted => "already granted",
                        crate::trust::ConsentStatus::Denied => {
                            problems.push("consent previously denied".to_owned());
                            "previously denied (ow trust forget asks again)"
                        }
                        crate::trust::ConsentStatus::Needed => {
                            problems.push("consent needed before the first run".to_owned());
                            "not yet granted: the first real run asks in a terminal"
                        }
                    }
                };
                out_line(format_args!("  consent:    {status}"));
            } else {
                out_line("  consent:    developer app (manifest next to the source, enforced, no prompt)");
            }
            for secret in &permissions.secrets {
                if secret == "*" {
                    continue;
                }
                if crate::trust::secret_get(&info.name, secret).is_some() {
                    out_line(format_args!("  secret:     {secret} is set"));
                } else {
                    out_line(format_args!(
                        "  secret:     {secret} is NOT set (ow secret set {} {secret})",
                        info.name
                    ));
                    problems.push(format!("secret {secret} is not set"));
                }
            }
        }
        None => out_line("  permissions: none declared (legacy unrestricted)"),
    }
    if info.dependencies.is_empty() {
        out_line("  dependencies: none declared");
    } else if no_deps {
        out_line(format_args!(
            "  dependencies: {} declared, but --no-deps skips preparing them",
            info.dependencies
        ));
    } else if offline {
        out_line(format_args!(
            "  dependencies: {} declared; --offline reuses the prepared cache only",
            info.dependencies
        ));
    } else {
        out_line(format_args!(
            "  dependencies: {} declared; prepared into the isolated cache if needed",
            info.dependencies
        ));
    }
    if report {
        let record = RunRecord {
            id: new_run_id(&info.name, now_epoch()),
            app: info.name.clone(),
            path: info.path.clone(),
            hash: info.hash.clone(),
            trigger: "dry-run".to_owned(),
            started: now_epoch(),
            duration_ms: 0,
            exit_code: if problems.is_empty() { 0 } else { 1 },
            status: "dry-run".to_owned(),
        };
        if let Some(path) = write_report(&info, &record, report_file, true) {
            note(format_args!("ow: run report written to {}", path.display()));
        }
    }
    if problems.is_empty() {
        out_line("Dry run OK: the app is ready to run.");
        Ok(0)
    } else {
        out_line(format_args!(
            "Dry run found {} problem(s): {}",
            problems.len(),
            problems.join("; ")
        ));
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(spec: &Spec, after: i64) -> i64 {
        next_after_with_offset(spec, after, &|_| 0).unwrap()
    }

    // 2026-12-21 00:00 UTC is a Monday.
    const MONDAY: i64 = 1_797_811_200;

    #[test]
    fn cron_parses_and_finds_next_runs() {
        let daily = Spec::Cron(parse_cron("0 9 * * *").unwrap(), "0 9 * * *".into());
        assert_eq!(utc(&daily, MONDAY), MONDAY + 9 * 3600);
        assert_eq!(utc(&daily, MONDAY + 9 * 3600), MONDAY + 33 * 3600);
        let weekly = Spec::Cron(parse_cron("30 8 * * mon").unwrap(), "x".into());
        assert_eq!(utc(&weekly, MONDAY), MONDAY + 8 * 3600 + 1800);
        assert_eq!(
            utc(&weekly, MONDAY + 9 * 3600),
            MONDAY + 7 * 86_400 + 8 * 3600 + 1800
        );
        let steps = Spec::Cron(parse_cron("*/15 * * * *").unwrap(), "x".into());
        assert_eq!(utc(&steps, MONDAY + 61), MONDAY + 900);
        let range = Spec::Cron(parse_cron("0 9-17/2 * * 1-5").unwrap(), "x".into());
        assert_eq!(utc(&range, MONDAY + 10 * 3600), MONDAY + 11 * 3600);
        // Feb 29 exists in 2028.
        let leap = Spec::Cron(parse_cron("0 0 29 2 *").unwrap(), "x".into());
        let next = utc(&leap, MONDAY);
        let time = local_from_naive(next);
        assert_eq!((time.year, time.month, time.day), (2028, 2, 29));
        // DOM/DOW both restricted: either matches (classic cron).
        let either = Spec::Cron(parse_cron("0 0 25 12 1").unwrap(), "x".into());
        let next = utc(&either, MONDAY);
        let time = local_from_naive(next);
        assert!(time.weekday == 1 || (time.month == 12 && time.day == 25));
        assert!(parse_cron("0 9 * *").is_err());
        assert!(parse_cron("61 9 * * *").is_err());
        assert!(parse_cron("0 9 * * funday").is_err());
        assert!(parse_cron("0 9 5-2 * *").is_err());
    }

    #[test]
    fn cron_respects_local_offset_and_dst_gap() {
        // UTC+1: 09:00 local is 08:00 UTC.
        let daily = Spec::Cron(parse_cron("0 9 * * *").unwrap(), "x".into());
        let next = next_after_with_offset(&daily, MONDAY, &|_| 3600).unwrap();
        assert_eq!(next, MONDAY + 8 * 3600);
        // Spring forward: offset jumps +1 -> +2 at 01:00 UTC on the
        // switch day, so 02:30 local never happens and is skipped.
        let switch = MONDAY + 6 * 86_400; // Sunday 00:00 UTC
        let offset = move |epoch: i64| if epoch < switch + 3600 { 3600 } else { 7200 };
        let gap = Spec::Cron(parse_cron("30 2 * * *").unwrap(), "x".into());
        let next = next_after_with_offset(&gap, switch, &offset).unwrap();
        let local = local_from_naive(next + offset(next));
        assert_eq!((local.hour, local.minute), (2, 30));
        assert!(next > switch + 86_400, "gap day must be skipped");
    }

    #[test]
    fn civil_math_round_trips() {
        for (year, month, day) in [(1970, 1, 1), (2026, 12, 21), (2028, 2, 29), (2000, 3, 1)] {
            assert_eq!(
                civil_from_days(days_from_civil(year, month, day)),
                (year, month, day)
            );
        }
        assert_eq!(local_from_naive(MONDAY).weekday, 1);
        assert_eq!(parse_utc_offset("+0530"), Some(19_800));
        assert_eq!(parse_utc_offset("-0400"), Some(-14_400));
        assert_eq!(parse_duration("1h").unwrap(), 3600);
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("soon").is_err());
    }

    #[test]
    fn schedule_fields_round_trip_through_encoding() {
        let schedule = Schedule {
            id: "demo-abc".into(),
            app_path: "/tmp/my app/demo.ow".into(),
            app_name: "demo".into(),
            spec: Spec::Cron(parse_cron("0 9 * * 1").unwrap(), "0 9 * * 1".into()),
            enabled: true,
            missed: "run-once".into(),
            notify: "always".into(),
            timeout_secs: 600,
            arguments: vec!["--flag".into(), "a b\tc".into()],
            created: 1,
            last_run: 2,
            next_run: 3,
            last_status: "ok".into(),
        };
        let fields = [
            schedule.id.clone(),
            schedule.app_path.clone(),
            schedule.spec.stored(),
            schedule.arguments.join("\u{1f}"),
        ];
        let encoded: Vec<String> = fields.iter().map(|f| encode_field(f)).collect();
        let decoded: Vec<String> = encoded.iter().map(|f| decode_field(f)).collect();
        assert_eq!(decoded, fields);
    }

    #[test]
    fn redaction_removes_secret_values_and_home() {
        let secrets = vec![("API_KEY".to_owned(), "s3cr3t-value".to_owned())];
        let text = redact("key is s3cr3t-value ok", &secrets);
        assert!(!text.contains("s3cr3t-value"));
        assert!(text.contains("[redacted]"));
    }
}
