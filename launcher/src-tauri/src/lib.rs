// A release build without the `custom-protocol` feature runs in Tauri
// development mode and tries to load the frontend from the `devUrl`
// server (http://127.0.0.1:1420), which does not exist on user devices:
// the app opens on a black screen. Fail the build instead. The feature
// is on by default (see Cargo.toml); `tauri dev` disables it on purpose
// in debug builds, which this guard does not affect.
#[cfg(all(not(debug_assertions), not(feature = "custom-protocol")))]
compile_error!(
    "release builds must enable the `custom-protocol` feature \
     (it is on by default; do not build releases with --no-default-features)"
);

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

const TOTAL_LANGUAGES: usize = 19;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEvent {
    task_id: String,
    stream: String,
    line: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandResult {
    code: i32,
    success: bool,
}

static ROOT_GRANTED: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RootStatus {
    android: bool,
    root: bool,
    state: String,
    su_path: Option<String>,
    detail: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct LanguageInfo {
    language: String,
    tool: String,
    status: String,
    install: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeInfo {
    found: usize,
    total: usize,
    default_language: String,
    default_installed: bool,
    languages: Vec<LanguageInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameworkInfo {
    installed: bool,
    source_path: Option<String>,
    version: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemStatus {
    platform: String,
    android: bool,
    flatpak: bool,
    fdroid: bool,
    root: bool,
    root_state: String,
    root_su_path: Option<String>,
    root_detail: String,
    ow_path: Option<String>,
    ow_version: Option<String>,
    cli_installed: bool,
    runtime: RuntimeInfo,
    framework: FrameworkInfo,
    repo_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirEntry {
    name: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirListing {
    path: String,
    parent: Option<String>,
    entries: Vec<DirEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectInfo {
    path: String,
    name: String,
    kind: String,
    language: Option<String>,
    entry: Option<String>,
    output_path: String,
    files: Vec<String>,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackageInfo {
    name: String,
    version: String,
    description: String,
    language: String,
    source_path: Option<String>,
    installed: bool,
    installed_path: Option<String>,
    author: String,
    kind: String,
    category: String,
    tags: Vec<String>,
    license: String,
    homepage: String,
    display_name: String,
    entry: String,
    files: Vec<String>,
    size: u64,
    package_type: String,
    screenshot: String,
}

fn is_android() -> bool {
    cfg!(target_os = "android")
}

// The F-Droid flavor builds the Rust library with OW_FDROID=1 (see
// launcher/src-tauri/gen/android/buildSrc BuildTask.kt). This build never
// updates or replaces itself: F-Droid signs and updates the app.
fn is_fdroid() -> bool {
    cfg!(openwork_fdroid)
}

fn detect_flatpak(flatpak_info_exists: bool, flatpak_id: Option<&str>) -> bool {
    flatpak_info_exists
        || flatpak_id
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
}

fn is_flatpak() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let flatpak_id = env::var("FLATPAK_ID").ok();
    detect_flatpak(Path::new("/.flatpak-info").is_file(), flatpak_id.as_deref())
}

// Package-manager builds (Snap, distro packages) set
// OPENWORK_DISABLE_UPDATES=1: the package manager owns updates, so the
// Launcher must never check GitHub or replace itself or the ow CLI.
fn updates_disabled_value(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

fn updates_disabled() -> bool {
    updates_disabled_value(env::var("OPENWORK_DISABLE_UPDATES").ok().as_deref())
}

const UPDATES_MANAGED_MESSAGE: &str =
    "Updates are managed by your package manager. OpenWork Launcher, the ow CLI and the framework update together with the package.";

fn flatpak_spawn_program() -> Result<String, String> {
    if let Some(path) = find_in_path("flatpak-spawn") {
        return Ok(path.display().to_string());
    }
    let fallback = PathBuf::from("/usr/bin/flatpak-spawn");
    if executable_file(&fallback) {
        return Ok(fallback.display().to_string());
    }
    Err(
        "flatpak-spawn was not found inside the Flatpak sandbox. Install the Flatpak with Flatpak's runtime (flatpak-spawn is provided by Flatpak) and try again."
            .to_string(),
    )
}

fn flatpak_spawn_args(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    colors: bool,
) -> Vec<String> {
    let mut out = vec!["--host".to_string()];
    if let Some(dir) = cwd {
        out.push(format!("--directory={}", dir.display()));
    }
    if colors {
        out.push("--unset-env=NO_COLOR".to_string());
        out.push("--env=CLICOLOR_FORCE=1".to_string());
    } else {
        out.push("--env=NO_COLOR=1".to_string());
        out.push("--unset-env=CLICOLOR_FORCE".to_string());
    }
    out.push(program.to_string());
    out.extend(args.iter().cloned());
    out
}

fn flatpak_host_error(detail: &str) -> String {
    format!(
        "OpenWork Launcher cannot run commands on the host from this Flatpak sandbox ({detail}). Allow the org.freedesktop.Flatpak permission for io.github.ciao22king.OpenWork (for example in Flatseal: Session Bus -> org.freedesktop.Flatpak), then try again."
    )
}

fn flatpak_host_check(spawn: &str) -> Result<(), String> {
    let output = Command::new(spawn)
        .args(["--host", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| flatpak_host_error(&error.to_string()))?;
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let detail = if detail.is_empty() {
        "flatpak-spawn --host failed".to_string()
    } else {
        detail
    };
    Err(flatpak_host_error(&detail))
}

fn home_dir(app: &AppHandle) -> Option<PathBuf> {
    if is_android() {
        if let Ok(base) = app.path().app_data_dir() {
            let home = base.join("home");
            let _ = fs::create_dir_all(&home);
            return Some(home);
        }
    }
    if let Ok(path) = app.path().home_dir() {
        return Some(path);
    }
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn android_native_lib_dir() -> Option<PathBuf> {
    let maps = fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        if !line.contains("libopenwork_launcher_lib.so") {
            continue;
        }
        let path = line.split_whitespace().last()?;
        if let Some(dir) = Path::new(path).parent() {
            return Some(dir.to_path_buf());
        }
    }
    None
}

fn android_runnable(path: &Path) -> bool {
    Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn android_workspace_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let home = home_dir(app).ok_or_else(|| "App storage is not available.".to_string())?;
    let projects = home.join("projects");
    let welcome = projects.join("hello");
    fs::create_dir_all(&welcome)
        .map_err(|error| format!("Could not create {}: {error}", welcome.display()))?;
    let sample = welcome.join("hello.ow");
    if !sample.exists() {
        let _ = fs::write(&sample, "print \"OpenWork is ready.\"\n");
    }
    Ok(projects)
}

fn emit_line(app: &AppHandle, task_id: &str, stream: &str, line: String) {
    let _ = app.emit(
        "ow-log",
        LogEvent {
            task_id: task_id.to_string(),
            stream: stream.to_string(),
            line,
        },
    );
}

fn cli_asset_name() -> Result<&'static str, String> {
    let arch = env::consts::ARCH;
    if cfg!(target_os = "android") {
        return match arch {
            "aarch64" => Ok("ow-android-aarch64"),
            other => Err(format!(
                "No prebuilt OpenWork CLI is available for Android {other}."
            )),
        };
    }
    if cfg!(target_os = "windows") {
        return match arch {
            "x86_64" => Ok("ow-windows-x64.exe"),
            other => Err(format!(
                "No prebuilt OpenWork CLI is available for Windows {other}."
            )),
        };
    }
    if cfg!(target_os = "macos") {
        return match arch {
            "x86_64" => Ok("ow-macos-x64"),
            "aarch64" => Ok("ow-macos-arm64"),
            other => Err(format!(
                "No prebuilt OpenWork CLI is available for macOS {other}."
            )),
        };
    }
    if cfg!(target_os = "linux") {
        return match arch {
            "x86_64" => Ok("ow-linux-x64"),
            other => Err(format!(
                "No prebuilt OpenWork CLI is available for Linux {other}."
            )),
        };
    }
    Err(format!(
        "No prebuilt OpenWork CLI is available for {}.",
        env::consts::OS
    ))
}

fn cli_install_path(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(target_os = "android") {
        let data = app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?;
        return Ok(data.join("bin").join("ow"));
    }
    if cfg!(target_os = "windows") {
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| "LOCALAPPDATA is not set.".to_string())?;
        return Ok(base.join("Programs").join("OpenWork").join("ow.exe"));
    }
    let home = home_dir(app).ok_or_else(|| "home directory not found.".to_string())?;
    Ok(home.join(".local").join("bin").join("ow"))
}

fn download_to(app: &AppHandle, task_id: &str, url: &str, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    emit_line(app, task_id, "stdout", format!("Downloading {url}"));
    let response = ureq::get(url)
        .call()
        .map_err(|error| format!("Download failed for {url}: {error}"))?;
    if response.status() != 200 {
        return Err(format!(
            "Download failed for {url}: HTTP {}",
            response.status()
        ));
    }
    let temporary = dest.with_extension("download");
    let mut file = fs::File::create(&temporary)
        .map_err(|error| format!("Could not write {}: {error}", temporary.display()))?;
    let mut reader = response.into_reader();
    std::io::copy(&mut reader, &mut file)
        .map_err(|error| format!("Could not save {}: {error}", temporary.display()))?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755)).map_err(|error| {
            format!("Could not make {} executable: {error}", temporary.display())
        })?;
    }
    fs::rename(&temporary, dest)
        .map_err(|error| format!("Could not place {}: {error}", dest.display()))?;
    emit_line(app, task_id, "stdout", format!("Saved {}", dest.display()));
    Ok(())
}

fn install_cli(app: &AppHandle, task_id: &str) -> Result<(), String> {
    let asset = cli_asset_name()?;
    let dest = cli_install_path(app)?;
    let url = format!("https://github.com/ciao22king/OpenWork/releases/latest/download/{asset}");
    download_to(app, task_id, &url, &dest)?;
    if is_flatpak() {
        let root = check_root_inner().root;
        let dest_text = dest.display().to_string();
        match run_capture(&dest_text, &["--version".to_string()], false, root) {
            Some(text) => {
                let version = text.lines().next().unwrap_or("").trim().to_string();
                if !version.is_empty() {
                    emit_line(app, task_id, "stdout", version);
                }
            }
            None => return Err("The downloaded CLI did not run on the host.".to_string()),
        }
        return Ok(());
    }
    match Command::new(&dest)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !version.is_empty() {
                emit_line(app, task_id, "stdout", version);
            }
        }
        _ if is_android() => {
            emit_line(
                app,
                task_id,
                "stderr",
                "Android does not allow this downloaded binary to start from app storage; the launcher uses its bundled CLI.".to_string(),
            );
        }
        Ok(output) => {
            return Err(format!(
                "The downloaded CLI did not run (exit code {}).",
                output.status.code().unwrap_or(1)
            ));
        }
        Err(error) => return Err(format!("The downloaded CLI did not run: {error}")),
    }
    Ok(())
}

fn termux_packages(language: &str) -> Option<Vec<&'static str>> {
    let packages: Vec<&'static str> = match language {
        "python" => vec!["python"],
        "javascript" | "typescript" => vec!["nodejs"],
        "ruby" => vec!["ruby"],
        "perl" => vec!["perl"],
        "php" => vec!["php"],
        "java" => vec!["openjdk-17"],
        "kotlin" => vec!["kotlin"],
        "go" => vec!["golang"],
        "c" | "cpp" => vec!["clang"],
        "rust" => vec!["rust"],
        "lua" => vec!["lua54"],
        "r" => vec!["r-base"],
        "elixir" => vec!["elixir"],
        "shell" => vec!["bash"],
        _ => Vec::new(),
    };
    if packages.is_empty() {
        None
    } else {
        Some(packages)
    }
}

fn executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if executable_file(&candidate) {
            return Some(candidate);
        }
        if cfg!(target_os = "windows") {
            let exe = dir.join(format!("{name}.exe"));
            if executable_file(&exe) {
                return Some(exe);
            }
        }
    }
    None
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn shell_line(program: &str, args: &[String], cwd: Option<&Path>, colors: bool) -> String {
    let mut line = String::new();
    if let Some(dir) = cwd {
        line.push_str(&format!("cd {} && ", quote(&dir.to_string_lossy())));
    }
    if colors {
        line.push_str("CLICOLOR_FORCE=1 ");
    } else {
        line.push_str("NO_COLOR=1 ");
    }
    line.push_str(&quote(program));
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    line
}

const SU_CANDIDATES: &[&str] = &[
    "/system/bin/su",
    "/system/xbin/su",
    "/sbin/su",
    "/su/bin/su",
    "/debug_ramdisk/su",
    "/data/adb/magisk/su",
];

fn find_su_in(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|path| executable_file(path))
        .cloned()
}

fn find_su() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = SU_CANDIDATES.iter().map(PathBuf::from).collect();
    if let Some(found) = find_in_path("su") {
        if !candidates.contains(&found) {
            candidates.insert(0, found);
        }
    }
    find_su_in(&candidates)
}

fn parse_root_identity(success: bool, text: &str) -> &'static str {
    if success && text.contains("uid=0") {
        "granted"
    } else {
        "denied"
    }
}

fn root_detail_for(state: &str, su_path: Option<&Path>) -> String {
    let su_label = su_path
        .map(|path| format!(" ({})", path.display()))
        .unwrap_or_default();
    match state {
        "not-needed" => "Root is not needed on this system.".to_string(),
        "not-installed" => "Root is not available. Install Magisk or another su manager if you want root shell commands. OpenWork works without root.".to_string(),
        "available" => format!(
            "Root tools found{su_label}. Request root access to run shell commands as root."
        ),
        "granted" => format!(
            "Root access granted{su_label}. Shell commands, compilers and Termux tools run as on Linux."
        ),
        _ => format!(
            "Root access was denied{su_label}. Allow OpenWork Launcher in Magisk, then request again. OpenWork works without root."
        ),
    }
}

