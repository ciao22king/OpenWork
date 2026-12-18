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
}

fn is_android() -> bool {
    cfg!(target_os = "android")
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

fn shell_command(command: &str, cwd: Option<&Path>) -> Command {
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
    cmd
}

fn build_command(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    android: bool,
    root: bool,
    colors: bool,
) -> Result<Command, String> {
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

fn resolve_ow(app: &AppHandle, configured: &str, android: bool, root: bool) -> Option<String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = Path::new(configured);
        if path.is_file() {
            return Some(configured.to_string());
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
                let name = fields
                    .get("name")
                    .cloned()
                    .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
                let entry_file = fields.get("entry").cloned().unwrap_or_default();
                let installed_path = installed_root
                    .as_ref()
                    .map(|root| root.join(&name))
                    .filter(|path| path.join("package.toml").is_file());
                packages.push(PackageInfo {
                    language: language_from_entry(&entry_file),
                    version: fields.get("version").cloned().unwrap_or_default(),
                    description: fields.get("description").cloned().unwrap_or_default(),
                    source_path: Some(dir.display().to_string()),
                    installed: installed_path.is_some(),
                    installed_path: installed_path.map(|path| path.display().to_string()),
                    name,
                });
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
            let installed_path = installed_root
                .as_ref()
                .map(|root| root.join(name))
                .filter(|path| path.join("package.toml").is_file());
            packages.push(PackageInfo {
                name: name.to_string(),
                version: version.to_string(),
                description: description.to_string(),
                language: catalog_language(entry_file),
                source_path: None,
                installed: installed_path.is_some(),
                installed_path: installed_path.map(|path| path.display().to_string()),
            });
        }
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packages)
}

#[tauri::command]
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
        .or_else(|| if android { home_dir(&app) } else { None });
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
        shell_command(trimmed, cwd_path.as_deref())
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
) -> Result<CommandResult, String> {
    let android = is_android();
    let root = check_root_inner().root;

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
            list_packages,
            run_ow,
            run_shell,
            run_install
        ])
        .run(tauri::generate_context!())
        .expect("error while running OpenWork Launcher");
}

#[cfg(test)]
mod tests {
    use super::{
        executable_file, find_su_in, parse_root_identity, quote, root_detail_for, root_probe_inner,
        root_shell_line, shell_line,
    };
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
            assert!(find_su_in(&[fake_su.clone()]).is_none());
            std::fs::set_permissions(&fake_su, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find_su_in(&[fake_su.clone()]), Some(fake_su.clone()));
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
}