fn root_probe_inner(android: bool, su: Option<PathBuf>, allow_prompt: bool) -> RootStatus {
    if !android {
        return RootStatus {
            android: false,
            root: true,
            state: "not-needed".to_string(),
            su_path: None,
            detail: root_detail_for("not-needed", None),
        };
    }
    let Some(su) = su else {
        ROOT_GRANTED.store(false, Ordering::SeqCst);
        return RootStatus {
            android: true,
            root: false,
            state: "not-installed".to_string(),
            su_path: None,
            detail: root_detail_for("not-installed", None),
        };
    };
    let su_text = Some(su.display().to_string());
    if !allow_prompt {
        let granted = ROOT_GRANTED.load(Ordering::SeqCst);
        let state = if granted { "granted" } else { "available" };
        return RootStatus {
            android: true,
            root: granted,
            state: state.to_string(),
            su_path: su_text,
            detail: root_detail_for(state, Some(&su)),
        };
    }
    let output = Command::new(&su)
        .arg("-c")
        .arg("id")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    match output {
        Ok(output) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let state = parse_root_identity(output.status.success(), &text);
            ROOT_GRANTED.store(state == "granted", Ordering::SeqCst);
            RootStatus {
                android: true,
                root: state == "granted",
                state: state.to_string(),
                su_path: su_text,
                detail: root_detail_for(state, Some(&su)),
            }
        }
        Err(error) => {
            ROOT_GRANTED.store(false, Ordering::SeqCst);
            RootStatus {
                android: true,
                root: false,
                state: "denied".to_string(),
                su_path: su_text,
                detail: format!(
                    "Could not start su ({}): {error}. Check Magisk and try again. OpenWork works without root.",
                    su.display()
                ),
            }
        }
    }
}

fn root_status_for_platform(android: bool, allow_prompt: bool) -> RootStatus {
    root_probe_inner(
        android,
        if android { find_su() } else { None },
        allow_prompt,
    )
}

fn root_env_prefix() -> String {
    let mut prefix = String::new();
    for key in ["HOME", "TMPDIR"] {
        if let Ok(value) = env::var(key) {
            if !value.is_empty() {
                prefix.push_str(&format!("export {key}={}; ", quote(&value)));
            }
        }
    }
    prefix.push_str("export PATH=\"/data/data/com.termux/files/usr/bin:$PATH\"; ");
    prefix
}

fn root_shell_line(program: &str, args: &[String], cwd: Option<&Path>, colors: bool) -> String {
    format!(
        "{}{}",
        root_env_prefix(),
        shell_line(program, args, cwd, colors)
    )
}

fn shell_command(command: &str, cwd: Option<&Path>) -> Result<Command, String> {
    if is_flatpak() {
        let spawn = flatpak_spawn_program()?;
        flatpak_host_check(&spawn)?;
        let mut cmd = Command::new(&spawn);
        let mut args = vec!["--host".to_string()];
        if let Some(dir) = cwd {
            args.push(format!("--directory={}", dir.display()));
        }
        args.push("sh".to_string());
        args.push("-c".to_string());
        args.push(command.to_string());
        cmd.args(args);
        cmd.env("NO_COLOR", "1");
        return Ok(cmd);
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", command]);
        cmd
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    };
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.env("NO_COLOR", "1");
    Ok(cmd)
}

fn build_command(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    android: bool,
    root: bool,
    colors: bool,
) -> Result<Command, String> {
    if is_flatpak() {
        let spawn = flatpak_spawn_program()?;
        flatpak_host_check(&spawn)?;
        let mut cmd = Command::new(spawn);
        cmd.args(flatpak_spawn_args(program, args, cwd, colors));
        cmd.stdin(Stdio::null());
        return Ok(cmd);
    }
    if android && root {
        let su = find_su().ok_or_else(|| {
            "Root is not available. Install Magisk or another su manager, or run without root."
                .to_string()
        })?;
        let line = root_shell_line(program, args, cwd, colors);
        let mut cmd = Command::new(su);
        cmd.arg("-c").arg(line);
        cmd.stdin(Stdio::null());
        return Ok(cmd);
    }
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    if colors {
        cmd.env("CLICOLOR_FORCE", "1");
        cmd.env_remove("NO_COLOR");
    } else {
        cmd.env("NO_COLOR", "1");
        cmd.env_remove("CLICOLOR_FORCE");
    }
    Ok(cmd)
}

fn run_capture(program: &str, args: &[String], android: bool, root: bool) -> Option<String> {
    if is_flatpak() {
        let spawn = flatpak_spawn_program().ok()?;
        flatpak_host_check(&spawn).ok()?;
        let output = Command::new(spawn)
            .args(flatpak_spawn_args(program, args, None, false))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        return Some(text);
    }
    if android {
        if let Ok(output) = Command::new(program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
        {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            return Some(text);
        }
        if !root {
            return None;
        }
    }
    let mut cmd = if android {
        let su = find_su().unwrap_or_else(|| PathBuf::from("su"));
        let mut cmd = Command::new(su);
        cmd.arg("-c")
            .arg(root_shell_line(program, args, None, false));
        cmd
    } else {
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd
    };
    let output = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Some(text)
}

fn stream_command(
    app: &AppHandle,
    task_id: &str,
    mut cmd: Command,
) -> Result<CommandResult, String> {
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    let mut child = cmd.spawn().map_err(|error| error.to_string())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_err = app.clone();
    let tid_err = task_id.to_string();
    let stderr_thread = std::thread::spawn(move || {
        if let Some(out) = stderr {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let _ = app_err.emit(
                    "ow-log",
                    LogEvent {
                        task_id: tid_err.clone(),
                        stream: "stderr".to_string(),
                        line,
                    },
                );
            }
        }
    });

    if let Some(out) = stdout {
        let reader = BufReader::new(out);
        for line in reader.lines().map_while(Result::ok) {
            let _ = app.emit(
                "ow-log",
                LogEvent {
                    task_id: task_id.to_string(),
                    stream: "stdout".to_string(),
                    line,
                },
            );
        }
    }
    let _ = stderr_thread.join();
    let status = child.wait().map_err(|error| error.to_string())?;
    let code = status.code().unwrap_or(1);
    Ok(CommandResult {
        code,
        success: status.success(),
    })
}

fn check_root_inner() -> RootStatus {
    root_status_for_platform(is_android(), false)
}

fn request_root_inner() -> RootStatus {
    root_status_for_platform(is_android(), true)
}

fn host_command_path(name: &str) -> Option<String> {
    let text = run_capture(
        "sh",
        &["-c".to_string(), format!("command -v {}", quote(name))],
        false,
        false,
    )?;
    let first = text.lines().next().unwrap_or("").trim().to_string();
    if first.starts_with('/') {
        Some(first)
    } else {
        None
    }
}

fn resolve_ow(app: &AppHandle, configured: &str, android: bool, root: bool) -> Option<String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = Path::new(configured);
        if path.is_file() {
            return Some(configured.to_string());
        }
        if is_flatpak() {
            if let Some(found) = host_command_path(configured) {
                return Some(found);
            }
        }
        if !android {
            if let Some(found) = find_in_path(configured) {
                return Some(found.to_string_lossy().into_owned());
            }
        }
    }
    if android {
        if let Ok(data) = app.path().app_data_dir() {
            let downloaded = data.join("bin").join("ow");
            if downloaded.is_file() && android_runnable(&downloaded) {
                return Some(downloaded.display().to_string());
            }
        }
        if let Some(dir) = android_native_lib_dir() {
            let bundled = dir.join("libow.so");
            if bundled.is_file() {
                return Some(bundled.display().to_string());
            }
        }
        let termux = PathBuf::from("/data/data/com.termux/files/usr/bin/ow");
        if termux.is_file() {
            return Some(termux.display().to_string());
        }
    }
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["ow.exe", "ow"]
    } else {
        &["ow"]
    };
    for name in names {
        if let Some(found) = find_in_path(name) {
            return Some(found.to_string_lossy().into_owned());
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = home_dir(app) {
        candidates.push(home.join(".local").join("bin").join("ow"));
        candidates.push(home.join(".openwork").join("bin").join("ow"));
        candidates.push(home.join(".cargo").join("bin").join("ow"));
    }
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local.join("Programs").join("OpenWork").join("ow.exe"));
    }
    for candidate in candidates {
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    if is_flatpak() {
        if let Some(found) = host_command_path("ow") {
            return Some(found);
        }
    }
    if android && root {
        if let Some(text) = run_capture(
            "sh",
            &["-c".to_string(), "command -v ow".to_string()],
            true,
            true,
        ) {
            let first = text.lines().next().unwrap_or("").trim().to_string();
            if !first.is_empty() {
                return Some(first);
            }
        }
    }
    None
}

fn find_repo_root(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(value) = env::var("OPENWORK_REPO") {
        if !value.trim().is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    if let Ok(value) = env::var("OPENWORK_HOME") {
        if !value.trim().is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = env::current_exe() {
        candidates.extend(exe.ancestors().map(Path::to_path_buf));
    }
    if let Some(home) = home_dir(app) {
        candidates.push(home.join("OpenWork"));
        candidates.push(home.join("openwork"));
        candidates.push(home.join("src").join("OpenWork"));
    }
    candidates.into_iter().find(|candidate| {
        candidate.join("framework").join("Cargo.toml").is_file()
            && candidate.join("setup.sh").is_file()
    })
}

fn parse_version_from_cargo(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("version") {
            if let Some((_, value)) = rest.split_once('=') {
                return Some(value.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn parse_toml_fields(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(
                key.trim().to_string(),
                value.trim().trim_matches('"').to_string(),
            );
        }
    }
    map
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn dir_size(path: &Path, budget: &mut u64) -> u64 {
    if *budget == 0 {
        return 0;
    }
    let Ok(reader) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in reader.flatten() {
        if *budget == 0 {
            break;
        }
        let entry_path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), "target" | ".git" | "node_modules") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&entry_path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total += dir_size(&entry_path, budget);
        } else {
            let size = meta.len();
            total += size;
            *budget = budget.saturating_sub(size);
        }
    }
    total
}

fn package_from_fields(
    dir: Option<&Path>,
    fallback_name: &str,
    fields: &HashMap<String, String>,
    installed_root: Option<&Path>,
) -> PackageInfo {
    let name = fields
        .get("name")
        .cloned()
        .unwrap_or_else(|| fallback_name.to_string());
    let entry_file = fields.get("entry").cloned().unwrap_or_default();
    let installed_path = installed_root
        .map(|root| root.join(&name))
        .filter(|path| path.join("package.toml").is_file());
    let mut file_list = split_list(fields.get("files").map(String::as_str).unwrap_or(""));
    if file_list.is_empty() && !entry_file.is_empty() {
        file_list.push(entry_file.clone());
    }
    let mut size = 0u64;
    if let Some(dir) = dir {
        let mut budget: u64 = 20 * 1024 * 1024;
        let manifest = dir.join("package.toml");
        size += fs::metadata(&manifest).map(|meta| meta.len()).unwrap_or(0);
        for file in &file_list {
            let path = dir.join(file);
            if let Ok(meta) = fs::metadata(&path) {
                if meta.is_file() {
                    size += meta.len();
                    budget = budget.saturating_sub(meta.len());
                } else if meta.is_dir() {
                    size += dir_size(&path, &mut budget);
                }
            }
        }
    }
    let kind = fields
        .get("kind")
        .cloned()
        .unwrap_or_else(|| "cli".to_string());
    let category = fields
        .get("category")
        .cloned()
        .unwrap_or_else(|| "Utilities".to_string());
    let language = fields
        .get("language")
        .cloned()
        .unwrap_or_else(|| language_from_entry(&entry_file));
    let package_type = fields.get("type").cloned().unwrap_or_else(|| {
        if kind == "gui" {
            "gui".to_string()
        } else {
            "cli".to_string()
        }
    });
    PackageInfo {
        language,
        version: fields.get("version").cloned().unwrap_or_default(),
        description: fields.get("description").cloned().unwrap_or_default(),
        source_path: dir.map(|path| path.display().to_string()),
        installed: installed_path.is_some(),
        installed_path: installed_path.map(|path| path.display().to_string()),
        author: fields
            .get("author")
            .cloned()
            .unwrap_or_else(|| "OpenWork".to_string()),
        kind,
        category,
        tags: split_list(fields.get("tags").map(String::as_str).unwrap_or("")),
        license: fields
            .get("license")
            .cloned()
            .unwrap_or_else(|| "Apache-2.0".to_string()),
        homepage: fields.get("homepage").cloned().unwrap_or_default(),
        display_name: fields
            .get("display_name")
            .cloned()
            .unwrap_or_else(|| name.clone()),
        entry: entry_file,
        files: file_list,
        size,
        package_type,
        screenshot: fields.get("screenshot").cloned().unwrap_or_default(),
        name,
    }
}

fn language_from_entry(entry: &str) -> String {
    let extension = Path::new(entry)
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "ow" => "OpenWork",
        "py" => "Python",
        "js" => "JavaScript",
        "ts" => "TypeScript",
        "rb" => "Ruby",
        "pl" => "Perl",
        "php" => "PHP",
        "java" => "Java",
        "kt" => "Kotlin",
        "cs" => "C#",
        "swift" => "Swift",
        "dart" => "Dart",
        "go" => "Go",
        "c" => "C",
        "cc" | "cpp" | "cxx" => "C++",
        "rs" => "Rust",
        "lua" => "Lua",
        "r" => "R",
        "exs" => "Elixir",
        "sh" => "Shell",
        _ => "Project",
    }
    .to_string()
}

fn catalog_language(entry: &str) -> String {
    language_from_entry(entry)
}

// ------------------------------------------------------------- updates ---

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_LATEST_RELEASE: &str =
    "https://api.github.com/repos/ciao22king/OpenWork/releases/latest";

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UpdateStatus {
    current_version: String,
    cli_version: Option<String>,
    latest_version: Option<String>,
    available: bool,
    app_update_available: bool,
    cli_update_available: bool,
    release_url: Option<String>,
    published_at: Option<String>,
    notes: Option<String>,
    asset_name: Option<String>,
    asset_url: Option<String>,
    asset_size: Option<u64>,
    cli_asset_name: Option<String>,
    cli_asset_url: Option<String>,
    install_kind: String,
    updates_disabled: bool,
    action_hint: String,
    message: String,
    error: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UpdateResult {
    success: bool,
    installed_version: Option<String>,
    app_updated: bool,
    cli_updated: bool,
    framework_updated: bool,
    needs_confirmation: bool,
    message: String,
    detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ReleaseAsset {
    name: String,
    url: String,
    size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LatestRelease {
    tag: String,
    version: String,
    html_url: String,
    published_at: String,
    body: String,
    prerelease: bool,
    assets: Vec<ReleaseAsset>,
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim().trim_start_matches('v');
    let core = text.split(['-', '+']).next()?;
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts[1].parse::<u64>().ok()?;
    let patch = parts[2].parse::<u64>().ok()?;
    Some((major, minor, patch))
}

fn version_is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(newer), Some(older)) => newer > older,
        _ => false,
    }
}

fn version_from_ow_output(text: &str) -> Option<String> {
    let first = text.lines().next().unwrap_or("").trim();
    let token = first.split_whitespace().nth(1)?;
    let version = token.trim_start_matches('v');
    parse_version(version).map(|_| version.to_string())
}

fn parse_release_json(value: &serde_json::Value) -> Option<LatestRelease> {
    let tag = value.get("tag_name")?.as_str()?.trim().to_string();
    let version = tag.trim_start_matches('v').to_string();
    parse_version(&version)?;
    let prerelease = value
        .get("prerelease")
        .and_then(|item| item.as_bool())
        .unwrap_or(false)
        || value
            .get("draft")
            .and_then(|item| item.as_bool())
            .unwrap_or(false);
    let html_url = value
        .get("html_url")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = value
        .get("published_at")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .to_string();
    let body = value
        .get("body")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .to_string();
    let mut assets = Vec::new();
    if let Some(items) = value.get("assets").and_then(|item| item.as_array()) {
        for item in items {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(url) = item.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            assets.push(ReleaseAsset {
                name: name.to_string(),
                url: url.to_string(),
                size,
            });
        }
    }
    Some(LatestRelease {
        tag,
        version,
        html_url,
        published_at,
        body,
        prerelease,
        assets,
    })
}

fn select_app_asset<'a>(assets: &'a [ReleaseAsset], kind: &str) -> Option<&'a ReleaseAsset> {
    let matches = |name: &str| -> bool {
        match kind {
            "apk" => {
                name.starts_with("openwork-launcher-") && name.ends_with("-universal-release.apk")
            }
            "windows" => name.ends_with("-setup.exe"),
            "dmg" => name.ends_with(".dmg"),
            "appimage" => name.ends_with(".AppImage"),
            "deb" => name.ends_with(".deb"),
            _ => false,
        }
    };
    assets.iter().find(|asset| matches(&asset.name))
}

fn cli_asset_for_platform(
    android: bool,
    windows: bool,
    macos: bool,
    linux: bool,
    arch: &str,
) -> Option<&'static str> {
    if android {
        return match arch {
            "aarch64" => Some("ow-android-aarch64"),
            _ => None,
        };
    }
    if windows {
        return match arch {
            "x86_64" => Some("ow-windows-x64.exe"),
            _ => None,
        };
    }
    if macos {
        return match arch {
            "x86_64" => Some("ow-macos-x64"),
            "aarch64" => Some("ow-macos-arm64"),
            _ => None,
        };
    }
    if linux {
        return match arch {
            "x86_64" => Some("ow-linux-x64"),
            _ => None,
        };
    }
    None
}

fn current_cli_asset_name() -> Option<&'static str> {
    cli_asset_for_platform(
        cfg!(target_os = "android"),
        cfg!(target_os = "windows"),
        cfg!(target_os = "macos"),
        cfg!(target_os = "linux"),
        env::consts::ARCH,
    )
}

#[allow(clippy::too_many_arguments)]
fn install_kind_for(
    android: bool,
    fdroid: bool,
    windows: bool,
    macos: bool,
    linux: bool,
    flatpak: bool,
    appimage: bool,
    exe: &str,
) -> String {
    if fdroid {
        return "fdroid".to_string();
    }
    if android {
        return "apk".to_string();
    }
    if windows {
        return "windows".to_string();
    }
    if macos {
        return "dmg".to_string();
    }
    if linux {
        if flatpak {
            return "flatpak".to_string();
        }
        if appimage || exe.ends_with(".AppImage") {
            return "appimage".to_string();
        }
        if exe.starts_with("/usr/") || exe.starts_with("/opt/") {
            return "deb".to_string();
        }
        return "binary".to_string();
    }
    "unknown".to_string()
}

fn detect_install_kind() -> String {
    let exe = env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let appimage = env::var("APPIMAGE")
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    install_kind_for(
        cfg!(target_os = "android"),
        is_fdroid(),
        cfg!(target_os = "windows"),
        cfg!(target_os = "macos"),
        cfg!(target_os = "linux"),
        is_flatpak(),
        appimage,
        &exe,
    )
}

fn update_action_hint(kind: &str) -> String {
    match kind {
        "deb" => "The new .deb package is downloaded and installed. Linux Mint may ask for your password.".to_string(),
        "appimage" => "The new AppImage replaces the OpenWork Launcher file. No password is needed when the file is in your home folder.".to_string(),
        "binary" => "The new ow CLI binary is downloaded to your OpenWork bin folder and copied over the current one when it is writable.".to_string(),
        "windows" => "The new setup .exe runs and updates OpenWork Launcher. Follow the installer if it asks.".to_string(),
        "dmg" => "The new .dmg is downloaded and the app is copied to Applications. macOS may ask for your password or permission.".to_string(),
        "apk" => "The new APK is downloaded and the Android installer opens. Tap Install; if Android asks, allow OpenWork Launcher to install unknown apps.".to_string(),
        "flatpak" => "OpenWork Launcher is updated by Flathub. The ow CLI and the bundled framework are updated from here.".to_string(),
        "fdroid" => "OpenWork Launcher is updated by F-Droid. The ow CLI and the framework are bundled in the app and update together with it.".to_string(),
        _ => "Download the new release from GitHub and install it.".to_string(),
    }
}

fn update_status_error(current: &str, kind: &str, message: String) -> UpdateStatus {
    UpdateStatus {
        current_version: current.to_string(),
        cli_version: None,
        latest_version: None,
        available: false,
        app_update_available: false,
        cli_update_available: false,
        release_url: None,
        published_at: None,
        notes: None,
        asset_name: None,
        asset_url: None,
        asset_size: None,
        cli_asset_name: None,
        cli_asset_url: None,
        install_kind: kind.to_string(),
        updates_disabled: false,
        action_hint: update_action_hint(kind),
        message: message.clone(),
        error: Some(message),
    }
}

fn update_status_from_release(
    release: Option<&LatestRelease>,
    current: &str,
    cli_version: Option<&str>,
    kind: &str,
    cli_asset: Option<&str>,
) -> UpdateStatus {
    let Some(release) = release else {
        return update_status_error(
            current,
            kind,
            "No stable release was found on GitHub.".to_string(),
        );
    };
    if release.prerelease {
        return update_status_error(
            current,
            kind,
            "The latest release is a pre-release. OpenWork only installs stable releases."
                .to_string(),
        );
    }
    // The F-Droid build bundles the ow CLI and the framework in the APK
    // and never downloads release assets, so it exposes no asset links.
    let fdroid = kind == "fdroid";
    let app_asset = if fdroid {
        None
    } else {
        select_app_asset(&release.assets, kind)
    };
    let cli_asset = if fdroid {
        None
    } else {
        cli_asset.and_then(|name| release.assets.iter().find(|asset| asset.name == name))
    };
    let app_newer = version_is_newer(&release.version, current);
    let cli_newer = cli_version
        .map(|version| version_is_newer(&release.version, version))
        .unwrap_or(false);
    // A Flatpak app never replaces itself: Flathub updates OpenWork Launcher,
    // while the ow CLI and the framework are updated from the app.
    // The F-Droid flavor never replaces itself either, and the ow CLI and the
    // framework are bundled in the APK, so they update together with the app.
    let app_update_available = kind != "flatpak"
        && kind != "fdroid"
        && app_newer
        && (kind == "binary" || app_asset.is_some());
    let cli_update_available = kind != "fdroid" && cli_newer && cli_asset.is_some();
    let available = app_update_available || cli_update_available;
    let message = if available {
        format!("OpenWork {} is available.", release.version)
    } else if kind == "flatpak" && app_newer {
        format!(
            "OpenWork {} is available. Update OpenWork Launcher from Flathub; the ow CLI and the framework can be updated here.",
            release.version
        )
    } else if kind == "fdroid" && app_newer {
        format!(
            "OpenWork {} is available. Update OpenWork Launcher from F-Droid; the ow CLI and the framework update together with the app.",
            release.version
        )
    } else if kind == "fdroid" {
        "OpenWork is up to date. OpenWork Launcher, the ow CLI and the framework update together from F-Droid."
            .to_string()
    } else if app_newer && kind != "binary" {
        format!(
            "OpenWork {} is available, but this release has no installer for this system. Download it from GitHub.",
            release.version
        )
    } else {
        "OpenWork is up to date.".to_string()
    };
    UpdateStatus {
        current_version: current.to_string(),
        cli_version: cli_version.map(|value| value.to_string()),
        latest_version: Some(release.version.clone()),
        available,
        app_update_available,
        cli_update_available,
        release_url: if release.html_url.is_empty() {
            None
        } else {
            Some(release.html_url.clone())
        },
        published_at: if release.published_at.is_empty() {
            None
        } else {
            Some(release.published_at.clone())
        },
        notes: if release.body.is_empty() {
            None
        } else {
            Some(release.body.clone())
        },
        asset_name: app_asset.map(|asset| asset.name.clone()),
        asset_url: app_asset.map(|asset| asset.url.clone()),
        asset_size: app_asset.map(|asset| asset.size),
        cli_asset_name: cli_asset.map(|asset| asset.name.clone()),
        cli_asset_url: cli_asset.map(|asset| asset.url.clone()),
        install_kind: kind.to_string(),
        updates_disabled: false,
        action_hint: update_action_hint(kind),
        message,
        error: None,
    }
}

fn fetch_latest_release() -> Result<LatestRelease, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(20))
        .build();
    let response = agent
        .get(GITHUB_LATEST_RELEASE)
        .set("User-Agent", &format!("OpenWork-Launcher/{APP_VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("Could not reach GitHub: {error}"))?;
    if response.status() != 200 {
        return Err(format!(
            "GitHub returned HTTP {} while checking for updates.",
            response.status()
        ));
    }
    let text = response
        .into_string()
        .map_err(|error| format!("Could not read the GitHub response: {error}"))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("GitHub sent an invalid response: {error}"))?;
    parse_release_json(&value)
        .ok_or_else(|| "GitHub did not return a stable vX.Y.Z release.".to_string())
}

fn cli_version_now(app: &AppHandle) -> Option<String> {
    let android = is_android();
    let root = check_root_inner().root;
    let ow = resolve_ow(app, "", android, root)?;
    let text = run_capture(&ow, &["--version".to_string()], android, root)?;
    version_from_ow_output(&text)
}

fn update_status_managed(current: &str, cli_version: Option<&str>, kind: &str) -> UpdateStatus {
    UpdateStatus {
        current_version: current.to_string(),
        cli_version: cli_version.map(|value| value.to_string()),
        latest_version: None,
        available: false,
        app_update_available: false,
        cli_update_available: false,
        release_url: None,
        published_at: None,
        notes: None,
        asset_name: None,
        asset_url: None,
        asset_size: None,
        cli_asset_name: None,
        cli_asset_url: None,
        install_kind: kind.to_string(),
        updates_disabled: true,
        action_hint: UPDATES_MANAGED_MESSAGE.to_string(),
        message: UPDATES_MANAGED_MESSAGE.to_string(),
        error: None,
    }
}

fn check_updates_inner(app: &AppHandle) -> UpdateStatus {
    let kind = detect_install_kind();
    if updates_disabled() {
        // No network check at all: the package manager owns updates.
        return update_status_managed(APP_VERSION, cli_version_now(app).as_deref(), &kind);
    }
    let cli_version = cli_version_now(app);
    match fetch_latest_release() {
        Ok(release) => update_status_from_release(
            Some(&release),
            APP_VERSION,
            cli_version.as_deref(),
            &kind,
            current_cli_asset_name(),
        ),
        Err(error) => update_status_error(APP_VERSION, &kind, error),
    }
}

fn run_elevated(program: &str, args: &[String]) -> Result<(), String> {
    if let Some(pkexec) = find_in_path("pkexec") {
        let status = Command::new(pkexec)
            .arg(program)
            .args(args)
            .status()
            .map_err(|error| format!("Could not run pkexec: {error}"))?;
        if status.success() {
            return Ok(());
        }
        return Err(format!(
            "{program} exited with code {}",
            status.code().unwrap_or(1)
        ));
    }
    if find_in_path("sudo").is_some() {
        let status = Command::new("sudo")
            .arg("-n")
            .arg(program)
            .args(args)
            .status()
            .map_err(|error| format!("Could not run sudo: {error}"))?;
        if status.success() {
            return Ok(());
        }
        return Err(format!(
            "{program} needs administrator permission. Run `sudo {program} {}` in a terminal.",
            args.join(" ")
        ));
    }
    Err(format!(
        "No graphical or passwordless elevation tool was found. Run `sudo {program} {}` in a terminal.",
        args.join(" ")
    ))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("Could not make {} executable: {error}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

struct AppInstallOutcome {
    updated: bool,
    needs_confirmation: bool,
    detail: String,
}

fn install_app_image(path: &Path, target: &Path) -> AppInstallOutcome {
    let mut next = target.as_os_str().to_os_string();
    next.push(".new");
    let next = PathBuf::from(next);
    let direct = fs::copy(path, &next)
        .map_err(|error| format!("Could not copy the AppImage: {error}"))
        .and_then(|_| make_executable(&next))
        .and_then(|_| {
            fs::rename(&next, target)
                .map_err(|error| format!("Could not replace {}: {error}", target.display()))
        });
    match direct {
        Ok(()) => AppInstallOutcome {
            updated: true,
            needs_confirmation: false,
            detail: format!("OpenWork Launcher was replaced at {}.", target.display()),
        },
        Err(_) => {
            let _ = fs::remove_file(&next);
            let args = vec![
                "install".to_string(),
                "-m".to_string(),
                "755".to_string(),
                path.display().to_string(),
                target.display().to_string(),
            ];
            match run_elevated("install", &args) {
                Ok(()) => AppInstallOutcome {
                    updated: true,
                    needs_confirmation: false,
                    detail: format!("OpenWork Launcher was replaced at {}.", target.display()),
                },
                Err(error) => AppInstallOutcome {
                    updated: false,
                    needs_confirmation: true,
                    detail: format!(
                        "The AppImage was saved to {}. Replace the old file with it, or run: sudo install -m 755 {} {}. ({error})",
                        path.display(),
                        path.display(),
                        target.display()
                    ),
                },
            }
        }
    }
}

fn install_app_outcome(
    app: &AppHandle,
    task_id: &str,
    status: &UpdateStatus,
    kind: &str,
) -> AppInstallOutcome {
    let Some(url) = status.asset_url.as_deref() else {
        return AppInstallOutcome {
            updated: false,
            needs_confirmation: false,
            detail: "This release has no installer for this system.".to_string(),
        };
    };
    let Some(name) = status.asset_name.as_deref() else {
        return AppInstallOutcome {
            updated: false,
            needs_confirmation: false,
            detail: "This release has no installer for this system.".to_string(),
        };
    };
    let cache = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| env::temp_dir().join("openwork-launcher"));
    if kind == "apk" {
        let _ = fs::create_dir_all(&cache);
        let dest = cache.join(name);
        if let Err(error) = download_to(app, task_id, url, &dest) {
            return AppInstallOutcome {
                updated: false,
                needs_confirmation: false,
                detail: error,
            };
        }
        let uri = format!("content://dev.openwork.launcher.fileprovider/my_cache_images/{name}");
        let output = Command::new("am")
            .args([
                "start",
                "-a",
                "android.intent.action.VIEW",
                "-d",
                &uri,
                "-t",
                "application/vnd.android.package-archive",
                "--grant-read-uri-permission",
            ])
            .stdin(Stdio::null())
            .output();
        return match output {
            Ok(output) if output.status.success() => AppInstallOutcome {
                updated: false,
                needs_confirmation: true,
                detail: "The Android installer is open. Tap Install to finish. If Android asks, allow OpenWork Launcher to install unknown apps, then tap Install again.".to_string(),
            },
            Ok(output) => AppInstallOutcome {
                updated: false,
                needs_confirmation: true,
                detail: format!(
                    "The APK was saved to {}. Open it from the Files app to install it, and allow unknown apps for OpenWork Launcher if Android asks. ({})",
                    dest.display(),
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            },
            Err(error) => AppInstallOutcome {
                updated: false,
                needs_confirmation: true,
                detail: format!(
                    "The APK was saved to {}. Open it from the Files app to install it. Android said: {error}",
                    dest.display()
                ),
            },
        };
    }
    let folder = if kind == "dmg" {
        cache.join(format!(
            "update-{}",
            status.latest_version.as_deref().unwrap_or("new")
        ))
    } else {
        cache
    };
    let _ = fs::create_dir_all(&folder);
    let dest = folder.join(name);
    if let Err(error) = download_to(app, task_id, url, &dest) {
        return AppInstallOutcome {
            updated: false,
            needs_confirmation: false,
            detail: error,
        };
    }
    match kind {
        "deb" => {
            let args = [
                "dpkg".to_string(),
                "-i".to_string(),
                dest.display().to_string(),
            ];
            match run_elevated("dpkg", &args[1..]) {
                Ok(()) => AppInstallOutcome {
                    updated: true,
                    needs_confirmation: false,
                    detail:
                        "The new .deb package is installed. Restart OpenWork Launcher to use it."
                            .to_string(),
                },
                Err(error) => AppInstallOutcome {
                    updated: false,
                    needs_confirmation: true,
                    detail: format!(
                        "The package was saved to {}. Install it with: sudo dpkg -i {} ({error})",
                        dest.display(),
                        dest.display()
                    ),
                },
            }
        }
        "appimage" => {
            let target = env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .or_else(|| env::current_exe().ok())
                .unwrap_or_else(|| PathBuf::from("OpenWork.Launcher.AppImage"));
            install_app_image(&dest, &target)
        }
        "windows" => {
            let silent = Command::new(&dest).arg("/S").status();
            match silent {
                Ok(status) if status.success() => AppInstallOutcome {
                    updated: true,
                    needs_confirmation: false,
                    detail: "The installer finished. Restart OpenWork Launcher to use it.".to_string(),
                },
                _ => match Command::new(&dest).spawn() {
                    Ok(_) => AppInstallOutcome {
                        updated: false,
                        needs_confirmation: true,
                        detail: "The OpenWork Launcher installer is open. Follow the steps, then open OpenWork Launcher again.".to_string(),
                    },
                    Err(error) => AppInstallOutcome {
                        updated: false,
                        needs_confirmation: true,
                        detail: format!("The installer was saved to {}. Run it to update: {error}", dest.display()),
                    },
                },
            }
        }
        "dmg" => {
            let mount = env::temp_dir().join(format!("openwork-dmg-{}", std::process::id()));
            let _ = fs::create_dir_all(&mount);
            let attach = Command::new("hdiutil")
                .args(["attach", "-nobrowse", "-noautoopen", "-mountpoint"])
                .arg(&mount)
                .arg(&dest)
                .output();
            if !matches!(&attach, Ok(output) if output.status.success()) {
                let _ = Command::new("open").arg(&dest).spawn();
                let _ = fs::remove_dir_all(&mount);
                return AppInstallOutcome {
                    updated: false,
                    needs_confirmation: true,
                    detail: format!(
                        "The .dmg was saved to {}. Open it and drag OpenWork Launcher to Applications.",
                        dest.display()
                    ),
                };
            }
            let source_app = fs::read_dir(&mount).ok().and_then(|reader| {
                reader.flatten().map(|entry| entry.path()).find(|path| {
                    path.extension()
                        .map(|ext| ext.eq_ignore_ascii_case("app"))
                        .unwrap_or(false)
                })
            });
            let target_app = env::current_exe()
                .ok()
                .and_then(|exe| {
                    exe.ancestors()
                        .find(|path| {
                            path.extension()
                                .map(|ext| ext.eq_ignore_ascii_case("app"))
                                .unwrap_or(false)
                        })
                        .map(Path::to_path_buf)
                })
                .unwrap_or_else(|| PathBuf::from("/Applications/OpenWork Launcher.app"));
            let outcome = match source_app {
                Some(source) => {
                    let _ = fs::remove_dir_all(&target_app);
                    let copy = Command::new("ditto").arg(&source).arg(&target_app).status();
                    if matches!(&copy, Ok(status) if status.success()) {
                        AppInstallOutcome {
                            updated: true,
                            needs_confirmation: false,
                            detail: "OpenWork Launcher was updated in Applications. Open it again to use the new version.".to_string(),
                        }
                    } else {
                        let script = format!(
                            "do shell script \"rm -rf {} && cp -R {} {}\" with administrator privileges",
                            quote(&target_app.display().to_string()),
                            quote(&source.display().to_string()),
                            quote(&target_app.display().to_string())
                        );
                        let elevated = Command::new("osascript").args(["-e", &script]).status();
                        if matches!(&elevated, Ok(status) if status.success()) {
                            AppInstallOutcome {
                                updated: true,
                                needs_confirmation: false,
                                detail: "OpenWork Launcher was updated in Applications. Open it again to use the new version.".to_string(),
                            }
                        } else {
                            let _ = Command::new("open").arg(&dest).spawn();
                            AppInstallOutcome {
                                updated: false,
                                needs_confirmation: true,
                                detail: "The .dmg was opened. Drag OpenWork Launcher to Applications, then open it again.".to_string(),
                            }
                        }
                    }
                }
                None => AppInstallOutcome {
                    updated: false,
                    needs_confirmation: true,
                    detail:
                        "The .dmg was saved. Open it and drag OpenWork Launcher to Applications."
                            .to_string(),
                },
            };
            let _ = Command::new("hdiutil")
                .args(["detach", "-quiet"])
                .arg(&mount)
                .status();
            let _ = fs::remove_dir_all(&mount);
            outcome
        }
        _ => AppInstallOutcome {
            updated: false,
            needs_confirmation: false,
            detail: format!("Installing {} is not supported on this system.", kind),
        },
    }
}

fn install_update_cli(
    app: &AppHandle,
    task_id: &str,
    status: &UpdateStatus,
) -> Result<bool, String> {
    if is_android() {
        return Ok(false);
    }
    let Some(url) = status.cli_asset_url.as_deref() else {
        return Ok(false);
    };
    let android = is_android();
    let root = check_root_inner().root;
    let default_dest = cli_install_path(app)?;
    let existing = resolve_ow(app, "", android, root).map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = existing {
        if !path.display().to_string().contains("/usr/") {
            candidates.push(path);
        }
    }
    if !candidates.contains(&default_dest) {
        candidates.push(default_dest);
    }
    let mut last_error = String::new();
    for dest in candidates {
        match download_to(app, task_id, url, &dest) {
            Ok(()) => return Ok(true),
            Err(error) => last_error = error,
        }
    }
    Err(format!("Could not install the new ow CLI: {last_error}"))
}

fn install_update_inner(app: &AppHandle, task_id: &str) -> UpdateResult {
    let status = check_updates_inner(app);
    if let Some(error) = status.error.clone() {
        return UpdateResult {
            success: false,
            installed_version: status.latest_version.clone(),
            app_updated: false,
            cli_updated: false,
            framework_updated: false,
            needs_confirmation: false,
            message: "Could not check for updates.".to_string(),
            detail: error,
        };
    }
    let kind = status.install_kind.clone();
    if kind == "fdroid" {
        let app_newer = status
            .latest_version
            .as_deref()
            .map(|version| version_is_newer(version, &status.current_version))
            .unwrap_or(false);
        let (message, detail) = if app_newer {
            (
                "Update from F-Droid".to_string(),
                "OpenWork Launcher, the ow CLI and the framework update together from F-Droid."
                    .to_string(),
            )
        } else {
            (
                "OpenWork is up to date.".to_string(),
                format!("Version {} is the latest release.", status.current_version),
            )
        };
        return UpdateResult {
            success: true,
            installed_version: status.latest_version.clone(),
            app_updated: false,
            cli_updated: false,
            framework_updated: false,
            needs_confirmation: false,
            message,
            detail,
        };
    }
    if status.updates_disabled {
        return UpdateResult {
            success: true,
            installed_version: Some(status.current_version.clone()),
            app_updated: false,
            cli_updated: false,
            framework_updated: false,
            needs_confirmation: false,
            message: "Updates are managed by your package manager.".to_string(),
            detail: UPDATES_MANAGED_MESSAGE.to_string(),
        };
    }
    if !status.available {
        return UpdateResult {
            success: true,
            installed_version: status.latest_version.clone(),
            app_updated: false,
            cli_updated: false,
            framework_updated: false,
            needs_confirmation: false,
            message: "OpenWork is up to date.".to_string(),
            detail: format!("Version {} is the latest release.", status.current_version),
        };
    }
    let mut details: Vec<String> = Vec::new();
    let mut app_updated = false;
    let mut cli_updated = false;
    let mut needs_confirmation = false;
    let mut failed = false;
    if status.app_update_available && kind != "binary" && kind != "flatpak" && kind != "fdroid" {
        let outcome = install_app_outcome(app, task_id, &status, &kind);
        app_updated = outcome.updated;
        needs_confirmation = outcome.needs_confirmation;
        if !outcome.updated && !outcome.needs_confirmation {
            failed = true;
        }
        details.push(outcome.detail);
    }
    if status.cli_update_available {
        match install_update_cli(app, task_id, &status) {
            Ok(true) => {
                cli_updated = true;
                details.push("The ow CLI and the bundled framework were updated.".to_string());
            }
            Ok(false) => {
                if kind == "apk" {
                    cli_updated = app_updated;
                    details.push("The ow CLI is bundled with the new APK.".to_string());
                }
            }
            Err(error) => {
                if status.app_update_available {
                    details.push(error);
                } else {
                    failed = true;
                    details.push(error);
                }
            }
        }
    } else if kind == "apk" && app_updated {
        cli_updated = true;
    }
    let framework_updated = cli_updated || (kind == "apk" && app_updated);
    let success = !failed;
    let message = if needs_confirmation {
        format!(
            "OpenWork {} was downloaded. One more step is needed.",
            status.latest_version.as_deref().unwrap_or("")
        )
    } else if success {
        format!(
            "OpenWork {} is installed.",
            status.latest_version.as_deref().unwrap_or("")
        )
    } else {
        "The update did not finish.".to_string()
    };
    UpdateResult {
        success,
        installed_version: status.latest_version.clone(),
        app_updated,
        cli_updated,
        framework_updated,
        needs_confirmation,
        message,
        detail: details.join(" "),
    }
}

#[tauri::command]
async fn check_updates(app: AppHandle) -> Result<UpdateStatus, String> {
    tauri::async_runtime::spawn_blocking(move || check_updates_inner(&app))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn install_update(app: AppHandle, task_id: String) -> Result<UpdateResult, String> {
    tauri::async_runtime::spawn_blocking(move || install_update_inner(&app, &task_id))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn check_root() -> Result<RootStatus, String> {
    Ok(check_root_inner())
}

#[tauri::command]
async fn request_root() -> Result<RootStatus, String> {
    Ok(request_root_inner())
}

#[tauri::command]
async fn load_state(app: AppHandle) -> Result<String, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?;
    let path = dir.join("state.json");
    if !path.is_file() {
        return Ok(String::new());
    }
    fs::read_to_string(&path).map_err(|error| error.to_string())
}

#[tauri::command]
async fn save_state(app: AppHandle, state: String) -> Result<(), String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("state.json");
    fs::write(&path, &state).map_err(|error| error.to_string())?;
    if !is_android() {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&state) {
            if let Some(language) = value.get("defaultLanguage").and_then(|item| item.as_str()) {
                let _ = update_ow_language(app, language);
            }
        }
    }
    Ok(())
}

fn update_ow_language(app: AppHandle, language: &str) -> Result<(), String> {
    let home = home_dir(&app).ok_or_else(|| "home directory not found".to_string())?;
    let dir = home.join(".openwork");
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("config.toml");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in existing.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("default_language") && trimmed.contains('=') {
            lines.push(format!("default_language = \"{language}\""));
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push(format!("default_language = \"{language}\""));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    fs::write(&path, text).map_err(|error| error.to_string())
}

#[tauri::command]
async fn system_status(
    app: AppHandle,
    ow_path: String,
    default_language: String,
) -> Result<SystemStatus, String> {
    let android = is_android();
    let root_status = check_root_inner();
    let root = root_status.root;
    let ow = resolve_ow(&app, &ow_path, android, root);
    let mut ow_version: Option<String> = None;
    let mut languages: Vec<LanguageInfo> = Vec::new();
    let mut found_count = 0usize;

    if let Some(ref ow_bin) = ow {
        if let Some(text) = run_capture(ow_bin, &["--version".to_string()], android, root) {
            let line = text.lines().next().unwrap_or("").trim().to_string();
            if !line.is_empty() {
                ow_version = Some(line);
            }
        }
        if let Some(text) = run_capture(
            ow_bin,
            &["languages".to_string(), "--json".to_string()],
            android,
            root,
        ) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(items) = value.get("languages").and_then(|item| item.as_array()) {
                    for item in items {
                        let language = item
                            .get("language")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let status = item
                            .get("status")
                            .and_then(|v| v.as_str())
                            .unwrap_or("missing")
                            .to_string();
                        if status == "found" {
                            found_count += 1;
                        }
                        languages.push(LanguageInfo {
                            language,
                            tool: item
                                .get("tool")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            status,
                            install: item
                                .get("install")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                        });
                    }
                }
            }
        }
    }

    let cli_installed = ow.is_some();
    let total = if languages.is_empty() {
        TOTAL_LANGUAGES
    } else {
        languages.len()
    };
    let default_id = default_language.trim().to_lowercase();
    let default_display = match default_id.as_str() {
        "csharp" => "c#".to_string(),
        "cpp" => "c++".to_string(),
        other => other.to_string(),
    };
    let default_installed = languages
        .iter()
        .any(|item| item.language.to_lowercase() == default_display && item.status == "found");

    let repo = find_repo_root(&app);
    let framework_version = repo
        .as_ref()
        .and_then(|dir| fs::read_to_string(dir.join("framework").join("Cargo.toml")).ok())
        .and_then(|text| parse_version_from_cargo(&text));
    let bundled_version = ow_version
        .as_ref()
        .and_then(|text| text.split_whitespace().nth(1))
        .map(|version| version.to_string());
    let framework = FrameworkInfo {
        installed: repo.is_some() || cli_installed,
        source_path: repo
            .as_ref()
            .map(|dir| dir.join("framework").display().to_string())
            .or_else(|| {
                if cli_installed {
                    Some("bundled with ow".to_string())
                } else {
                    None
                }
            }),
        version: framework_version.or(bundled_version),
    };

    Ok(SystemStatus {
        platform: env::consts::OS.to_string(),
        android,
        flatpak: is_flatpak(),
        fdroid: is_fdroid(),
        root,
        root_state: root_status.state,
        root_su_path: root_status.su_path,
        root_detail: root_status.detail,
        ow_path: ow,
        ow_version,
        cli_installed,
        runtime: RuntimeInfo {
            found: found_count,
            total,
            default_language,
            default_installed,
            languages,
        },
        framework,
        repo_path: repo.map(|dir| dir.display().to_string()),
    })
}

#[tauri::command]
async fn list_dirs(app: AppHandle, path: String) -> Result<DirListing, String> {
    let android = is_android();
    let trimmed = path.trim();
    let shared = Path::new("/storage/emulated/0");
    let start = if !trimmed.is_empty() {
        PathBuf::from(trimmed)
    } else if android {
        android_workspace_dir(&app)?
    } else if shared.is_dir() {
        PathBuf::from(shared)
    } else if let Some(home) = home_dir(&app) {
        home
    } else {
        app.path()
            .app_data_dir()
            .map_err(|error| error.to_string())?
    };
    if !start.is_dir() {
        return Err(format!("Not a folder: {}", start.display()));
    }
    let mut entries: Vec<DirEntry> = Vec::new();
    let reader = fs::read_dir(&start)
        .map_err(|error| format!("Could not read {}: {error}", start.display()))?;
    for entry in reader.flatten() {
        let entry_path = entry.path();
        if !entry_path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        entries.push(DirEntry {
            name,
            path: entry_path.display().to_string(),
        });
    }
    entries.sort_by_key(|a| a.name.to_lowercase());
    entries.truncate(300);
    let parent = start.parent().map(|dir| dir.display().to_string());
    Ok(DirListing {
        path: start.display().to_string(),
        parent,
        entries,
    })
}

const LANGUAGE_ORDER: &[(&str, &[&str])] = &[
    ("Python", &["py"]),
    ("JavaScript", &["js", "mjs", "cjs"]),
    ("TypeScript", &["ts"]),
    ("Ruby", &["rb"]),
    ("Perl", &["pl"]),
    ("PHP", &["php"]),
    ("Java", &["java"]),
    ("Kotlin", &["kt", "kts"]),
    ("C#", &["cs"]),
    ("Swift", &["swift"]),
    ("Dart", &["dart"]),
    ("Go", &["go"]),
    ("C", &["c"]),
    ("C++", &["cc", "cpp", "cxx"]),
    ("Rust", &["rs"]),
    ("Lua", &["lua"]),
    ("R", &["r"]),
    ("Elixir", &["exs"]),
    ("Shell", &["sh"]),
];

fn collect_files(root: &Path, current: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 6 || out.len() >= 200 {
        return;
    }
    let Ok(reader) = fs::read_dir(current) else {
        return;
    };
    for entry in reader.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && name != "." {
            continue;
        }
        if path.is_dir() {
            if matches!(
                name.as_str(),
                "target" | "build" | "dist" | "vendor" | "node_modules"
            ) {
                continue;
            }
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            collect_files(root, &path, depth + 1, out);
        } else if path.is_file() {
            if let Ok(relative) = path.strip_prefix(root) {
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn fnv_hash(text: &str) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for byte in text.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() {
        "project".to_string()
    } else {
        cleaned
    }
}

#[tauri::command]
async fn inspect_project(app: AppHandle, path: String) -> Result<ProjectInfo, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Choose a project folder first.".to_string());
    }
    let target = PathBuf::from(trimmed);
    if !target.exists() {
        return Err(format!("The folder does not exist: {trimmed}"));
    }
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;

    if target.is_file() {
        if target
            .extension()
            .map(|ext| ext.eq_ignore_ascii_case("ow"))
            .unwrap_or(false)
        {
            let name = target
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| "app.ow".to_string());
            let output_path = target.display().to_string();
            return Ok(ProjectInfo {
                path: target.display().to_string(),
                name,
                kind: "app".to_string(),
                language: Some("OpenWork".to_string()),
                entry: Some(target.display().to_string()),
                output_path,
                files: vec![target
                    .file_name()
                    .map(|value| value.to_string_lossy().into_owned())
                    .unwrap_or_default()],
                message: None,
            });
        }
        return Err("Select a folder or an .ow file.".to_string());
    }
    if !target.is_dir() {
        return Err(format!("Not a folder: {trimmed}"));
    }

    let mut files: Vec<String> = Vec::new();
    collect_files(&target, &target, 0, &mut files);
    files.sort();

    let mut ow_entries: Vec<String> = files
        .iter()
        .filter(|name| !name.contains('/') && name.to_lowercase().ends_with(".ow"))
        .cloned()
        .collect();
    ow_entries.sort();
    let mut present: Vec<&str> = Vec::new();
    for &(language, extensions) in LANGUAGE_ORDER {
        let has = files.iter().any(|name| {
            let lower = name.to_lowercase();
            extensions
                .iter()
                .any(|ext| lower.ends_with(&format!(".{ext}")))
        });
        if has {
            present.push(language);
        }
    }
    let name = target
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".to_string());

    if !ow_entries.is_empty() {
        let entry_name = ow_entries[0].clone();
        let entry = target.join(&entry_name);
        let entry_text = entry.display().to_string();
        return Ok(ProjectInfo {
            path: target.display().to_string(),
            name: name.clone(),
            kind: "app".to_string(),
            language: Some("OpenWork".to_string()),
            entry: Some(entry_text.clone()),
            output_path: entry_text,
            files,
            message: None,
        });
    }
    if present.is_empty() {
        return Err(
            "No OpenWork app or supported source files were found in this folder.".to_string(),
        );
    }
    let language = present[0].to_string();
    let safe = safe_file_name(&name);
    let hash = fnv_hash(&target.display().to_string());
    let build_dir = app_data.join("builds").join(format!("{safe}-{hash:08x}"));
    let _ = fs::create_dir_all(&build_dir);
    let output_path = build_dir.join(format!("{safe}.ow")).display().to_string();
    Ok(ProjectInfo {
        path: target.display().to_string(),
        name,
        kind: "project".to_string(),
        language: Some(language),
        entry: None,
        output_path,
        files,
        message: None,
    })
}

#[tauri::command]
async fn list_packages(app: AppHandle) -> Result<Vec<PackageInfo>, String> {
    let home = home_dir(&app);
    let installed_root = home.map(|dir| dir.join(".openwork").join("packages"));
    let repo = find_repo_root(&app);
    let mut packages: Vec<PackageInfo> = Vec::new();

    if let Some(ref repo_dir) = repo {
        let packages_dir = repo_dir.join("packages");
        if let Ok(reader) = fs::read_dir(&packages_dir) {
            for entry in reader.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let manifest = dir.join("package.toml");
                let Ok(text) = fs::read_to_string(&manifest) else {
                    continue;
                };
                let fields = parse_toml_fields(&text);
                let fallback = entry.file_name().to_string_lossy().into_owned();
                packages.push(package_from_fields(
                    Some(&dir),
                    &fallback,
                    &fields,
                    installed_root.as_deref(),
                ));
            }
        }
    }
    if packages.is_empty() {
        let catalog = [
            (
                "hello",
                "1.0.0",
                "Print a greeting from an OpenWork package.",
                "hello.ow",
            ),
            (
                "clock",
                "1.0.0",
                "Print the current date and time.",
                "clock.sh",
            ),
            (
                "json",
                "1.0.0",
                "Pretty-print a JSON file or stdin.",
                "json.sh",
            ),
            (
                "tree",
                "1.0.0",
                "Print the folder tree, skipping hidden folders.",
                "tree.sh",
            ),
        ];
        for (name, version, description, entry_file) in catalog {
            let mut fields: HashMap<String, String> = HashMap::new();
            fields.insert("name".to_string(), name.to_string());
            fields.insert("version".to_string(), version.to_string());
            fields.insert("description".to_string(), description.to_string());
            fields.insert("entry".to_string(), entry_file.to_string());
            fields.insert("language".to_string(), catalog_language(entry_file));
            packages.push(package_from_fields(
                None,
                name,
                &fields,
                installed_root.as_deref(),
            ));
        }
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packages)
}

#[tauri::command]
async fn list_projects(
    app: AppHandle,
    dir: String,
    projects_dir: String,
) -> Result<Vec<ProjectInfo>, String> {
    let trimmed = dir.trim();
    let root = if !trimmed.is_empty() {
        PathBuf::from(trimmed)
    } else if !projects_dir.trim().is_empty() {
        PathBuf::from(projects_dir.trim())
    } else if let Some(home) = home_dir(&app) {
        home
    } else {
        return Err("Choose a projects folder in Settings.".to_string());
    };
    if !root.is_dir() {
        return Err(format!("Not a folder: {}", root.display()));
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let reader = fs::read_dir(&root)
        .map_err(|error| format!("Could not read {}: {error}", root.display()))?;
    for entry in reader.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let is_ow = path.is_file()
            && path
                .extension()
                .map(|ext| ext.eq_ignore_ascii_case("ow"))
                .unwrap_or(false);
        if path.is_dir() || is_ow {
            candidates.push(path);
        }
    }
    candidates.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
    });
    let mut projects: Vec<ProjectInfo> = Vec::new();
    for path in candidates.into_iter().take(80) {
        if let Ok(info) = inspect_project(app.clone(), path.display().to_string()).await {
            projects.push(info);
        }
    }
    Ok(projects)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn run_ow(
    app: AppHandle,
    task_id: String,
    ow_path: String,
    command: String,
    args: Vec<String>,
    cwd: Option<String>,
    colors: bool,
    use_root: Option<bool>,
) -> Result<CommandResult, String> {
    let android = is_android();
    let wanted_root = use_root.unwrap_or(false) && android;
    let mut root = wanted_root;
    if wanted_root {
        if find_su().is_none() {
            emit_line(
                &app,
                &task_id,
                "stderr",
                "Root is not available; running ow without root.".to_string(),
            );
            root = false;
        } else if !ROOT_GRANTED.load(Ordering::SeqCst) {
            emit_line(
                &app,
                &task_id,
                "stderr",
                "Root access is not granted; running ow without root. Request root access first."
                    .to_string(),
            );
            root = false;
        }
    }
    let ow = resolve_ow(&app, &ow_path, android, root).ok_or_else(|| {
        "ow was not found. Install the CLI from Settings, or set the ow path in Settings."
            .to_string()
    })?;
    let mut full_args: Vec<String> = Vec::new();
    if !command.is_empty() {
        full_args.push(command);
    }
    full_args.extend(args);
    let cwd_path = cwd
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from);
    let cmd = build_command(&ow, &full_args, cwd_path.as_deref(), android, root, colors)?;
    stream_command(&app, &task_id, cmd)
}

#[tauri::command]
async fn run_shell(
    app: AppHandle,
    task_id: String,
    command: String,
    cwd: Option<String>,
    use_root: bool,
) -> Result<CommandResult, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Type a command to run.".to_string());
    }
    let android = is_android();
    let cwd_path = cwd
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            if android || is_flatpak() {
                home_dir(&app)
            } else {
                None
            }
        });
    let cmd = if use_root && android {
        let su = find_su().ok_or_else(|| {
            "Root is not available. Install Magisk or another su manager, or run the command without root.".to_string()
        })?;
        let status = request_root_inner();
        if !status.root {
            return Err(format!("Root access was not granted. {}", status.detail));
        }
        let mut line = String::new();
        if let Some(dir) = &cwd_path {
            line.push_str(&format!("cd {} && ", quote(&dir.to_string_lossy())));
        }
        line.push_str(&root_env_prefix());
        line.push_str(trimmed);
        let mut cmd = Command::new(su);
        cmd.arg("-c").arg(line);
        cmd.stdin(Stdio::null());
        cmd
    } else {
        shell_command(trimmed, cwd_path.as_deref())?
    };
    stream_command(&app, &task_id, cmd)
}

fn apt_packages(language: &str) -> Option<Vec<&'static str>> {
    let packages: Vec<&'static str> = match language {
        "python" => vec!["python3"],
        "javascript" => vec!["nodejs"],
        "typescript" => vec!["nodejs", "npm"],
        "ruby" => vec!["ruby"],
        "perl" => vec!["perl"],
        "php" => vec!["php-cli"],
        "java" => vec!["default-jdk-headless"],
        "csharp" => vec!["dotnet-sdk-8.0"],
        "go" => vec!["golang-go"],
        "c" => vec!["gcc"],
        "cpp" => vec!["g++"],
        "rust" => vec!["rustc", "cargo"],
        "lua" => vec!["lua5.4"],
        "r" => vec!["r-base-core"],
        "elixir" => vec!["elixir"],
        "shell" => vec!["bash"],
        _ => Vec::new(),
    };
    if packages.is_empty() {
        None
    } else {
        Some(packages)
    }
}

fn brew_formula(language: &str) -> Option<&'static str> {
    match language {
        "python" => Some("python"),
        "javascript" => Some("node"),
        "ruby" => Some("ruby"),
        "perl" => Some("perl"),
        "php" => Some("php"),
        "java" => Some("openjdk"),
        "kotlin" => Some("kotlin"),
        "csharp" => Some("dotnet"),
        "go" => Some("go"),
        "lua" => Some("lua"),
        "r" => Some("r"),
        "elixir" => Some("elixir"),
        _ => None,
    }
}

fn winget_id(language: &str) -> Option<&'static str> {
    match language {
        "python" => Some("Python.Python.3.12"),
        "javascript" => Some("OpenJS.NodeJS.LTS"),
        "typescript" => Some("OpenJS.NodeJS.LTS"),
        "ruby" => Some("RubyInstallerTeam.Ruby"),
        "perl" => Some("StrawberryPerl.StrawberryPerl"),
        "php" => Some("PHP.PHP"),
        "java" => Some("EclipseAdoptium.Temurin.21.JDK"),
        "csharp" => Some("Microsoft.DotNet.SDK.8"),
        "dart" => Some("Google.DartSDK"),
        "go" => Some("GoLang.Go"),
        "rust" => Some("Rustlang.Rustup"),
        "lua" => Some("Lua.Lua"),
        "r" => Some("RProject.R"),
        _ => None,
    }
}

fn runtime_spec(language: &str) -> Result<(String, Vec<String>), String> {
    let language = language.trim().to_lowercase();
    if cfg!(target_os = "windows") {
        let id = winget_id(&language).ok_or_else(|| {
            format!("Automatic install is not available for {language} on Windows.")
        })?;
        return Ok((
            "winget".to_string(),
            vec![
                "install".to_string(),
                "--id".to_string(),
                id.to_string(),
                "-e".to_string(),
                "--accept-source-agreements".to_string(),
                "--accept-package-agreements".to_string(),
            ],
        ));
    }
    if cfg!(target_os = "macos") {
        let formula = brew_formula(&language).ok_or_else(|| {
            format!("Automatic install is not available for {language} on macOS.")
        })?;
        let brew = find_in_path("brew")
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "brew".to_string());
        return Ok((brew, vec!["install".to_string(), formula.to_string()]));
    }
    let packages = apt_packages(&language).ok_or_else(|| {
        format!("Automatic install is not available for {language} on this system.")
    })?;
    if is_flatpak() {
        // Inside the Flatpak sandbox no system package can be installed. Run
        // the host package manager through flatpak-spawn, with the password
        // prompt handled by pkexec or sudo on the host.
        let install = format!(
            "env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends {}",
            packages.join(" ")
        );
        let script = format!(
            "if command -v pkexec >/dev/null 2>&1; then exec pkexec {install}; elif command -v sudo >/dev/null 2>&1; then exec sudo -n {install}; else echo 'No pkexec or sudo was found on the host. Install these tools on the host: apt-get install {}' >&2; exit 1; fi",
            packages.join(" ")
        );
        return Ok(("sh".to_string(), vec!["-c".to_string(), script]));
    }
    let mut args: Vec<String> = vec![
        "env".to_string(),
        "DEBIAN_FRONTEND=noninteractive".to_string(),
        "apt-get".to_string(),
        "install".to_string(),
        "-y".to_string(),
        "--no-install-recommends".to_string(),
    ];
    args.extend(packages.iter().map(|item| item.to_string()));
    if let Some(pkexec) = find_in_path("pkexec") {
        return Ok((pkexec.display().to_string(), args));
    }
    if find_in_path("sudo").is_some() {
        let mut sudo_args = vec!["-n".to_string()];
        sudo_args.extend(args);
        return Ok(("sudo".to_string(), sudo_args));
    }
    Err(format!(
        "No graphical or passwordless elevation tool was found. Install it manually: apt-get install {}",
        packages.join(" ")
    ))
}

#[tauri::command]
async fn run_install(
    app: AppHandle,
    task_id: String,
    component: String,
    default_language: String,
    colors: bool,
    language: Option<String>,
) -> Result<CommandResult, String> {
    let android = is_android();
    let root = check_root_inner().root;
    let default_language = language
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or(default_language);

    match component.as_str() {
        "cli" => {
            install_cli(&app, &task_id)?;
            Ok(CommandResult {
                code: 0,
                success: true,
            })
        }
        "runtime" => {
            if android {
                let packages = termux_packages(&default_language.trim().to_lowercase())
                    .ok_or_else(|| {
                        format!(
                            "Automatic install is not available for {default_language} on Android."
                        )
                    })?;
                let check = run_capture(
                    "sh",
                    &[
                        "-c".to_string(),
                        "if [ -x /data/data/com.termux/files/usr/bin/pkg ]; then echo termux; fi"
                            .to_string(),
                    ],
                    true,
                    root,
                );
                if root && check.unwrap_or_default().contains("termux") {
                    let prefix = "/data/data/com.termux/files/usr";
                    let home = "/data/data/com.termux/files/home";
                    let line = format!(
                        "export PREFIX=\"{prefix}\"; export HOME=\"{home}\"; export PATH=\"{prefix}/bin:$PATH\"; pkg install -y {}",
                        packages.join(" ")
                    );
                    let su = find_su().unwrap_or_else(|| PathBuf::from("su"));
                    let mut cmd = Command::new(su);
                    cmd.arg("-c").arg(line);
                    return stream_command(&app, &task_id, cmd);
                }
                return Err(format!(
                    "On Android, install these tools inside Termux: pkg install {}. OpenWork .ow apps run with the built-in CLI without extra tools.",
                    packages.join(" ")
                ));
            }
            let (program, args) = runtime_spec(&default_language)?;
            let cmd = build_command(&program, &args, None, android, root, colors)?;
            stream_command(&app, &task_id, cmd)
        }
        "framework" => {
            if resolve_ow(&app, "", android, root).is_none() {
                install_cli(&app, &task_id)?;
            }
            emit_line(
                &app,
                &task_id,
                "stdout",
                "The OpenWork framework is bundled with the ow binary. No compile step is needed."
                    .to_string(),
            );
            Ok(CommandResult {
                code: 0,
                success: true,
            })
        }
        other => Err(format!("Unknown component: {other}")),
    }
}

// ------------------------------------------------------------- OWSAP ------
// Quarantine instances. `ow ps` has no --json mode (only
// `ow inspect <id> --json` does), so listing runs `ow ps` first — which
// also recovers orphans, marking dead workers crashed — then enriches
// each row with `ow inspect <id> --json`. Without a usable CLI it reads
// the registry directly: $OW_HOME/instances/*.json, default
// ~/.openwork/instances (runner/src/owsap.rs, trust_home in trust.rs).
// Every id is validated before it reaches a process argument; commands
// are spawned with an argv array via build_command, never a shell line
// built from frontend input (the Flatpak host path quotes each arg).

const OWSAP_STATES: [&str; 7] = [
    "starting",
    "running",
    "suspended",
    "stopping",
    "crashed",
    "killed-limit",
    "exited",
];
const OWSAP_MAX_INSTANCES: usize = 200;
const OWSAP_LOG_TAIL_BYTES: usize = 64 * 1024;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct OwsapInstance {
    id: String,
    app: String,
    app_hash: String,
    pid: u32,
    state: String,
    started_unix: u64,
    exit_code: Option<i32>,
    sandbox: String,
    attempts: u32,
    detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwsapList {
    instances: Vec<OwsapInstance>,
    source: String,
    ow_available: bool,
    registry_path: String,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwsapLogs {
    id: String,
    text: String,
    truncated: bool,
}

/// Same shape the runner generates (`ow-<pid>-<nanos>`) and accepts in
/// valid_instance_id, with a length cap. Rejects path separators, `..`,
/// leading dashes and anything shell-shaped before it is used as an
/// argv element or a registry file name.
fn valid_owsap_id(id: &str) -> bool {
    id.len() > 3
        && id.len() <= 128
        && id.starts_with("ow-")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn owsap_sandbox(value: Option<&str>) -> String {
    match value {
        Some("strong") => "strong".to_string(),
        Some("brokered") => "brokered".to_string(),
        _ => "unknown".to_string(),
    }
}

fn parse_owsap_instance(value: &serde_json::Value) -> Option<OwsapInstance> {
    let id = value.get("id")?.as_str()?;
    if !valid_owsap_id(id) {
        return None;
    }
    let state = value.get("state")?.as_str()?;
    if !OWSAP_STATES.contains(&state) {
        return None;
    }
    let text = |key: &str| {
        value
            .get(key)
            .and_then(|item| item.as_str())
            .unwrap_or("")
            .chars()
            .take(4096)
            .collect::<String>()
    };
    Some(OwsapInstance {
        id: id.to_string(),
        app: text("app"),
        app_hash: text("app_hash"),
        pid: value
            .get("pid")
            .and_then(|item| item.as_u64())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32,
        state: state.to_string(),
        started_unix: value
            .get("started_unix")
            .and_then(|item| item.as_u64())
            .unwrap_or(0),
        exit_code: value
            .get("exit_code")
            .and_then(|item| item.as_i64())
            .map(|code| code.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
        sandbox: owsap_sandbox(value.get("sandbox").and_then(|item| item.as_str())),
        attempts: value
            .get("attempts")
            .and_then(|item| item.as_u64())
            .unwrap_or(1)
            .min(u64::from(u32::MAX)) as u32,
        detail: text("detail"),
    })
}

/// Parse `ow ps` rows: `INSTANCE STATE PID  APP [sandbox]`. The app path
/// may contain spaces; only the trailing bracketed level is stripped.
/// Header, "no OWSAP instances recorded" and orphan-recovery lines on
/// stderr never match the id/state/pid shape and are skipped.
fn parse_owsap_ps(text: &str) -> Vec<OwsapInstance> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(id), Some(state), Some(pid)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if !valid_owsap_id(id) || !OWSAP_STATES.contains(&state) {
            continue;
        }
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        let rest = parts.collect::<Vec<_>>().join(" ");
        let (app, sandbox) = match rest.rsplit_once(" [") {
            Some((app, level)) if level.ends_with(']') => (
                app.to_string(),
                owsap_sandbox(Some(&level[..level.len() - 1])),
            ),
            _ => (rest, "unknown".to_string()),
        };
        out.push(OwsapInstance {
            id: id.to_string(),
            app,
            app_hash: String::new(),
            pid,
            state: state.to_string(),
            started_unix: 0,
            exit_code: None,
            sandbox,
            attempts: 1,
            detail: String::new(),
        });
        if out.len() >= OWSAP_MAX_INSTANCES {
            break;
        }
    }
    out
}

fn owsap_registry_dir(app: &AppHandle) -> PathBuf {
    if let Ok(dir) = env::var("OW_HOME") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir).join("instances");
        }
    }
    match home_dir(app) {
        Some(home) => home.join(".openwork").join("instances"),
        None => PathBuf::from(".openwork").join("instances"),
    }
}

fn read_owsap_registry(dir: &Path) -> Vec<OwsapInstance> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|ext| ext != "json").unwrap_or(true) {
                continue;
            }
            // Only `<valid-id>.json` registry entries, never subfolders
            // (instance data/cwd live next to the .json files).
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !valid_owsap_id(&stem) {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(instance) = parse_owsap_instance(&value) {
                        if instance.id == stem {
                            out.push(instance);
                        }
                    }
                }
            }
            if out.len() >= OWSAP_MAX_INSTANCES {
                break;
            }
        }
    }
    sort_owsap(&mut out);
    out
}

fn sort_owsap(instances: &mut [OwsapInstance]) {
    // Active first, then newest; id breaks ties (ps-only rows have no
    // start time and keep a stable order).
    instances.sort_by(|a, b| {
        let active = |item: &OwsapInstance| {
            matches!(
                item.state.as_str(),
                "starting" | "running" | "suspended" | "stopping"
            )
        };
        active(b)
            .cmp(&active(a))
            .then(b.started_unix.cmp(&a.started_unix))
            .then(a.id.cmp(&b.id))
    });
}

/// Run one fixed ow subcommand and capture stdout/stderr separately
/// (orphan-recovery notes go to stderr and must not pollute JSON).
fn run_ow_capture(
    app: &AppHandle,
    ow_path: &str,
    args: &[&str],
) -> Result<(bool, String, String), String> {
    let android = is_android();
    let ow = resolve_ow(app, ow_path, android, false).ok_or_else(|| {
        "ow was not found. Install the CLI from Environment, or set the ow path in Settings."
            .to_string()
    })?;
    let argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut cmd = build_command(&ow, &argv, None, android, false, false)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = cmd
        .output()
        .map_err(|error| format!("could not run ow {}: {error}", args.join(" ")))?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

fn owsap_failure(stdout: &str, stderr: &str, fallback: &str) -> String {
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if detail.is_empty() {
        fallback.to_string()
    } else {
        detail.chars().take(2000).collect()
    }
}

fn owsap_list_inner(app: &AppHandle, ow_path: &str) -> OwsapList {
    let registry = owsap_registry_dir(app);
    let registry_path = registry.display().to_string();
    let mut message = None;
    // Preferred source: the CLI itself (host registry under Flatpak,
    // orphan recovery, inspect JSON). Fall back to the registry files
    // when ow is missing or too old to know `ps`.
    match run_ow_capture(app, ow_path, &["ps"]) {
        Ok((true, stdout, _stderr)) => {
            let mut instances = parse_owsap_ps(&stdout);
            for row in instances.iter_mut() {
                let id = row.id.clone();
                if let Ok((true, json, _)) =
                    run_ow_capture(app, ow_path, &["inspect", &id, "--json"])
                {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(json.trim()) {
                        if let Some(full) = parse_owsap_instance(&value) {
                            if full.id == row.id {
                                *row = full;
                            }
                        }
                    }
                }
            }
            sort_owsap(&mut instances);
            return OwsapList {
                instances,
                source: "ow".to_string(),
                ow_available: true,
                registry_path,
                message: None,
            };
        }
        Ok((false, stdout, stderr)) => {
            message = Some(owsap_failure(
                &stdout,
                &stderr,
                "ow ps failed; showing the registry on disk.",
            ));
        }
        Err(error) => {
            message = Some(error);
        }
    }
    let ow_available = resolve_ow(app, ow_path, is_android(), false).is_some();
    OwsapList {
        instances: read_owsap_registry(&registry),
        source: "registry".to_string(),
        ow_available,
        registry_path,
        message,
    }
}

#[tauri::command]
async fn owsap_list(app: AppHandle, ow_path: String) -> Result<OwsapList, String> {
    tauri::async_runtime::spawn_blocking(move || owsap_list_inner(&app, &ow_path))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn owsap_kill(app: AppHandle, ow_path: String, id: String) -> Result<String, String> {
    if !valid_owsap_id(&id) {
        return Err("Invalid OWSAP instance id.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (ok, stdout, stderr) = run_ow_capture(&app, &ow_path, &["kill", &id])?;
        if ok {
            let text = stdout.trim().to_string();
            Ok(if text.is_empty() {
                format!("stopped instance {id}")
            } else {
                text
            })
        } else {
            Err(owsap_failure(
                &stdout,
                &stderr,
                &format!("could not stop instance {id}"),
            ))
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

fn owsap_log_tail(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let mut start = text.len() - max_bytes;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    // Start at a line boundary when one is nearby.
    if let Some(newline) = text[start..].find('\n') {
        if newline < 512 {
            start += newline + 1;
        }
    }
    (text[start..].to_string(), true)
}

#[tauri::command]
async fn owsap_logs(app: AppHandle, ow_path: String, id: String) -> Result<OwsapLogs, String> {
    if !valid_owsap_id(&id) {
        return Err("Invalid OWSAP instance id.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (ok, stdout, stderr) = run_ow_capture(&app, &ow_path, &["logs", &id])?;
        if !ok {
            return Err(owsap_failure(
                &stdout,
                &stderr,
                &format!("no logs for instance `{id}`; try `ow ps`"),
            ));
        }
        let (text, truncated) = owsap_log_tail(&stdout, OWSAP_LOG_TAIL_BYTES);
        Ok(OwsapLogs {
            id: id.clone(),
            text,
            truncated,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwtooUnsupported {
    line: u64,
    what: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwtooMapping {
    source_line: u64,
    output_line: u64,
    construct: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwtooResult {
    language: String,
    coverage_percent: f64,
    total_lines: u64,
    translated_lines: u64,
    scaffolding_lines: u64,
    unsupported: Vec<OwtooUnsupported>,
    mappings: Vec<OwtooMapping>,
    fallback: String,
    output: String,
    blocked: bool,
}
const OWTOO_EXTS: &[&str] = &[
    "py", "js", "mjs", "go", "rb", "lua", "php", "java", "cs", "ts", "mts", "rs", "pl", "kt",
    "swift", "dart", "c", "h", "cpp", "cc", "cxx", "hpp", "r", "ex", "exs", "sh",
];
fn owtoo_translate_inner(
    app: &AppHandle,
    ow_path: &str,
    extension: &str,
    source: &str,
    allow_partial: bool,
) -> Result<OwtooResult, String> {
    if !OWTOO_EXTS.contains(&extension) {
        return Err("Unsupported OWToO language.".into());
    }
    if source.len() > 1024 * 1024 {
        return Err("Source is larger than 1 MiB.".into());
    }
    let dir = std::env::temp_dir().join(format!(
        "openwork-owtoo-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let input = dir.join(format!("input.{extension}"));
    let output_path = dir.join("output.ow");
    let result = (|| {
        fs::write(&input, source).map_err(|e| e.to_string())?;
        let input_s = input.to_string_lossy().into_owned();
        let output_s = output_path.to_string_lossy().into_owned();
        let mut args = vec![
            "translate",
            input_s.as_str(),
            "--json",
            "-o",
            output_s.as_str(),
        ];
        if allow_partial {
            args.push("--allow-partial");
        }
        let (ok, _stdout, stderr) = run_ow_capture(app, ow_path, &args)?;
        let json_start = stderr
            .find('{')
            .ok_or_else(|| owsap_failure("", &stderr, "ow translate produced no report"))?;
        let value: serde_json::Value = serde_json::from_str(stderr[json_start..].trim())
            .map_err(|e| format!("invalid ow translate report: {e}"))?;
        let output = fs::read_to_string(&output_path).unwrap_or_default();
        Ok(OwtooResult {
            language: value["language"].as_str().unwrap_or_default().to_string(),
            coverage_percent: value["coverage_percent"].as_f64().unwrap_or(0.0),
            total_lines: value["total_lines"].as_u64().unwrap_or(0),
            translated_lines: value["translated_lines"].as_u64().unwrap_or(0),
            scaffolding_lines: value["scaffolding_lines"].as_u64().unwrap_or(0),
            unsupported: value["unsupported"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|v| OwtooUnsupported {
                            line: v["line"].as_u64().unwrap_or(0),
                            what: v["what"].as_str().unwrap_or_default().to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            mappings: value["mappings"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .take(500)
                        .map(|v| OwtooMapping {
                            source_line: v["source_line"].as_u64().unwrap_or(0),
                            output_line: v["output_line"].as_u64().unwrap_or(0),
                            construct: v["construct"].as_str().unwrap_or_default().to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            fallback: value["fallback"].as_str().unwrap_or_default().to_string(),
            output,
            blocked: !ok,
        })
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}
#[tauri::command]
async fn owtoo_translate(
    app: AppHandle,
    ow_path: String,
    extension: String,
    source: String,
    allow_partial: bool,
) -> Result<OwtooResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        owtoo_translate_inner(&app, &ow_path, &extension, &source, allow_partial)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn owtoo_save(path: String, content: String) -> Result<String, String> {
    if !path.ends_with(".ow") {
        return Err("Save path must end in .ow".into());
    }
    if content.len() > 2 * 1024 * 1024 {
        return Err("Output is larger than 2 MiB.".into());
    }
    let target = std::path::Path::new(&path);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    fs::write(target, content).map_err(|e| e.to_string())?;
    Ok(path)
}
#[tauri::command]
async fn owtoo_run_quarantine(
    app: AppHandle,
    ow_path: String,
    path: String,
) -> Result<String, String> {
    if !path.ends_with(".ow") {
        return Err("Only .ow files run in quarantine.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (ok, stdout, stderr) = run_ow_capture(
            &app,
            &ow_path,
            &["run", "--quarantine", "--timeout", "30", &path],
        )?;
        let text = format!("{stdout}{stderr}");
        if ok {
            Ok(text)
        } else {
            Err(if text.trim().is_empty() {
                "quarantine run failed".into()
            } else {
                text
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if is_android() {
                if let Ok(base) = app.path().app_data_dir() {
                    let home = base.join("home");
                    let _ = fs::create_dir_all(&home);
                    std::env::set_var("HOME", &home);
                }
                if let Ok(cache) = app.path().app_cache_dir() {
                    let temp = cache.join("tmp");
                    let _ = fs::create_dir_all(&temp);
                    std::env::set_var("TMPDIR", &temp);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            check_root,
            request_root,
            load_state,
            save_state,
            system_status,
            list_dirs,
            inspect_project,
            list_projects,
            list_packages,
            run_ow,
            run_shell,
            run_install,
            check_updates,
            install_update,
            owsap_list,
            owsap_kill,
            owsap_logs,
            owtoo_translate,
            owtoo_save,
            owtoo_run_quarantine
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenWork Launcher");
}

#[cfg(test)]
mod tests {
    use super::{
        detect_flatpak, executable_file, find_su_in, flatpak_spawn_args, install_kind_for,
        owsap_log_tail, package_from_fields, parse_owsap_instance, parse_owsap_ps,
        parse_release_json, parse_root_identity, parse_toml_fields, parse_version, quote,
        root_detail_for, root_probe_inner, root_shell_line, select_app_asset, shell_line,
        split_list, update_status_from_release, update_status_managed, updates_disabled_value,
        valid_owsap_id, version_from_ow_output, version_is_newer, ReleaseAsset,
    };
    use std::collections::HashMap;
    use std::path::Path;

    #[test]
    fn root_identity_parsing_accepts_only_uid_zero() {
        assert_eq!(
            parse_root_identity(true, "uid=0(root) gid=0(root) groups=0(root)\n"),
            "granted"
        );
        assert_eq!(parse_root_identity(true, "uid=2000(shell)"), "denied");
        assert_eq!(parse_root_identity(false, "uid=0(root)"), "denied");
        assert_eq!(parse_root_identity(false, "permission denied"), "denied");
    }

    #[test]
    fn root_probe_without_su_falls_back_to_not_installed() {
        let status = root_probe_inner(true, None, false);
        assert!(status.android);
        assert!(!status.root);
        assert_eq!(status.state, "not-installed");
        assert!(status.detail.contains("works without root"));
        let desktop = root_probe_inner(false, None, false);
        assert!(!desktop.android);
        assert!(desktop.root);
        assert_eq!(desktop.state, "not-needed");
    }

    #[test]
    fn root_probe_sees_available_su_without_prompting() {
        let directory =
            std::env::temp_dir().join(format!("openwork-launcher-su-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let fake_su = directory.join("su");
        std::fs::write(&fake_su, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_su, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(find_su_in(std::slice::from_ref(&fake_su)).is_none());
            std::fs::set_permissions(&fake_su, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            find_su_in(std::slice::from_ref(&fake_su)),
            Some(fake_su.clone())
        );
        let status = root_probe_inner(true, Some(fake_su), false);
        assert_eq!(status.state, "available");
        assert!(!status.root);
        assert!(status.detail.contains("Request root access"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn shell_quoting_handles_spaces_and_quotes() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("it's here"), "'it'\\''s here'");
        let args = vec!["run".to_string(), "my app.ow".to_string()];
        assert_eq!(
            shell_line("ow", &args, Some(Path::new("/tmp/my dir")), false),
            "cd '/tmp/my dir' && NO_COLOR=1 'ow' 'run' 'my app.ow'"
        );
        assert!(shell_line("ow", &args, None, true).starts_with("CLICOLOR_FORCE=1 'ow'"));
    }

    #[test]
    fn root_shell_line_includes_termux_path_and_quotes_command() {
        let args = vec!["echo".to_string(), "a 'b'".to_string()];
        let line = root_shell_line("/system/bin/ow", &args, None, false);
        assert!(line.contains("export PATH=\"/data/data/com.termux/files/usr/bin:$PATH\";"));
        assert!(line.ends_with(&format!(
            "NO_COLOR=1 {} 'echo' {}",
            quote("/system/bin/ow"),
            quote("a 'b'")
        )));
        assert!(root_detail_for("denied", None).contains("works without root"));
    }

    #[test]
    fn path_lookup_requires_an_executable_file() {
        let directory = std::env::temp_dir().join(format!(
            "openwork-launcher-path-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("ow");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!executable_file(&file));
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(executable_file(&file));
        }
        #[cfg(not(unix))]
        {
            assert!(executable_file(&file));
        }
        assert!(!executable_file(&directory));
        let _ = std::fs::remove_dir_all(&directory);
    }
    #[test]
    fn version_comparison_handles_tags_and_prereleases() {
        assert_eq!(parse_version("v0.0.3"), Some((0, 0, 3)));
        assert_eq!(parse_version("1.2.10"), Some((1, 2, 10)));
        assert_eq!(parse_version("not-a-version"), None);
        assert!(version_is_newer("0.0.3", "0.0.2"));
        assert!(version_is_newer("1.0.0", "0.9.9"));
        assert!(!version_is_newer("0.0.3", "0.0.3"));
        assert!(!version_is_newer("0.0.2", "0.0.3"));
        assert_eq!(
            version_from_ow_output("ow 0.0.2 (build 1)\n"),
            Some("0.0.2".to_string())
        );
    }

    #[test]
    fn release_assets_match_the_install_format() {
        let assets = vec![
            ReleaseAsset {
                name: "openwork-launcher-0.0.3-universal-release.apk".to_string(),
                url: "https://example/apk".to_string(),
                size: 10,
            },
            ReleaseAsset {
                name: "openwork-launcher-0.0.3-aarch64-release.apk".to_string(),
                url: "https://example/arm".to_string(),
                size: 10,
            },
            ReleaseAsset {
                name: "OpenWork.Launcher_0.0.3_amd64.deb".to_string(),
                url: "https://example/deb".to_string(),
                size: 10,
            },
            ReleaseAsset {
                name: "OpenWork.Launcher_0.0.3_amd64.AppImage".to_string(),
                url: "https://example/appimage".to_string(),
                size: 10,
            },
            ReleaseAsset {
                name: "OpenWork.Launcher_0.0.3_x64-setup.exe".to_string(),
                url: "https://example/exe".to_string(),
                size: 10,
            },
            ReleaseAsset {
                name: "OpenWork.Launcher_0.0.3_aarch64.dmg".to_string(),
                url: "https://example/dmg".to_string(),
                size: 10,
            },
        ];
        assert_eq!(
            select_app_asset(&assets, "apk").map(|asset| asset.url.as_str()),
            Some("https://example/apk")
        );
        assert_eq!(
            select_app_asset(&assets, "deb").map(|asset| asset.url.as_str()),
            Some("https://example/deb")
        );
        assert_eq!(
            select_app_asset(&assets, "appimage").map(|asset| asset.url.as_str()),
            Some("https://example/appimage")
        );
        assert_eq!(
            select_app_asset(&assets, "windows").map(|asset| asset.url.as_str()),
            Some("https://example/exe")
        );
        assert_eq!(
            select_app_asset(&assets, "dmg").map(|asset| asset.url.as_str()),
            Some("https://example/dmg")
        );
        assert!(select_app_asset(&assets, "binary").is_none());
        assert!(select_app_asset(&assets, "flatpak").is_none());
        assert_eq!(
            install_kind_for(
                false,
                false,
                false,
                false,
                true,
                false,
                true,
                "/opt/OpenWork.AppImage"
            ),
            "appimage"
        );
        assert_eq!(
            install_kind_for(
                false,
                false,
                false,
                false,
                true,
                false,
                false,
                "/usr/bin/openwork-launcher"
            ),
            "deb"
        );
        assert_eq!(
            install_kind_for(
                false,
                false,
                false,
                false,
                true,
                true,
                false,
                "/app/bin/openwork-launcher"
            ),
            "flatpak"
        );
        assert_eq!(
            install_kind_for(
                true,
                false,
                false,
                false,
                false,
                false,
                false,
                "/data/app/lib.so"
            ),
            "apk"
        );
        assert_eq!(
            install_kind_for(
                true,
                true,
                false,
                false,
                false,
                false,
                false,
                "/data/app/lib.so"
            ),
            "fdroid"
        );
    }

    #[test]
    fn fdroid_never_updates_itself_and_bundles_the_cli() {
        let release = super::LatestRelease {
            tag: "v0.0.4".to_string(),
            version: "0.0.4".to_string(),
            html_url: "https://github.com/ciao22king/OpenWork/releases/tag/v0.0.4".to_string(),
            published_at: "2026-12-20T10:00:00Z".to_string(),
            body: String::new(),
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: "ow-android-aarch64".to_string(),
                    url: "https://example/ow".to_string(),
                    size: 10,
                },
                ReleaseAsset {
                    name: "openwork-launcher-0.0.4-universal-release.apk".to_string(),
                    url: "https://example/apk".to_string(),
                    size: 10,
                },
            ],
        };
        let status = update_status_from_release(
            Some(&release),
            "0.0.3",
            Some("0.0.3"),
            "fdroid",
            Some("ow-android-aarch64"),
        );
        assert!(!status.app_update_available);
        assert!(!status.cli_update_available);
        assert!(!status.available);
        assert!(status.asset_url.is_none());
        assert!(status.cli_asset_url.is_none());
        assert!(status.message.contains("F-Droid"));
        assert_eq!(
            status.action_hint,
            "OpenWork Launcher is updated by F-Droid. The ow CLI and the framework are bundled in the app and update together with it."
        );
        assert!(!super::is_fdroid());
        let current = update_status_from_release(
            Some(&release),
            "0.0.4",
            Some("0.0.4"),
            "fdroid",
            Some("ow-android-aarch64"),
        );
        assert!(!current.available);
        assert!(current.message.contains("update together from F-Droid"));
    }

    #[test]
    fn package_metadata_defaults_and_lists_are_parsed() {
        assert_eq!(
            split_list("games, puzzle, , cli "),
            vec!["games", "puzzle", "cli"]
        );
        assert!(split_list("").is_empty());
        let text = "name = \"maze\"\nversion = \"1.0.0\"\ndescription = \"Solve a maze.\"\nauthor = \"OpenWork\"\nentry = \"maze.py\"\nlicense = \"Apache-2.0\"\ncategory = \"Games\"\nkind = \"cli\"\ntags = \"games, python\"\nfiles = \"maze.py,README.md\"";
        let fields = parse_toml_fields(text);
        let package = package_from_fields(None, "maze", &fields, None);
        assert_eq!(package.name, "maze");
        assert_eq!(package.language, "Python");
        assert_eq!(package.category, "Games");
        assert_eq!(package.tags, vec!["games", "python"]);
        assert_eq!(package.files, vec!["maze.py", "README.md"]);
        assert_eq!(package.license, "Apache-2.0");
        assert_eq!(package.display_name, "maze");
        assert_eq!(package.package_type, "cli");
        assert!(!package.installed);

        let minimal: HashMap<String, String> = [("entry".to_string(), "hello.ow".to_string())]
            .into_iter()
            .collect();
        let fallback = package_from_fields(None, "hello", &minimal, None);
        assert_eq!(fallback.category, "Utilities");
        assert_eq!(fallback.kind, "cli");
        assert_eq!(fallback.author, "OpenWork");
        assert_eq!(fallback.files, vec!["hello.ow"]);
    }

    #[test]
    fn flatpak_is_detected_from_the_info_file_or_the_app_id() {
        assert!(detect_flatpak(true, None));
        assert!(detect_flatpak(false, Some("io.github.ciao22king.OpenWork")));
        assert!(detect_flatpak(true, Some("")));
        assert!(!detect_flatpak(false, None));
        assert!(!detect_flatpak(false, Some("")));
        assert!(!detect_flatpak(false, Some("   ")));
    }

    #[test]
    fn flatpak_spawn_arguments_run_on_the_host_with_directory_and_colors() {
        let args = vec!["run".to_string(), "my app.ow".to_string()];
        assert_eq!(
            flatpak_spawn_args("ow", &args, Some(Path::new("/home/user/My App")), false),
            vec![
                "--host",
                "--directory=/home/user/My App",
                "--env=NO_COLOR=1",
                "--unset-env=CLICOLOR_FORCE",
                "ow",
                "run",
                "my app.ow"
            ]
        );
        assert_eq!(
            flatpak_spawn_args("ow", &["--version".to_string()], None, true),
            vec![
                "--host",
                "--unset-env=NO_COLOR",
                "--env=CLICOLOR_FORCE=1",
                "ow",
                "--version"
            ]
        );
    }

    #[test]
    fn flatpak_never_updates_itself_but_updates_the_cli() {
        let release = super::LatestRelease {
            tag: "v0.0.4".to_string(),
            version: "0.0.4".to_string(),
            html_url: "https://github.com/ciao22king/OpenWork/releases/tag/v0.0.4".to_string(),
            published_at: "2026-12-20T10:00:00Z".to_string(),
            body: String::new(),
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: "ow-linux-x64".to_string(),
                    url: "https://example/ow".to_string(),
                    size: 10,
                },
                ReleaseAsset {
                    name: "OpenWork.Launcher_0.0.4_amd64.deb".to_string(),
                    url: "https://example/deb".to_string(),
                    size: 10,
                },
            ],
        };
        let app_only = update_status_from_release(
            Some(&release),
            "0.0.3",
            Some("0.0.4"),
            "flatpak",
            Some("ow-linux-x64"),
        );
        assert!(!app_only.app_update_available);
        assert!(!app_only.cli_update_available);
        assert!(!app_only.available);
        assert!(app_only.message.contains("Flathub"));
        assert!(app_only.asset_url.is_none());
        let both = update_status_from_release(
            Some(&release),
            "0.0.3",
            Some("0.0.3"),
            "flatpak",
            Some("ow-linux-x64"),
        );
        assert!(!both.app_update_available);
        assert!(both.cli_update_available);
        assert!(both.available);
        assert_eq!(both.cli_asset_url.as_deref(), Some("https://example/ow"));
        assert_eq!(
            both.action_hint,
            "OpenWork Launcher is updated by Flathub. The ow CLI and the bundled framework are updated from here."
        );
    }

    #[test]
    fn update_status_compares_app_and_cli_versions() {
        let value: serde_json::Value = serde_json::from_str(
            r#"{
              "tag_name": "v0.0.3",
              "html_url": "https://github.com/ciao22king/OpenWork/releases/tag/v0.0.3",
              "published_at": "2026-12-19T10:00:00Z",
              "body": "Fixes",
              "prerelease": false,
              "assets": [
                {"name": "openwork-launcher-0.0.3-universal-release.apk", "browser_download_url": "https://example/apk", "size": 123},
                {"name": "ow-android-aarch64", "browser_download_url": "https://example/ow", "size": 456}
              ]
            }"#,
        )
        .unwrap();
        let release = parse_release_json(&value).unwrap();
        let status = update_status_from_release(
            Some(&release),
            "0.0.2",
            Some("0.0.2"),
            "apk",
            Some("ow-android-aarch64"),
        );
        assert!(status.available);
        assert!(status.app_update_available);
        assert!(status.cli_update_available);
        assert_eq!(status.latest_version.as_deref(), Some("0.0.3"));
        assert_eq!(
            status.asset_name.as_deref(),
            Some("openwork-launcher-0.0.3-universal-release.apk")
        );
        assert_eq!(status.cli_asset_url.as_deref(), Some("https://example/ow"));
        let current = update_status_from_release(
            Some(&release),
            "0.0.3",
            Some("0.0.3"),
            "apk",
            Some("ow-android-aarch64"),
        );
        assert!(!current.available);
        assert!(!current.app_update_available);
        assert!(current.message.contains("up to date"));
        let old_cli = update_status_from_release(
            Some(&release),
            "0.0.3",
            Some("0.0.2"),
            "apk",
            Some("ow-android-aarch64"),
        );
        assert!(old_cli.available);
        assert!(!old_cli.app_update_available);
        assert!(old_cli.cli_update_available);
        let linux = update_status_from_release(
            Some(&release),
            "0.0.2",
            Some("0.0.2"),
            "deb",
            Some("ow-linux-x64"),
        );
        assert!(!linux.app_update_available);
        assert!(linux.message.contains("no installer"));
    }
    #[test]
    fn disable_updates_env_and_managed_status() {
        assert!(updates_disabled_value(Some("1")));
        assert!(updates_disabled_value(Some(" true ")));
        assert!(updates_disabled_value(Some("YES")));
        assert!(!updates_disabled_value(Some("0")));
        assert!(!updates_disabled_value(Some("")));
        assert!(!updates_disabled_value(None));
        let status = update_status_managed("0.0.5", Some("0.0.5"), "deb");
        assert!(status.updates_disabled);
        assert!(!status.available);
        assert!(!status.app_update_available);
        assert!(!status.cli_update_available);
        assert!(status.latest_version.is_none());
        assert!(status.message.contains("package manager"));
        assert!(status.error.is_none());
    }

    #[test]
    fn owsap_ids_are_validated_before_any_command() {
        assert!(valid_owsap_id("ow-4211-902104337"));
        assert!(valid_owsap_id("ow-a_b-1"));
        for bad in [
            "",
            "ow-",
            "../ow-1",
            "ow-../secret",
            "ow-1; rm -rf /",
            "ow-1 $(id)",
            "--help",
            "ow-1.json",
            "OW-1-2",
        ] {
            assert!(!valid_owsap_id(bad), "{bad}");
        }
        assert!(!valid_owsap_id(&format!("ow-{}", "a".repeat(200))));
    }

    #[test]
    fn owsap_ps_rows_parse_with_spaces_in_app_paths() {
        let text = "ow: recovered 1 orphaned instance(s) (marked crashed)\n\
                    INSTANCE STATE PID  APP\n\
                    ow-4211-902 running 4211  /home/demo/My Apps/hello.ow [strong]\n\
                    ow-3980-551 exited 0  /home/demo/untrusted.ow [brokered]\n\
                    ow-bad running notapid  /x.ow [strong]\n";
        let rows = parse_owsap_ps(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].app, "/home/demo/My Apps/hello.ow");
        assert_eq!(rows[0].sandbox, "strong");
        assert_eq!(rows[0].pid, 4211);
        assert_eq!(rows[1].state, "exited");
        assert!(parse_owsap_ps("no OWSAP instances recorded\n").is_empty());
    }

    #[test]
    fn owsap_registry_json_is_checked_field_by_field() {
        let value: serde_json::Value = serde_json::from_str(
            r#"{"id":"ow-1-2","app":"/a/b.ow","app_hash":"fnv1a:00:3","pid":42,
                "state":"killed-limit","started_unix":1700000000,"exit_code":null,
                "sandbox":"brokered","attempts":2,"detail":"output cap"}"#,
        )
        .unwrap();
        let item = parse_owsap_instance(&value).unwrap();
        assert_eq!(item.state, "killed-limit");
        assert_eq!(item.sandbox, "brokered");
        assert_eq!(item.attempts, 2);
        assert_eq!(item.exit_code, None);
        let bad_state: serde_json::Value =
            serde_json::from_str(r#"{"id":"ow-1-2","app":"/a.ow","state":"pwned"}"#).unwrap();
        assert!(parse_owsap_instance(&bad_state).is_none());
        let bad_id: serde_json::Value =
            serde_json::from_str(r#"{"id":"../../etc","app":"/a.ow","state":"running"}"#).unwrap();
        assert!(parse_owsap_instance(&bad_id).is_none());
    }

    #[test]
    fn owsap_logs_are_tailed_on_a_char_boundary() {
        let text = "à".repeat(100);
        let (tail, truncated) = owsap_log_tail(&text, 51);
        assert!(truncated);
        assert!(tail.len() <= 51);
        let (whole, truncated) = owsap_log_tail("short\n", 51);
        assert!(!truncated);
        assert_eq!(whole, "short\n");
    }
}
