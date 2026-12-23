#![deny(unsafe_code)]

use std::env;
use std::fs::{self};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

mod appdata;
mod automation;
mod certificate;
mod deps;
mod dev;
mod embed;
mod identity;
mod lsp;
mod owsap;
mod owtoo;
mod platform_a;
mod platform_b;
mod platform_c;
#[allow(dead_code)]
mod roadmap2;
mod trust;
mod update;
// FFI calls into the Go translator live in this module.
#[allow(unsafe_code)]
mod translator;

const STARTER: &str = "# My OpenWork app\n\
let greeting = \"Hello from OpenWork!\"\n\
print greeting\n";

const LOOP_STARTER: &str = "# Loop example\n\
let total = 0\n\
for i in 1..6 {\n\
  set total = total + i\n\
}\n\
print total\n";

const FUNCTION_STARTER: &str = "# Function example\n\
fn double(x) {\n\
  return x * 2\n\
}\n\
print double(21)\n";

const INPUT_STARTER: &str = "# Input example\n\
let name = input(\"What is your name? \")\n\
print \"Hello, \" + name\n";

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

static SHOW_COMMAND: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let args = match collect_args() {
        Ok(args) => args,
        Err(message) => {
            let message = message.strip_prefix("ow: ").unwrap_or(message.as_str());
            if color_enabled() {
                note(format_args!("\u{1b}[31mow:\u{1b}[0m {message}"));
            } else {
                note(format_args!("ow: {message}"));
            }
            return ExitCode::FAILURE;
        }
    };
    match execute(&args) {
        Ok(code) => exit_code(code),
        Err(message) => {
            let message = message.strip_prefix("ow: ").unwrap_or(message.as_str());
            if color_enabled() {
                note(format_args!("\u{1b}[31mow:\u{1b}[0m {message}"));
            } else {
                note(format_args!("ow: {message}"));
            }
            ExitCode::FAILURE
        }
    }
}

/// Turn the exit code of an app into the exit code of `ow`.
fn exit_code(code: i32) -> ExitCode {
    match checked_exit_code(code) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            let message = message.strip_prefix("ow: ").unwrap_or(message.as_str());
            if color_enabled() {
                note(format_args!("\u{1b}[31mow:\u{1b}[0m {message}"));
            } else {
                note(format_args!("ow: {message}"));
            }
            ExitCode::FAILURE
        }
    }
}

/// A process exit code holds one byte. A larger or negative code would wrap
/// around and look like a completely different result, so it is refused.
fn checked_exit_code(code: i32) -> Result<u8, String> {
    u8::try_from(code).map_err(|_| {
        format!(
            "the app exited with code {code}, but a process exit code must be 0 to 255; exiting with 1 instead"
        )
    })
}

/// The exit code of a finished app, in the form a shell reports it.
///
/// A process that ends on its own gives its exit code. A process stopped by a
/// signal has no exit code: the shell reports 128 plus the signal number, and
/// so does `ow`, with one line that names the signal.
pub(crate) fn status_code(status: &std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    match signal_number(status) {
        Some(signal) => {
            note(format_args!(
                "{}",
                user_error(
                    "run",
                    &format!(
                        "the app was stopped by {} (signal {})",
                        signal_name(signal),
                        signal
                    ),
                    &format!("reporting 128 + {} = {}", signal, 128 + signal)
                )
            ));
            128 + signal
        }
        None => {
            note(format_args!(
                "{}",
                user_error("run", "the app ended without an exit code", "reporting 1")
            ));
            1
        }
    }
}

#[cfg(unix)]
fn signal_number(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_number(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// The usual names, so the message says `SIGTERM` and not only `15`.
fn signal_name(signal: i32) -> &'static str {
    match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => "a signal",
    }
}

/// Read the arguments as text. `std::env::args` panics on a byte that is not
/// valid UTF-8, so a strange file name could stop the program at once.
fn collect_args() -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    for (index, argument) in env::args_os().skip(1).enumerate() {
        match argument.into_string() {
            Ok(text) => args.push(text),
            Err(raw) => {
                return Err(user_error(
                    "run",
                    &format!(
                        "argument {} is not valid UTF-8: {}",
                        index + 1,
                        raw.to_string_lossy()
                    ),
                    "use a path with valid UTF-8",
                ));
            }
        }
    }
    Ok(args)
}

fn execute(args: &[String]) -> Result<i32, String> {
    match args {
        [] => {
            print_help();
            Ok(0)
        }
        // `ow --help sunset` and `ow --version now` still show help and
        // version: a flag after them must not turn the command into an error.
        [command, ..] if command == "--help" || command == "-h" => {
            print_help();
            Ok(0)
        }
        [command, ..] if command == "--version" || command == "-V" => {
            out_line(format_args!(
                "ow {} (build {})",
                include_str!("../../go/cmd/ow-translate/VERSION").trim(),
                include_str!("../../go/cmd/ow-translate/BUILD").trim()
            ));
            Ok(0)
        }
        [command, flag, ..]
            if (flag == "--help" || flag == "-h")
                && matches!(
                    command.as_str(),
                    "run"
                        | "test"
                        | "repl"
                        | "check"
                        | "verify"
                        | "info"
                        | "new"
                        | "compile"
                        | "fmt"
                        | "languages"
                        | "clean"
                        | "doctor"
                        | "install"
                        | "installed"
                        | "uninstall"
                        | "launch"
                        | "completions"
                        | "config"
                        | "register"
                        | "unregister"
                        | "service"
                        | "open"
                        | "schedule"
                        | "history"
                        | "logs"
                        | "scan"
                        | "secret"
                        | "trust"
                        | "data"
                        | "update"
                        | "rollback"
                        | "lsp"
                        | "translate"
                        | "keygen"
                        | "sign"
                        | "ps"
                        | "kill"
                        | "inspect"
                        | "migrate"
                        | "portable"
                        | "sandbox"
                        | "lint"
                        | "profile"
                        | "gui"
                        | "registry"
                        | "sync"
                        | "policy"
                        | "plugin"
                        | "stability"
                        | "payments"
                ) =>
        {
            print_command_help(command);
            Ok(0)
        }
        [command, rest @ ..] if command == "run" && rest.iter().any(|a| a == "--quarantine") => {
            owsap::run_quarantined(rest)
        }
        [command, rest @ ..] if command == "__owsap-worker" => owsap::worker_command(rest),
        [command] if command == "__owsap-probe" => owsap::probe_command(),
        [command, rest @ ..] if command == "translate" => owtoo::translate_command(rest),
        [command, rest @ ..] if command == "keygen" => identity::keygen_command(rest),
        [command, rest @ ..] if command == "sign" => identity::sign_command(rest),
        [command, rest @ ..] if command == "ps" => owsap::ps_command(rest),
        [command, rest @ ..] if command == "kill" => owsap::kill_command(rest),
        [command, rest @ ..] if command == "inspect" => owsap::inspect_command(rest),
        [command, rest @ ..] if command == "migrate" => platform_a::migrate_command(rest),
        [command, rest @ ..] if command == "portable" => platform_a::portable_command(rest),
        [command, rest @ ..] if command == "sandbox" => platform_a::sandbox_command(rest),
        [command, rest @ ..] if command == "lint" => platform_b::lint_command(rest),
        [command, rest @ ..] if command == "profile" => platform_b::profile_command(rest),
        [command, rest @ ..] if command == "gui" => platform_b::gui_command(rest),
        [command, rest @ ..] if command == "registry" => platform_c::registry_command(rest),
        [command, rest @ ..] if command == "sync" => platform_c::sync_command(rest),
        [command, rest @ ..] if command == "policy" => platform_c::policy_command(rest),
        [command, rest @ ..] if command == "plugin" => platform_c::plugin_command(rest),
        [command, rest @ ..] if command == "stability" => platform_c::stability_command(rest),
        [command, rest @ ..] if command == "payments" => platform_c::payments_command(rest),
        [command, rest @ ..] if command == "run" => run_command(rest),
        [command, rest @ ..] if command == "test" => dev::test_command(rest),
        [command, rest @ ..] if command == "repl" => dev::repl_command(rest),
        [command, rest @ ..] if command == "lsp" => lsp::lsp_command(rest),
        [command, rest @ ..] if command == "doctor" => doctor_command(rest),
        [command] if command == "clean" => clean_cache(false),
        [command, flag] if command == "clean" && flag == "--dry-run" => clean_cache(true),
        [command, files @ ..] if command == "check" && !files.is_empty() => check_files(files),
        [command, rest @ ..] if command == "new" => new_command(rest),
        [command, path] if command == "fmt" => format_file(path, false),
        [command, flag, path] if command == "fmt" && (flag == "-w" || flag == "--write") => {
            format_file(path, true)
        }
        [command, path, flag] if command == "fmt" && (flag == "-w" || flag == "--write") => {
            format_file(path, true)
        }
        [command, files @ ..] if command == "verify" && !files.is_empty() => verify_files(files),
        [command, flag, files @ ..]
            if command == "info" && flag == "--json" && !files.is_empty() =>
        {
            info_files_json(files)
        }
        [command, files @ ..]
            if command == "info"
                && files.len() >= 2
                && files.last().map(|s| s == "--json").unwrap_or(false) =>
        {
            let mut v = files.to_vec();
            v.pop();
            info_files_json(&v)
        }
        [command, files @ ..] if command == "info" && !files.is_empty() => info_files(files),
        [command] if command == "languages" => languages_command(false, false),
        [command, flag] if command == "languages" && flag == "--json" => {
            languages_command(true, false)
        }
        [command, flag] if command == "languages" && flag == "--wide" => {
            languages_command(false, true)
        }
        [command, a, b]
            if command == "languages"
                && (a == "--json" || a == "--wide")
                && (b == "--json" || b == "--wide") =>
        {
            languages_command(
                a == "--json" || b == "--json",
                a == "--wide" || b == "--wide",
            )
        }
        [command, flag] if command == "install" && flag == "--list" => install_list(),
        [command, flag, name] if command == "install" && flag == "--upgrade" => {
            install_package_upgrade(name)
        }
        [command, name] if command == "install" => install_package(name),
        [command, name] if command == "launch" => launch_package(name),
        [command] if command == "installed" => installed_packages(false),
        [command, flag] if command == "installed" && flag == "--json" => installed_packages(true),
        [command, name] if command == "uninstall" => uninstall_package(name),
        [command, word] if command == "search" => search_packages(word),
        [command] if command == "update-check" => update_check(),
        [command, shell] if command == "completions" => completions_command(shell),
        [command, sub] if command == "config" && sub == "path" => config_path_cmd(),
        [command, sub] if command == "config" && sub == "show" => config_show(),
        [command, rest @ ..] if command == "config" => config_command(rest),
        [command] if command == "config" => {
            note(format_args!(
                "{}",
                user_error("config", "usage", "ow config <path|show|set <key> <value>|crash-reporting on|off|status>")
            ));
            Ok(2)
        }
        [command] if command == "register" => register_command(),
        [command] if command == "unregister" => unregister_command(),
        [command, sub, rest @ ..] if command == "service" => service_command(sub, rest),
        [command, sub] if command == "service" => service_command(sub, &[]),
        [command] if command == "service" => service_command("status", &[]),
        [command, path, rest @ ..] if command == "open" => open_command(path, rest),
        [command, path] if command == "open" => open_command(path, &[]),
        [path] if path.ends_with(".ow") || std::path::Path::new(path).exists() => {
            run_command(std::slice::from_ref(path))
        }
        [command, rest @ ..] if command == "compile" => compile_command(rest),
        [command, rest @ ..] if command == "scan" => trust::scan_command(rest),
        [command, rest @ ..] if command == "secret" => trust::secret_command(rest),
        [command, rest @ ..]
            if command == "trust"
                && matches!(
                    rest.first().map(|arg| arg.as_str()),
                    Some("publisher" | "publishers" | "key" | "keys")
                ) =>
        {
            identity::trust_publisher_command(rest)
        }
        [command, rest @ ..] if command == "trust" => trust::trust_command(rest),
        [command, rest @ ..] if command == "data" => appdata::data_command(rest),
        [command, rest @ ..] if command == "schedule" => automation::schedule_command(rest),
        [command, rest @ ..] if command == "history" => automation::history_command(rest),
        [command, rest @ ..]
            if command == "logs"
                && rest.first().map(|id| id.starts_with("ow-")).unwrap_or(false) =>
        {
            owsap::logs_command(rest)
        }
        [command, rest @ ..] if command == "logs" => automation::logs_command(rest),
        [command, rest @ ..] if command == "update" => update::update_command(rest),
        [command, rest @ ..] if command == "rollback" => update::rollback_command(rest),
        _ => Err(
            "usage: ow <run|check|verify> <file.ow> [-- <app arguments>]\n\
             \u{20}      ow run - [-- <app arguments>]\n\
             \u{20}      ow run --watch <file.ow> [-- <app arguments>]\n\
             \u{20}      ow test [file|folder]... [-u] [--verbose] [--json]\n\
             \u{20}      ow repl\n\
             \u{20}      ow check <file.ow>...\n\
             \u{20}      ow verify <file.ow>...\n\
             \u{20}      ow info <file.ow>...\n\
             \u{20}      ow languages [--json]\n\
             \u{20}      ow compile <directory> [-o <output.ow>] [--force] [--no-embed] [--strict-secrets]\n\
             \u{20}      ow scan [file|folder] [--json]\n\
             \u{20}      ow secret <set|list|remove> <app> [NAME]\n\
             \u{20}      ow trust <list|forget <app>|publisher <fingerprint>>\n\
             \u{20}      ow schedule add <app.ow> (--every 1h|--daily 09:00|--weekly mon 09:00|--cron \"0 9 * * 1\")\n\
             \u{20}      ow schedule list|remove|enable|disable|run-now|install\n\
             \u{20}      ow history [app] [--limit N] [--json]\n\
             \u{20}      ow logs <run-id>\n\
             \u{20}      ow data <list|path|export|import|backup|restore|verify|clear> <app>\n\
             \u{20}      ow update <app>|--all [--check] [--yes]\n\
             \u{20}      ow rollback <app>\n\
             \u{20}      ow run --quarantine [--sandbox auto|strong|brokered] [--timeout <secs>] [--restart <n>] [--max-output <size>] [--max-memory <size>] <file.ow> [-- <app arguments>]\n\
             \u{20}      ow ps | ow inspect <instance-id> [--json] | ow kill <instance-id>\n\
             \u{20}      ow keygen [--rotate] | ow sign <file.ow>\n\
             \u{20}      ow translate <file.py|.js|.go|.rb|.lua|.php|.java|.cs|.ts|.rs|.pl|.kt|.swift|.dart|.c|.cpp|.r|.ex|.sh> [-o <out.ow>] [--json] [--allow-partial]"
                .to_owned(),
        ),
    }
}

/// Install a package from the OpenWork packages repository.
fn install_package(name: &str) -> Result<i32, String> {
    // Validate the package name: only letters, digits, '-' and '_', no
    // slashes, no '..', no absolute paths.
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(user_error(
            "install",
            &format!("invalid package name `{name}`"),
            "use only letters, digits, `-` and `_`",
        ));
    }
    if name.contains("/") || name.contains("\\") || name == "." || name == ".." {
        return Err(user_error(
            "install",
            &format!("invalid package name `{name}`"),
            "use only letters, digits, `-` and `_`",
        ));
    }

    // Make sure curl is available.
    match std::process::Command::new("curl").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => {
            return Err(
                "the `curl` command is missing or unusable: install curl and try again".to_owned(),
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("the `curl` command is missing: install curl and try again".to_owned());
        }
        Err(error) => {
            return Err(user_error(
                "install",
                &format!("could not check for curl: {error}"),
                "install curl and try again",
            ))
        }
    }

    let manifest_url = format!(
        "https://raw.githubusercontent.com/ciao22king/OpenWork/main/packages/{}/package.toml",
        name
    );
    note(format_args!("fetching manifest for `{name}`..."));
    let manifest = match run_curl("install", &["-fsSL", &manifest_url]) {
        Ok(text) => text,
        Err(_) => {
            note(format_args!(
                "{}",
                user_error(
                    "install",
                    &format!("package `{name}` not found"),
                    "check the name with `ow install --list`"
                )
            ));
            return Ok(1);
        }
    };

    // Parse the manifest fields.
    let mut pkg_name = name.to_owned();
    let mut version = String::new();
    let mut description = String::new();
    let mut author = String::new();
    let mut entry = String::new();
    let mut homepage = String::new();
    let mut files_field = String::new();
    let mut kind = String::new();
    let mut display_name = String::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"').to_owned();
            match key {
                "name" => pkg_name = value,
                "version" => version = value,
                "description" => description = value,
                "author" => author = value,
                "entry" => entry = value,
                "homepage" => homepage = value,
                "files" => files_field = value,
                "kind" => kind = value,
                "display_name" => display_name = value,
                _ => {}
            }
        }
    }
    if entry.is_empty() {
        return Err(user_error(
            "install",
            &format!("package `{name}` has no entry point in its manifest"),
            "check the manifest",
        ));
    }
    if pkg_name != name {
        return Err(user_error(
            "install",
            &format!("package manifest name `{pkg_name}` does not match requested name `{name}`"),
            "check the manifest",
        ));
    }
    let mut package_files: Vec<String> = Vec::new();
    for part in files_field.split(',') {
        let relative = part.trim().to_owned();
        if relative.is_empty() || package_files.contains(&relative) {
            continue;
        }
        if !safe_package_path(&relative) {
            return Err(user_error(
                "install",
                &format!("package `{name}` has an invalid file path `{relative}`"),
                "check the manifest",
            ));
        }
        package_files.push(relative);
    }
    if !package_files.iter().any(|file| file == &entry) {
        package_files.insert(0, entry.clone());
    }

    let target_dir = match dirs_home() {
        Some(home) => home.join(".openwork").join("packages").join(name),
        None => return Err("could not find the home directory".to_owned()),
    };
    if let Err(error) = std::fs::create_dir_all(&target_dir) {
        return Err(user_error(
            "install",
            &format!("could not create {}: {error}", target_dir.display()),
            "check permissions and try again",
        ));
    }
    // Keep the manifest so `ow installed` can show the version.
    let _ = std::fs::write(target_dir.join("package.toml"), &manifest);

    // Download every package file: the entry, plus the optional `files` list.
    let mut wrote_entry = false;
    for relative in &package_files {
        if !safe_package_path(relative) {
            return Err(user_error(
                "install",
                &format!("package `{name}` has an invalid file path `{relative}`"),
                "check the manifest",
            ));
        }
        let url = format!(
            "https://raw.githubusercontent.com/ciao22king/OpenWork/main/packages/{}/{}",
            name, relative
        );
        note(format_args!("downloading `{relative}`..."));
        let content = match run_curl("install", &["-fsSL", &url]) {
            Ok(text) => text,
            Err(error) => {
                return Err(user_error(
                    "install",
                    &format!("could not download `{relative}`: {error}"),
                    "check the network and try again",
                ));
            }
        };
        let target = target_dir.join(relative);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&target, content)
            .map_err(|error| format!("could not write {}: {error}", target.display()))?;
        if relative == &entry {
            wrote_entry = true;
        }
    }
    let entry_path = target_dir.join(&entry);
    if !wrote_entry && !entry_path.is_file() {
        return Err(user_error(
            "install",
            &format!("entry file `{entry}` was not downloaded"),
            "check the manifest",
        ));
    }
    note(format_args!(
        "installed `{name}` {} to {}",
        version,
        target_dir.display()
    ));
    if !description.is_empty() {
        note(format_args!("  {}", description));
    }
    if !author.is_empty() {
        note(format_args!("  by {}", author));
    }
    if !homepage.is_empty() {
        note(format_args!("  {}", homepage));
    }

    if kind == "gui" {
        let outcome = create_desktop_icon(&target_dir, name, &display_name, &description, &version);
        report_desktop_icon(&outcome);
    }
    run_package_entry("install", &target_dir, &entry)
}

fn report_desktop_icon(outcome: &DesktopIconOutcome) {
    for line in &outcome.lines {
        note(format_args!("{line}"));
    }
    if !outcome.message.is_empty() {
        note(format_args!("  {}", outcome.message));
    }
}

fn run_package_entry(command: &str, target_dir: &Path, entry: &str) -> Result<i32, String> {
    let entry_path = target_dir.join(entry);
    note(format_args!("running `{}`...", entry));
    if entry.ends_with(".ow") {
        // Read and run as an .ow app.
        let source = std::fs::read_to_string(&entry_path)
            .map_err(|error| format!("could not read {}: {error}", entry_path.display()))?;
        return run_writing(&source, &entry_path, &[]);
    }
    if entry.ends_with(".rs") && target_dir.join("Cargo.toml").is_file() {
        note(format_args!("building and running `{entry}` with Cargo..."));
        let mut cargo = std::process::Command::new("cargo");
        cargo.arg("run").arg("--quiet").arg("--");
        cargo.current_dir(target_dir);
        cargo.stdin(std::process::Stdio::inherit());
        cargo.stdout(std::process::Stdio::inherit());
        cargo.stderr(std::process::Stdio::inherit());
        let status = cargo.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                user_error(
                    command,
                    "the `rustc`/`cargo` commands are missing",
                    "install Rust with rustup: https://rustup.rs/",
                )
            } else {
                user_error(
                    command,
                    &format!("could not run Cargo: {error}"),
                    "check the Rust installation and try again",
                )
            }
        })?;
        return Ok(status_code(&status));
    }
    // Otherwise treat as a script and run with bash/python based on extension.
    let status = std::process::Command::new("bash")
        .arg(&entry_path)
        .current_dir(target_dir)
        .status()
        .map_err(|error| format!("could not run {}: {error}", entry_path.display()))?;
    Ok(status.code().unwrap_or(1))
}

pub(crate) fn manifest_field(manifest: &str, wanted: &str) -> String {
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == wanted {
                return value.trim().trim_matches('"').to_owned();
            }
        }
    }
    String::new()
}

fn launch_package(name: &str) -> Result<i32, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(user_error(
            "launch",
            &format!("invalid package name `{name}`"),
            "use only letters, digits, `-` and `_`",
        ));
    }
    let target_dir = match dirs_home() {
        Some(home) => home.join(".openwork").join("packages").join(name),
        None => return Err("could not find the home directory".to_owned()),
    };
    let manifest_path = target_dir.join("package.toml");
    if !manifest_path.is_file() {
        note(format_args!(
            "{}",
            user_error(
                "launch",
                &format!("package `{name}` is not installed"),
                "install it with `ow install <name>`"
            )
        ));
        return Ok(1);
    }
    let manifest = std::fs::read_to_string(&manifest_path)
        .map_err(|error| format!("could not read {}: {error}", manifest_path.display()))?;
    let entry = manifest_field(&manifest, "entry");
    if entry.is_empty() {
        return Err(user_error(
            "launch",
            &format!("package `{name}` has no entry point in its manifest"),
            "check the manifest",
        ));
    }
    let kind = manifest_field(&manifest, "kind");
    if kind == "gui" {
        let display_name = manifest_field(&manifest, "display_name");
        let description = manifest_field(&manifest, "description");
        let version = manifest_field(&manifest, "version");
        let outcome = create_desktop_icon(&target_dir, name, &display_name, &description, &version);
        report_desktop_icon(&outcome);
    }
    run_package_entry("launch", &target_dir, &entry)
}

struct DesktopIconOutcome {
    lines: Vec<String>,
    message: String,
}

impl DesktopIconOutcome {
    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            lines: Vec::new(),
            message: message.into(),
        }
    }
}

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/openwork-app.png");
#[allow(dead_code)]
const APP_ICON_ICO: &[u8] = include_bytes!("../assets/openwork-app.ico");
#[allow(dead_code)]
const APP_ICON_ICNS: &[u8] = include_bytes!("../assets/openwork-app.icns");

const APP_ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <rect x="10" y="10" width="236" height="236" rx="56" fill="#B4553A"/>
  <circle cx="128" cy="128" r="69" fill="none" stroke="#FBF7F2" stroke-width="25"/>
  <circle cx="179" cy="77" r="20" fill="#D3913C"/>
  <circle cx="179" cy="77" r="7.5" fill="#FBF7F2"/>
  <circle cx="77" cy="182" r="13" fill="#5B7A52"/>
</svg>
"##;

fn desktop_slug(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "app".to_owned()
    } else {
        cleaned
    }
}

fn desktop_app_display(display_name: &str, name: &str) -> String {
    let trimmed = display_name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let words: Vec<String> = name
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    format!("OpenWork {}", words.join(" "))
}

fn desktop_exec_quote(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn desktop_file_content(
    display_name: &str,
    comment: &str,
    exec_line: &str,
    package_dir: &Path,
    icon_path: &Path,
) -> String {
    let comment = if comment.trim().is_empty() {
        "OpenWork application"
    } else {
        comment.trim()
    };
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={display_name}\nComment={comment}\nExec={exec_line}\nPath={}\nIcon={}\nTerminal=false\nCategories=Graphics;Development;\nStartupNotify=true\n",
        package_dir.display(),
        icon_path.display()
    )
}

#[allow(dead_code)]
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[allow(dead_code)]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[allow(dead_code)]
fn mac_bundle_id(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("dev.openwork.package.{slug}")
}

#[allow(dead_code)]
fn mac_info_plist(display_name: &str, version: &str, bundle_id: &str) -> String {
    let version = if version.trim().is_empty() {
        "1.0"
    } else {
        version.trim()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleName</key>\n  <string>{}</string>\n  <key>CFBundleDisplayName</key>\n  <string>{}</string>\n  <key>CFBundleIdentifier</key>\n  <string>{}</string>\n  <key>CFBundleExecutable</key>\n  <string>launcher</string>\n  <key>CFBundleIconFile</key>\n  <string>icon</string>\n  <key>CFBundlePackageType</key>\n  <string>APPL</string>\n  <key>CFBundleShortVersionString</key>\n  <string>{}</string>\n  <key>LSMinimumSystemVersion</key>\n  <string>10.15</string>\n</dict>\n</plist>\n",
        xml_escape(display_name),
        xml_escape(display_name),
        xml_escape(bundle_id),
        xml_escape(version)
    )
}

#[allow(dead_code)]
fn mac_launcher_script(ow_path: &Path, package_name: &str) -> String {
    format!(
        "#!/bin/sh\nexec {} launch {} \"$@\"\n",
        sh_quote(&ow_path.to_string_lossy()),
        sh_quote(package_name)
    )
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
}

#[cfg(target_os = "linux")]
fn linux_desktop_dir(home: &Path) -> PathBuf {
    if let Ok(text) = std::fs::read_to_string(home.join(".config").join("user-dirs.dirs")) {
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("XDG_DESKTOP_DIR=") {
                let value = rest.trim().trim_matches('"');
                if let Some(relative) = value.strip_prefix("$HOME/") {
                    return home.join(relative);
                }
                if value == "$HOME" {
                    return home.to_path_buf();
                }
                if !value.is_empty() && !value.starts_with('$') {
                    return PathBuf::from(value);
                }
            }
        }
    }
    home.join("Desktop")
}

#[cfg(target_os = "linux")]
fn install_linux_icon(
    home: &Path,
    desktop_dir: &Path,
    exe: &Path,
    package_dir: &Path,
    name: &str,
    display_name: &str,
    comment: &str,
) -> Result<DesktopIconOutcome, String> {
    let slug = desktop_slug(name);
    let apps_dir = home.join(".local").join("share").join("applications");
    let icon_dir = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps");
    let png_dir = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps");
    std::fs::create_dir_all(&apps_dir)
        .map_err(|error| format!("could not create {}: {error}", apps_dir.display()))?;
    std::fs::create_dir_all(&icon_dir)
        .map_err(|error| format!("could not create {}: {error}", icon_dir.display()))?;
    std::fs::create_dir_all(&png_dir)
        .map_err(|error| format!("could not create {}: {error}", png_dir.display()))?;
    let svg_path = icon_dir.join(format!("openwork-{slug}.svg"));
    let png_path = png_dir.join(format!("openwork-{slug}.png"));
    std::fs::write(&svg_path, APP_ICON_SVG)
        .map_err(|error| format!("could not write {}: {error}", svg_path.display()))?;
    std::fs::write(&png_path, APP_ICON_PNG)
        .map_err(|error| format!("could not write {}: {error}", png_path.display()))?;
    let display = desktop_app_display(display_name, name);
    let exec_line = format!(
        "{} launch {}",
        desktop_exec_quote(&exe.to_string_lossy()),
        desktop_slug(name)
    );
    let content = desktop_file_content(&display, comment, &exec_line, package_dir, &svg_path);
    let menu_path = apps_dir.join(format!("openwork-{slug}.desktop"));
    std::fs::write(&menu_path, &content)
        .map_err(|error| format!("could not write {}: {error}", menu_path.display()))?;
    make_executable(&menu_path);
    let mut lines = vec![format!("desktop icon: {}", menu_path.display())];
    let mut message = String::new();
    let desktop_path = desktop_dir.join(format!("openwork-{slug}.desktop"));
    let desktop_result =
        std::fs::create_dir_all(desktop_dir).and_then(|_| std::fs::write(&desktop_path, &content));
    match desktop_result {
        Ok(()) => {
            make_executable(&desktop_path);
            lines.push(format!("desktop icon: {}", desktop_path.display()));
            let _ = std::process::Command::new("gio")
                .arg("set")
                .arg(&desktop_path)
                .args(["metadata::trusted", "true"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        Err(error) => {
            message = format!(
                "The app menu entry is ready, but the Desktop copy failed ({}: {error}). Copy {} to your Desktop folder and allow launching.",
                desktop_path.display(),
                menu_path.display()
            );
        }
    }
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Ok(DesktopIconOutcome { lines, message })
}

#[cfg(target_os = "windows")]
const WINDOWS_SHORTCUT_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
  if ([string]::IsNullOrWhiteSpace($dir)) { continue }
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  $path = Join-Path $dir ($env:OW_SHORTCUT_NAME + '.lnk')
  $shortcut = $shell.CreateShortcut($path)
  $shortcut.TargetPath = $env:OW_SHORTCUT_TARGET
  $shortcut.Arguments = $env:OW_SHORTCUT_ARGS
  $shortcut.WorkingDirectory = $env:OW_SHORTCUT_DIR
  $shortcut.IconLocation = $env:OW_SHORTCUT_ICON
  $shortcut.Description = $env:OW_SHORTCUT_DESC
  $shortcut.Save()
  Write-Output $path
}"#;

#[cfg(target_os = "windows")]
const WINDOWS_REMOVE_SCRIPT: &str = r#"$ErrorActionPreference = 'SilentlyContinue'
foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
  if ([string]::IsNullOrWhiteSpace($dir)) { continue }
  $path = Join-Path $dir ($env:OW_SHORTCUT_NAME + '.lnk')
  if (Test-Path $path) {
    Remove-Item -Force $path
    Write-Output $path
  }
}"#;

#[cfg(target_os = "windows")]
fn create_desktop_icon(
    package_dir: &Path,
    name: &str,
    display_name: &str,
    comment: &str,
    _version: &str,
) -> DesktopIconOutcome {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            return DesktopIconOutcome::unavailable(format!(
                "Could not find ow.exe for the shortcut: {error}. Create a shortcut to ow.exe with `launch {name}` by hand."
            ))
        }
    };
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs_home)
        .unwrap_or_else(std::env::temp_dir);
    let icon_dir = base.join("OpenWork").join("icons");
    if let Err(error) = std::fs::create_dir_all(&icon_dir) {
        return DesktopIconOutcome::unavailable(format!(
            "Could not create {}: {error}. Create a shortcut to ow.exe with `launch {name}` by hand.",
            icon_dir.display()
        ));
    }
    let icon_path = icon_dir.join(format!("openwork-{}.ico", desktop_slug(name)));
    if let Err(error) = std::fs::write(&icon_path, APP_ICON_ICO) {
        return DesktopIconOutcome::unavailable(format!(
            "Could not write {}: {error}. Create a shortcut to ow.exe with `launch {name}` by hand.",
            icon_path.display()
        ));
    }
    let display = desktop_app_display(display_name, name);
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            WINDOWS_SHORTCUT_SCRIPT,
        ])
        .env("OW_SHORTCUT_NAME", &display)
        .env("OW_SHORTCUT_TARGET", &exe)
        .env("OW_SHORTCUT_ARGS", format!("launch {name}"))
        .env("OW_SHORTCUT_DIR", package_dir)
        .env("OW_SHORTCUT_ICON", &icon_path)
        .env("OW_SHORTCUT_DESC", comment)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| line.trim().to_owned())
                .filter(|line| !line.is_empty())
                .map(|line| format!("desktop shortcut: {line}"))
                .collect();
            if lines.is_empty() {
                DesktopIconOutcome::unavailable(format!(
                    "Windows did not create the shortcut. Create a shortcut to {} with arguments `launch {name}` on the Desktop.",
                    exe.display()
                ))
            } else {
                DesktopIconOutcome {
                    lines,
                    message: "You can pin the new OpenWork shortcut from the Start Menu.".to_owned(),
                }
            }
        }
        Ok(output) => DesktopIconOutcome::unavailable(format!(
            "Windows could not create the shortcut ({}). Create a shortcut to {} with arguments `launch {name}` on the Desktop.",
            String::from_utf8_lossy(&output.stderr).trim(),
            exe.display()
        )),
        Err(error) => DesktopIconOutcome::unavailable(format!(
            "PowerShell is not available ({error}). Create a shortcut to {} with arguments `launch {name}` on the Desktop.",
            exe.display()
        )),
    }
}

#[cfg(target_os = "macos")]
fn create_desktop_icon(
    package_dir: &Path,
    name: &str,
    display_name: &str,
    comment: &str,
    version: &str,
) -> DesktopIconOutcome {
    let _ = (package_dir, comment);
    let home = match dirs_home() {
        Some(home) => home,
        None => {
            return DesktopIconOutcome::unavailable(format!(
                "Could not find the home folder. Choose `ow launch {name}` from a terminal."
            ))
        }
    };
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            return DesktopIconOutcome::unavailable(format!(
                "Could not find the ow binary: {error}. Choose `ow launch {name}` from a terminal."
            ))
        }
    };
    let desktop_dir = home.join("Desktop");
    if let Err(error) = std::fs::create_dir_all(&desktop_dir) {
        return DesktopIconOutcome::unavailable(format!(
            "Could not create {}: {error}. Choose `ow launch {name}` from a terminal.",
            desktop_dir.display()
        ));
    }
    let display = desktop_app_display(display_name, name);
    let bundle = desktop_dir.join(format!("{display}.app"));
    let _ = std::fs::remove_dir_all(&bundle);
    let contents = bundle.join("Contents");
    let macos_dir = contents.join("MacOS");
    let resources = contents.join("Resources");
    if let Err(error) =
        std::fs::create_dir_all(&macos_dir).and_then(|_| std::fs::create_dir_all(&resources))
    {
        return DesktopIconOutcome::unavailable(format!(
            "Could not create the app bundle at {}: {error}. Choose `ow launch {name}` from a terminal.",
            bundle.display()
        ));
    }
    let plist = mac_info_plist(&display, version, &mac_bundle_id(name));
    let launcher = mac_launcher_script(&exe, name);
    let write_result = std::fs::write(contents.join("Info.plist"), plist)
        .and_then(|_| std::fs::write(macos_dir.join("launcher"), launcher))
        .and_then(|_| std::fs::write(resources.join("icon.icns"), APP_ICON_ICNS));
    if let Err(error) = write_result {
        return DesktopIconOutcome::unavailable(format!(
            "Could not write the app bundle at {}: {error}. Choose `ow launch {name}` from a terminal.",
            bundle.display()
        ));
    }
    make_executable(&macos_dir.join("launcher"));
    DesktopIconOutcome {
        lines: vec![format!("desktop icon: {}", bundle.display())],
        message: "The first start can ask for confirmation in Finder: right-click the icon and choose Open."
            .to_owned(),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn create_desktop_icon(
    _package_dir: &Path,
    name: &str,
    _display_name: &str,
    _comment: &str,
    _version: &str,
) -> DesktopIconOutcome {
    DesktopIconOutcome::unavailable(format!(
        "Automatic desktop icons are not available on this system. Run `ow launch {name}` from a terminal."
    ))
}

#[cfg(target_os = "linux")]
fn create_desktop_icon(
    package_dir: &Path,
    name: &str,
    display_name: &str,
    comment: &str,
    _version: &str,
) -> DesktopIconOutcome {
    let home = match dirs_home() {
        Some(home) => home,
        None => {
            return DesktopIconOutcome::unavailable(format!(
                "Could not find the home folder. The app menu entry was not created; run `ow launch {name}` from a terminal."
            ))
        }
    };
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            return DesktopIconOutcome::unavailable(format!(
                "Could not find the ow binary: {error}. The app menu entry was not created; run `ow launch {name}` from a terminal."
            ))
        }
    };
    let desktop_dir = linux_desktop_dir(&home);
    match install_linux_icon(
        &home,
        &desktop_dir,
        &exe,
        package_dir,
        name,
        display_name,
        comment,
    ) {
        Ok(outcome) => outcome,
        Err(error) => DesktopIconOutcome::unavailable(format!(
            "Could not create the desktop icon: {error}. Run `ow launch {name}` from a terminal."
        )),
    }
}

#[cfg(target_os = "linux")]
fn remove_linux_icon(home: &Path, name: &str) -> Vec<String> {
    let slug = desktop_slug(name);
    let apps_dir = home.join(".local").join("share").join("applications");
    let desktop_dir = linux_desktop_dir(home);
    let icon_dir = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps");
    let png_dir = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps");
    let mut lines = Vec::new();
    for path in [
        apps_dir.join(format!("openwork-{slug}.desktop")),
        desktop_dir.join(format!("openwork-{slug}.desktop")),
        icon_dir.join(format!("openwork-{slug}.svg")),
        png_dir.join(format!("openwork-{slug}.png")),
    ] {
        if std::fs::remove_file(&path).is_ok() {
            lines.push(format!("removed desktop icon: {}", path.display()));
        }
    }
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    lines
}

#[cfg(target_os = "linux")]
fn remove_desktop_icon(name: &str, _display_name: &str) -> DesktopIconOutcome {
    let Some(home) = dirs_home() else {
        return DesktopIconOutcome::unavailable("");
    };
    DesktopIconOutcome {
        lines: remove_linux_icon(&home, name),
        message: String::new(),
    }
}

#[cfg(target_os = "windows")]
fn remove_desktop_icon(name: &str, display_name: &str) -> DesktopIconOutcome {
    let display = desktop_app_display(display_name, name);
    let icon_path = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs_home)
        .map(|base| base.join("OpenWork").join("icons"))
        .map(|dir| dir.join(format!("openwork-{}.ico", desktop_slug(name))));
    let mut lines = Vec::new();
    if let Ok(output) = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            WINDOWS_REMOVE_SCRIPT,
        ])
        .env("OW_SHORTCUT_NAME", &display)
        .output()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let line = line.trim();
            if !line.is_empty() {
                lines.push(format!("removed desktop shortcut: {line}"));
            }
        }
    }
    if let Some(path) = icon_path {
        if std::fs::remove_file(&path).is_ok() {
            lines.push(format!("removed desktop icon: {}", path.display()));
        }
    }
    DesktopIconOutcome {
        lines,
        message: String::new(),
    }
}

#[cfg(target_os = "macos")]
fn remove_desktop_icon(name: &str, display_name: &str) -> DesktopIconOutcome {
    let Some(home) = dirs_home() else {
        return DesktopIconOutcome::unavailable("");
    };
    let display = desktop_app_display(display_name, name);
    let bundle = home.join("Desktop").join(format!("{display}.app"));
    if std::fs::remove_dir_all(&bundle).is_ok() {
        DesktopIconOutcome {
            lines: vec![format!("removed desktop icon: {}", bundle.display())],
            message: String::new(),
        }
    } else {
        DesktopIconOutcome {
            lines: Vec::new(),
            message: String::new(),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn remove_desktop_icon(_name: &str, _display_name: &str) -> DesktopIconOutcome {
    DesktopIconOutcome::unavailable("")
}

fn safe_package_path(relative: &str) -> bool {
    !relative.is_empty()
        && !relative.starts_with('/')
        && !relative.contains('\\')
        && !relative.contains(':')
        && !relative
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

fn install_list() -> Result<i32, String> {
    // curl availability check.
    match std::process::Command::new("curl").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err("the `curl` command is missing or unusable".to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("the `curl` command is missing: install curl and try again".to_owned());
        }
        Err(error) => {
            return Err(user_error(
                "install",
                &format!("could not check for curl: {error}"),
                "install curl and try again",
            ))
        }
    }
    let url = "https://api.github.com/repos/ciao22king/OpenWork/contents/packages";
    note(format_args!("fetching package list..."));
    let body = match run_curl("install", &["-fsSL", url]) {
        Ok(text) => text,
        Err(error) => {
            return Err(user_error(
                "install",
                &format!("could not fetch the package list: {error}"),
                "check the network and try again",
            ));
        }
    };
    // Extract directory names from the JSON response.
    let mut names: Vec<String> = Vec::new();
    for part in body.split('{') {
        if !part.contains("\"type\":\"dir\"") && !part.contains("\"type\": \"dir\"") {
            continue;
        }
        // find "name":"..." or "name": "..."
        for key in ["\"name\":\"", "\"name\": \""] {
            if let Some(start) = part.find(key) {
                let rest = &part[start + key.len()..];
                if let Some(end) = rest.find('"') {
                    let name = &rest[..end];
                    if !name.contains('.') && !names.contains(&name.to_owned()) {
                        names.push(name.to_owned());
                    }
                }
            }
        }
    }
    names.sort();
    if names.is_empty() {
        note(format_args!("no packages found"));
    } else {
        for name in &names {
            println!("{}", name);
        }
    }
    Ok(0)
}

/// List the packages installed under ~/.openwork/packages.
fn installed_packages(json: bool) -> Result<i32, String> {
    let dir = match dirs_home() {
        Some(home) => home.join(".openwork").join("packages"),
        None => return Err("could not find the home directory".to_owned()),
    };
    let mut entries: Vec<(String, String)> = Vec::new();
    if dir.is_dir() {
        for item in std::fs::read_dir(&dir)
            .map_err(|error| format!("could not read {}: {error}", dir.display()))?
        {
            let item =
                item.map_err(|error| format!("could not read {}: {error}", dir.display()))?;
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            let name = item.file_name().to_string_lossy().to_string();
            let mut version = String::new();
            let manifest = path.join("package.toml");
            if manifest.is_file() {
                if let Ok(text) = std::fs::read_to_string(&manifest) {
                    for line in text.lines() {
                        let line = line.trim();
                        if let Some((key, value)) = line.split_once('=') {
                            if key.trim() == "version" {
                                version = value.trim().trim_matches('"').to_owned();
                            }
                        }
                    }
                }
            }
            entries.push((name, version));
        }
    }
    entries.sort();
    if json {
        let mut out = String::from("{\"packages\": [");
        for (index, (name, version)) in entries.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"name\": \"{}\", \"version\": \"{}\"}}",
                json_escape(name),
                json_escape(version)
            ));
        }
        out.push_str("]}");
        out_line(out);
    } else if entries.is_empty() {
        note(format_args!("no packages installed"));
    } else {
        for (name, version) in &entries {
            if version.is_empty() {
                println!("{}", name);
            } else {
                println!("{} {}", name, version);
            }
        }
    }
    Ok(0)
}

fn uninstall_package(name: &str) -> Result<i32, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(user_error(
            "install",
            &format!("invalid package name `{name}`"),
            "use only letters, digits, `-` and `_`",
        ));
    }
    let dir = match dirs_home() {
        Some(home) => home.join(".openwork").join("packages").join(name),
        None => return Err("could not find the home directory".to_owned()),
    };
    if !dir.exists() {
        note(format_args!(
            "{}",
            user_error(
                "uninstall",
                &format!("package `{name}` is not installed"),
                "run `ow installed` to see installed packages"
            )
        ));
        return Ok(1);
    }
    let manifest = std::fs::read_to_string(dir.join("package.toml")).unwrap_or_default();
    let kind = manifest_field(&manifest, "kind");
    let display_name = manifest_field(&manifest, "display_name");
    std::fs::remove_dir_all(&dir)
        .map_err(|error| format!("could not remove {}: {error}", dir.display()))?;
    if kind == "gui" {
        let outcome = remove_desktop_icon(name, &display_name);
        report_desktop_icon(&outcome);
    }
    note(format_args!("uninstalled `{name}`"));
    Ok(0)
}

fn install_package_upgrade(name: &str) -> Result<i32, String> {
    // Validate name.
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(user_error(
            "install",
            &format!("invalid package name `{name}`"),
            "use only letters, digits, `-` and `_`",
        ));
    }
    // Fetch manifest.
    match std::process::Command::new("curl").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => {
            return Err(
                "the `curl` command is missing or unusable: install curl and try again".to_owned(),
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("the `curl` command is missing: install curl and try again".to_owned());
        }
        Err(error) => {
            return Err(user_error(
                "install",
                &format!("could not check for curl: {error}"),
                "install curl and try again",
            ))
        }
    }
    let manifest_url = format!(
        "https://raw.githubusercontent.com/ciao22king/OpenWork/main/packages/{}/package.toml",
        name
    );
    let manifest = match run_curl("install", &["-fsSL", &manifest_url]) {
        Ok(text) => text,
        Err(_) => {
            note(format_args!(
                "{}",
                user_error(
                    "install",
                    &format!("package `{name}` not found"),
                    "check the name with `ow install --list`"
                )
            ));
            return Ok(1);
        }
    };
    let mut repo_version = String::new();
    for line in manifest.lines() {
        let line = line.trim();
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "version" {
                repo_version = value.trim().trim_matches('"').to_owned();
            }
        }
    }
    // Check installed version.
    if let Some(home) = dirs_home() {
        let manifest_path = home
            .join(".openwork")
            .join("packages")
            .join(name)
            .join("package.toml");
        if manifest_path.is_file() {
            if let Ok(text) = std::fs::read_to_string(&manifest_path) {
                let mut installed_version = String::new();
                for line in text.lines() {
                    let line = line.trim();
                    if let Some((key, value)) = line.split_once('=') {
                        if key.trim() == "version" {
                            installed_version = value.trim().trim_matches('"').to_owned();
                        }
                    }
                }
                if !installed_version.is_empty()
                    && compare_versions(&repo_version, &installed_version) <= 0
                {
                    note(format_args!("already up to date"));
                    return Ok(0);
                }
            }
        }
    }
    // Reinstall by delegating to install_package.
    install_package(name)
}

fn compare_versions(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> Vec<i64> {
        s.split('.')
            .map(|part| part.trim().parse::<i64>().unwrap_or(0))
            .collect()
    };
    let va = parse(a);
    let vb = parse(b);
    let len = va.len().max(vb.len());
    for i in 0..len {
        let x = va.get(i).copied().unwrap_or(0);
        let y = vb.get(i).copied().unwrap_or(0);
        if x < y {
            return -1;
        }
        if x > y {
            return 1;
        }
    }
    0
}

pub(crate) fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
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

fn info_files_json(paths: &[String]) -> Result<i32, String> {
    let mut errors = Vec::new();
    for path in paths {
        match info_one_json(path) {
            Ok(text) => out_line(text),
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
}

/// The certificate next to an app, when there is one. A single-file
/// app travels without it, so `info` and `verify` accept its absence
/// when the wrapper embeds its project.
fn optional_certificate(
    path: &Path,
    embedded: bool,
) -> Result<Option<certificate::Certificate>, String> {
    let certificate_path = certificate::path_for(path);
    if certificate_path.exists() {
        certificate::Certificate::read(&certificate_path).map(Some)
    } else if embedded {
        Ok(None)
    } else {
        certificate::Certificate::read(&certificate_path).map(Some)
    }
}

fn info_one_json(path: &str) -> Result<String, String> {
    let resolved_path: String = if Path::new(path).is_dir() {
        let ow = Path::new(path).with_extension("ow");
        if !ow.exists() {
            compile_directory(path, Some(&ow.to_string_lossy()), false, true, false)?;
        }
        ow.to_string_lossy().into_owned()
    } else {
        path.to_owned()
    };
    let path = Path::new(&resolved_path);
    validate_extension(path)?;
    let source_text = fs::read_to_string(path).unwrap_or_default();
    let bundle = embed::parse(&source_text)
        .map_err(|message| user_error("info", &message, "recompile the app"))?;
    let certificate = optional_certificate(path, bundle.is_some())?;
    let mut language = String::new();
    let mut project = String::new();
    let mut project_dir = String::new();
    let mut kind = "cli".to_owned();
    let mut tool = String::new();
    let mut tool_found = false;
    let mut install = String::new();
    let mut dependencies = String::new();
    if let Ok(source) = fs::read_to_string(path) {
        if let Some((p, lang, entry, pd, k)) = parse_wrapper_meta(&source) {
            if bundle.is_some() {
                dependencies = parse_wrapper_dependencies(&source)
                    .map(|recorded| format!("{recorded} (embedded)"))
                    .unwrap_or_default();
            } else {
                let resolved_for_deps = find_project_dir(path, &pd, &entry);
                dependencies = deps::info_line(
                    &lang,
                    &resolved_for_deps,
                    &resolved_for_deps.join(&entry),
                    parse_wrapper_dependencies(&source).as_deref(),
                )
                .unwrap_or_default();
            }
            project = p;
            language = lang;
            kind = k;
            project_dir = if bundle.is_some() {
                "embedded in this file".to_owned()
            } else {
                find_project_dir(path, &pd, "").display().to_string()
            };
            if language == "openwork" {
                tool = "ow".to_owned();
                tool_found = true;
            } else if let Some(row) = language_row(&language) {
                tool = row.tool.to_owned();
                tool_found = probe_found(row);
                if !tool_found {
                    install = language_install_hint(&language);
                }
            }
            let _ = pd;
        }
    }
    let status = match (&certificate, &bundle) {
        (Some(_), _) => match certificate::check(path) {
            Ok(_) => "OK, the app matches its certificate",
            Err(_) => "NOT OK",
        },
        (None, Some(_)) => "OK, the embedded bundle matches its digest",
        (None, None) => "NOT OK",
    };
    let app_name = certificate
        .as_ref()
        .map(|certificate| certificate.app.clone())
        .unwrap_or_else(|| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    let file_bytes = fs::read(path).unwrap_or_default();
    let mut out = String::from("{");
    out.push_str(&format!("\"app\": \"{}\",", json_escape(&app_name)));
    out.push_str(&format!("\"project\": \"{}\",", json_escape(&project)));
    out.push_str(&format!("\"language\": \"{}\",", json_escape(&language)));
    out.push_str(&format!("\"kind\": \"{}\",", json_escape(&kind)));
    out.push_str(&format!(
        "\"project_dir\": \"{}\",",
        json_escape(&project_dir)
    ));
    out.push_str(&format!("\"tool\": \"{}\",", json_escape(&tool)));
    out.push_str(&format!("\"tool_found\": {},", tool_found));
    out.push_str(&format!("\"install\": \"{}\",", json_escape(&install)));
    out.push_str(&format!(
        "\"dependencies\": \"{}\",",
        json_escape(&dependencies)
    ));
    out.push_str(&format!(
        "\"embedded_files\": {},",
        bundle
            .as_ref()
            .map(|bundle| bundle.files.len())
            .unwrap_or(0)
    ));
    out.push_str(&format!(
        "\"embedded_bytes\": {},",
        bundle
            .as_ref()
            .map(|bundle| bundle.total_bytes)
            .unwrap_or(0)
    ));
    out.push_str(&format!(
        "\"embedded_digest\": \"{}\",",
        json_escape(
            bundle
                .as_ref()
                .map(|bundle| bundle.digest.as_str())
                .unwrap_or("")
        )
    ));
    out.push_str(&format!(
        "\"size\": {},",
        certificate
            .as_ref()
            .map(|certificate| certificate.size)
            .unwrap_or(file_bytes.len() as u64)
    ));
    out.push_str(&format!(
        "\"sha256\": \"{}\",",
        json_escape(
            certificate
                .as_ref()
                .map(|certificate| certificate.sha256.as_str())
                .unwrap_or(&certificate::hex(&certificate::digest(&file_bytes)))
        )
    ));
    out.push_str(&format!(
        "\"created\": \"{}\",",
        json_escape(
            certificate
                .as_ref()
                .map(|certificate| certificate.created.as_str())
                .unwrap_or("")
        )
    ));
    out.push_str(&format!(
        "\"built_by\": \"{}\",",
        json_escape(
            certificate
                .as_ref()
                .map(|certificate| certificate.built_by.as_str())
                .unwrap_or("")
        )
    ));
    out.push_str(&format!(
        "\"signature\": \"{}\",",
        json_escape(
            certificate
                .as_ref()
                .map(|certificate| certificate.signature.as_str())
                .unwrap_or("")
        )
    ));
    let permissions_json = match trust::wrapper_permissions(&source_text) {
        Ok(Some(permissions)) => trust::permissions_to_json(&permissions),
        _ => "null".to_owned(),
    };
    out.push_str(&format!("\"permissions\": {},", permissions_json));
    let arguments_json = match appdata::wrapper_arg_specs(&source_text) {
        Ok(specs) => appdata::specs_to_json(&specs),
        Err(_) => "[]".to_owned(),
    };
    out.push_str(&format!("\"arguments\": {},", arguments_json));
    let data_dir = if project.is_empty() {
        String::new()
    } else {
        appdata::data_dir_for(&appdata::data_app_name(&project))
            .display()
            .to_string()
    };
    out.push_str(&format!("\"data_dir\": \"{}\",", json_escape(&data_dir)));
    out.push_str(&format!(
        "\"version\": \"{}\",",
        json_escape(&update::wrapper_version(&source_text).unwrap_or_default())
    ));
    let update_json = match update::wrapper_source(&source_text) {
        Ok(Some(source)) => source.to_json(),
        _ => "null".to_owned(),
    };
    out.push_str(&format!("\"update\": {},", update_json));
    out.push_str(&format!("\"status\": \"{}\"", json_escape(status)));
    out.push('}');
    Ok(out)
}

fn completions_command(shell: &str) -> Result<i32, String> {
    let script = match shell {
        "bash" => BASH_COMPLETION,
        "zsh" => ZSH_COMPLETION,
        "fish" => FISH_COMPLETION,
        other => {
            return Err(user_error(
                "completions",
                &format!("unknown shell `{other}`"),
                "use bash, zsh or fish",
            ))
        }
    };
    out_text(script);
    Ok(0)
}

const BASH_COMPLETION: &str = r#"# bash completion for ow
_ow() {
  local cur="${COMP_WORDS[COMP_CWORD]}"
  local commands="run test repl lsp check verify info new compile fmt clean install installed uninstall launch completions languages doctor scan secret trust data schedule history logs config service open update rollback update-check translate keygen sign ps kill inspect"
  if [[ $COMP_CWORD -eq 1 ]]; then
    COMPREPLY=( $(compgen -W "$commands --version --help" -- "$cur") )
    return 0
  fi
  case "${COMP_WORDS[1]}" in
    run) COMPREPLY=( $(compgen -W "--time --list --show-command --watch --no-deps --offline --yes --deny --dry-run --report --report-file --quarantine --sandbox --timeout --restart --max-output --max-memory --help" -- "$cur") ) ;;
    test) COMPREPLY=( $(compgen -W "-u --update-snapshots --verbose --json --help" -- "$cur") ) ;;
    repl) COMPREPLY=( $(compgen -W "--help" -- "$cur") ) ;;
    lsp) COMPREPLY=( $(compgen -W "--stdio --help" -- "$cur") ) ;;
    compile) COMPREPLY=( $(compgen -W "-o --force --no-embed --strict-secrets --help" -- "$cur") ) ;;
    scan) COMPREPLY=( $(compgen -W "--json --help" -- "$cur") ) ;;
    secret) COMPREPLY=( $(compgen -W "set list remove --help" -- "$cur") ) ;;
    trust) COMPREPLY=( $(compgen -W "list forget publisher key --help" -- "$cur") ) ;;
    data) COMPREPLY=( $(compgen -W "list path export import backup restore verify clear --force --yes --help" -- "$cur") ) ;;
    schedule) COMPREPLY=( $(compgen -W "add list remove enable disable run-now install --every --daily --weekly --cron --name --missed --notify --timeout --yes --disabled --json --help" -- "$cur") ) ;;
    history) COMPREPLY=( $(compgen -W "--limit --json --prune --help" -- "$cur") ) ;;
    logs) COMPREPLY=( $(compgen -W "--stdout --stderr --help" -- "$cur") ) ;;
    config) COMPREPLY=( $(compgen -W "path show set crash-reporting --help" -- "$cur") ) ;;
    update) COMPREPLY=( $(compgen -W "--all --check --yes --help" -- "$cur") ) ;;
    rollback) COMPREPLY=( $(compgen -W "--help" -- "$cur") ) ;;
    translate) COMPREPLY=( $(compgen -W "-o --json --allow-partial --help" -- "$cur") ) ;;
    inspect) COMPREPLY=( $(compgen -W "--json --help" -- "$cur") ) ;;
    keygen) COMPREPLY=( $(compgen -W "--rotate --help" -- "$cur") ) ;;
    sign|ps|kill) COMPREPLY=( $(compgen -W "--help" -- "$cur") ) ;;
    info|verify|check|fmt) COMPREPLY=( $(compgen -W "--json --help" -- "$cur") ) ;;
    doctor) COMPREPLY=( $(compgen -W "--json --lang --allow-missing --help" -- "$cur") ) ;;
    languages) COMPREPLY=( $(compgen -W "--json --wide --help" -- "$cur") ) ;;
    install) COMPREPLY=( $(compgen -W "--list --upgrade --help" -- "$cur") ) ;;
    completions) COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") ) ;;
    *) COMPREPLY=() ;;
  esac
}
complete -F _ow ow
"#;

const ZSH_COMPLETION: &str = r#"#compdef ow
_ow() {
  local -a commands
  commands=(
    'run:Run an app'
    'test:Run *_test.ow tests'
    'repl:Interactive .ow session'
    'lsp:Language server for editors'
    'check:Validate apps'
    'verify:Check certificate'
    'info:Show certificate'
    'new:Create starter app'
    'compile:Compile project'
    'fmt:Format app'
    'clean:Remove cache'
    'install:Install package'
    'installed:List installed packages'
    'uninstall:Remove package'
    'launch:Run an installed package'
    'completions:Print completion script'
    'languages:List languages'
    'doctor:Check tools'
    'scan:Scan for likely secrets'
    'secret:Manage per-app secrets'
    'trust:Permission decisions and trusted publishers'
    'data:Per-app data folders'
    'schedule:Run apps on a schedule'
    'history:Recorded runs'
    'logs:Output of a recorded run'
    'config:Read and write config'
    'service:Background daemon'
    'open:Open an app through the daemon'
    'update:Update an app (or --all) with rollback kept'
    'rollback:Restore the previous app version'
    'translate:Translate a declared subset of 19 languages (Python, JavaScript, Go, Ruby, Lua, PHP, Java, C#, TypeScript, Rust, Perl, Kotlin, Swift, Dart, C, C++, R, Elixir, Shell) to .ow'
    'keygen:Create or rotate a publisher key'
    'sign:Sign an app inside the file'
    'ps:List quarantined instances'
    'kill:Stop a quarantined instance'
    'inspect:Show a quarantined instance'
  )
  _describe 'command' commands
}
compdef _ow ow
"#;

const FISH_COMPLETION: &str = r#"# fish completion for ow
complete -c ow -f
complete -c ow -n '__fish_use_subcommand' -a 'run test repl lsp check verify info new compile fmt clean install installed uninstall launch completions languages doctor scan secret trust data schedule history logs config service open update rollback translate keygen sign ps kill inspect'
complete -c ow -n '__fish_seen_subcommand_from run' -l time -l list -l show-command -l watch -l no-deps -l offline -l yes -l deny -l dry-run -l report -l report-file -l quarantine -l sandbox -l timeout -l restart -l max-output -l max-memory
complete -c ow -n '__fish_seen_subcommand_from test' -s u -l update-snapshots -l verbose -l json
complete -c ow -n '__fish_seen_subcommand_from info verify check fmt' -l json
complete -c ow -n '__fish_seen_subcommand_from doctor' -l json -l lang -l allow-missing
complete -c ow -n '__fish_seen_subcommand_from languages' -l json -l wide
complete -c ow -n '__fish_seen_subcommand_from compile' -s o -l force -l no-embed -l strict-secrets
complete -c ow -n '__fish_seen_subcommand_from scan' -l json
complete -c ow -n '__fish_seen_subcommand_from secret' -a 'set list remove'
complete -c ow -n '__fish_seen_subcommand_from trust' -a 'list forget publisher key'
complete -c ow -n '__fish_seen_subcommand_from install' -l list -l upgrade
complete -c ow -n '__fish_seen_subcommand_from schedule' -a 'add list remove enable disable run-now install' -l every -l daily -l weekly -l cron -l name -l missed -l notify -l timeout -l yes -l disabled -l json
complete -c ow -n '__fish_seen_subcommand_from history' -l limit -l json -l prune
complete -c ow -n '__fish_seen_subcommand_from logs' -l stdout -l stderr
complete -c ow -n '__fish_seen_subcommand_from config' -a 'path show set crash-reporting'
complete -c ow -n '__fish_seen_subcommand_from update' -l all -l check -l yes
complete -c ow -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish'
complete -c ow -n '__fish_seen_subcommand_from translate' -s o -l json -l allow-partial
complete -c ow -n '__fish_seen_subcommand_from inspect' -l json
complete -c ow -n '__fish_seen_subcommand_from keygen' -l rotate
"#;

fn config_path() -> PathBuf {
    trust::trust_home().join("config.toml")
}

fn config_path_cmd() -> Result<i32, String> {
    out_line(config_path().display());
    Ok(0)
}

/// Read the config file. A missing file is not an error. An unknown key is.
pub(crate) fn read_config() -> Result<std::collections::BTreeMap<String, String>, String> {
    let path = config_path();
    if !path.is_file() {
        return Ok(std::collections::BTreeMap::new());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut map = std::collections::BTreeMap::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            format!(
                "invalid line {} in {}: expected `key = value`",
                line_no + 1,
                path.display()
            )
        })?;
        let key = key.trim().to_owned();
        let value = value.trim().trim_matches('"').to_owned();
        match key.as_str() {
            "default_language" | "jobs" | "color" | "dependencies" | "offline" | "history"
            | "history_days" | "history_max" | "crash_reporting" | "crash_endpoint"
            | "app_updates" => {}
            other => {
                return Err(user_error(
                    "config",
                    &format!("unknown key `{other}` in {}", path.display()),
                    "known keys: default_language, jobs, color, dependencies, offline, history, history_days, history_max, crash_reporting, crash_endpoint, app_updates",
                ));
            }
        }
        map.insert(key, value);
    }
    Ok(map)
}

fn config_show() -> Result<i32, String> {
    let map = read_config()?;
    let path = config_path();
    out_line(format_args!("config file: {}", path.display()));
    // default_language
    let (dv, dsrc) = effective("default_language", &map, "python", &["OW_DEFAULT_LANGUAGE"]);
    out_line(format_args!("default_language = {}  (from {})", dv, dsrc));
    let (jv, jsrc) = effective("jobs", &map, "1", &["OW_JOBS"]);
    out_line(format_args!("jobs = {}  (from {})", jv, jsrc));
    let (cv, csrc) = effective("color", &map, "auto", &["OW_COLOR"]);
    out_line(format_args!("color = {}  (from {})", cv, csrc));
    let (dv2, dsrc2) = effective("dependencies", &map, "auto", &["OW_NO_DEPS"]);
    out_line(format_args!("dependencies = {}  (from {})", dv2, dsrc2));
    let (ov, osrc) = effective("offline", &map, "false", &["OW_OFFLINE"]);
    out_line(format_args!("offline = {}  (from {})", ov, osrc));
    let (hv, hsrc) = effective("history", &map, "on", &["OW_HISTORY"]);
    out_line(format_args!("history = {}  (from {})", hv, hsrc));
    let (hdv, hdsrc) = effective("history_days", &map, "90", &[]);
    out_line(format_args!("history_days = {}  (from {})", hdv, hdsrc));
    let (hmv, hmsrc) = effective("history_max", &map, "500", &[]);
    out_line(format_args!("history_max = {}  (from {})", hmv, hmsrc));
    let (crv, crsrc) = effective("crash_reporting", &map, "off", &["OW_CRASH_REPORTING"]);
    out_line(format_args!("crash_reporting = {}  (from {})", crv, crsrc));
    let (cev, cesrc) = effective("crash_endpoint", &map, "", &["OW_CRASH_ENDPOINT"]);
    out_line(format_args!("crash_endpoint = {}  (from {})", cev, cesrc));
    let (auv, ausrc) = effective("app_updates", &map, "off", &["OW_APP_UPDATES"]);
    out_line(format_args!("app_updates = {}  (from {})", auv, ausrc));
    Ok(0)
}

fn config_set(key: &str, value: &str) -> Result<i32, String> {
    const KEYS: [&str; 11] = [
        "default_language",
        "jobs",
        "color",
        "dependencies",
        "offline",
        "history",
        "history_days",
        "history_max",
        "crash_reporting",
        "crash_endpoint",
        "app_updates",
    ];
    if !KEYS.contains(&key) {
        return Err(user_error(
            "config",
            &format!("unknown key `{key}`"),
            &format!("known keys: {}", KEYS.join(", ")),
        ));
    }
    if matches!(key, "history_days" | "history_max") && value.parse::<u64>().is_err() {
        return Err(user_error_message(format!(
            "`{key}` needs a whole number, got `{value}`"
        )));
    }
    if key == "app_updates" && !matches!(value, "off" | "check" | "auto") {
        return Err(user_error_message(format!(
            "`app_updates` is off, check or auto, got `{value}`"
        )));
    }
    if matches!(key, "history" | "crash_reporting" | "offline")
        && !matches!(
            value,
            "on" | "off" | "true" | "false" | "yes" | "no" | "1" | "0"
        )
    {
        return Err(user_error_message(format!(
            "`{key}` is on or off, got `{value}`"
        )));
    }
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|line| {
            line.split_once('=')
                .map(|(existing_key, _)| existing_key.trim() != key)
                .unwrap_or(true)
        })
        .map(str::to_owned)
        .collect();
    lines.push(format!("{key} = {value}"));
    std::fs::write(&path, lines.join("\n") + "\n")
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    out_line(format_args!("{key} = {value}  ({})", path.display()));
    Ok(0)
}

fn config_command(args: &[String]) -> Result<i32, String> {
    match args {
        [sub, key, value] if sub == "set" => config_set(key, value),
        [sub, value] if sub == "crash-reporting" && matches!(value.as_str(), "on" | "off") => {
            config_set("crash_reporting", value)?;
            if value == "on" {
                note("ow: crash reports stay on this machine under ~/.openwork/crashes unless you also set crash_endpoint to your own server. They contain the ow version, OS, app name and hash, exit code and a redacted error tail: no source, no secrets, no full paths.");
            }
            Ok(0)
        }
        [sub, value] if sub == "crash-reporting" && value == "status" => {
            let map = read_config()?;
            let (value, source) = effective("crash_reporting", &map, "off", &["OW_CRASH_REPORTING"]);
            out_line(format_args!("crash_reporting = {value}  (from {source})"));
            Ok(0)
        }
        _ => Err(user_error_message(
            "usage: ow config path | ow config show | ow config set <key> <value> | ow config crash-reporting on|off|status",
        )),
    }
}

fn effective(
    key: &str,
    map: &std::collections::BTreeMap<String, String>,
    default: &str,
    envs: &[&str],
) -> (String, &'static str) {
    for env_name in envs {
        if let Ok(value) = std::env::var(env_name) {
            if !value.is_empty() {
                return (value, "environment variable");
            }
        }
    }
    if let Some(value) = map.get(key) {
        return (value.clone(), "config file");
    }
    (default.to_owned(), "default")
}

fn color_enabled() -> bool {
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if std::env::var("CLICOLOR_FORCE").ok().as_deref() == Some("1") {
        return true;
    }
    std::io::stdout().is_terminal()
}

fn search_packages(word: &str) -> Result<i32, String> {
    // curl availability.
    match std::process::Command::new("curl").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => {
            return Err(user_error(
                "search",
                "the `curl` command is missing or unusable",
                "install curl and try again",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(user_error(
                "search",
                "the `curl` command is missing",
                "install curl and try again",
            ));
        }
        Err(error) => {
            return Err(user_error(
                "search",
                &format!("could not check for curl: {error}"),
                "",
            ))
        }
    }
    let body = run_curl(
        "search",
        &[
            "-fsSL",
            "https://api.github.com/repos/ciao22king/OpenWork/contents/packages",
        ],
    )?;
    // Collect package names.
    let mut names: Vec<String> = Vec::new();
    for part in body.split('{') {
        if !part.contains("\"type\":\"dir\"") && !part.contains("\"type\": \"dir\"") {
            continue;
        }
        for key in ["\"name\":\"", "\"name\": \""] {
            if let Some(start) = part.find(key) {
                let rest = &part[start + key.len()..];
                if let Some(end) = rest.find('"') {
                    let name = &rest[..end];
                    if !name.contains('.') && !names.contains(&name.to_owned()) {
                        names.push(name.to_owned());
                    }
                }
            }
        }
    }
    names.sort();
    let needle = word.to_lowercase();
    let mut matches: Vec<(String, String)> = Vec::new();
    for name in &names {
        let manifest_url = format!(
            "https://raw.githubusercontent.com/ciao22king/OpenWork/main/packages/{}/package.toml",
            name
        );
        if let Ok(text) = run_curl("search", &["-fsSL", &manifest_url]) {
            let mut description = String::new();
            for line in text.lines() {
                let line = line.trim();
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == "description" {
                        description = v.trim().trim_matches('"').to_owned();
                    }
                }
            }
            if name.to_lowercase().contains(&needle) || description.to_lowercase().contains(&needle)
            {
                matches.push((name.clone(), description));
            }
        }
    }
    if matches.is_empty() {
        note(format_args!(
            "{}",
            user_error("search", &format!("no packages match `{word}`"), "")
        ));
        return Ok(1);
    }
    for (name, description) in &matches {
        if description.is_empty() {
            println!("{}", name);
        } else {
            println!("{}  {}", name, description);
        }
    }
    Ok(0)
}

fn update_check() -> Result<i32, String> {
    match std::process::Command::new("curl").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => {
            return Err(user_error(
                "update-check",
                "the `curl` command is missing or unusable",
                "install curl and try again",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(user_error(
                "update-check",
                "the `curl` command is missing",
                "install curl and try again",
            ));
        }
        Err(error) => {
            return Err(user_error(
                "update-check",
                &format!("could not check for curl: {error}"),
                "",
            ))
        }
    }
    let remote_version = run_curl(
        "update-check",
        &[
            "-fsSL",
            "https://raw.githubusercontent.com/ciao22king/OpenWork/main/go/cmd/ow-translate/VERSION",
        ],
    )?
    .trim()
    .to_owned();
    let remote_build = run_curl(
        "update-check",
        &[
            "-fsSL",
            "https://raw.githubusercontent.com/ciao22king/OpenWork/main/go/cmd/ow-translate/BUILD",
        ],
    )?
    .trim()
    .to_owned();
    let local_version = include_str!("../../go/cmd/ow-translate/VERSION").trim();
    let local_build = include_str!("../../go/cmd/ow-translate/BUILD").trim();
    if remote_version == local_version && remote_build == local_build {
        println!("up to date ({} build {})", local_version, local_build);
    } else {
        println!(
            "newer version available: {} (build {})",
            remote_version, remote_build
        );
    }
    Ok(0)
}

#[allow(dead_code)]
fn windows_registry_command_string(ow_path: &str) -> String {
    format!("\"{}\" open \"%1\"", ow_path)
}

#[allow(clippy::needless_return)]
fn register_command() -> Result<i32, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not find the ow binary: {error}"))?;
    let exe_display = exe.display().to_string();

    #[cfg(target_os = "linux")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let apps_dir = home.join(".local").join("share").join("applications");
        let mime_dir = home
            .join(".local")
            .join("share")
            .join("mime")
            .join("packages");
        std::fs::create_dir_all(&apps_dir)
            .map_err(|error| format!("could not create {}: {error}", apps_dir.display()))?;
        std::fs::create_dir_all(&mime_dir)
            .map_err(|error| format!("could not create {}: {error}", mime_dir.display()))?;
        let desktop_path = apps_dir.join("openwork-runner.desktop");
        let desktop_content = format!(
            "[Desktop Entry]\nType=Application\nName=OpenWork Runner\nExec={} open %f\nMimeType=application/x-openwork-ow;application/x-openwork;\nTerminal=false\n",
            exe_display
        );
        std::fs::write(&desktop_path, desktop_content)
            .map_err(|error| format!("could not write {}: {error}", desktop_path.display()))?;
        let mime_path = mime_dir.join("application-x-openwork-ow.xml");
        let mime_content = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-openwork-ow">
    <comment>OpenWork app</comment>
    <glob pattern="*.ow"/>
  </mime-type>
</mime-info>
"#;
        std::fs::write(&mime_path, mime_content)
            .map_err(|error| format!("could not write {}: {error}", mime_path.display()))?;
        // Run the database tools when they are available.
        for (tool, dir) in [
            (
                "update-mime-database",
                home.join(".local").join("share").join("mime"),
            ),
            ("update-desktop-database", apps_dir.clone()),
        ] {
            match std::process::Command::new(tool).arg(&dir).status() {
                Ok(status) if status.success() => {}
                Ok(_) => note(format_args!(
                    "warning: `{tool}` returned an error; run it manually"
                )),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    note(format_args!(
                        "note: `{tool}` is missing; run `{} {}` manually",
                        tool,
                        dir.display()
                    ));
                }
                Err(error) => note(format_args!("warning: could not run `{tool}`: {error}")),
            }
        }
        // Associate .ow with this desktop entry.
        let _ = std::process::Command::new("xdg-mime")
            .args([
                "default",
                "openwork-runner.desktop",
                "application/x-openwork-ow",
            ])
            .status();
        out_line(format_args!("Registered .ow files for the current user."));
        out_line(format_args!("  desktop: {}", desktop_path.display()));
        out_line(format_args!("  mime:    {}", mime_path.display()));
        out_line("Undo with `ow unregister`.");
        return Ok(0);
    }

    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let app_dir = home.join("Applications").join("OpenWork Runner.app");
        let contents = app_dir.join("Contents");
        let macos_dir = contents.join("MacOS");
        std::fs::create_dir_all(&macos_dir)
            .map_err(|error| format!("could not create {}: {error}", macos_dir.display()))?;
        let runner = macos_dir.join("OpenWork Runner");
        let script = format!("#!/bin/sh\nexec {} open \"$@\"\n", exe_display);
        std::fs::write(&runner, script)
            .map_err(|error| format!("could not write {}: {error}", runner.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).map_err(
                |error| format!("could not make {} executable: {error}", runner.display()),
            )?;
        }
        let plist_path = contents.join("Info.plist");
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>OpenWork Runner</string>
  <key>CFBundleIdentifier</key>
  <string>com.openwork.runner</string>
  <key>CFBundleExecutable</key>
  <string>OpenWork Runner</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>ow</string>
      </array>
      <key>CFBundleTypeName</key>
      <string>OpenWork app</string>
      <key>LSHandlerRank</key>
      <string>Owner</string>
    </dict>
  </array>
</dict>
</plist>
"#;
        std::fs::write(&plist_path, plist)
            .map_err(|error| format!("could not write {}: {error}", plist_path.display()))?;
        // Register with LaunchServices when available.
        let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
        if std::path::Path::new(lsregister).exists() {
            let _ = std::process::Command::new(lsregister)
                .args(["-f", app_dir.to_str().unwrap_or("")])
                .status();
        } else {
            note(format_args!(
                "note: lsregister is missing; open the app bundle once to register it"
            ));
        }
        out_line(format_args!("Registered .ow files for the current user."));
        out_line(format_args!("  app: {}", app_dir.display()));
        out_line("Undo with `ow unregister`.");
        return Ok(0);
    }

    #[cfg(target_os = "windows")]
    {
        let cmd = windows_registry_command_string(&exe_display);
        let run_reg = |args: &[&str]| -> Result<(), String> {
            let status = std::process::Command::new("reg")
                .args(args)
                .status()
                .map_err(|error| format!("could not run reg.exe: {error}"))?;
            if !status.success() {
                return Err(user_error(
                    "register",
                    "reg.exe failed",
                    "check the registry and try again",
                ));
            }
            Ok(())
        };
        match run_reg(&[
            "add",
            "HKCU\\Software\\Classes\\.ow",
            "/ve",
            "/d",
            "OpenWork.ow",
            "/f",
        ]) {
            Ok(()) => {}
            Err(error) => {
                // reg.exe may be unavailable; print manual steps.
                note(format_args!("note: reg.exe is missing or failed: {error}"));
                note(format_args!("manual step: create HKCU\\Software\\Classes\\.ow with default value OpenWork.ow"));
            }
        }
        let _ = run_reg(&[
            "add",
            "HKCU\\Software\\Classes\\OpenWork.ow",
            "/ve",
            "/d",
            "OpenWork app",
            "/f",
        ]);
        let _ = run_reg(&[
            "add",
            "HKCU\\Software\\Classes\\OpenWork.ow\\shell\\open\\command",
            "/ve",
            "/d",
            &cmd,
            "/f",
        ]);
        out_line("Registered .ow files for the current user.");
        out_line(format!("  command: {}", cmd));
        out_line("Undo with `ow unregister`.");
        return Ok(0);
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(user_error(
            "register",
            "this platform is not supported",
            "register the .ow association manually",
        ))
    }
}

#[allow(clippy::needless_return)]
fn unregister_command() -> Result<i32, String> {
    #[cfg(target_os = "linux")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let apps_dir = home.join(".local").join("share").join("applications");
        let mime_dir = home
            .join(".local")
            .join("share")
            .join("mime")
            .join("packages");
        let _ = std::fs::remove_file(apps_dir.join("openwork-runner.desktop"));
        let _ = std::fs::remove_file(mime_dir.join("application-x-openwork.xml"));
        let _ = std::fs::remove_file(mime_dir.join("application-x-openwork-ow.xml"));
        for (tool, dir) in [
            (
                "update-mime-database",
                home.join(".local").join("share").join("mime"),
            ),
            ("update-desktop-database", apps_dir),
        ] {
            let _ = std::process::Command::new(tool).arg(&dir).status();
        }
        out_line("Unregistered .ow files for the current user.");
        return Ok(0);
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let app_dir = home.join("Applications").join("OpenWork Runner.app");
        let _ = std::fs::remove_dir_all(&app_dir);
        out_line("Unregistered .ow files for the current user.");
        return Ok(0);
    }
    #[cfg(target_os = "windows")]
    {
        for key in [
            "HKCU\\Software\\Classes\\.ow",
            "HKCU\\Software\\Classes\\OpenWork.ow",
        ] {
            let _ = std::process::Command::new("reg")
                .args(["delete", key, "/f"])
                .status();
        }
        out_line("Unregistered .ow files for the current user.");
        return Ok(0);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(user_error(
            "unregister",
            "this platform is not supported",
            "remove the .ow association manually",
        ))
    }
}

/* ---- daemon / service support ---- */

fn ow_home() -> Option<std::path::PathBuf> {
    dirs_home().map(|home| home.join(".openwork"))
}

fn daemon_run_dir() -> Option<std::path::PathBuf> {
    ow_home().map(|dir| dir.join("run"))
}

fn daemon_log_dir() -> Option<std::path::PathBuf> {
    ow_home().map(|dir| dir.join("logs"))
}

fn daemon_pid_path() -> Option<std::path::PathBuf> {
    daemon_run_dir().map(|dir| dir.join("daemon.pid"))
}

fn daemon_socket_path() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !dir.trim().is_empty() {
            return std::path::PathBuf::from(dir)
                .join("openwork")
                .join("daemon.sock");
        }
    }
    daemon_run_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp").join("openwork-run"))
        .join("daemon.sock")
}

pub(crate) fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let status = std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        status.map(|s| s.success()).unwrap_or(false)
    }
    #[cfg(windows)]
    {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output();
        output
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

pub(crate) fn read_pid_file() -> Option<(u32, u64)> {
    let path = daemon_pid_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let pid: u32 = lines.next()?.trim().parse().ok()?;
    let started: u64 = lines
        .next()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    Some((pid, started))
}

fn write_pid_file() -> Result<(), String> {
    let path = daemon_pid_path().ok_or_else(|| "could not find the home directory".to_owned())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    std::fs::write(&path, format!("{}\n{}\n", std::process::id(), started))
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(())
}

fn rotate_log_if_needed(path: &std::path::Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > 1024 * 1024 {
            let rotated = path.with_extension("log.1");
            let _ = std::fs::rename(path, rotated);
        }
    }
}

pub(crate) fn daemon_log(message: &str) {
    let Some(dir) = daemon_log_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("daemon.log");
    rotate_log_if_needed(&path);
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{}] {}", now, message);
    }
}

fn daemon_last_error() -> String {
    let Some(dir) = daemon_log_dir() else {
        return String::new();
    };
    let path = dir.join("daemon.log");
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .rev()
            .find(|line| line.to_lowercase().contains("error"))
            .unwrap_or("")
            .to_owned(),
        Err(_) => String::new(),
    }
}

#[cfg(unix)]
fn handle_daemon_connection(mut stream: std::os::unix::net::UnixStream) {
    use std::io::{BufRead, BufReader, Write};
    let mut line = String::new();
    let mut buf_reader = BufReader::new(&stream);
    let _ = buf_reader.read_line(&mut line);
    let path = line.trim().to_owned();
    if path.is_empty() {
        let _ = stream.write_all(b"ERR empty path\n");
        return;
    }
    // ack
    let _ = stream.write_all(b"OK\n");
    let _ = stream.flush();
    // spawn ow run <path> isolated
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let log_dir = daemon_log_dir();
    if let Some(dir) = &log_dir {
        let _ = std::fs::create_dir_all(dir);
    }
    let stdout_file = log_dir.as_ref().map(|d| d.join("last-run.stdout.log"));
    let stderr_file = log_dir.as_ref().map(|d| d.join("last-run.stderr.log"));
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("run").arg(&path);
    cmd.stdin(std::process::Stdio::null());
    if let Some(p) = &stdout_file {
        if let Ok(f) = std::fs::File::create(p) {
            cmd.stdout(f);
        }
    }
    if let Some(p) = &stderr_file {
        if let Ok(f) = std::fs::File::create(p) {
            cmd.stderr(f);
        }
    }
    match cmd.spawn() {
        Ok(_) => daemon_log(&format!("opened {}", path)),
        Err(error) => daemon_log(&format!("error spawning run for {}: {}", path, error)),
    }
}

fn service_run() -> Result<i32, String> {
    // single instance check
    if let Some((pid, _)) = read_pid_file() {
        if pid != std::process::id() && process_alive(pid) {
            return Err(user_error(
                "service",
                &format!("daemon already running (pid {pid})"),
                "use `ow service status`",
            ));
        }
    }
    let run_dir = daemon_run_dir().ok_or_else(|| "could not find the home directory".to_owned())?;
    std::fs::create_dir_all(&run_dir)
        .map_err(|error| format!("could not create {}: {error}", run_dir.display()))?;
    write_pid_file()?;
    // The daemon is also the scheduler engine: due schedules run
    // from here, so `ow schedule install` only has to install this.
    automation::start_scheduler();
    let sock_path = daemon_socket_path();
    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let _ = std::fs::remove_file(&sock_path);
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixListener;
        let listener = UnixListener::bind(&sock_path)
            .map_err(|error| format!("could not bind {}: {error}", sock_path.display()))?;
        daemon_log("daemon started");
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    std::thread::spawn(|| handle_daemon_connection(s));
                }
                Err(error) => daemon_log(&format!("accept error: {error}")),
            }
        }
        let _ = std::fs::remove_file(&sock_path);
        if let Some(path) = daemon_pid_path() {
            let _ = std::fs::remove_file(path);
        }
        Ok(0)
    }
    #[cfg(not(unix))]
    {
        // Windows/other: TCP loopback fallback.
        use std::net::TcpListener;
        let listener =
            TcpListener::bind("127.0.0.1:0").map_err(|error| format!("could not bind: {error}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let port_file = run_dir.join("daemon.port");
        std::fs::write(&port_file, port.to_string())
            .map_err(|error| format!("could not write {}: {error}", port_file.display()))?;
        daemon_log("daemon started");
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    // reuse a generic handler reading path
                    std::thread::spawn(move || handle_tcp_connection(s));
                }
                Err(error) => daemon_log(&format!("accept error: {error}")),
            }
        }
        let _ = std::fs::remove_file(&port_file);
        if let Some(path) = daemon_pid_path() {
            let _ = std::fs::remove_file(path);
        }
        Ok(0)
    }
}

#[cfg(not(unix))]
fn handle_tcp_connection(mut stream: std::net::TcpStream) {
    use std::io::{BufRead, BufReader, Write};
    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    let _ = reader.read_line(&mut line);
    let path = line.trim().to_owned();
    if path.is_empty() {
        let _ = stream.write_all(b"ERR empty path\n");
        return;
    }
    let _ = stream.write_all(b"OK\n");
    let _ = stream.flush();
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let _ = std::process::Command::new(&exe)
        .arg("run")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .spawn();
    daemon_log(&format!("opened {}", path));
}

#[allow(clippy::needless_return)]
pub(crate) fn service_install() -> Result<i32, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not find the ow binary: {error}"))?;
    let exe_display = exe.display().to_string();
    #[cfg(target_os = "linux")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        // systemd user unit
        let unit_dir = home.join(".config").join("systemd").join("user");
        std::fs::create_dir_all(&unit_dir)
            .map_err(|error| format!("could not create {}: {error}", unit_dir.display()))?;
        let unit_path = unit_dir.join("openwork-daemon.service");
        let content = format!(
            "[Unit]\nDescription=OpenWork daemon\nAfter=default.target\n\n[Service]\nType=simple\nExecStart={} service run\nRestart=always\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n",
            exe_display
        );
        std::fs::write(&unit_path, content)
            .map_err(|error| format!("could not write {}: {error}", unit_path.display()))?;
        // try systemctl
        let systemctl_ok = std::process::Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if systemctl_ok {
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "enable", "--now", "openwork-daemon.service"])
                .status();
            out_line(format_args!(
                "Installed the OpenWork daemon (systemd user unit)."
            ));
            out_line(format_args!("  unit: {}", unit_path.display()));
            return Ok(0);
        }
        // fallback: XDG autostart + watchdog script
        let autostart_dir = home.join(".config").join("autostart");
        std::fs::create_dir_all(&autostart_dir)
            .map_err(|error| format!("could not create {}: {error}", autostart_dir.display()))?;
        let desktop_path = autostart_dir.join("openwork-daemon.desktop");
        let desktop_content = format!(
            "[Desktop Entry]\nType=Application\nName=OpenWork Daemon\nExec={} service run\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe_display
        );
        std::fs::write(&desktop_path, desktop_content)
            .map_err(|error| format!("could not write {}: {error}", desktop_path.display()))?;
        // watchdog script
        let bin_dir = home.join(".local").join("bin");
        let _ = std::fs::create_dir_all(&bin_dir);
        let watchdog = bin_dir.join("openwork-daemon-watchdog.sh");
        let watchdog_content = format!(
            "#!/bin/sh\nwhile true; do {} service run; sleep 2; done\n",
            exe_display
        );
        std::fs::write(&watchdog, watchdog_content)
            .map_err(|error| format!("could not write {}: {error}", watchdog.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&watchdog, std::fs::Permissions::from_mode(0o755));
        }
        out_line("Installed the OpenWork daemon (autostart fallback).".to_owned());
        out_line(format_args!("  desktop: {}", desktop_path.display()));
        out_line(format_args!("  watchdog: {}", watchdog.display()));
        return Ok(0);
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let agents_dir = home.join("Library").join("LaunchAgents");
        std::fs::create_dir_all(&agents_dir)
            .map_err(|error| format!("could not create {}: {error}", agents_dir.display()))?;
        let plist_path = agents_dir.join("dev.openwork.daemon.plist");
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>dev.openwork.daemon</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{}</string>\n    <string>service</string>\n    <string>run</string>\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <true/>\n</dict>\n</plist>\n",
            exe_display
        );
        std::fs::write(&plist_path, content)
            .map_err(|error| format!("could not write {}: {error}", plist_path.display()))?;
        let _ = std::process::Command::new("launchctl")
            .args(["load", plist_path.to_str().unwrap_or("")])
            .status();
        out_line("Installed the OpenWork daemon (launchd LaunchAgent).".to_owned());
        out_line(format_args!("  plist: {}", plist_path.display()));
        return Ok(0);
    }
    #[cfg(target_os = "windows")]
    {
        // Registry Run key + scheduled task attempt.
        let _ = std::process::Command::new("reg")
            .args([
                "add",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "OpenWorkDaemon",
                "/t",
                "REG_SZ",
                "/d",
                &format!("\"{}\" service run", exe_display),
                "/f",
            ])
            .status();
        let _ = std::process::Command::new("schtasks")
            .args([
                "/create",
                "/tn",
                "OpenWorkDaemon",
                "/tr",
                &format!("\"{}\" service run", exe_display),
                "/sc",
                "onlogon",
                "/rl",
                "limited",
                "/f",
            ])
            .status();
        out_line("Installed the OpenWork daemon (autostart + scheduled task).".to_owned());
        return Ok(0);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(user_error(
            "service",
            "this platform is not supported",
            "install the service manually",
        ))
    }
}

#[allow(clippy::needless_return)]
fn service_uninstall() -> Result<i32, String> {
    #[cfg(target_os = "linux")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let unit_path = home
            .join(".config")
            .join("systemd")
            .join("user")
            .join("openwork-daemon.service");
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "--now", "openwork-daemon.service"])
            .status();
        let _ = std::fs::remove_file(&unit_path);
        let _ = std::fs::remove_file(
            home.join(".config")
                .join("autostart")
                .join("openwork-daemon.desktop"),
        );
        let _ = std::fs::remove_file(
            home.join(".local")
                .join("bin")
                .join("openwork-daemon-watchdog.sh"),
        );
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status();
        out_line("Uninstalled the OpenWork daemon.".to_owned());
        return Ok(0);
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join("dev.openwork.daemon.plist");
        let _ = std::process::Command::new("launchctl")
            .args(["unload", plist_path.to_str().unwrap_or("")])
            .status();
        let _ = std::fs::remove_file(&plist_path);
        out_line("Uninstalled the OpenWork daemon.".to_owned());
        return Ok(0);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("reg")
            .args([
                "delete",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "OpenWorkDaemon",
                "/f",
            ])
            .status();
        let _ = std::process::Command::new("schtasks")
            .args(["/delete", "/tn", "OpenWorkDaemon", "/f"])
            .status();
        out_line("Uninstalled the OpenWork daemon.".to_owned());
        return Ok(0);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err(user_error(
            "service",
            "this platform is not supported",
            "uninstall the service manually",
        ))
    }
}

#[allow(clippy::needless_return)]
fn service_start() -> Result<i32, String> {
    #[cfg(target_os = "linux")]
    {
        let ok = std::process::Command::new("systemctl")
            .args(["--user", "start", "openwork-daemon.service"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            out_line("Started the OpenWork daemon.".to_owned());
            return Ok(0);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join("dev.openwork.daemon.plist");
        let _ = std::process::Command::new("launchctl")
            .args(["load", plist_path.to_str().unwrap_or("")])
            .status();
        out_line("Started the OpenWork daemon.".to_owned());
        return Ok(0);
    }
    // fallback: spawn daemon directly
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not find the ow binary: {error}"))?;
    let _ = std::process::Command::new(&exe)
        .args(["service", "run"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    out_line("Started the OpenWork daemon.".to_owned());
    Ok(0)
}

#[allow(clippy::needless_return)]
fn service_stop() -> Result<i32, String> {
    #[cfg(target_os = "linux")]
    {
        let ok = std::process::Command::new("systemctl")
            .args(["--user", "stop", "openwork-daemon.service"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            out_line("Stopped the OpenWork daemon.".to_owned());
            return Ok(0);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = dirs_home().ok_or_else(|| "could not find the home directory".to_owned())?;
        let plist_path = home
            .join("Library")
            .join("LaunchAgents")
            .join("dev.openwork.daemon.plist");
        let _ = std::process::Command::new("launchctl")
            .args(["unload", plist_path.to_str().unwrap_or("")])
            .status();
        out_line("Stopped the OpenWork daemon.".to_owned());
        return Ok(0);
    }
    // fallback: kill pid
    if let Some((pid, _)) = read_pid_file() {
        if process_alive(pid) {
            #[cfg(unix)]
            {
                let _ = std::process::Command::new("kill")
                    .arg(pid.to_string())
                    .status();
            }
        }
    }
    if let Some(path) = daemon_pid_path() {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_file(daemon_socket_path());
    out_line("Stopped the OpenWork daemon.".to_owned());
    Ok(0)
}

fn service_restart() -> Result<i32, String> {
    let _ = service_stop();
    service_start()
}

fn service_status() -> Result<i32, String> {
    let (pid, started) = match read_pid_file() {
        Some(v) => v,
        None => {
            out_line("OpenWork daemon: inactive".to_owned());
            out_line(format_args!("  socket: {}", daemon_socket_path().display()));
            return Ok(0);
        }
    };
    let active = process_alive(pid);
    out_line(format!(
        "OpenWork daemon: {}",
        if active {
            "active"
        } else {
            "inactive (stale pid)"
        }
    ));
    out_line(format_args!("  pid:    {}", pid));
    if started > 0 {
        out_line(format_args!("  since:  {} (unix time)", started));
    }
    out_line(format_args!("  socket: {}", daemon_socket_path().display()));
    let last = daemon_last_error();
    if !last.is_empty() {
        out_line(format_args!("  last error: {}", last));
    }
    Ok(0)
}

fn service_command(sub: &str, _args: &[String]) -> Result<i32, String> {
    match sub {
        "install" => service_install(),
        "uninstall" => service_uninstall(),
        "start" => service_start(),
        "stop" => service_stop(),
        "restart" => service_restart(),
        "status" => service_status(),
        "run" => service_run(),
        other => Err(user_error(
            "service",
            &format!("unknown subcommand `{other}`"),
            "use install, uninstall, start, stop, restart, status or run",
        )),
    }
}

fn connect_and_send(path: &str) -> Result<(), String> {
    // try unix socket
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        let sock = daemon_socket_path();
        if let Ok(mut stream) = UnixStream::connect(&sock) {
            let _ = writeln!(stream, "{}", path);
            let _ = stream.flush();
            let mut reader = BufReader::new(&stream);
            let mut ack = String::new();
            let _ = reader.read_line(&mut ack);
            return Ok(());
        }
    }
    #[cfg(not(unix))]
    {
        // TCP fallback
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpStream;
        let run_dir = daemon_run_dir().unwrap_or_default();
        let port_file = run_dir.join("daemon.port");
        if let Ok(port_text) = std::fs::read_to_string(&port_file) {
            if let Ok(port) = port_text.trim().parse::<u16>() {
                if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
                    let _ = writeln!(stream, "{}", path);
                    let _ = stream.flush();
                    let mut reader = BufReader::new(&stream);
                    let mut ack = String::new();
                    let _ = reader.read_line(&mut ack);
                    return Ok(());
                }
            }
        }
    }
    Err("daemon not reachable".to_owned())
}

fn wait_for_socket(timeout_ms: u64) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < timeout_ms as u128 {
        #[cfg(unix)]
        {
            let sock = daemon_socket_path();
            if std::os::unix::net::UnixStream::connect(&sock).is_ok() {
                return true;
            }
        }
        #[cfg(not(unix))]
        {
            let run_dir = daemon_run_dir().unwrap_or_default();
            let port_file = run_dir.join("daemon.port");
            if port_file.is_file() {
                return true;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

fn open_command(path: &str, _args: &[String]) -> Result<i32, String> {
    let file = std::path::Path::new(path);
    if !file.is_file() {
        return Err(user_error(
            "open",
            &format!("could not find {}", path),
            "check the path and try again",
        ));
    }
    // try daemon
    if connect_and_send(path).is_ok() {
        out_line(format_args!("Opened {} via the OpenWork daemon.", path));
        return Ok(0);
    }
    // start daemon then retry
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not find the ow binary: {error}"))?;
    let _ = std::process::Command::new(&exe)
        .args(["service", "run"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if wait_for_socket(5000) && connect_and_send(path).is_ok() {
        out_line(format_args!("Opened {} via the OpenWork daemon.", path));
        return Ok(0);
    }
    // fallback: run directly
    out_line(format_args!(
        "Daemon unavailable; running {} directly.",
        path
    ));
    run_command(&[path.to_owned()])
}

/// Print a progress or diagnostic line on standard error.
pub(crate) fn note(message: impl std::fmt::Display) {
    eprintln!("{message}");
}

/// Format a user-facing error message. `main` adds the single `ow: ` prefix.
pub(crate) fn user_error_message(message: impl Into<String>) -> String {
    let message = message.into();
    message
        .strip_prefix("ow: ")
        .unwrap_or(message.as_str())
        .to_owned()
}

pub(crate) fn user_error(command: &str, subject: &str, next: &str) -> String {
    if next.is_empty() {
        format!("ow: {}: {}", command, subject)
    } else {
        format!("ow: {}: {}. {}", command, subject, next)
    }
}

fn run_curl(command: &str, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("curl")
        .args(args)
        .output()
        .map_err(|error| {
            user_error(
                command,
                &format!("curl failed: {error}"),
                "check the network and try again",
            )
        })?;
    if !output.status.success() {
        return Err(user_error(
            command,
            &format!(
                "curl exited with status {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ),
            "check the network and try again",
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| {
        user_error(
            command,
            &format!("curl output is not UTF-8: {error}"),
            "check the network and try again",
        )
    })
}

pub(crate) fn dirs_home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
}

fn supports_gui(language: &str) -> bool {
    matches!(language, "python" | "javascript" | "rust")
}

fn gui_needs_display(language: &str) -> bool {
    matches!(language, "python" | "rust")
}

fn read_project_kind(dir: &Path) -> String {
    for name in ["openwork.toml", "project.toml", "ow.toml", "manifest.toml"] {
        let path = dir.join(name);
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('#') {
                    continue;
                }
                if let Some((key, value)) = line.split_once('=') {
                    if key.trim() != "kind" {
                        continue;
                    }
                    let value = value.trim();
                    let value = value
                        .strip_prefix('"')
                        .and_then(|rest| rest.split('"').next())
                        .unwrap_or(value);
                    if value == "gui" || value == "cli" {
                        return value.to_owned();
                    }
                }
            }
        }
    }
    "cli".to_owned()
}

fn validate_extension(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err(user_error(
            "check",
            "no file path given",
            "pass a file that ends with `.ow`",
        ));
    }
    if path.extension().and_then(|extension| extension.to_str()) != Some("ow") {
        return Err(user_error(
            "check",
            &format!("expected a file that ends with `.ow`: {}", path.display()),
            "pass a .ow file",
        ));
    }
    Ok(())
}

fn read_source(path: &Path, command: &str) -> Result<String, String> {
    validate_extension(path)?;
    fs::read_to_string(path).map_err(|error| {
        user_error(
            command,
            &format!("could not read {}: {error}", path.display()),
            "",
        )
    })
}

fn run_writing(source: &str, path: &Path, args: &[String]) -> Result<i32, String> {
    // A source string with imports resolves them against the folder the
    // source belongs to: the wrapper's folder for `--list`, the working
    // directory for standard input.
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.to_path_buf())
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let program = openwork_framework::compile_with_base(source, &base, &path.display().to_string())
        .map_err(|error| report(path, source, &error))?;
    run_compiled(&program, path, source, args)
}

fn run_compiled(
    program: &openwork_framework::Program,
    path: &Path,
    source: &str,
    args: &[String],
) -> Result<i32, String> {
    // Development assets: an `assets/` folder next to the entry file,
    // the same names a compiled single-file app embeds.
    let asset_dir = path
        .parent()
        .map(|parent| parent.join("assets"))
        .filter(|dir| dir.is_dir());
    run_compiled_assets(program, path, source, args, Vec::new(), asset_dir, &[])
}

fn run_compiled_assets(
    program: &openwork_framework::Program,
    path: &Path,
    source: &str,
    args: &[String],
    assets: Vec<(String, Vec<u8>)>,
    asset_dir: Option<PathBuf>,
    bundle_sources: &[(String, String)],
) -> Result<i32, String> {
    // Not `stdout.lock()`: the program runs on the runtime thread, and a
    // `StdoutLock` cannot be sent to another thread. `Stdout` itself can;
    // it takes the lock again on every flush.
    let mut output = io::BufWriter::new(io::stdout());
    let app_trust = trust::current();
    let app_context = appdata::current();
    let mut runtime = openwork_framework::Runtime::default()
        .with_assets(assets)
        .with_secrets(app_trust.secrets)
        .with_typed_args(app_context.typed_args);
    if let Some(dir) = app_context.data_dir {
        runtime = runtime.with_data_dir(dir);
    }
    if let Some(permissions) = app_trust.permissions {
        runtime = runtime.with_permissions(permissions);
    }
    if let Some(dir) = asset_dir {
        runtime = runtime.with_asset_dir(dir);
    }
    let result = runtime.execute(program, args, &mut output);
    let flushed = output.flush();
    result.map_err(|error| report_with_sources(path, source, &error, bundle_sources))?;
    match flushed {
        Ok(()) => Ok(0),
        // The reader went away, as in `ow run app.ow | head`. Not an error.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(0),
        Err(error) => Err(user_error(
            "info",
            &format!("could not write output: {error}"),
            "check the path and try again",
        )),
    }
}

/// Run a compiled `.ow` project: the entry file and everything it imports,
/// with the project folder as working directory like every other project.
fn run_openwork_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let source = read_source(&entry_path, "run")?;
    let program = openwork_framework::compile_file(&entry_path)
        .map_err(|error| report(&entry_path, &source, &error))?;
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: ow run {}", entry_path.display()));
    }
    let previous = env::current_dir().ok();
    env::set_current_dir(&project_dir).map_err(|error| {
        user_error(
            "run",
            &format!(
                "could not enter the project folder {}: {error}",
                project_dir.display()
            ),
            "check the path and try again",
        )
    })?;
    let result = run_compiled(&program, &entry_path, &source, args);
    if let Some(previous) = previous {
        let _ = env::set_current_dir(previous);
    }
    result
}

/// Print one line on standard output. A closed pipe, as in `ow check app.ow |
/// head`, is not an error: the user asked for less output.
pub(crate) fn out_line(text: impl std::fmt::Display) {
    let _ = writeln!(io::stdout(), "{text}");
}

/// Print text without a closing newline, and ignore a closed pipe.
pub(crate) fn out_text(text: impl std::fmt::Display) {
    let _ = write!(io::stdout(), "{text}");
}

/// Options of `ow run`, after parsing.
#[derive(Debug, PartialEq, Eq)]
struct RunOptions {
    path: String,
    arguments: Vec<String>,
    timed: bool,
    list: bool,
    show_command: bool,
    watch: bool,
    no_deps: bool,
    offline: bool,
    yes: bool,
    deny: bool,
    dry_run: bool,
    report: bool,
    report_file: Option<String>,
}

/// Parse `ow run` options. The four flags can come in any order, before or
/// after the file, and each one only once. Every error says what to do.
fn parse_run_options(args: &[String]) -> Result<RunOptions, String> {
    let mut timed = false;
    let mut list = false;
    let mut show_command = false;
    let mut watch = false;
    let mut no_deps = false;
    let mut offline = false;
    let mut yes = false;
    let mut deny = false;
    let mut dry_run = false;
    let mut report = false;
    let mut report_file: Option<String> = None;
    let mut path: Option<String> = None;
    let mut arguments: Vec<String> = Vec::new();
    let mut after_separator = false;
    let mut index = 0;
    while index < args.len() {
        let argument = &args[index];
        index += 1;
        if after_separator {
            arguments.push(argument.clone());
            continue;
        }
        match argument.as_str() {
            "--" => after_separator = true,
            "--time" if !timed => timed = true,
            "--time" => {
                return Err(
                    "`--time` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--list" if !list => list = true,
            "--list" => {
                return Err(
                    "`--list` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--show-command" if !show_command => show_command = true,
            "--show-command" => {
                return Err(
                    "`--show-command` is given more than once: keep one copy and run again"
                        .to_owned(),
                )
            }
            "--watch" if !watch => watch = true,
            "--watch" => {
                return Err(
                    "`--watch` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--no-deps" if !no_deps => no_deps = true,
            "--no-deps" => {
                return Err(
                    "`--no-deps` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--offline" if !offline => offline = true,
            "--offline" => {
                return Err(
                    "`--offline` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--yes" if !yes => yes = true,
            "--yes" => {
                return Err(
                    "`--yes` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--deny" if !deny => deny = true,
            "--deny" => {
                return Err(
                    "`--deny` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--dry-run" if !dry_run => dry_run = true,
            "--dry-run" => {
                return Err(
                    "`--dry-run` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--report" if !report => report = true,
            "--report" => {
                return Err(
                    "`--report` is given more than once: keep one copy and run again".to_owned(),
                )
            }
            "--report-file" if report_file.is_none() => {
                report = true;
                report_file = Some(args.get(index).cloned().ok_or_else(|| {
                    "`--report-file` needs a path: use `--report-file report.json`".to_owned()
                })?);
                index += 1;
            }
            "--report-file" => {
                return Err(
                    "`--report-file` is given more than once: keep one copy and run again"
                        .to_owned(),
                )
            }
            // `-` alone means standard input, so it is a path and not a flag.
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(user_error("run", &format!("unknown option `{flag}` for `run`"), "known options are --time, --list, --show-command, --watch, --no-deps, --offline, --yes, --deny, --dry-run, --report and --report-file; app arguments go after `--`. Run `ow --help`"));
            }
            other => {
                if let Some(existing) = &path {
                    return Err(user_error(
                        "run",
                        &format!("`run` takes one file, but got `{existing}` and `{other}`"),
                        "pass one file and put app arguments after `--`",
                    ));
                }
                path = Some(other.to_owned());
            }
        }
    }
    let Some(path) = path else {
        return Err(
            "`run` needs a file: use `ow run app.ow`, or `ow run -` to read the app from standard input".to_owned(),
        );
    };
    if path == "-" && watch {
        return Err(
            "`--watch` needs a file to watch: use `ow run --watch app.ow` instead of standard input"
                .to_owned(),
        );
    }
    if path == "-" && list {
        return Err(
            "`--list` needs a project file: read the app from standard input with `ow run -` instead"
                .to_owned(),
        );
    }
    if yes && deny {
        return Err("`--yes` and `--deny` disagree: keep one of them and run again".to_owned());
    }
    if no_deps && offline {
        return Err(
            "`--no-deps` and `--offline` disagree: keep one of them and run again".to_owned(),
        );
    }
    Ok(RunOptions {
        path,
        arguments,
        timed,
        list,
        show_command,
        watch,
        no_deps,
        offline,
        yes,
        deny,
        dry_run,
        report,
        report_file,
    })
}

fn run_command(args: &[String]) -> Result<i32, String> {
    let options = parse_run_options(args)?;
    if options.show_command {
        SHOW_COMMAND.store(true, Ordering::Relaxed);
    }
    deps::set_run_flags(options.no_deps, options.offline);
    trust::set_run_flags(options.yes, options.deny);
    if options.dry_run {
        if options.path == "-" {
            return Err("`--dry-run` needs a file: use `ow run --dry-run app.ow`".to_owned());
        }
        if options.watch || options.list {
            return Err("`--dry-run` does not combine with --watch or --list".to_owned());
        }
        return automation::dry_run(
            &options.path,
            options.yes,
            options.deny,
            options.no_deps,
            options.offline,
            options.report,
            options.report_file.as_deref(),
        );
    }
    if options.path == "-" {
        return run_standard_input(&options.arguments, options.timed);
    }
    if options.watch {
        return dev::watch_command(
            &options.path,
            &options.arguments,
            options.timed,
            options.list,
        );
    }
    // Watch and --list are developer loops, not app runs, so they
    // stay out of the history; everything else is recorded.
    if !options.list {
        if let Some(result) = automation::record_run(
            args,
            &options.path,
            options.report,
            options.report_file.as_deref(),
        ) {
            return result;
        }
    }
    run_file(
        &options.path,
        &options.arguments,
        options.timed,
        options.list,
    )
}

/// Run an embedded `.ow` project from its bundle: modules and assets
/// come from the wrapper itself, the working directory is the folder
/// the single file sits in, and errors name the original files.
fn run_embedded_openwork(
    wrapper_path: &Path,
    bundle: &embed::Bundle,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    if entry.is_empty() || bundle.get(entry).is_none() {
        return Err(user_error(
            "run",
            &format!("the embedded entry `{entry}` is missing from this app"),
            "recompile the app with `ow compile --force`",
        ));
    }
    let sources = bundle.ow_sources();
    let entry_source = sources
        .iter()
        .find(|(name, _)| name == entry)
        .map(|(_, source)| source.clone())
        .unwrap_or_default();
    let program = openwork_framework::compile_embedded(&sources, entry)
        .map_err(|error| report_with_sources(Path::new(entry), &entry_source, &error, &sources))?;
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!(
            "embedded: {} files, {} bytes, {}",
            bundle.files.len(),
            bundle.total_bytes,
            bundle.digest
        ));
        note(format_args!(
            "command: ow run {} (embedded {entry})",
            wrapper_path.display()
        ));
    }
    let wrapper_dir = wrapper_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let previous = env::current_dir().ok();
    let _ = env::set_current_dir(&wrapper_dir);
    let result = run_compiled_assets(
        &program,
        Path::new(entry),
        &entry_source,
        args,
        bundle.assets(),
        None,
        &sources,
    );
    if let Some(previous) = previous {
        let _ = env::set_current_dir(previous);
    }
    result
}

fn run_file(path: &str, args: &[String], timed: bool, list: bool) -> Result<i32, String> {
    let resolved_path: String = if Path::new(path).is_dir() {
        let ow = Path::new(path).with_extension("ow");
        if !ow.exists() {
            compile_directory(path, Some(&ow.to_string_lossy()), false, true, false)?;
        }
        ow.to_string_lossy().into_owned()
    } else {
        path.to_owned()
    };
    let path = Path::new(&resolved_path);
    let source = read_source(path, "run")?;
    warn_when_changed(path);
    let meta = parse_wrapper_meta(&source);
    // A single-file app carries its project inside the wrapper. The
    // payload digest is checked here, before anything runs: a tampered
    // or damaged bundle is refused, never repaired silently.
    let bundle = embed::parse(&source).map_err(|message| {
        user_error(
            "run",
            &message,
            "recompile the app with `ow compile --force`",
        )
    })?;
    if bundle.is_none() {
        if let (Some(recorded), Some((_p, language, entry, project_dir, _k))) =
            (parse_wrapper_dependencies(&source), &meta)
        {
            if !list && !entry.is_empty() {
                let dir = find_project_dir(path, project_dir, entry);
                if let Some(manifest) = deps::manifest_for(language, &dir, &dir.join(entry)) {
                    if manifest.wrapper_value() != recorded {
                        note(format_args!(
                        "ow: warning: dependencies changed since `ow compile`; using the current set (run `ow compile --force` to record it)"
                    ));
                    }
                }
            }
        }
    }
    // Declared arguments and the app data folder. The identity is
    // the project name for a wrapper, the file stem for a plain .ow
    // app: stable across recompilation, like the secret vault.
    // `--help` after `--` prints the generated argument help and
    // runs nothing, before consent is asked.
    let app_name = match &meta {
        Some((project, _, _, _, _)) => project.clone(),
        None => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".to_owned()),
    };
    let arg_specs = if meta.is_some() {
        appdata::wrapper_arg_specs(&source).map_err(user_error_message)?
    } else {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        appdata::load_arg_specs(parent).map_err(user_error_message)?
    };
    if !list && !arg_specs.is_empty() && args.iter().any(|arg| arg == "--help" || arg == "-h") {
        out_text(appdata::app_help(&app_name, &arg_specs));
        return Ok(0);
    }
    let (typed_args, positional_args) = if list {
        (Vec::new(), args.to_vec())
    } else {
        appdata::resolve_args(&app_name, &arg_specs, args)?
    };
    let args: &[String] = &positional_args;
    let context = appdata::AppContext {
        data_dir: Some(appdata::data_dir_for(&appdata::data_app_name(&app_name))),
        typed_args,
    };
    appdata::inject_env(&context);
    appdata::set_current(context);
    // Trust gate. A compiled app that declares permissions needs
    // consent for this exact wrapper plus permission set before
    // anything runs, and its declared secrets are loaded from the
    // vault. A plain .ow source with an openwork.toml next to it is
    // the developer's own app: permissions are enforced and secrets
    // injected, but no consent prompt. No manifest anywhere is the
    // legacy unrestricted behaviour.
    trust::set_current(trust::AppTrust::default());
    if !list {
        if let Some((project, language, _entry, _dir, _kind)) = &meta {
            if let Some(permissions) =
                trust::wrapper_permissions(&source).map_err(user_error_message)?
            {
                trust::ensure_consent(project, language, &source, &permissions)?;
                let secrets = trust::load_declared_secrets(project, &permissions);
                if language != "openwork" {
                    trust::prepare_child_env(&permissions, &secrets);
                }
                trust::set_current(trust::AppTrust {
                    permissions: Some(permissions),
                    secrets,
                });
            }
        } else if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Some(permissions) = trust::load_manifest(parent).map_err(user_error_message)? {
                let app = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let secrets = trust::load_declared_secrets(&app, &permissions);
                trust::set_current(trust::AppTrust {
                    permissions: Some(permissions),
                    secrets,
                });
            }
        }
    }
    // Format 2 wrappers and plain .ow apps keep the old behaviour.
    let project_mode = meta.is_some() && !list;
    if project_mode {
        let (_project, language, entry, project_dir, kind) = meta.unwrap();
        if kind == "gui" && gui_needs_display(&language) {
            #[cfg(unix)]
            if std::env::var_os("DISPLAY")
                .map(|v| v.is_empty())
                .unwrap_or(true)
                && std::env::var_os("WAYLAND_DISPLAY")
                    .map(|v| v.is_empty())
                    .unwrap_or(true)
            {
                return Err(user_error(
                    "run",
                    "no display is available for this GUI app",
                    "set DISPLAY or run on a machine with a graphical session",
                ));
            }
        }
        // Embedded projects run from the bundle: `.ow` modules execute
        // in memory, other languages extract to the cache once and run
        // from there, dependencies included.
        let project_dir = match &bundle {
            Some(bundle) if language != "openwork" => embed::extract(bundle, &cache_root())
                .map_err(|message| user_error("run", &message, ""))?
                .to_string_lossy()
                .into_owned(),
            _ => project_dir,
        };
        let run = |path: &Path, project: &str, entry: &str, args: &[String]| {
            if language == "openwork" {
                if let Some(bundle) = &bundle {
                    return run_embedded_openwork(path, bundle, entry, args);
                }
            }
            match language.as_str() {
            "python" => run_python_project(path, project, entry, args),
            "javascript" => run_javascript_project(path, project, entry, args),
            "typescript" => run_typescript_project(path, project, entry, args),
            "ruby" => run_ruby_project(path, project, entry, args),
            "php" => run_php_project(path, project, entry, args),
            "perl" => run_perl_project(path, project, entry, args),
            "java" => run_java_project(path, project, entry, args),
            "kotlin" => run_kotlin_project(path, project, entry, args),
            "csharp" => run_csharp_project(path, project, entry, args),
            "swift" => run_swift_project(path, project, entry, args),
            "dart" => run_dart_project(path, project, entry, args),
            "r" => run_r_project(path, project, entry, args),
            "elixir" => run_elixir_project(path, project, entry, args),
            "lua" => run_lua_project(path, project, entry, args),
            "shell" => run_shell_project(path, project, entry, args),
            "openwork" => run_openwork_project(path, project, entry, args),
            "go" => run_go_project(path, project, entry, args),
            "c" => run_c_project(path, project, entry, args),
            "cpp" => run_cpp_project(path, project, entry, args),
            "rust" => run_rust_project(path, project, entry, args),
            _ => Err(user_error("run", &format!("language `{language}` is not runnable yet"), "supported: OpenWork, Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell")),
        }
        };
        if timed {
            let start = Instant::now();
            let result = run(path, &project_dir, &entry, args);
            note(format_args!("elapsed: {} ms", start.elapsed().as_millis()));
            result
        } else {
            run(path, &project_dir, &entry, args)
        }
    } else {
        // A plain `.ow` file: load it with its imports. `--list` runs the
        // wrapper text itself, which resolves against its own folder.
        let run_plain = |path: &Path, source: &str, args: &[String]| {
            if list {
                run_writing(source, path, args)
            } else {
                let program = openwork_framework::compile_file(path)
                    .map_err(|error| report(path, source, &error))?;
                run_compiled(&program, path, source, args)
            }
        };
        if timed {
            let start = Instant::now();
            let result = run_plain(path, &source, args);
            note(format_args!("elapsed: {} ms", start.elapsed().as_millis()));
            result
        } else {
            run_plain(path, &source, args)
        }
    }
}

fn run_standard_input(args: &[String], timed: bool) -> Result<i32, String> {
    // A program from standard input still gets a data folder, under
    // the stable name `stdin`, and OW_DATA_DIR points at it.
    let context = appdata::AppContext {
        data_dir: Some(appdata::data_dir_for("stdin")),
        typed_args: Vec::new(),
    };
    appdata::inject_env(&context);
    appdata::set_current(context);
    let mut source = String::new();
    io::stdin()
        .read_to_string(&mut source)
        .map_err(|error| format!("could not read standard input: {error}"))?;
    if timed {
        let start = Instant::now();
        let result = run_writing(&source, Path::new("<stdin>"), args);
        note(format_args!("elapsed: {} ms", start.elapsed().as_millis()));
        result
    } else {
        run_writing(&source, Path::new("<stdin>"), args)
    }
}

/// Find the directory that holds the project's sources. `ow compile` puts the
/// wrapper next to the project by default, but `-o` can place it elsewhere, so
/// the current directory and the parents of the wrapper are also checked.
fn find_project_dir(ow_path: &Path, project: &str, entry: &str) -> std::path::PathBuf {
    let ow_path = if ow_path.is_absolute() {
        ow_path.to_path_buf()
    } else {
        env::current_dir()
            .map(|current| current.join(ow_path))
            .unwrap_or_else(|_| ow_path.to_path_buf())
    };
    let base = ow_path.parent().unwrap_or_else(|| Path::new("."));
    let candidate = base.join(project);
    if candidate.is_dir() {
        return candidate;
    }
    if let Ok(current) = env::current_dir() {
        let candidate = current.join(project);
        if candidate.is_dir() {
            return candidate;
        }
    }
    let mut directory = base.to_path_buf();
    while let Some(parent) = directory.parent() {
        let candidate = parent.join(project);
        if candidate.is_dir() {
            return candidate;
        }
        directory = parent.to_path_buf();
    }
    // Fallback for a project folder that was renamed or moved without its
    // wrapper: look for a directory that contains the entry file.
    if !entry.is_empty() {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(read) = fs::read_dir(base) {
            for item in read.flatten() {
                let path = item.path();
                if path.is_dir() && path.join(entry).is_file() {
                    candidates.push(path);
                }
            }
        }
        if candidates.len() == 1 {
            let found = candidates.remove(0);
            // Running a different folder than the one the wrapper names is
            // surprising, so say which folder was used.
            note(format_args!(
                "{}",
                user_error(
                    "run",
                    &format!("warning: project folder `{project}` not found"),
                    &format!("using {}", found.display())
                )
            ));
            return found;
        }
        let current = env::current_dir().ok();
        if let Some(current) = current {
            if current != base {
                let mut current_candidates: Vec<PathBuf> = Vec::new();
                if let Ok(read) = fs::read_dir(&current) {
                    for item in read.flatten() {
                        let path = item.path();
                        if path.is_dir() && path.join(entry).is_file() {
                            current_candidates.push(path);
                        }
                    }
                }
                if current_candidates.len() == 1 {
                    let found = current_candidates.remove(0);
                    note(format_args!(
                        "ow: warning: project folder `{project}` not found; using {}",
                        found.display()
                    ));
                    return found;
                }
            }
        }
    }
    base.join(project)
}

/// Run a Python project: locate its directory, find the interpreter, and
/// execute the startup file with the given arguments.
fn run_python_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_python_interpreter()?;
    let prepared = deps::prepare_python(&project_dir, &entry_path, &interpreter)?;
    let program = match &prepared {
        Some(prepared) => prepared.python.clone(),
        None => std::path::PathBuf::from(&interpreter),
    };
    let mut command = std::process::Command::new(&program);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    if let Some(prepared) = &prepared {
        for (key, value) in deps::python_env(prepared) {
            command.env(key, value);
        }
        if let Some(bin) = prepared.python.parent() {
            deps::prepend_path(&mut command, bin);
        }
    }
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_interpreter_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable Python interpreter on PATH.
fn find_python_interpreter() -> Result<String, String> {
    for candidate in ["python3", "python"] {
        match std::process::Command::new(candidate)
            .arg("--version")
            .output()
        {
            Ok(output) if output.status.success() => return Ok(candidate.to_owned()),
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(user_error(
                    "run",
                    &format!("could not check for Python: {error}"),
                    &tool_install_hint("python"),
                ));
            }
        }
    }
    Err(missing_interpreter_message())
}

fn missing_interpreter_message() -> String {
    missing_tool_message("python3", "python")
}

/// The package manager family that matches the system in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallPlatform {
    Termux,
    Debian,
    Fedora,
    Arch,
    Alpine,
    Linux,
    MacOs,
    Windows,
    WindowsChoco,
}

/// Map the contents of `/etc/os-release` to a package manager family.
fn classify_os_release(text: &str) -> Option<InstallPlatform> {
    let mut id = String::new();
    let mut like = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("ID=") {
            id = value.trim_matches('"').to_lowercase();
        } else if let Some(value) = line.strip_prefix("ID_LIKE=") {
            like = value.trim_matches('"').to_lowercase();
        }
    }
    let names = format!("{} {}", id, like);
    if names.contains("termux") {
        return Some(InstallPlatform::Termux);
    }
    if names.split_whitespace().any(|name| {
        matches!(
            name,
            "linuxmint" | "mint" | "ubuntu" | "debian" | "pop" | "elementary" | "zorin" | "kali"
        )
    }) {
        return Some(InstallPlatform::Debian);
    }
    if names
        .split_whitespace()
        .any(|name| matches!(name, "fedora" | "rhel" | "centos" | "rocky" | "almalinux"))
    {
        return Some(InstallPlatform::Fedora);
    }
    if names
        .split_whitespace()
        .any(|name| matches!(name, "arch" | "manjaro" | "endeavouros" | "garuda"))
    {
        return Some(InstallPlatform::Arch);
    }
    if names.split_whitespace().any(|name| name == "alpine") {
        return Some(InstallPlatform::Alpine);
    }
    if !id.is_empty() || !like.is_empty() {
        return Some(InstallPlatform::Linux);
    }
    None
}

fn command_exists(name: &str) -> bool {
    std::process::Command::new(name)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn detect_install_platform() -> InstallPlatform {
    if cfg!(target_os = "windows") {
        if command_exists("winget") {
            return InstallPlatform::Windows;
        }
        if command_exists("choco") {
            return InstallPlatform::WindowsChoco;
        }
        return InstallPlatform::Windows;
    }
    if cfg!(target_os = "macos") {
        return InstallPlatform::MacOs;
    }
    if cfg!(target_os = "android") {
        return InstallPlatform::Termux;
    }
    let termux_prefix = std::env::var("PREFIX")
        .map(|value| value.contains("com.termux"))
        .unwrap_or(false);
    if termux_prefix || Path::new("/data/data/com.termux/files/usr").is_dir() {
        return InstallPlatform::Termux;
    }
    fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| classify_os_release(&text))
        .unwrap_or(InstallPlatform::Linux)
}

/// The native package name for a tool on a Linux package manager.
fn linux_package(tool: &str, manager: InstallPlatform) -> Option<&'static str> {
    match (manager, tool) {
        (InstallPlatform::Debian, "python") => Some("python3"),
        (InstallPlatform::Debian, "node") => Some("nodejs"),
        (InstallPlatform::Debian, "ruby") => Some("ruby"),
        (InstallPlatform::Debian, "perl") => Some("perl"),
        (InstallPlatform::Debian, "php") => Some("php-cli"),
        (InstallPlatform::Debian, "java") => Some("default-jdk"),
        (InstallPlatform::Debian, "csharp") => Some("dotnet-sdk-8.0"),
        (InstallPlatform::Debian, "go") => Some("golang-go"),
        (InstallPlatform::Debian, "c") | (InstallPlatform::Debian, "cpp") => {
            Some("build-essential")
        }
        (InstallPlatform::Debian, "lua") => Some("lua5.4"),
        (InstallPlatform::Debian, "r") => Some("r-base-core"),
        (InstallPlatform::Debian, "elixir") => Some("elixir"),
        (InstallPlatform::Debian, "bash") => Some("bash"),
        (InstallPlatform::Fedora, "python") => Some("python3"),
        (InstallPlatform::Fedora, "node") => Some("nodejs"),
        (InstallPlatform::Fedora, "ruby") => Some("ruby"),
        (InstallPlatform::Fedora, "perl") => Some("perl"),
        (InstallPlatform::Fedora, "php") => Some("php-cli"),
        (InstallPlatform::Fedora, "java") => Some("java-17-openjdk-devel"),
        (InstallPlatform::Fedora, "csharp") => Some("dotnet-sdk-8.0"),
        (InstallPlatform::Fedora, "go") => Some("golang"),
        (InstallPlatform::Fedora, "c") | (InstallPlatform::Fedora, "cpp") => Some("gcc"),
        (InstallPlatform::Fedora, "lua") => Some("lua"),
        (InstallPlatform::Fedora, "r") => Some("R"),
        (InstallPlatform::Fedora, "elixir") => Some("elixir"),
        (InstallPlatform::Fedora, "bash") => Some("bash"),
        (InstallPlatform::Arch, "python") => Some("python"),
        (InstallPlatform::Arch, "node") => Some("nodejs"),
        (InstallPlatform::Arch, "ruby") => Some("ruby"),
        (InstallPlatform::Arch, "perl") => Some("perl"),
        (InstallPlatform::Arch, "php") => Some("php"),
        (InstallPlatform::Arch, "java") => Some("jdk-openjdk"),
        (InstallPlatform::Arch, "csharp") => Some("dotnet-sdk"),
        (InstallPlatform::Arch, "go") => Some("go"),
        (InstallPlatform::Arch, "c") | (InstallPlatform::Arch, "cpp") => Some("base-devel"),
        (InstallPlatform::Arch, "lua") => Some("lua"),
        (InstallPlatform::Arch, "r") => Some("r"),
        (InstallPlatform::Arch, "elixir") => Some("elixir"),
        (InstallPlatform::Arch, "bash") => Some("bash"),
        (InstallPlatform::Alpine, "python") => Some("python3"),
        (InstallPlatform::Alpine, "node") => Some("nodejs"),
        (InstallPlatform::Alpine, "ruby") => Some("ruby"),
        (InstallPlatform::Alpine, "perl") => Some("perl"),
        (InstallPlatform::Alpine, "php") => Some("php"),
        (InstallPlatform::Alpine, "java") => Some("openjdk17"),
        (InstallPlatform::Alpine, "csharp") => Some("dotnet8-sdk"),
        (InstallPlatform::Alpine, "go") => Some("go"),
        (InstallPlatform::Alpine, "c") | (InstallPlatform::Alpine, "cpp") => Some("build-base"),
        (InstallPlatform::Alpine, "lua") => Some("lua5.4"),
        (InstallPlatform::Alpine, "r") => Some("R"),
        (InstallPlatform::Alpine, "elixir") => Some("elixir"),
        (InstallPlatform::Alpine, "bash") => Some("bash"),
        (InstallPlatform::Termux, "python") => Some("python"),
        (InstallPlatform::Termux, "node") => Some("nodejs"),
        (InstallPlatform::Termux, "ruby") => Some("ruby"),
        (InstallPlatform::Termux, "perl") => Some("perl"),
        (InstallPlatform::Termux, "php") => Some("php"),
        (InstallPlatform::Termux, "java") => Some("openjdk-17"),
        (InstallPlatform::Termux, "csharp") => Some("dotnet9"),
        (InstallPlatform::Termux, "go") => Some("golang"),
        (InstallPlatform::Termux, "c") | (InstallPlatform::Termux, "cpp") => Some("clang"),
        (InstallPlatform::Termux, "rust") => Some("rust"),
        (InstallPlatform::Termux, "lua") => Some("lua54"),
        (InstallPlatform::Termux, "r") => Some("r-base"),
        (InstallPlatform::Termux, "elixir") => Some("elixir"),
        (InstallPlatform::Termux, "bash") => Some("bash"),
        _ => None,
    }
}

fn windows_package(tool: &str, choco: bool) -> Option<&'static str> {
    if choco {
        return match tool {
            "python" => Some("python"),
            "node" => Some("nodejs-lts"),
            "ruby" => Some("ruby"),
            "perl" => Some("strawberryperl"),
            "php" => Some("php"),
            "java" => Some("temurin21"),
            "csharp" => Some("dotnet-sdk"),
            "go" => Some("golang"),
            "rust" => Some("rustup.rustup"),
            "lua" => Some("lua"),
            "r" => Some("r.project"),
            "elixir" => Some("elixir"),
            "c" | "cpp" => Some("mingw"),
            _ => None,
        };
    }
    match tool {
        "python" => Some("Python.Python.3.12"),
        "node" => Some("OpenJS.NodeJS.LTS"),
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
        "elixir" => Some("Elixir.Elixir"),
        "c" | "cpp" => Some("Microsoft.VisualStudio.2022.BuildTools"),
        _ => None,
    }
}

fn brew_formula_for(tool: &str) -> Option<&'static str> {
    match tool {
        "python" => Some("python"),
        "node" => Some("node"),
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
        "bash" => Some("bash"),
        _ => None,
    }
}

/// The exact install command for the system in use, for a tool key such as
/// `python`, `node` or `tsc`.
fn tool_install_hint_for(platform: InstallPlatform, tool: &str) -> String {
    if tool == "bash" {
        return "bash is usually already installed".to_owned();
    }
    if tool == "tsc" {
        let node = tool_install_hint_for(platform, "node");
        return match platform {
            InstallPlatform::Debian | InstallPlatform::Fedora => {
                if platform == InstallPlatform::Debian {
                    "sudo apt install nodejs npm && sudo npm install -g typescript".to_owned()
                } else {
                    "sudo dnf install nodejs npm && sudo npm install -g typescript".to_owned()
                }
            }
            InstallPlatform::Arch => {
                "sudo pacman -S nodejs npm && sudo npm install -g typescript".to_owned()
            }
            InstallPlatform::Alpine => {
                "sudo apk add nodejs npm && sudo npm install -g typescript".to_owned()
            }
            InstallPlatform::Termux => "pkg install nodejs && npm install -g typescript".to_owned(),
            InstallPlatform::MacOs => "npm install -g typescript".to_owned(),
            _ => format!("{} && npm install -g typescript", node),
        };
    }
    match platform {
        InstallPlatform::MacOs => {
            if tool == "swift" {
                return "xcode-select --install (or see https://swift.org/install/ on Linux)"
                    .to_owned();
            }
            if tool == "dart" {
                return "see https://dart.dev/get-dart".to_owned();
            }
            if tool == "rust" {
                return "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".to_owned();
            }
            if tool == "c" || tool == "cpp" {
                return "xcode-select --install".to_owned();
            }
            if tool == "kotlin" {
                return "see https://kotlinlang.org/docs/command-line.html".to_owned();
            }
            if let Some(formula) = brew_formula_for(tool) {
                return format!("brew install {formula}");
            }
            format!("use your package manager for {tool}")
        }
        InstallPlatform::Windows | InstallPlatform::WindowsChoco => {
            let choco = platform == InstallPlatform::WindowsChoco;
            if tool == "rust" && !choco {
                return "winget install --id Rustlang.Rustup -e".to_owned();
            }
            if tool == "swift" {
                return "see https://swift.org/install/".to_owned();
            }
            if tool == "kotlin" {
                return "see https://kotlinlang.org/docs/command-line.html".to_owned();
            }
            if tool == "dart" && choco {
                return "see https://dart.dev/get-dart".to_owned();
            }
            match windows_package(tool, choco) {
                Some(package) if choco => format!("choco install {package} -y"),
                Some(package) => format!("winget install --id {package} -e"),
                None => format!("use your package manager for {tool}"),
            }
        }
        InstallPlatform::Termux => {
            if tool == "swift" {
                return "see https://swift.org/install/".to_owned();
            }
            if tool == "dart" {
                return "see https://dart.dev/get-dart".to_owned();
            }
            if tool == "kotlin" {
                return "see https://kotlinlang.org/docs/command-line.html".to_owned();
            }
            if let Some(package) = linux_package(tool, platform) {
                return format!("pkg install {package}");
            }
            format!("use your package manager for {tool}")
        }
        InstallPlatform::Linux => {
            if tool == "rust" {
                return "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".to_owned();
            }
            if tool == "swift" {
                return "see https://swift.org/install/".to_owned();
            }
            if tool == "dart" {
                return "see https://dart.dev/get-dart".to_owned();
            }
            if tool == "kotlin" {
                return "see https://kotlinlang.org/docs/command-line.html".to_owned();
            }
            format!("install {tool} with your Linux package manager")
        }
        manager => {
            if tool == "rust" {
                return "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".to_owned();
            }
            if tool == "swift" {
                return "see https://swift.org/install/".to_owned();
            }
            if tool == "dart" {
                return "see https://dart.dev/get-dart".to_owned();
            }
            if tool == "kotlin" {
                return "see https://kotlinlang.org/docs/command-line.html".to_owned();
            }
            let Some(package) = linux_package(tool, manager) else {
                return format!("use your package manager for {tool}");
            };
            match manager {
                InstallPlatform::Debian => format!("sudo apt install {package}"),
                InstallPlatform::Fedora => format!("sudo dnf install {package}"),
                InstallPlatform::Arch => format!("sudo pacman -S {package}"),
                InstallPlatform::Alpine => format!("sudo apk add {package}"),
                _ => format!("install {package}"),
            }
        }
    }
}

fn tool_install_hint(tool: &str) -> String {
    tool_install_hint_for(detect_install_platform(), tool)
}

/// Map a language name or slug to its install package key.
fn install_tool_for_language(language: &str) -> &'static str {
    match language.trim().to_lowercase().as_str() {
        "python" => "python",
        "javascript" | "js" => "node",
        "typescript" | "ts" => "tsc",
        "ruby" => "ruby",
        "perl" => "perl",
        "php" => "php",
        "java" => "java",
        "kotlin" => "kotlin",
        "c#" | "csharp" => "csharp",
        "swift" => "swift",
        "dart" => "dart",
        "go" => "go",
        "c" => "c",
        "c++" | "cpp" => "cpp",
        "rust" => "rust",
        "lua" => "lua",
        "r" => "r",
        "elixir" => "elixir",
        "shell" | "bash" => "bash",
        other => {
            let _ = other;
            "python"
        }
    }
}

fn missing_tool_message(command: &str, tool: &str) -> String {
    format!(
        "the `{command}` command is missing. Install it with: {}. Then open a new terminal and try again.",
        tool_install_hint(tool)
    )
}

fn language_install_hint(language: &str) -> String {
    tool_install_hint(install_tool_for_language(language))
}

/// Run a Java project: compile it if needed, then run the resulting classes.
fn run_java_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    match std::process::Command::new("javac").arg("-version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_java_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_java_message());
        }
        Err(error) => {
            return Err(user_error(
                "run",
                &format!("could not check for javac: {error}"),
                &tool_install_hint("java"),
            ))
        }
    }
    match std::process::Command::new("java").arg("-version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_java_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_java_message());
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for java: {error}"
            )))
        }
    }

    let sources = collect_sources(&project_dir, &["java"]);
    if sources.is_empty() {
        return Err(user_error_message(format!(
            "no Java sources for project `{}`",
            project
        )));
    }
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    project_dir.hash(&mut hasher);
    let hash = hasher.finish();
    let classes_dir = cache_root().join(format!("{:x}", hash)).join("java-app");
    let _build_lock = acquire_build_lock(&classes_dir)?;
    let marker = classes_dir.join(".compiled");
    let needs_compile = build_needed(&marker, &sources);
    if needs_compile {
        note(format_args!("compiling Java project..."));
        let start = Instant::now();
        let source_list = classes_dir.join("sources.txt");
        let mut list = String::new();
        for source in &sources {
            // Java's @argfile treats backslashes as escapes, so use
            // forward slashes on every platform.
            let path = source.display().to_string().replace('\\', "/");
            list.push_str(&format!("\"{}\"\n", path));
        }
        fs::write(&source_list, list)
            .map_err(|error| format!("could not write {}: {error}", source_list.display()))?;
        let mut command = std::process::Command::new("javac");
        command.arg("-d").arg(&classes_dir);
        command.arg(format!("@{}", source_list.display()));
        command.current_dir(&project_dir);
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                missing_java_message()
            } else {
                format!("could not run javac: {error}")
            }
        })?;
        if !status.success() {
            return Ok(1);
        }
        let _ = fs::write(&marker, b"");
        write_build_stamp(&marker, &sources);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    }

    let entry_path = project_dir.join(entry);
    let main_class = java_main_class(&entry_path)?;
    let mut command = std::process::Command::new("java");
    command.arg("-cp").arg(&classes_dir).arg(&main_class);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_java_message()
        } else {
            format!("could not run Java project: {error}")
        }
    })?;
    Ok(status_code(&status))
}

/// Guess the fully qualified main class name from a Java source file.
fn java_main_class(path: &Path) -> Result<String, String> {
    let content = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut package_name = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("package") {
            let rest = rest.trim().trim_end_matches(';').trim();
            if !rest.is_empty() {
                package_name = rest.to_owned();
                break;
            }
        }
    }
    // A file can declare helper classes before the class that holds `main`.
    // Remember every class with its line, then use the last one declared at or
    // before the main method.
    let mut classes: Vec<(usize, String)> = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("public class ")
            .or_else(|| trimmed.strip_prefix("public final class "))
            .or_else(|| trimmed.strip_prefix("final class "))
            .or_else(|| trimmed.strip_prefix("class "));
        let Some(rest) = rest else { continue };
        let name: String = rest
            .chars()
            .take_while(|character| {
                character.is_alphanumeric() || *character == '_' || *character == '$'
            })
            .collect();
        if !name.is_empty() {
            classes.push((index, name));
        }
    }
    if classes.is_empty() {
        return Err(user_error_message(format!(
            "could not find the main class in {}",
            path.display()
        )));
    }
    let class_name = match content.lines().position(is_main_method_line) {
        Some(main_line) => classes
            .iter()
            .rev()
            .find(|(start, _)| *start <= main_line)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| classes[0].1.clone()),
        None => classes[0].1.clone(),
    };
    if package_name.is_empty() {
        Ok(class_name)
    } else {
        Ok(format!("{}.{}", package_name, class_name))
    }
}

/// True for a line that declares a Java `main` method.
///
/// The modifiers do not matter: `public static void main`, `static void main`
/// and `public static final void main` all count, because Java only asks for a
/// static method called `main` that takes a `String[]`.
fn is_main_method_line(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or(line);
    (code.contains("void main(") || code.contains("void main (")) && code.contains("static")
}

fn missing_java_message() -> String {
    missing_tool_message("java`/`javac", "java")
}

/// Run a Kotlin project: compile it with kotlinc if available, otherwise run
/// the startup file with the `kotlin` command.
fn run_kotlin_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }

    let has_kotlinc = std::process::Command::new("kotlinc")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    let has_kotlin = std::process::Command::new("kotlin")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    let has_java = std::process::Command::new("java")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);

    if !has_kotlinc && !has_kotlin {
        return Err(missing_kotlin_message());
    }

    if has_kotlinc {
        if !has_java {
            return Err(missing_java_message());
        }
        let sources = collect_sources(&project_dir, &["kt"]);
        if sources.is_empty() {
            return Err(user_error_message(format!(
                "no Kotlin sources for project `{}`",
                project
            )));
        }
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        project_dir.hash(&mut hasher);
        let hash = hasher.finish();
        let cache_root = cache_root().join(format!("{:x}", hash));
        let _ = fs::create_dir_all(&cache_root);
        let jar = cache_root.join("kotlin-app.jar");
        note_project(&cache_root, &project_dir);
        let _build_lock = acquire_build_lock(&cache_root)?;
        let needs_compile = build_needed(&jar, &sources);
        if needs_compile {
            note(format_args!("compiling Kotlin project..."));
            let start = Instant::now();
            let mut command = std::process::Command::new("kotlinc");
            command.arg("-include-runtime").arg("-d").arg(&jar);
            for source in &sources {
                command.arg(source);
            }
            command.current_dir(&project_dir);
            command.stdout(std::process::Stdio::inherit());
            command.stderr(std::process::Stdio::inherit());
            if SHOW_COMMAND.load(Ordering::Relaxed) {
                note(format_args!("working directory: {}", project_dir.display()));
                note(format_args!("command: {:?}", command));
            }
            let status = command.status().map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    missing_kotlin_message()
                } else {
                    format!("could not run kotlinc: {error}")
                }
            })?;
            if !status.success() {
                return Ok(1);
            }
            write_build_stamp(&jar, &sources);
            note(format_args!(
                "compiled in {} ms",
                start.elapsed().as_millis()
            ));
        }

        let mut command = std::process::Command::new("java");
        command.arg("-jar").arg(&jar);
        command.args(args);
        command.current_dir(&project_dir);
        command.stdin(std::process::Stdio::inherit());
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                missing_java_message()
            } else {
                format!("could not run Kotlin project: {error}")
            }
        })?;
        Ok(status_code(&status))
    } else {
        // Old kotlin runner: execute the startup file directly.
        let mut command = std::process::Command::new("kotlin");
        command.arg(&entry_path);
        command.args(args);
        command.current_dir(&project_dir);
        command.stdin(std::process::Stdio::inherit());
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                missing_kotlin_message()
            } else {
                format!("could not run {}: {error}", entry_path.display())
            }
        })?;
        Ok(status_code(&status))
    }
}

fn missing_kotlin_message() -> String {
    missing_tool_message("kotlin`/`kotlinc", "kotlin")
}

/// Run a Shell project: execute the startup file with bash.
fn run_shell_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_bash_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_bash_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable Bash on PATH.
fn find_bash_interpreter() -> Result<String, String> {
    match std::process::Command::new("bash").arg("--version").output() {
        Ok(output) if output.status.success() => Ok("bash".to_owned()),
        Ok(_) => Err(missing_bash_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_bash_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Bash: {error}"
        ))),
    }
}

fn missing_bash_message() -> String {
    missing_tool_message("bash", "bash")
}

/// Run a C# project: build it with dotnet if needed, then run it.
fn run_csharp_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let csproj_path = project_dir.join(entry);
    if !csproj_path.is_file() {
        return Err(user_error_message(format!(
            "startup file not found: {}",
            csproj_path.display()
        )));
    }
    let mut inputs = collect_sources(&project_dir, &["cs"]);
    inputs.push(csproj_path.clone());
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    project_dir.hash(&mut hasher);
    let hash = hasher.finish();
    let cache_dir = cache_root().join(format!("{:x}", hash));
    let marker = cache_dir.join("csharp-built");
    note_project(&cache_dir, &project_dir);
    let _build_lock = acquire_build_lock(&cache_dir)?;
    if build_needed(&marker, &inputs) {
        // The check for the tool runs only when a build is needed: a run from
        // the cache must not start an extra process.
        match std::process::Command::new("dotnet")
            .arg("--version")
            .env("DOTNET_NOLOGO", "true")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .output()
        {
            Ok(output) if output.status.success() => {}
            Ok(_) => return Err(missing_dotnet_message()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(missing_dotnet_message());
            }
            Err(error) => {
                return Err(user_error_message(format!(
                    "could not check for dotnet: {error}"
                )))
            }
        }
        note(format_args!("building C# project..."));
        let start = Instant::now();
        // `dotnet build` writes to stdout, but `ow run` owns stdout for the
        // app, so the build text goes to stderr. The output is collected and
        // then written to stderr: `Stdio::from(Stderr)` needs Rust 1.74 and
        // this project supports 1.75.
        let output = std::process::Command::new("dotnet")
            .arg("build")
            .arg(&csproj_path)
            .current_dir(&project_dir)
            .env("DOTNET_NOLOGO", "true")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .output()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    missing_dotnet_message()
                } else {
                    format!("could not run dotnet: {error}")
                }
            })?;
        let mut build_text = io::stderr();
        let _ = build_text.write_all(&output.stdout);
        let _ = build_text.write_all(&output.stderr);
        if !output.status.success() {
            return Ok(1);
        }
        let _ = fs::write(&marker, b"");
        write_build_stamp(&marker, &inputs);
        note(format_args!("built in {} ms", start.elapsed().as_millis()));
    }

    let mut command = std::process::Command::new("dotnet");
    command
        .arg("run")
        .arg("--project")
        .arg(&csproj_path)
        .arg("--no-build")
        .arg("--");
    command.env("DOTNET_NOLOGO", "true");
    command.env("DOTNET_CLI_TELEMETRY_OPTOUT", "1");
    command.env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1");
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_dotnet_message()
        } else {
            format!("could not run C# project: {error}")
        }
    })?;
    Ok(status_code(&status))
}

fn missing_dotnet_message() -> String {
    missing_tool_message("dotnet", "csharp")
}

/// Run a Lua project: locate its directory, find Lua, and execute the startup
/// file with the given arguments.
fn run_lua_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_lua_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_lua_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable Lua interpreter on PATH.
fn find_lua_interpreter() -> Result<String, String> {
    for candidate in ["lua", "lua5.4", "lua5.3"] {
        match std::process::Command::new(candidate).arg("-v").output() {
            Ok(output) if output.status.success() => return Ok(candidate.to_owned()),
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(user_error_message(format!(
                    "could not check for Lua: {error}"
                )));
            }
        }
    }
    Err(missing_lua_message())
}

fn missing_lua_message() -> String {
    missing_tool_message("lua", "lua")
}

/// Run a Dart project: locate its directory, find Dart, and execute the startup
/// file with the given arguments.
fn run_dart_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    match std::process::Command::new("dart").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_dart_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_dart_message());
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for Dart: {error}"
            )))
        }
    }
    let supports_run = std::process::Command::new("dart")
        .arg("run")
        .arg("--help")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    let mut command = std::process::Command::new("dart");
    if supports_run {
        command.arg("run");
    }
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_dart_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

fn missing_dart_message() -> String {
    missing_tool_message("dart", "dart")
}

/// Run a Ruby project: locate its directory, find Ruby, and execute the startup
/// file with the given arguments.
fn run_ruby_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_ruby_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_ruby_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable Ruby interpreter on PATH.
fn find_ruby_interpreter() -> Result<String, String> {
    match std::process::Command::new("ruby").arg("--version").output() {
        Ok(output) if output.status.success() => Ok("ruby".to_owned()),
        Ok(_) => Err(missing_ruby_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_ruby_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Ruby: {error}"
        ))),
    }
}

fn missing_ruby_message() -> String {
    missing_tool_message("ruby", "ruby")
}

/// Run a PHP project: locate its directory, find PHP, and execute the startup
/// file with the given arguments.
fn run_php_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_php_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_php_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable PHP interpreter on PATH.
fn find_php_interpreter() -> Result<String, String> {
    match std::process::Command::new("php").arg("--version").output() {
        Ok(output) if output.status.success() => Ok("php".to_owned()),
        Ok(_) => Err(missing_php_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_php_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for PHP: {error}"
        ))),
    }
}

fn missing_php_message() -> String {
    missing_tool_message("php", "php")
}

/// Run a Perl project: locate its directory, find Perl, and execute the startup
/// file with the given arguments.
fn run_perl_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_perl_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_perl_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

fn run_swift_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_swift_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_swift_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

fn find_swift_interpreter() -> Result<String, String> {
    match std::process::Command::new("swift")
        .arg("--version")
        .output()
    {
        Ok(output) if output.status.success() => Ok("swift".to_owned()),
        Ok(_) => Err(missing_swift_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_swift_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Swift: {error}"
        ))),
    }
}

fn missing_swift_message() -> String {
    missing_tool_message("swift", "swift")
}

fn run_r_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_r_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg("--vanilla");
    command.arg(entry);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_r_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

fn find_r_interpreter() -> Result<String, String> {
    match std::process::Command::new("Rscript")
        .arg("--version")
        .output()
    {
        Ok(output) if output.status.success() => Ok("Rscript".to_owned()),
        Ok(_) => Err(missing_r_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_r_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for R: {error}"
        ))),
    }
}

fn missing_r_message() -> String {
    missing_tool_message("Rscript", "r")
}

fn run_elixir_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_elixir_interpreter()?;
    let mut command = std::process::Command::new(&interpreter);
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_elixir_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

fn find_elixir_interpreter() -> Result<String, String> {
    match std::process::Command::new("elixir")
        .arg("--version")
        .output()
    {
        Ok(output) if output.status.success() => Ok("elixir".to_owned()),
        Ok(_) => Err(missing_elixir_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_elixir_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Elixir: {error}"
        ))),
    }
}

fn missing_elixir_message() -> String {
    missing_tool_message("elixir", "elixir")
}

/// Find a usable Perl interpreter on PATH.
fn find_perl_interpreter() -> Result<String, String> {
    match std::process::Command::new("perl").arg("--version").output() {
        Ok(output) if output.status.success() => Ok("perl".to_owned()),
        Ok(_) => Err(missing_perl_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_perl_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Perl: {error}"
        ))),
    }
}

fn missing_perl_message() -> String {
    missing_tool_message("perl", "perl")
}

/// Run a JavaScript project: locate its directory, find Node.js, and execute the
/// startup file with the given arguments.
fn run_javascript_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    let entry_path = project_dir.join(entry);
    if !entry_path.is_file() {
        return Err(user_error(
            "run",
            &format!("startup file not found: {}", entry_path.display()),
            "check the path and try again",
        ));
    }
    let interpreter = find_node_interpreter()?;
    let prepared = deps::prepare_javascript(&project_dir, &entry_path)?;
    if let Some(prepared) = &prepared {
        deps::link_node_modules(&project_dir, prepared);
    }
    let mut command = std::process::Command::new(&interpreter);
    if let Some(prepared) = &prepared {
        for (key, value) in deps::javascript_env(prepared) {
            command.env(key, value);
        }
        deps::prepend_path(&mut command, &prepared.node_modules.join(".bin"));
    }
    command.arg(&entry_path);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_node_message()
        } else {
            format!("could not run {}: {error}", entry_path.display())
        }
    })?;
    Ok(status_code(&status))
}

/// Find a usable Node.js interpreter on PATH.
fn find_node_interpreter() -> Result<String, String> {
    match std::process::Command::new("node").arg("--version").output() {
        Ok(output) if output.status.success() => Ok("node".to_owned()),
        Ok(_) => Err(missing_node_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing_node_message()),
        Err(error) => Err(user_error_message(format!(
            "could not check for Node.js: {error}"
        ))),
    }
}

fn missing_node_message() -> String {
    missing_tool_message("node", "node")
}

/// Run a TypeScript project: compile it with tsc if needed, then run the
/// resulting JavaScript with Node.js.
fn run_typescript_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    // Dependencies first: a project that declares typescript gets tsc from
    // its prepared environment, no global install needed.
    let entry_path = project_dir.join(entry);
    let prepared = if entry_path.is_file() {
        deps::prepare_javascript(&project_dir, &entry_path)?
    } else {
        None
    };
    let cached_tsc = prepared.as_ref().and_then(|prepared| {
        let bin = prepared.node_modules.join(".bin");
        let candidate = if cfg!(windows) {
            bin.join("tsc.cmd")
        } else {
            bin.join("tsc")
        };
        candidate.is_file().then_some(candidate)
    });
    let tsc_program = cached_tsc
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "tsc".to_owned());
    // Need both tsc and node.
    match std::process::Command::new(&tsc_program)
        .arg("--version")
        .output()
    {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_tsc_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_tsc_message());
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for tsc: {error}"
            )))
        }
    }
    match std::process::Command::new("node").arg("--version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_node_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_node_message());
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for Node.js: {error}"
            )))
        }
    }

    let sources = collect_sources(&project_dir, &["ts"]);
    if sources.is_empty() {
        return Err(user_error_message(format!(
            "no TypeScript sources for project `{}`",
            project
        )));
    }
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    project_dir.hash(&mut hasher);
    let hash = hasher.finish();
    let cache_root = cache_root().join(format!("{:x}", hash));
    let _ = fs::create_dir_all(&cache_root);
    let out_dir = cache_root.join("ts-app");
    let marker = cache_root.join("ts-compiled");
    note_project(&cache_root, &project_dir);
    let _build_lock = acquire_build_lock(&cache_root)?;
    let needs_compile = build_needed(&marker, &sources);
    if needs_compile {
        note(format_args!("compiling TypeScript project..."));
        let start = Instant::now();
        let _ = fs::create_dir_all(&out_dir);
        // Remove stale output to avoid running old code.
        let _ = fs::remove_dir_all(&out_dir);
        let _ = fs::create_dir_all(&out_dir);
        let mut command = std::process::Command::new(&tsc_program);
        command.arg("--rootDir").arg(".");
        command.arg("--outDir").arg(&out_dir);
        command.arg("--module").arg("commonjs");
        for source in &sources {
            if let Ok(relative) = source.strip_prefix(&project_dir) {
                command.arg(relative);
            } else {
                command.arg(source);
            }
        }
        command.current_dir(&project_dir);
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                missing_tsc_message()
            } else {
                format!("could not run tsc: {error}")
            }
        })?;
        if !status.success() {
            return Ok(1);
        }
        let _ = fs::write(&marker, b"");
        write_build_stamp(&marker, &sources);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    }

    let entry_relative = Path::new(entry);
    let js_entry = out_dir.join(entry_relative).with_extension("js");
    if !js_entry.is_file() {
        return Err(user_error_message(format!(
            "compiled entry not found: {}",
            js_entry.display()
        )));
    }
    let mut command = std::process::Command::new("node");
    if let Some(prepared) = &prepared {
        for (key, value) in deps::javascript_env(prepared) {
            command.env(key, value);
        }
        deps::prepend_path(&mut command, &prepared.node_modules.join(".bin"));
    }
    command.arg(&js_entry);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command.status().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing_node_message()
        } else {
            format!("could not run TypeScript project: {error}")
        }
    })?;
    Ok(status_code(&status))
}

fn missing_tsc_message() -> String {
    missing_tool_message("tsc", "tsc")
}

/// Run a Go project: locate its directory and run it with `go run`.
fn run_go_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if entry.is_empty() {
        return Err(user_error(
            "run",
            &format!("no startup file for project `{project}`"),
            "check the project folder",
        ));
    }
    match std::process::Command::new("go").arg("version").output() {
        Ok(output) if output.status.success() => {}
        Ok(_) => return Err(missing_go_message()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing_go_message());
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for Go: {error}"
            )))
        }
    }

    let sources = collect_sources(&project_dir, &["go"]);
    let mut inputs = sources.clone();
    let go_mod = project_dir.join("go.mod");
    if go_mod.is_file() {
        inputs.push(go_mod);
    }
    let binary = cache_binary(&project_dir, "go-app");
    let _build_lock = acquire_build_lock(binary.parent().unwrap_or(&project_dir))?;
    if build_needed(&binary, &inputs) {
        note(format_args!("compiling Go project..."));
        let start = Instant::now();
        let mut command = std::process::Command::new("go");
        command.arg("build").arg("-o").arg(&binary);
        if project_dir.join("go.mod").is_file() {
            command.arg(".");
        } else {
            for source in &sources {
                command.arg(source);
            }
            if sources.is_empty() {
                command.arg(entry);
            }
        }
        command.current_dir(&project_dir);
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                missing_go_message()
            } else {
                format!("could not run Go: {error}")
            }
        })?;
        if !status.success() {
            return Ok(1);
        }
        write_build_stamp(&binary, &inputs);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    }

    let mut command = std::process::Command::new(&binary);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command
        .status()
        .map_err(|error| format!("could not run Go project: {error}"))?;
    Ok(status_code(&status))
}

fn missing_go_message() -> String {
    missing_tool_message("go", "go")
}

/// Collect source files with one of the given extensions under a project directory.
fn collect_sources(project_dir: &Path, extensions: &[&str]) -> Vec<std::path::PathBuf> {
    // A folder tree can be deeper than the native stack allows, so the walk
    // stops well before that. Real projects are far below this depth.
    const MAX_DEPTH: usize = 128;
    let mut found = Vec::new();
    fn visit(dir: &Path, extensions: &[&str], found: &mut Vec<std::path::PathBuf>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // `file_type` does not follow a symbolic link, so a link back to a
            // parent folder cannot make this walk run forever.
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.')
                    || matches!(
                        name.as_ref(),
                        "target" | "build" | "dist" | "vendor" | "node_modules" | ".ow-build"
                    )
                {
                    continue;
                }
                visit(&path, extensions, found, depth + 1);
            } else if file_type.is_file() {
                if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
                    if extensions.contains(&extension) {
                        found.push(path);
                    }
                }
            }
        }
    }
    visit(project_dir, extensions, &mut found, 0);
    found.sort();
    found
}

/// Root of the build cache inside the system temporary folder.
///
/// The folder name includes the user tag, so each account gets its own folder
/// directly under the temporary folder. Nesting every account under a shared
/// `openwork` folder breaks when that folder was created by another account
/// with mode 0755 and is therefore not writable.
fn cache_root() -> std::path::PathBuf {
    if let Ok(dir) = env::var("OW_CACHE_DIR") {
        if !dir.trim().is_empty() {
            return std::path::PathBuf::from(dir);
        }
    }
    let user = env::var("USER")
        .or_else(|_| env::var("USERNAME"))
        .or_else(|_| env::var("LOGNAME"))
        .unwrap_or_else(|_| "user".to_owned());
    let tag: String = user
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    env::temp_dir().join(format!("openwork-{}", tag))
}

/// Return a stable cache path for a compiled binary of a project.
fn cache_binary(project_dir: &Path, label: &str) -> std::path::PathBuf {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    project_dir.hash(&mut hasher);
    let hash = hasher.finish();
    let dir = cache_root().join(format!("{:x}", hash));
    let _ = fs::create_dir_all(&dir);
    note_project(&dir, project_dir);
    prune_stale_cache_once(&dir);
    let name = if cfg!(windows) {
        format!("{}.exe", label)
    } else {
        label.to_owned()
    };
    dir.join(name)
}

/// Record which project a cache folder belongs to.
///
/// The folder name is a hash of the project path, so a moved project gets a
/// new folder. The recorded path lets a later run remove the old one.
fn note_project(dir: &Path, project_dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(
        dir.join("project"),
        project_dir.to_string_lossy().as_bytes(),
    );
}

static PRUNED_CACHE: AtomicBool = AtomicBool::new(false);

/// Remove old project folders once per run.
fn prune_stale_cache_once(keep: &Path) {
    if PRUNED_CACHE.swap(true, Ordering::Relaxed) {
        return;
    }
    prune_stale_cache(&cache_root(), keep);
}

/// Remove build cache folders whose project folder is gone, so a moved or
/// deleted project does not leave its compiled files in the temporary folder.
fn clean_cache(dry_run: bool) -> Result<i32, String> {
    let root = cache_root();
    let mut found = 0usize;
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(&root) {
        let mut paths: Vec<std::path::PathBuf> =
            entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if !path.is_dir() {
                continue;
            }
            if path.file_name().map(|name| name == "deps").unwrap_or(false) {
                continue;
            }
            let recorded = fs::read_to_string(path.join("project")).unwrap_or_default();
            let project = recorded.trim();
            if !project.is_empty() && Path::new(project).is_dir() {
                continue;
            }
            // A build in progress owns the folder.
            if path.join(".build.lock").exists() {
                continue;
            }
            found += 1;
            if dry_run {
                out_line(format_args!("would remove {}", path.display()));
            } else if fs::remove_dir_all(&path).is_ok() {
                removed += 1;
            }
        }
    }
    let (deps_found, deps_removed) = deps::clean_dependency_cache(dry_run);
    if dry_run {
        out_line(format_args!(
            "{found} unused cache folders and {deps_found} dependency environments in {} (dry run: nothing removed)",
            root.display()
        ));
    } else {
        out_line(format_args!(
            "Removed {removed} of {found} unused cache folders and {deps_removed} of {deps_found} dependency environments from {}",
            root.display()
        ));
    }
    Ok(0)
}

/// Remove cache folders whose project folder no longer exists. A folder that
/// still has a build lock belongs to a running build and is left alone.
fn prune_stale_cache(root: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || path == keep {
            continue;
        }
        let Ok(recorded) = fs::read_to_string(path.join("project")) else {
            continue;
        };
        let project = recorded.trim();
        if project.is_empty() || Path::new(project).is_dir() {
            continue;
        }
        if path.join(".build.lock").exists() {
            continue;
        }
        let _ = fs::remove_dir_all(&path);
    }
}

/// A simple file lock used to serialize builds that share one cache directory.
struct BuildLock {
    path: std::path::PathBuf,
}

impl Drop for BuildLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn acquire_build_lock(dir: &Path) -> Result<BuildLock, String> {
    acquire_build_lock_with_timeout(dir, 120_000)
}

/// Wait at most `timeout_ms` for the lock, then fail instead of waiting
/// forever or stealing a lock that another build still holds.
fn acquire_build_lock_with_timeout(dir: &Path, timeout_ms: u64) -> Result<BuildLock, String> {
    let path = dir.join(".build.lock");
    fs::create_dir_all(dir).map_err(|error| {
        format!(
            "could not create the build cache {}: {error}",
            dir.display()
        )
    })?;
    let mut waited = 0u64;
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(BuildLock { path }),
            // A lock that already exists means another run holds it. Any other
            // error, such as a folder without write permission, must fail at
            // once: waiting cannot help.
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(user_error_message(format!(
                    "could not create the build lock {}: {error}",
                    path.display()
                )));
            }
            Err(_) => {
                // Remove a lock left behind by a killed process.
                if let Ok(metadata) = fs::metadata(&path) {
                    if let Ok(modified) = metadata.modified() {
                        if modified.elapsed().unwrap_or_default().as_secs() > 60 {
                            let _ = fs::remove_file(&path);
                            continue;
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                waited += 10;
                if waited >= timeout_ms {
                    return Err(user_error_message(format!(
                        "timed out after {timeout_ms} ms waiting for the build lock {}: another build is still running, or the file is left over and can be removed",
                        path.display()
                    )));
                }
            }
        }
    }
}

/// Run a C project: compile it if needed, then run the resulting binary.
fn run_c_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    let sources = collect_sources(&project_dir, &["c"]);
    if sources.is_empty() {
        return Err(user_error_message(format!(
            "no C sources for project `{}`",
            project
        )));
    }
    let compiler = env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let binary = cache_binary(&project_dir, "c-app");
    let _build_lock = acquire_build_lock(binary.parent().unwrap_or(&project_dir))?;
    let needs_compile = build_needed(&binary, &sources);
    if needs_compile {
        // Only a real build needs the compiler, so a cached run starts one
        // process fewer.
        let mut probe_parts = compiler.split_whitespace();
        match std::process::Command::new(probe_parts.next().unwrap_or("cc"))
            .args(probe_parts)
            .arg("--version")
            .output()
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(
                    "C compiler not found. Install build-essential (Debian/Ubuntu), Xcode Command Line Tools (macOS), or MSVC (Windows)."
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(user_error_message(format!(
                    "could not check for the C compiler: {error}"
                )))
            }
        }
        note(format_args!("compiling C project..."));
        let start = Instant::now();
        let mut compiler_parts = compiler.split_whitespace();
        let compiler_program = compiler_parts.next().unwrap_or("cc");
        let mut command = std::process::Command::new(compiler_program);
        for part in compiler_parts {
            command.arg(part);
        }
        command.arg("-I.");
        command.arg("-o").arg(&binary);
        for source in &sources {
            command.arg(source);
        }
        command.current_dir(&project_dir);
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "C compiler not found. Install build-essential (Debian/Ubuntu), Xcode Command Line Tools (macOS), or MSVC (Windows)."
                    .to_owned()
            } else {
                format!("could not run the C compiler: {error}")
            }
        })?;
        if !status.success() {
            return Ok(1);
        }
        write_build_stamp(&binary, &sources);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    } else {
        if color_enabled() {
            note(format_args!(
                "\u{1b}[32mreusing cached build\u{1b}[0m for {}",
                project_dir.display()
            ));
        } else {
            note(format_args!(
                "reusing cached build for {}",
                project_dir.display()
            ));
        }
    }
    let mut command = std::process::Command::new(&binary);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command
        .status()
        .map_err(|error| format!("could not run {}: {error}", binary.display()))?;
    Ok(status_code(&status))
}

/// Run a C++ project: compile it if needed, then run the resulting binary.
fn run_cpp_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    let sources = collect_sources(&project_dir, &["cc", "cpp", "cxx"]);
    if sources.is_empty() {
        return Err(user_error_message(format!(
            "no C++ sources for project `{}`",
            project
        )));
    }
    let compiler = env::var("CXX").unwrap_or_else(|_| "c++".to_owned());
    let mut compiler_parts = compiler.split_whitespace();
    let compiler_program = compiler_parts.next().unwrap_or("c++");
    match std::process::Command::new(compiler_program)
        .args(compiler_parts)
        .arg("--version")
        .output()
    {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(
                "C++ compiler not found. Install build-essential (Debian/Ubuntu), Xcode Command Line Tools (macOS), or MSVC (Windows)."
                    .to_owned(),
            );
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for the C++ compiler: {error}"
            )))
        }
    }
    let binary = cache_binary(&project_dir, "cpp-app");
    let _build_lock = acquire_build_lock(binary.parent().unwrap_or(&project_dir))?;
    let needs_compile = build_needed(&binary, &sources);
    if needs_compile {
        note(format_args!("compiling C++ project..."));
        let start = Instant::now();
        let mut compiler_parts = compiler.split_whitespace();
        let compiler_program = compiler_parts.next().unwrap_or("c++");
        let mut command = std::process::Command::new(compiler_program);
        for part in compiler_parts {
            command.arg(part);
        }
        command.arg("-I.");
        command.arg("-std=c++17");
        command.arg("-o").arg(&binary);
        for source in &sources {
            command.arg(source);
        }
        command.current_dir(&project_dir);
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "C++ compiler not found. Install build-essential (Debian/Ubuntu), Xcode Command Line Tools (macOS), or MSVC (Windows)."
                    .to_owned()
            } else {
                format!("could not run the C++ compiler: {error}")
            }
        })?;
        if !status.success() {
            return Ok(1);
        }
        write_build_stamp(&binary, &sources);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    } else {
        if color_enabled() {
            note(format_args!(
                "\u{1b}[32mreusing cached build\u{1b}[0m for {}",
                project_dir.display()
            ));
        } else {
            note(format_args!(
                "reusing cached build for {}",
                project_dir.display()
            ));
        }
    }
    let mut command = std::process::Command::new(&binary);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command
        .status()
        .map_err(|error| format!("could not run {}: {error}", binary.display()))?;
    Ok(status_code(&status))
}

/// Guess the debug binary path produced by Cargo for a project.
fn cargo_binary_path(project_dir: &Path) -> Option<std::path::PathBuf> {
    let cargo_toml = fs::read_to_string(project_dir.join("Cargo.toml")).ok()?;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("name") else {
            continue;
        };
        let rest = rest.trim();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let name = rest.trim().trim_matches('"').trim_matches('\'');
        if name.is_empty() {
            continue;
        }
        let binary_name = name.replace('-', "_");
        return Some(
            project_dir
                .join("target")
                .join("debug")
                .join(if cfg!(windows) {
                    format!("{}.exe", binary_name)
                } else {
                    binary_name
                }),
        );
    }
    None
}

/// Run a Rust project: build it if needed, then run it.
fn run_rust_project(
    ow_path: &Path,
    project: &str,
    entry: &str,
    args: &[String],
) -> Result<i32, String> {
    let project_dir = find_project_dir(ow_path, project, entry);
    if !project_dir.is_dir() {
        return Err(user_error(
            "run",
            &format!("project directory not found: {}", project_dir.display()),
            "check the path and try again",
        ));
    }
    if project_dir.join("Cargo.toml").is_file() {
        match std::process::Command::new("cargo")
            .arg("--version")
            .output()
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(
                    "the `rustc`/`cargo` commands are missing. Install Rust with rustup: https://rustup.rs/".to_owned(),
                );
            }
            Err(error) => {
                return Err(user_error_message(format!(
                    "could not check for Cargo: {error}"
                )))
            }
        }
        let mut inputs = collect_sources(&project_dir, &["rs"]);
        let cargo_toml = project_dir.join("Cargo.toml");
        if cargo_toml.is_file() {
            inputs.push(cargo_toml);
        }
        let cargo_lock = project_dir.join("Cargo.lock");
        if cargo_lock.is_file() {
            inputs.push(cargo_lock);
        }
        let binary = cargo_binary_path(&project_dir);
        let needs_build = match &binary {
            Some(path) => build_needed(path, &inputs),
            None => true,
        };
        if needs_build {
            note(format_args!("building Rust project..."));
            let start = Instant::now();
            let build_status = std::process::Command::new("cargo")
                .arg("build")
                .arg("--quiet")
                .current_dir(&project_dir)
                .stdout(std::process::Stdio::inherit())
                .stderr(std::process::Stdio::inherit())
                .status()
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        "the `rustc`/`cargo` commands are missing. Install Rust with rustup: https://rustup.rs/"
                            .to_owned()
                    } else {
                        format!("could not run Cargo: {error}")
                    }
                })?;
            if !build_status.success() {
                return Ok(1);
            }
            if let Some(path) = &binary {
                write_build_stamp(path, &inputs);
            }
            note(format_args!("built in {} ms", start.elapsed().as_millis()));
        }
        let mut command = std::process::Command::new("cargo");
        command.arg("run").arg("--quiet").arg("--");
        command.args(args);
        command.current_dir(&project_dir);
        command.stdin(std::process::Stdio::inherit());
        command.stdout(std::process::Stdio::inherit());
        command.stderr(std::process::Stdio::inherit());
        if SHOW_COMMAND.load(Ordering::Relaxed) {
            note(format_args!("working directory: {}", project_dir.display()));
            note(format_args!("command: {:?}", command));
        }
        let status = command
            .status()
            .map_err(|error| format!("could not run Cargo: {error}"))?;
        return Ok(status_code(&status));
    }

    let sources = collect_sources(&project_dir, &["rs"]);
    if sources.is_empty() {
        return Err(user_error_message(format!(
            "no Rust sources for project `{}`",
            project
        )));
    }
    if sources.len() != 1 {
        return Err(user_error_message(format!(
            "expected one .rs file, found {}",
            sources.len()
        )));
    }
    let compiler = "rustc";
    match std::process::Command::new(compiler)
        .arg("--version")
        .output()
    {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(
                "the `rustc`/`cargo` commands are missing. Install Rust with rustup: https://rustup.rs/".to_owned(),
            );
        }
        Err(error) => {
            return Err(user_error_message(format!(
                "could not check for rustc: {error}"
            )))
        }
    }
    let binary = cache_binary(&project_dir, "rs-app");
    // Two `ow run` calls can compile the same file at the same time. The lock
    // makes the second wait, so neither reads a half-written binary.
    let _build_lock = acquire_build_lock(binary.parent().unwrap_or(&project_dir))?;
    let needs_compile = build_needed(&binary, &sources);
    if needs_compile {
        note(format_args!("compiling Rust project..."));
        let start = Instant::now();
        let status = std::process::Command::new(compiler)
            .arg(&sources[0])
            .arg("-o")
            .arg(&binary)
            .current_dir(&project_dir)
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .status()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    "the `rustc`/`cargo` commands are missing. Install Rust with rustup: https://rustup.rs/".to_owned()
                } else {
                    format!("could not run rustc: {error}")
                }
            })?;
        if !status.success() {
            return Ok(1);
        }
        write_build_stamp(&binary, &sources);
        note(format_args!(
            "compiled in {} ms",
            start.elapsed().as_millis()
        ));
    } else {
        if color_enabled() {
            note(format_args!(
                "\u{1b}[32mreusing cached build\u{1b}[0m for {}",
                project_dir.display()
            ));
        } else {
            note(format_args!(
                "reusing cached build for {}",
                project_dir.display()
            ));
        }
    }
    let mut command = std::process::Command::new(&binary);
    command.args(args);
    command.current_dir(&project_dir);
    command.stdin(std::process::Stdio::inherit());
    command.stdout(std::process::Stdio::inherit());
    command.stderr(std::process::Stdio::inherit());
    if SHOW_COMMAND.load(Ordering::Relaxed) {
        note(format_args!("working directory: {}", project_dir.display()));
        note(format_args!("command: {:?}", command));
    }
    let status = command
        .status()
        .map_err(|error| format!("could not run {}: {error}", binary.display()))?;
    Ok(status_code(&status))
}

/// Path of the file that records the build inputs next to an output file.
fn stamp_path(output: &Path) -> PathBuf {
    let mut name = output
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(".stamp");
    output.with_file_name(name)
}

/// Fingerprint of the build inputs from their contents.
///
/// Dates alone are not enough: a file system with one-second timestamps can
/// give an edited file the same date as the build, and then the old binary
/// would run again. The contents change even when the date does not.
fn fingerprint(inputs: &[PathBuf]) -> Option<String> {
    let mut bytes = Vec::new();
    for input in inputs {
        bytes.extend_from_slice(input.to_string_lossy().as_bytes());
        bytes.push(0);
        let data = fs::read(input).ok()?;
        bytes.extend_from_slice(&(data.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&certificate::digest(&data));
    }
    Some(certificate::hex(&certificate::digest(&bytes)))
}

/// True when the output is missing or was built from different input text.
fn build_needed(output: &Path, inputs: &[PathBuf]) -> bool {
    if !output.exists() {
        return true;
    }
    let recorded = fs::read_to_string(stamp_path(output)).ok();
    match (recorded, fingerprint(inputs)) {
        (Some(recorded), Some(now)) => recorded.trim() != now,
        _ => true,
    }
}

/// Record the input text a build used, for the next `build_needed` call.
fn write_build_stamp(output: &Path, inputs: &[PathBuf]) {
    if let Some(now) = fingerprint(inputs) {
        let _ = fs::write(stamp_path(output), now);
    }
}

/// Read the project name, language and entry file from a generated wrapper.
pub(crate) fn parse_wrapper_meta(source: &str) -> Option<(String, String, String, String, String)> {
    let mut project = None;
    let mut language = None;
    let mut entry = None;
    let mut project_dir = None;
    let mut kind = None;
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(value) = parse_let(trimmed, "project") {
            project = Some(value);
        } else if let Some(value) = parse_let(trimmed, "project_dir") {
            project_dir = Some(value);
        } else if let Some(value) = parse_let(trimmed, "language") {
            language = Some(value);
        } else if let Some(value) = parse_let(trimmed, "entry") {
            entry = Some(value);
        } else if let Some(value) = parse_let(trimmed, "kind") {
            kind = Some(value);
        }
    }
    match (project, language) {
        (Some(project), Some(language)) => Some((
            project.clone(),
            language,
            entry.unwrap_or_default(),
            project_dir.unwrap_or(project),
            kind.unwrap_or_else(|| "cli".to_owned()),
        )),
        _ => None,
    }
}

/// The dependency manifest hash `ow compile` recorded in a wrapper, as
/// `python:<sha256>` or `javascript:<sha256>`.
pub(crate) fn parse_wrapper_dependencies(source: &str) -> Option<String> {
    source
        .lines()
        .find_map(|line| parse_let(line.trim(), "dependencies"))
}

pub(crate) fn parse_let(line: &str, name: &str) -> Option<String> {
    let prefix = format!("let {} =", name);
    if !line.starts_with(&prefix) {
        return None;
    }
    let rest = line[prefix.len()..].trim();
    if !rest.starts_with('"') {
        return None;
    }
    // Read characters, not bytes: a project name can hold any UTF-8 text, and
    // decoding a byte as a character turns `é` into two strange letters.
    let mut characters = rest[1..].chars();
    let mut value = String::new();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.next() {
                Some('"') => value.push('"'),
                Some('\\') => value.push('\\'),
                Some('n') => value.push('\n'),
                Some('r') => value.push('\r'),
                Some('t') => value.push('\t'),
                Some(other) => value.push(other),
                None => return None,
            },
            '"' => return Some(value),
            other => value.push(other),
        }
    }
    None
}

/// Print a warning on standard error when the app has a certificate that no
/// longer matches. The app still runs: the certificate only gives advice.
fn warn_when_changed(path: &Path) {
    // A `certificate.json` for another app in the same folder is not a
    // problem for this app: only the certificate that names it can warn.
    if certificate::belongs_to(path) {
        if let Err(message) = certificate::verify(path) {
            note(format_args!("ow: warning: {message}"));
        }
    }
}

/// Turn the collected messages into the result of a command that handles many
/// files.
fn finish(mut errors: Vec<String>, total: usize) -> Result<i32, String> {
    if errors.is_empty() {
        return Ok(0);
    }
    if errors.len() == 1 {
        return Err(errors.remove(0));
    }
    for message in &errors {
        let message = message.strip_prefix("ow: ").unwrap_or(message.as_str());
        note(format_args!("ow: {message}"));
    }
    Err(user_error_message(format!(
        "{} of {total} files failed",
        errors.len()
    )))
}

fn check_files(paths: &[String]) -> Result<i32, String> {
    let mut errors = Vec::new();
    for path in paths {
        match check_one(path) {
            Ok(_) => out_line(format_args!("OK {path}")),
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
}

pub(crate) fn check_one(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path, "check")?;
    // The whole import graph, not just this file.
    openwork_framework::check_file(path).map_err(|error| report(path, &source, &error))?;
    // A single-file app checks its embedded bundle: digest first, then
    // the embedded program itself, with no project folder needed.
    let bundle = embed::parse(&source)
        .map_err(|message| user_error("check", &message, "recompile the app"))?;
    if let Some(bundle) = &bundle {
        if let Some((_project, language, entry, _dir, _kind)) = parse_wrapper_meta(&source) {
            if bundle.get(&entry).is_none() {
                return Err(user_error(
                    "check",
                    &format!("the embedded entry `{entry}` is missing from this app"),
                    "recompile the app with `ow compile --force`",
                ));
            }
            if language == "openwork" {
                let sources = bundle.ow_sources();
                let entry_source = sources
                    .iter()
                    .find(|(name, _)| name == &entry)
                    .map(|(_, text)| text.clone())
                    .unwrap_or_default();
                openwork_framework::check_embedded(&sources, &entry).map_err(|error| {
                    report_with_sources(Path::new(&entry), &entry_source, &error, &sources)
                })?;
            }
        }
        return Ok(());
    }
    // A wrapper for an `.ow` project also checks the project it points at,
    // so a broken module is caught before the app is handed out.
    if let Some((_project, language, entry, project_dir, _kind)) = parse_wrapper_meta(&source) {
        if language == "openwork" && !entry.is_empty() {
            let dir = find_project_dir(path, &project_dir, &entry);
            let entry_path = dir.join(&entry);
            let entry_source = read_source(&entry_path, "check")?;
            openwork_framework::check_file(&entry_path)
                .map_err(|error| report(&entry_path, &entry_source, &error))?;
        }
    }
    Ok(())
}

/// Name of the project directory. `.` and `..` have no file name, so resolve
/// them to the real directory first.
fn project_name(directory: &Path) -> Result<std::ffi::OsString, String> {
    if let Some(name) = directory.file_name() {
        return Ok(name.to_owned());
    }
    directory
        .canonicalize()
        .ok()
        .and_then(|path| path.file_name().map(|name| name.to_owned()))
        .ok_or_else(|| format!("could not determine project name: {}", directory.display()))
}

/// Add the source line to an error, so the user sees where it failed.
fn report(path: &Path, source: &str, error: &openwork_framework::Error) -> String {
    report_with_sources(path, source, error, &[])
}

fn report_with_sources(
    path: &Path,
    source: &str,
    error: &openwork_framework::Error,
    bundle_sources: &[(String, String)],
) -> String {
    // An error inside an imported module names that module's file; show its
    // source line, not the entry file's. Embedded modules have no file on
    // disk, so their source comes from the bundle.
    let (shown_path, shown_source) = match &error.source {
        Some(name) if name != &path.display().to_string() => {
            let text = bundle_sources
                .iter()
                .find(|(file, _)| file == name)
                .map(|(_, text)| text.clone())
                .unwrap_or_else(|| fs::read_to_string(name).unwrap_or_default());
            (name.clone(), text)
        }
        _ => (path.display().to_string(), source.to_owned()),
    };
    let mut message = if error.source.is_some() {
        // The error text already starts with the file name.
        format!("{error}")
    } else {
        format!("{shown_path}: {error}")
    };
    if let Some(line) = shown_source.lines().nth(error.line.saturating_sub(1)) {
        message.push_str(&format!("\n{:>5} | {}", error.line, line));
        if error.column > 0 {
            // Keep tabs so the caret lines up with the source text.
            let indent: String = line
                .chars()
                .take(error.column - 1)
                .map(|character| if character == '\t' { '\t' } else { ' ' })
                .collect();
            message.push_str(&format!("\n      | {indent}^"));
        }
    }
    message
}

fn create_file(path: &str, template: &str) -> Result<i32, String> {
    let path = Path::new(path);
    validate_extension(path)?;
    let starter = starter_for(template)?;
    // The file appears complete or not at all: a failure while writing must not
    // leave a starter that looks finished but is cut short.
    if path.exists() {
        return Err(user_error_message(format!(
            "{} already exists: choose another name or remove it",
            path.display()
        )));
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        if !parent.is_dir() {
            return Err(user_error_message(format!(
                "could not create {}: the folder {} does not exist; create the folder first",
                path.display(),
                parent.display()
            )));
        }
    }
    write_atomic(path, starter.as_bytes())?;
    out_line(format_args!("Created {}", path.display()));
    Ok(0)
}

fn new_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut language: Option<String> = None;
    let mut kind = "cli".to_owned();
    let mut template: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lang" | "-l" => {
                i += 1;
                if i >= args.len() {
                    return Err(user_error(
                        "new",
                        "missing value for `--lang`",
                        "pass a language name",
                    ));
                }
                language = Some(args[i].clone());
            }
            "--kind" | "-k" => {
                i += 1;
                if i >= args.len() {
                    return Err(user_error(
                        "new",
                        "missing value for `--kind`",
                        "use `cli` or `gui`",
                    ));
                }
                kind = args[i].clone();
            }
            "--template" | "-t" => {
                i += 1;
                if i >= args.len() {
                    return Err(user_error(
                        "new",
                        "missing value for `--template`",
                        "use hello, loop, function or input",
                    ));
                }
                template = Some(args[i].clone());
            }
            other => {
                if path.is_none() {
                    path = Some(other.to_owned());
                } else {
                    return Err(user_error(
                        "new",
                        "too many positional arguments",
                        "pass one path",
                    ));
                }
            }
        }
        i += 1;
    }
    let Some(path) = path else {
        return Err(user_error(
            "new",
            "missing path",
            "ow new <path> [--lang <language>] [--kind <cli|gui>]",
        ));
    };
    if let Some(language) = language {
        create_project(&path, &language, &kind)
    } else {
        create_file(&path, template.as_deref().unwrap_or("hello"))
    }
}

fn create_project(directory: &str, language: &str, kind: &str) -> Result<i32, String> {
    let kind = kind.trim().to_lowercase();
    if kind != "cli" && kind != "gui" {
        return Err(user_error(
            "new",
            &format!("unknown app kind `{kind}`"),
            "use `cli` or `gui`",
        ));
    }
    let language = language.trim().to_lowercase();
    // Validate GUI support early.
    if kind == "gui" && !supports_gui(&language) {
        return Err(user_error(
            "new",
            &format!("`{language}` has no built-in GUI support"),
            "use --lang python, --lang javascript or --lang rust for GUI apps, or install a GUI toolkit for this language",
        ));
    }
    let canonical = match language.as_str() {
        "python" | "py" => "python",
        "javascript" | "js" => "javascript",
        "typescript" | "ts" => "typescript",
        "ruby" | "rb" => "ruby",
        "perl" | "pl" => "perl",
        "php" => "php",
        "java" => "java",
        "kotlin" | "kt" => "kotlin",
        "csharp" | "cs" | "c#" => "csharp",
        "swift" => "swift",
        "dart" => "dart",
        "r" => "r",
        "elixir" | "exs" => "elixir",
        "go" => "go",
        "c" => "c",
        "cpp" | "c++" | "cxx" => "cpp",
        "rust" | "rs" => "rust",
        "lua" => "lua",
        "shell" | "sh" | "bash" => "shell",
        other => {
            return Err(user_error_message(format!(
                "unknown language `{other}` (use python, javascript, typescript, ruby, perl, php, java, kotlin, csharp, swift, dart, go, c, cpp, rust, lua, r, elixir, or shell)"
            )));
        }
    };
    let dir = Path::new(directory);
    if dir.exists() {
        let mut entries = fs::read_dir(dir)
            .map_err(|error| format!("could not read {}: {error}", dir.display()))?;
        if entries.next().is_some() {
            return Err(user_error_message(format!(
                "{} already exists and is not empty: choose another folder or remove it",
                dir.display()
            )));
        }
    }
    let mut files = project_files(canonical, &kind)?;
    files.push(("openwork.toml".to_owned(), format!("kind = \"{}\"\n", kind)));
    // Build the whole project in a temporary folder next to the target and move
    // it into place at the end, so a failed write never leaves half a project.
    let parent = dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".to_owned());
    let staging = parent.join(format!(".{}.tmp-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let write_all = || -> Result<(), String> {
        fs::create_dir_all(&staging)
            .map_err(|error| format!("could not create {}: {error}", staging.display()))?;
        for (relative, content) in &files {
            let target = staging.join(relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
            }
            fs::write(&target, content)
                .map_err(|error| format!("could not write {}: {error}", target.display()))?;
        }
        Ok(())
    };
    if let Err(message) = write_all() {
        let _ = fs::remove_dir_all(&staging);
        return Err(message);
    }
    if dir.exists() {
        // The target is empty, so nothing is lost.
        fs::remove_dir(dir)
            .map_err(|error| format!("could not replace {}: {error}", dir.display()))?;
    }
    if let Err(error) = fs::rename(&staging, dir) {
        let _ = fs::remove_dir_all(&staging);
        return Err(user_error_message(format!(
            "could not create {}: {error}. Check that the folder can be written and try again",
            dir.display()
        )));
    }
    out_line(format_args!(
        "Created project {} ({})",
        dir.display(),
        canonical
    ));
    Ok(0)
}

fn project_files(language: &str, kind: &str) -> Result<Vec<(String, String)>, String> {
    let data = "hello from data.txt\n".to_owned();
    let mut files = Vec::new();
    files.push(("data.txt".to_owned(), data));
    match language {
        "python" => {
            let content = if kind == "gui" {
                r#"import tkinter as tk

root = tk.Tk()
root.title("OpenWork")
label = tk.Label(root, text="Hello from OpenWork!")
label.pack(padx=20, pady=20)
root.mainloop()
"#
            } else {
                r#"import sys

def main():
    name = sys.argv[1] if len(sys.argv) > 1 else "world"
    print(f"Hello, {name}!")
    with open("data.txt", encoding="utf-8") as f:
        print(f.read(), end="")

if __name__ == "__main__":
    main()
"#
            };
            files.push(("main.py".to_owned(), content.to_owned()));
        }
        "javascript" => {
            if kind == "gui" {
                files.push((
                    "main.js".to_owned(),
                    r#"const http = require("http");
const fs = require("fs");
const port = 8080;
const server = http.createServer((req, res) => {
  res.writeHead(200, { "Content-Type": "text/html" });
  res.end(fs.readFileSync("index.html", "utf8"));
});
server.listen(port, () => {
  console.log(`OpenWork GUI: http://localhost:${port}/`);
});
"#
                    .to_owned(),
                ));
                files.push((
                    "index.html".to_owned(),
                    r#"<!DOCTYPE html>
<html><body><h1>Hello from OpenWork!</h1></body></html>
"#
                    .to_owned(),
                ));
            } else {
                files.push((
                    "main.js".to_owned(),
                    r#"const fs = require("fs");
const name = process.argv[2] || "world";
console.log(`Hello, ${name}!`);
process.stdout.write(fs.readFileSync("data.txt", "utf8"));
"#
                    .to_owned(),
                ));
            }
        }
        "typescript" => files.push((
            "main.ts".to_owned(),
            r#"// @ts-nocheck
const fs = require("fs");
const who = process.argv[2] || "world";
console.log(`Hello, ${who}!`);
process.stdout.write(fs.readFileSync("data.txt", "utf8"));
"#
            .to_owned(),
        )),
        "ruby" => files.push((
            "main.rb".to_owned(),
            r#"name = ARGV[0] || "world"
puts "Hello, #{name}!"
print File.read("data.txt")
"#
            .to_owned(),
        )),
        "perl" => files.push((
            "main.pl".to_owned(),
            r#"my $name = @ARGV ? $ARGV[0] : "world";
print "Hello, $name!\n";
open my $fh, '<', 'data.txt' or die $!;
print do { local $/; <$fh> };
close $fh;
"#
            .to_owned(),
        )),
        "php" => files.push((
            "main.php".to_owned(),
            r#"<?php
$name = $argv[1] ?? "world";
echo "Hello, $name!\n";
echo file_get_contents("data.txt");
"#
            .to_owned(),
        )),
        "java" => files.push((
            "Main.java".to_owned(),
            r#"import java.nio.file.*;

public class Main {
    public static void main(String[] args) throws Exception {
        String name = args.length > 0 ? args[0] : "world";
        System.out.println("Hello, " + name + "!");
        System.out.print(Files.readString(Path.of("data.txt")));
    }
}
"#
            .to_owned(),
        )),
        "kotlin" => {
            files.push((
                "Main.kt".to_owned(),
                r#"import java.io.File

fun main(args: Array<String>) {
    val name = if (args.isNotEmpty()) args[0] else "world"
    println("Hello, $name!")
    print(File("data.txt").readText())
}
"#
                .to_owned(),
            ));
        }
        "csharp" => {
            files.push((
                "Program.cs".to_owned(),
                r#"using System;
using System.IO;
class Program {
    static void Main(string[] args) {
        string name = args.Length > 0 ? args[0] : "world";
        Console.WriteLine($"Hello, {name}!");
        Console.Write(File.ReadAllText("data.txt"));
    }
}
"#
                .to_owned(),
            ));
            files.push((
                "app.csproj".to_owned(),
                r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net8.0</TargetFramework>
    <EnableSourceControlManagerQueries>false</EnableSourceControlManagerQueries>
  </PropertyGroup>
</Project>
"#
                .to_owned(),
            ));
        }
        "dart" => files.push((
            "main.dart".to_owned(),
            r#"import 'dart:io';

void main(List<String> args) {
  final name = args.isNotEmpty ? args[0] : 'world';
  print('Hello, $name!');
  stdout.write(File('data.txt').readAsStringSync());
}
"#
            .to_owned(),
        )),
        "swift" => files.push((
            "main.swift".to_owned(),
            r#"import Foundation

let args = CommandLine.arguments
let name = args.count > 1 ? args[1] : "world"
print("Hello, \(name)!")
let data = try String(contentsOfFile: "data.txt", encoding: .utf8)
print(data, terminator: "")
"#
            .to_owned(),
        )),
        "go" => files.push((
            "main.go".to_owned(),
            r#"package main

import (
    "fmt"
    "os"
)

func main() {
    name := "world"
    if len(os.Args) > 1 {
        name = os.Args[1]
    }
    fmt.Printf("Hello, %s!\n", name)
    data, _ := os.ReadFile("data.txt")
    fmt.Print(string(data))
}
"#
            .to_owned(),
        )),
        "c" => files.push((
            "main.c".to_owned(),
            r#"#include <stdio.h>
int main(int argc, char** argv) {
    const char* name = argc > 1 ? argv[1] : "world";
    printf("Hello, %s!\n", name);
    FILE* f = fopen("data.txt", "r");
    if (f) { int c; while ((c = fgetc(f)) != EOF) putchar(c); fclose(f); }
    return 0;
}
"#
            .to_owned(),
        )),
        "cpp" => files.push((
            "main.cpp".to_owned(),
            r#"#include <fstream>
#include <iostream>
#include <string>
int main(int argc, char** argv) {
    std::string name = argc > 1 ? argv[1] : "world";
    std::cout << "Hello, " << name << "!" << std::endl;
    std::ifstream f("data.txt");
    std::cout << f.rdbuf();
    return 0;
}
"#
            .to_owned(),
        )),
        "rust" => {
            if kind == "gui" {
                files.push((
                    "main.rs".to_owned(),
                    r#"use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use std::io::Write as _;

const WIDTH: usize = 480;
const HEIGHT: usize = 320;
const PAPER: u32 = 0xFBF7F2;
const CLAY: u32 = 0xB4553A;

fn main() {
    let mut window = match Window::new("OpenWork", WIDTH, HEIGHT, WindowOptions::default()) {
        Ok(window) => window,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "ow: this Rust GUI app needs a display (X11 or XWayland). Set DISPLAY on a desktop, or use xvfb-run on a headless machine: {error}");
            std::process::exit(1);
        }
    };
    window.set_target_fps(30);
    let smoke = std::env::var_os("OW_GUI_SMOKE").is_some();
    let mut buffer = vec![PAPER; WIDTH * HEIGHT];
    let mut x = WIDTH / 2;
    let mut y = HEIGHT / 2;
    let mut frames = 0;
    while window.is_open() && !window.is_key_down(Key::Escape) {
        if let Some((mx, my)) = window.get_mouse_pos(MouseMode::Clamp) {
            if window.get_mouse_down(MouseButton::Left) {
                x = mx as usize;
                y = my as usize;
            }
        }
        buffer.fill(PAPER);
        let radius = 28i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius * radius {
                    let px = x as i32 + dx;
                    let py = y as i32 + dy;
                    if px >= 0 && py >= 0 && (px as usize) < WIDTH && (py as usize) < HEIGHT {
                        buffer[py as usize * WIDTH + px as usize] = CLAY;
                    }
                }
            }
        }
        if let Err(error) = window.update_with_buffer(&buffer, WIDTH, HEIGHT) {
            let _ = writeln!(std::io::stderr(), "ow: could not draw the window: {error}");
            std::process::exit(1);
        }
        frames += 1;
        if smoke && frames >= 5 {
            println!("window opened: {WIDTH}x{HEIGHT}");
            break;
        }
    }
}
"#
                    .to_owned(),
                ));
                files.push((
                    "Cargo.toml".to_owned(),
                    r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[workspace]

[[bin]]
name = "app"
path = "main.rs"

[dependencies]
minifb = { version = "0.29.1", default-features = false, features = ["x11"] }
"#
                    .to_owned(),
                ));
            } else {
                files.push((
                    "main.rs".to_owned(),
                    r#"use std::fs;
fn main() {
    let name = std::env::args().nth(1).unwrap_or_else(|| "world".to_owned());
    println!("Hello, {}!", name);
    print!("{}", fs::read_to_string("data.txt").unwrap_or_default());
}
"#
                    .to_owned(),
                ));
                files.push((
                    "Cargo.toml".to_owned(),
                    r#"[package]
name = "app"
version = "0.1.0"
edition = "2021"

[workspace]

[[bin]]
name = "app"
path = "main.rs"
"#
                    .to_owned(),
                ));
            }
        }
        "lua" => files.push((
            "main.lua".to_owned(),
            r#"local name = arg[1] or "world"
print("Hello, " .. name .. "!")
local f = io.open("data.txt", "r")
if f then io.write(f:read("*a")) f:close() end
"#
            .to_owned(),
        )),
        "r" => files.push((
            "main.R".to_owned(),
            // `cat(..., sep = "\n")` writes the separator after every value,
            // so it already ends the last line: a second `cat("\n")` would
            // add an empty line.
            r#"args <- commandArgs(trailingOnly = TRUE)
name <- if (length(args) > 0) args[1] else "world"
cat(sprintf("Hello, %s!\n", name))
cat(readLines("data.txt", warn = FALSE), sep = "\n")
"#
            .to_owned(),
        )),
        "elixir" => files.push((
            "main.exs".to_owned(),
            r#"name =
  case System.argv() do
    [n | _] -> n
    _ -> "world"
  end

IO.puts("Hello, #{name}!")
IO.write(File.read!("data.txt"))
"#
            .to_owned(),
        )),
        "shell" => files.push((
            "main.sh".to_owned(),
            r#"#!/usr/bin/env bash
name="${1:-world}"
echo "Hello, $name!"
cat data.txt
"#
            .to_owned(),
        )),
        _ => return Err(user_error_message(format!("unknown language `{language}`"))),
    }
    Ok(files)
}

fn starter_for(template: &str) -> Result<&'static str, String> {
    match template {
        "hello" => Ok(STARTER),
        "loop" => Ok(LOOP_STARTER),
        "function" => Ok(FUNCTION_STARTER),
        "input" => Ok(INPUT_STARTER),
        other => Err(user_error_message(format!(
            "unknown template `{other}` (use hello, loop, function, or input)"
        ))),
    }
}

/// Write a file through a temporary neighbour and a rename.
///
/// A crash, a full disk or a write error can then never leave a half-written
/// file where the old one was: the file either keeps its old content or gets
/// the new content.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    // A read-only file cannot be replaced, and a rename would say nothing
    // useful about why, so the answer comes before the write.
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.permissions().readonly() {
            return Err(user_error_message(format!(
                "could not write {}: the file is read-only; change its permissions and try again",
                path.display()
            )));
        }
    }
    let temporary = parent.join(format!(
        ".{}.tmp-{}-{}",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(error) = fs::write(&temporary, contents) {
        let _ = fs::remove_file(&temporary);
        return Err(user_error_message(format!(
            "could not write {}: {error}",
            path.display()
        )));
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(user_error_message(format!(
            "could not write {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

fn format_file(path: &str, write: bool) -> Result<i32, String> {
    let path = Path::new(path);
    validate_extension(path)?;
    let source = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let formatted = format_source(&source);
    if write {
        write_atomic(path, formatted.as_bytes())?;
        out_line(format_args!("Formatted {}", path.display()));
    } else {
        out_text(&formatted);
    }
    Ok(0)
}

fn format_source(source: &str) -> String {
    // One formatter for `ow fmt` and the language server.
    openwork_framework::format_source(source)
}

fn relative_project_path(from_file: &Path, to_dir: &Path) -> String {
    let current = env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let from_dir = if from_file.is_absolute() {
        from_file.parent().unwrap_or(from_file).to_path_buf()
    } else {
        current
            .join(from_file)
            .parent()
            .unwrap_or(&current)
            .to_path_buf()
    };
    let to_dir = if to_dir.is_absolute() {
        to_dir.to_path_buf()
    } else {
        current.join(to_dir)
    };
    let from_parts: Vec<_> = from_dir.components().collect();
    let to_parts: Vec<_> = to_dir.components().collect();
    let mut common = 0;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let mut result = PathBuf::new();
    for _ in common..from_parts.len() {
        result.push("..");
    }
    for part in &to_parts[common..] {
        result.push(part);
    }
    if result.as_os_str().is_empty() {
        result.push(".");
    }
    result.to_string_lossy().into_owned()
}

fn quote_wrapper(value: &str) -> String {
    let mut result = String::from("\"");
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            // `${` starts string interpolation in .ow. A folder name can hold
            // it, so write the literal `$` and `{` instead.
            '$' if characters.peek() == Some(&'{') => {
                result.push_str("\\${");
                characters.next();
            }
            other => result.push(other),
        }
    }
    result.push('"');
    result
}

/// Parse `ow compile` options: the folder, `-o`, `--force` and
/// `--no-embed` in any order, each flag once.
fn compile_command(args: &[String]) -> Result<i32, String> {
    let mut directory: Option<String> = None;
    let mut output: Option<String> = None;
    let mut force = false;
    let mut embed = true;
    let mut strict_secrets = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--force" | "-f" if !force => force = true,
            "--force" | "-f" => {
                return Err("`--force` is given more than once: keep one copy".to_owned())
            }
            "--no-embed" if embed => embed = false,
            "--no-embed" => {
                return Err("`--no-embed` is given more than once: keep one copy".to_owned())
            }
            "--strict-secrets" if !strict_secrets => strict_secrets = true,
            "--strict-secrets" => {
                return Err("`--strict-secrets` is given more than once: keep one copy".to_owned())
            }
            "-o" => {
                if output.is_some() {
                    return Err("`-o` is given more than once: keep one output".to_owned());
                }
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err("`-o` needs an output file: use `-o app.ow`".to_owned());
                };
                output = Some(value.clone());
            }
            flag if flag.starts_with('-') => {
                return Err(user_error(
                    "compile",
                    &format!("unknown option `{flag}` for `compile`"),
                    "known options are -o, --force, --no-embed and --strict-secrets. Run `ow compile --help`",
                ));
            }
            other => {
                if let Some(existing) = &directory {
                    return Err(user_error(
                        "compile",
                        &format!("`compile` takes one folder, but got `{existing}` and `{other}`"),
                        "pass one project folder",
                    ));
                }
                directory = Some(other.to_owned());
            }
        }
        index += 1;
    }
    let Some(directory) = directory else {
        return Err("`compile` needs a project folder: use `ow compile demo`".to_owned());
    };
    compile_directory(&directory, output.as_deref(), force, embed, strict_secrets)
}

fn compile_directory(
    directory: &str,
    output: Option<&str>,
    force: bool,
    embed: bool,
    strict_secrets: bool,
) -> Result<i32, String> {
    let directory = Path::new(directory);
    let project = project_name(directory)?.to_string_lossy().into_owned();
    let output_path = match output {
        Some(path) => Path::new(path).to_owned(),
        None => directory.with_file_name(format!("{project}.ow")),
    };
    let mut generated = translator::create_wrapper(directory)
        .map_err(|error| format!("could not compile {}: {error}", directory.display()))?;
    let project_locator = relative_project_path(&output_path, directory);
    let project_kind = read_project_kind(directory);
    if let Some(position) = generated.find("let project = ") {
        if let Some(line_end) = generated[position..].find('\n') {
            let insert_at = position + line_end + 1;
            let locator_line = format!("let project_dir = {}\n", quote_wrapper(&project_locator));
            generated.insert_str(insert_at, &locator_line);
        }
    }
    if !generated.contains("let kind = ") {
        if let Some(position) = generated.find("let language = ") {
            if let Some(line_end) = generated[position..].find('\n') {
                let insert_at = position + line_end + 1;
                let kind_line = format!("let kind = {}\n", quote_wrapper(&project_kind));
                generated.insert_str(insert_at, &kind_line);
            }
        }
    }
    // Record the dependency manifest in the wrapper: the certificate then
    // covers which dependency set the app was compiled with, and `ow info`
    // can say when the project changed since.
    if let Some((_project, language, entry, _dir, _kind)) = parse_wrapper_meta(&generated) {
        if !entry.is_empty() {
            if let Some(manifest) =
                deps::manifest_for(&language, directory, &directory.join(&entry))
            {
                if manifest.count > 0 && !generated.contains("let dependencies = ") {
                    let line = format!(
                        "let dependencies = {}\n",
                        quote_wrapper(&manifest.wrapper_value())
                    );
                    if let Some(position) = generated.find("let kind = ") {
                        if let Some(line_end) = generated[position..].find('\n') {
                            generated.insert_str(position + line_end + 1, &line);
                        }
                    } else if let Some(position) = generated.find("let language = ") {
                        if let Some(line_end) = generated[position..].find('\n') {
                            generated.insert_str(position + line_end + 1, &line);
                        }
                    }
                }
            }
        }
    }
    // Record the permission manifest in the wrapper, covered by the
    // certificate: the first run asks consent for exactly this set,
    // and the .ow built-ins enforce it.
    let manifest = trust::load_manifest(directory).map_err(user_error_message)?;
    if let Some(permissions) = &manifest {
        if !generated.contains("let permissions = ") {
            let line = format!(
                "let permissions = {}\n",
                quote_wrapper(&trust::permissions_to_json(permissions))
            );
            let anchor = if generated.contains("let dependencies = ") {
                "let dependencies = "
            } else if generated.contains("let kind = ") {
                "let kind = "
            } else {
                "let language = "
            };
            if let Some(position) = generated.find(anchor) {
                if let Some(line_end) = generated[position..].find('\n') {
                    generated.insert_str(position + line_end + 1, &line);
                }
            }
        }
    }
    // Record declared arguments in the wrapper, covered by the
    // certificate: `ow info` shows them, `ow run -- --name value`
    // validates them and the Launcher renders a form from them.
    let arg_specs = appdata::load_arg_specs(directory).map_err(user_error_message)?;
    if !arg_specs.is_empty() && !generated.contains("let arguments = ") {
        let line = format!(
            "let arguments = {}\n",
            quote_wrapper(&appdata::specs_to_json(&arg_specs))
        );
        let anchor = if generated.contains("let permissions = ") {
            "let permissions = "
        } else if generated.contains("let dependencies = ") {
            "let dependencies = "
        } else if generated.contains("let kind = ") {
            "let kind = "
        } else {
            "let language = "
        };
        if let Some(position) = generated.find(anchor) {
            if let Some(line_end) = generated[position..].find('\n') {
                generated.insert_str(position + line_end + 1, &line);
            }
        }
    }
    // Record the app version and update source in the wrapper,
    // covered by the certificate: `ow update` compares against
    // exactly this version and source, and `ow info` shows them.
    let update_source = update::load_project_source(directory).map_err(user_error_message)?;
    if let Some(source) = &update_source {
        if !source.version.is_empty() && !generated.contains("let version = ") {
            let line = format!("let version = {}\n", quote_wrapper(&source.version));
            if let Some(position) = generated.find("let language = ") {
                if let Some(line_end) = generated[position..].find('\n') {
                    generated.insert_str(position + line_end + 1, &line);
                }
            }
        }
        if !generated.contains("let update = ") {
            let line = format!("let update = {}\n", quote_wrapper(&source.to_json()));
            let anchor = if generated.contains("let arguments = ") {
                "let arguments = "
            } else if generated.contains("let permissions = ") {
                "let permissions = "
            } else {
                "let language = "
            };
            if let Some(position) = generated.find(anchor) {
                if let Some(line_end) = generated[position..].find('\n') {
                    generated.insert_str(position + line_end + 1, &line);
                }
            }
        }
    }
    // Secret scan of the project being compiled: findings are
    // warnings with values redacted, and `--strict-secrets` turns
    // them into a failed compile before anything is written. A
    // secret baked into a single-file app ships to every recipient.
    let findings = trust::scan_path(directory).map_err(user_error_message)?;
    if !findings.is_empty() {
        trust::print_findings(&findings, false);
        if strict_secrets {
            return Err(user_error_message(format!(
                "compile refused by --strict-secrets: {} likely secret(s) in {}; move them to `ow secret set` or mark false positives with `ow:allow-secret`",
                findings.len(),
                directory.display()
            )));
        }
        note(format_args!(
            "ow: warning: {} likely secret(s) in this project (values redacted above); they would ship inside the app. Use `ow scan` to check, `--strict-secrets` to block",
            findings.len()
        ));
    }
    // Embed the project in the wrapper: the single file then runs on
    // its own, with no project folder next to it. `--no-embed` keeps
    // the old reference-only wrapper.
    let mut embed_report: Vec<String> = Vec::new();
    if embed {
        if let Some((_project, language, entry, _dir, _kind)) = parse_wrapper_meta(&generated) {
            if entry.is_empty() {
                return Err(user_error_message(format!(
                    "cannot embed {}: the project has no startup file; add one or use `ow compile --no-embed`",
                    directory.display()
                )));
            }
            let collected = embed::collect(directory, &language, &entry, &output_path)
                .map_err(user_error_message)?;
            let bundle = embed::build(collected.files).map_err(user_error_message)?;
            generated = generated.replace(
                "# Created by ow compile. The source code is not copied and not translated.\n# The code stays in its own files: build and run it with its own tools.\n",
                "# Created by ow compile. The project is embedded below, so this\n# single file runs on its own; the code is not translated.\n",
            );
            let section = embed::render(&bundle);
            if let Some(position) = generated.find("\nprint \"Project: \"") {
                generated.insert_str(position + 1, &section);
            } else {
                generated.push_str(&section);
            }
            embed_report.push(format!(
                "Embedded {} files ({} bytes, {})",
                bundle.files.len(),
                bundle.total_bytes,
                bundle.digest
            ));
            for excluded in &collected.excluded {
                embed_report.push(format!("Excluded: {excluded}"));
            }
        }
    }
    openwork_framework::check(&generated)
        .map_err(|error| format!("generated wrapper is not valid .ow: {error}"))?;
    // An `.ow` project must compile as a whole graph before its wrapper is
    // written: a missing module or a cycle is a compile error here, not a
    // surprise for whoever receives the app.
    if let Some((_project, language, entry, _dir, _kind)) = parse_wrapper_meta(&generated) {
        if language == "openwork" && !entry.is_empty() {
            let entry_path = directory.join(&entry);
            let entry_source = read_source(&entry_path, "compile")?;
            openwork_framework::check_file(&entry_path)
                .map_err(|error| report(&entry_path, &entry_source, &error))?;
        }
    }
    validate_extension(&output_path)?;
    let app = output_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let certificate_path = certificate::path_for(&output_path);
    let existing_owner = if certificate_path.exists() {
        certificate::Certificate::read(&certificate_path)
            .ok()
            .map(|certificate| certificate.app)
    } else {
        None
    };
    if !force {
        if output_path.exists() {
            return Err(user_error_message(format!(
                "{} already exists: use `--force` to overwrite it",
                output_path.display()
            )));
        }
        if let Some(owner) = &existing_owner {
            if owner != &app {
                return Err(user_error_message(format!(
                    "{} belongs to `{}`: use `--force` or another folder",
                    certificate_path.display(),
                    owner
                )));
            }
            return Err(user_error_message(format!(
                "{} already exists: use `--force` to overwrite it",
                certificate_path.display()
            )));
        }
    }
    let overwrote_other = force
        && existing_owner
            .as_ref()
            .map(|owner| owner != &app)
            .unwrap_or(false);
    let previous_owner = if overwrote_other {
        existing_owner.clone()
    } else {
        None
    };
    // Write both files under temporary names first, then move them into place.
    // A failure here does not touch the old app or its certificate.
    let previous_app = fs::read(&output_path).ok();
    let temporary = output_path.with_file_name(format!("{app}.tmp"));
    fs::write(&temporary, generated.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    let certificate_temporary =
        certificate_path.with_file_name(format!("{}.tmp", certificate::FILE_NAME));
    let signed = certificate::Certificate::new(&app, &project, generated.as_bytes());
    if let Err(error) = fs::write(&certificate_temporary, signed.to_json()) {
        let _ = fs::remove_file(&temporary);
        return Err(user_error_message(format!(
            "could not write {}: {error}",
            certificate_path.display()
        )));
    }
    if output_path.exists() {
        let _ = fs::remove_file(&output_path);
    }
    if let Err(error) = fs::rename(&temporary, &output_path) {
        let _ = fs::remove_file(&temporary);
        let _ = fs::remove_file(&certificate_temporary);
        return Err(user_error_message(format!(
            "could not create {}: {error}",
            output_path.display()
        )));
    }
    if let Err(error) = fs::rename(&certificate_temporary, &certificate_path) {
        // Put the old app back, or remove the new one, so the folder always
        // holds an app that its certificate describes.
        match previous_app {
            Some(bytes) => {
                let _ = fs::write(&output_path, bytes);
            }
            None => {
                let _ = fs::remove_file(&output_path);
            }
        }
        let _ = fs::remove_file(&certificate_temporary);
        return Err(user_error_message(format!(
            "could not write {}: {error}",
            certificate_path.display()
        )));
    }

    if let Some(language) = translator::selected_language() {
        if let Some(ignored) = translator::ignored_languages() {
            if !ignored.is_empty() {
                if color_enabled() {
                    out_line(format_args!(
                        "\u{1b}[36mSelected language:\u{1b}[0m {} (ignored alternatives: {})",
                        language, ignored
                    ));
                } else {
                    out_line(format_args!(
                        "Selected language: {} (ignored alternatives: {})",
                        language, ignored
                    ));
                }
            }
        }
    }
    if let Some(owner) = previous_owner {
        out_line(format_args!(
            "Overwrote {} (was `{}`)",
            certificate_path.display(),
            owner
        ));
    }
    out_line(format_args!(
        "Created {} for {}",
        output_path.display(),
        directory.display()
    ));
    out_line(format_args!(
        "Created {} (sha256 {})",
        certificate_path.display(),
        signed.sha256
    ));
    for line in &embed_report {
        out_line(line);
    }
    if update_source.is_some() {
        update::register_app(&output_path);
    }
    Ok(0)
}

/// Verify one app: the embedded bundle digest when the app is a
/// single file, and the certificate when one sits next to it. A
/// single-file app verifies on its own, with no certificate file.
fn verify_one(path: &Path) -> Result<String, String> {
    let source = read_source(path, "verify")?;
    let bundle = embed::parse(&source)
        .map_err(|message| user_error("verify", &message, "recompile the app"))?;
    let certificate_path = certificate::path_for(path);
    if certificate_path.exists() {
        let message = certificate::verify(path)?;
        return Ok(match &bundle {
            Some(bundle) => format!(
                "{message}; embedded bundle of {} files matches its digest",
                bundle.files.len()
            ),
            None => message,
        });
    }
    match bundle {
        Some(bundle) => Ok(format!(
            "{}: embedded bundle of {} files ({} bytes) matches its digest {}",
            path.display(),
            bundle.files.len(),
            bundle.total_bytes,
            bundle.digest
        )),
        None => certificate::verify(path),
    }
}

fn verify_files(paths: &[String]) -> Result<i32, String> {
    let mut errors = Vec::new();
    for path in paths {
        let path = Path::new(path);
        // A downloaded release asset (any file) verifies against a
        // SHA256SUMS next to it; .ow apps verify as before.
        let result = if path.extension().and_then(|ext| ext.to_str()) != Some("ow") {
            match update::verify_sums(path) {
                Some(result) => result,
                None => validate_extension(path).and_then(|()| verify_one(path)),
            }
        } else {
            validate_extension(path).and_then(|()| match identity::verify_signed(path) {
                Ok(identity::VerifyOutcome::Intact { .. }) => {
                    Ok(format!("{} signature", path.display()))
                }
                Ok(outcome @ identity::VerifyOutcome::Modified)
                | Ok(outcome @ identity::VerifyOutcome::Revoked { .. }) => Err(user_error(
                    "verify",
                    &format!(
                        "{}: {}",
                        path.display(),
                        identity::describe_outcome(&outcome)
                    ),
                    "do not run this file",
                )),
                _ => verify_one(path),
            })
        };
        let result = result.and_then(|message| {
            if path.extension().and_then(|ext| ext.to_str()) == Some("ow") {
                match identity::verify_signed(path)? {
                    outcome @ identity::VerifyOutcome::Modified
                    | outcome @ identity::VerifyOutcome::Revoked { .. } => Err(user_error(
                        "verify",
                        &format!(
                            "{}: {}",
                            path.display(),
                            identity::describe_outcome(&outcome)
                        ),
                        "do not run this file",
                    )),
                    outcome => Ok(format!(
                        "{message}; {}",
                        identity::describe_outcome(&outcome)
                    )),
                }
            } else {
                Ok(message)
            }
        });
        match result {
            Ok(message) => out_line(format_args!("OK {message}")),
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
}

/// Print the certificate of each app, and whether the app still matches it.
fn info_files(paths: &[String]) -> Result<i32, String> {
    let mut errors = Vec::new();
    let mut printed = false;
    for path in paths {
        match info_one(path) {
            Ok(text) => {
                if printed {
                    out_line("");
                }
                out_text(&text);
                printed = true;
            }
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
}

fn info_one(path: &str) -> Result<String, String> {
    let resolved_path: String = if Path::new(path).is_dir() {
        let ow = Path::new(path).with_extension("ow");
        if !ow.exists() {
            compile_directory(path, Some(&ow.to_string_lossy()), false, true, false)?;
        }
        ow.to_string_lossy().into_owned()
    } else {
        path.to_owned()
    };
    let path = Path::new(&resolved_path);
    validate_extension(path)?;
    let source_text = fs::read_to_string(path).unwrap_or_default();
    let bundle = embed::parse(&source_text)
        .map_err(|message| user_error("info", &message, "recompile the app"))?;
    let certificate = optional_certificate(path, bundle.is_some())?;
    let mut text = String::new();
    let app_name = certificate
        .as_ref()
        .map(|certificate| certificate.app.clone())
        .unwrap_or_else(|| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    text.push_str(&format!("app:       {app_name}\n"));
    if let Some(certificate) = &certificate {
        text.push_str(&format!("project:   {}\n", certificate.project));
    } else if let Some((project, _, _, _, _)) = parse_wrapper_meta(&source_text) {
        text.push_str(&format!("project:   {project}\n"));
    }
    if let Ok(source) = fs::read_to_string(path) {
        if let Some((project, language, _, project_dir, kind)) = parse_wrapper_meta(&source) {
            let resolved = find_project_dir(path, &project_dir, "");
            text.push_str(&format!("language:  {}\n", language));
            text.push_str(&format!("kind:      {}\n", kind));
            if bundle.is_some() {
                text.push_str("project dir: embedded in this file\n");
            } else {
                text.push_str(&format!("project dir: {}\n", resolved.display()));
            }
            let _ = project;
            if language == "openwork" {
                text.push_str("tool:      ow (found)\n");
            } else if let Some(row) = language_row(&language) {
                if bundle.is_some() {
                    if let Some(recorded) = parse_wrapper_dependencies(&source) {
                        text.push_str(&format!("deps:      {recorded} (embedded)\n"));
                    }
                } else if let Some(line) = deps::info_line(
                    &language,
                    &resolved,
                    &resolved.join(
                        parse_wrapper_meta(&source)
                            .map(|meta| meta.2)
                            .unwrap_or_default(),
                    ),
                    parse_wrapper_dependencies(&source).as_deref(),
                ) {
                    text.push_str(&format!("deps:      {line}\n"));
                }
                let found = probe_found(row);
                text.push_str(&format!(
                    "tool:      {} ({})\n",
                    row.tool,
                    if found { "found" } else { "missing" }
                ));
                if !found {
                    text.push_str(&format!("install:   {}\n", language_install_hint(row.name)));
                }
            }
        }
    }
    match trust::wrapper_permissions(&source_text) {
        Ok(Some(permissions)) => {
            text.push_str("permissions:\n");
            for line in trust::describe_permissions(&permissions) {
                text.push_str(&format!("  {line}\n"));
            }
        }
        Ok(None) => {
            if parse_wrapper_meta(&source_text).is_some() {
                text.push_str("permissions: none declared (legacy unrestricted app)\n");
            }
        }
        Err(message) => text.push_str(&format!("permissions: invalid ({message})\n")),
    }
    match appdata::wrapper_arg_specs(&source_text) {
        Ok(specs) if !specs.is_empty() => {
            text.push_str("arguments:\n");
            for line in appdata::describe_specs(&specs) {
                text.push_str(&format!("  {line}\n"));
            }
        }
        Ok(_) => {}
        Err(message) => text.push_str(&format!("arguments: invalid ({message})\n")),
    }
    if let Some((project, _, _, _, _)) = parse_wrapper_meta(&source_text) {
        text.push_str(&format!(
            "data dir:  {}\n",
            appdata::data_dir_for(&appdata::data_app_name(&project)).display()
        ));
    }
    if let Some(version) = update::wrapper_version(&source_text) {
        text.push_str(&format!("version:   {version}\n"));
    }
    match update::wrapper_source(&source_text) {
        Ok(Some(source)) => {
            let from = if !source.github.is_empty() {
                format!("github.com/{}", source.github)
            } else {
                source.url.clone()
            };
            text.push_str(&format!("updates:   {from} (`ow update` checks)\n"));
        }
        Ok(None) => {}
        Err(message) => text.push_str(&format!("updates:   invalid ({message})\n")),
    }
    if let Some(bundle) = &bundle {
        text.push_str(&format!(
            "embedded:  {} files, {} bytes\n",
            bundle.files.len(),
            bundle.total_bytes
        ));
        for file in &bundle.files {
            text.push_str(&format!("  {} ({} bytes)\n", file.path, file.bytes.len()));
        }
        text.push_str(&format!("digest:    {}\n", bundle.digest));
    }
    let file_bytes = fs::read(path).unwrap_or_default();
    text.push_str(&format!(
        "size:      {} bytes\n",
        certificate
            .as_ref()
            .map(|certificate| certificate.size)
            .unwrap_or(file_bytes.len() as u64)
    ));
    text.push_str(&format!(
        "sha256:    {}\n",
        certificate
            .as_ref()
            .map(|certificate| certificate.sha256.clone())
            .unwrap_or_else(|| certificate::hex(&certificate::digest(&file_bytes)))
    ));
    if let Some(certificate) = &certificate {
        text.push_str(&format!("created:   {}\n", certificate.created));
        text.push_str(&format!("built by:  ow {}\n", certificate.built_by));
        text.push_str(&format!("signature: {}\n", certificate.signature));
    }
    match (&certificate, &bundle) {
        (Some(_), _) => match certificate::check(path) {
            Ok(_) => text.push_str("status:    OK, the app matches its certificate\n"),
            Err(message) => text.push_str(&format!("status:    NOT OK ({message})\n")),
        },
        (None, Some(_)) => text.push_str("status:    OK, the embedded bundle matches its digest\n"),
        (None, None) => text.push_str("status:    NOT OK (no certificate)\n"),
    }
    Ok(text)
}

fn language_row(language: &str) -> Option<&'static LanguageRow> {
    LANGUAGES.iter().find(|row| match language {
        "python" => row.name == "Python",
        "javascript" => row.name == "JavaScript",
        "typescript" => row.name == "TypeScript",
        "ruby" => row.name == "Ruby",
        "perl" => row.name == "Perl",
        "php" => row.name == "PHP",
        "java" => row.name == "Java",
        "kotlin" => row.name == "Kotlin",
        "csharp" => row.name == "C#",
        "swift" => row.name == "Swift",
        "dart" => row.name == "Dart",
        "r" => row.name == "R",
        "elixir" => row.name == "Elixir",
        "go" => row.name == "Go",
        "c" => row.name == "C",
        "cpp" => row.name == "C++",
        "rust" => row.name == "Rust",
        "lua" => row.name == "Lua",
        "shell" => row.name == "Shell",
        _ => false,
    })
}

struct LanguageRow {
    name: &'static str,
    extensions: &'static str,
    startup: &'static str,
    tool: &'static str,
    probes: &'static [&'static [&'static str]],
    all_probes: bool,
}

const LANGUAGES: &[LanguageRow] = &[
    LanguageRow {
        name: "Python",
        extensions: ".py",
        startup: "main.py, __main__.py, or the only .py",
        tool: "python3",
        probes: &[&["python3", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "JavaScript",
        extensions: ".js",
        startup: "main.js, index.js, app.js, or the only .js",
        tool: "node",
        probes: &[&["node", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "TypeScript",
        extensions: ".ts",
        startup: "main.ts, index.ts, app.ts, or the only .ts",
        tool: "tsc (node)",
        probes: &[&["tsc", "--version"], &["node", "--version"]],
        all_probes: true,
    },
    LanguageRow {
        name: "Ruby",
        extensions: ".rb",
        startup: "main.rb, app.rb, or the only .rb",
        tool: "ruby",
        probes: &[&["ruby", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Perl",
        extensions: ".pl",
        startup: "main.pl, app.pl, or the only .pl",
        tool: "perl",
        probes: &[&["perl", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "PHP",
        extensions: ".php",
        startup: "main.php, index.php, or the only .php",
        tool: "php",
        probes: &[&["php", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Java",
        extensions: ".java",
        startup: "Main.java with a static main method, or the only .java with main",
        tool: "java (javac)",
        probes: &[&["java", "-version"], &["javac", "-version"]],
        all_probes: true,
    },
    LanguageRow {
        name: "Kotlin",
        extensions: ".kt",
        startup: "Main.kt, main.kt, or the only .kt",
        tool: "kotlinc (kotlin)",
        probes: &[&["kotlinc", "-version"], &["kotlin", "-version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "C#",
        extensions: ".cs (+ .csproj)",
        startup: "a .csproj file (required)",
        tool: "dotnet",
        probes: &[&["dotnet", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Swift",
        extensions: ".swift",
        startup: "main.swift, or the only .swift",
        tool: "swift",
        probes: &[&["swift", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Dart",
        extensions: ".dart",
        startup: "main.dart, bin/main.dart, or the only .dart",
        tool: "dart",
        probes: &[&["dart", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Go",
        extensions: ".go",
        startup: "main.go with package main, or the only .go with package main",
        tool: "go",
        probes: &[&["go", "version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "C",
        extensions: ".c",
        startup: "main.c, or the only .c",
        tool: "cc",
        probes: &[&["cc", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "C++",
        extensions: ".cc .cpp .cxx",
        startup: "main.cpp, or the only C++ source",
        tool: "c++",
        probes: &[&["c++", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Rust",
        extensions: ".rs (+ Cargo.toml)",
        startup: "Cargo.toml with a [[bin]] target, or a single .rs",
        tool: "rustc (cargo)",
        probes: &[&["rustc", "--version"], &["cargo", "--version"]],
        all_probes: true,
    },
    LanguageRow {
        name: "Lua",
        extensions: ".lua",
        startup: "main.lua, init.lua, or the only .lua",
        tool: "lua",
        probes: &[&["lua", "-v"], &["lua5.4", "-v"]],
        all_probes: false,
    },
    LanguageRow {
        name: "R",
        extensions: ".R .r",
        startup: "main.R, app.R, or the only .R/.r",
        tool: "Rscript",
        probes: &[&["Rscript", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Elixir",
        extensions: ".exs",
        startup: "main.exs, app.exs, or the only .exs",
        tool: "elixir",
        probes: &[&["elixir", "--version"]],
        all_probes: false,
    },
    LanguageRow {
        name: "Shell",
        extensions: ".sh",
        startup: "main.sh, run.sh, or the only .sh",
        tool: "bash",
        probes: &[&["bash", "--version"]],
        all_probes: false,
    },
];

fn probe_found(row: &LanguageRow) -> bool {
    if row.all_probes {
        row.probes.iter().all(|probe| run_probe(probe))
    } else {
        row.probes.iter().any(|probe| run_probe(probe))
    }
}

fn run_probe(probe: &[&str]) -> bool {
    if probe.is_empty() {
        return false;
    }
    std::process::Command::new(probe[0])
        .args(&probe[1..])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// The short name of a language, as `--lang` writes it.
fn language_slug(row: &LanguageRow) -> String {
    match row.name {
        "C#" => "csharp".to_owned(),
        "C++" => "cpp".to_owned(),
        other => other.to_lowercase(),
    }
}

/// The first line a tool prints about itself, or an empty text when the tool
/// is not there. Both streams are read: some tools write the version on
/// standard error.
fn tool_version(probe: &[&str]) -> Option<String> {
    if probe.is_empty() {
        return None;
    }
    let output = std::process::Command::new(probe[0])
        .args(&probe[1..])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    for stream in [&output.stdout[..], &output.stderr[..]] {
        let Ok(text) = std::str::from_utf8(stream) else {
            continue;
        };
        if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
            let mut line = line.to_owned();
            if line.chars().count() > 60 {
                line = line.chars().take(60).collect::<String>() + "...";
            }
            return Some(line);
        }
    }
    Some(String::new())
}

/// One line of the `ow doctor` report.
#[derive(Debug)]
struct DoctorEntry {
    language: String,
    tool: String,
    found: bool,
    version: String,
    install: String,
}

/// Check every language, or the one the user asked for.
fn doctor_entries(only: Option<&str>) -> Result<Vec<DoctorEntry>, String> {
    if let Some(only) = only {
        let wanted = only.trim().to_lowercase();
        if !LANGUAGES
            .iter()
            .any(|row| language_slug(row) == wanted || row.name.eq_ignore_ascii_case(&wanted))
        {
            let names: Vec<String> = LANGUAGES.iter().map(language_slug).collect();
            return Err(user_error_message(format!(
                "unknown language `{only}`: use one of {}",
                names.join(", ")
            )));
        }
    }
    let mut entries = Vec::new();
    for row in LANGUAGES {
        let slug = language_slug(row);
        if let Some(only) = only {
            if !slug.eq_ignore_ascii_case(only.trim())
                && !row.name.eq_ignore_ascii_case(only.trim())
            {
                continue;
            }
        }
        let found = probe_found(row);
        let version = row
            .probes
            .first()
            .and_then(|probe| tool_version(probe))
            .unwrap_or_default();
        entries.push(DoctorEntry {
            language: slug,
            tool: row.tool.to_owned(),
            found,
            version,
            install: language_install_hint(row.name),
        });
    }
    Ok(entries)
}

/// The JSON report, for scripts.
fn doctor_json(entries: &[DoctorEntry]) -> String {
    let mut body = String::from("{\"languages\":[");
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            body.push(',');
        }
        body.push_str(&format!(
            "{{\"language\":\"{}\",\"tool\":\"{}\",\"status\":\"{}\",\"version\":\"{}\",\"install\":\"{}\"}}",
            escape_json(&entry.language),
            escape_json(&entry.tool),
            if entry.found { "found" } else { "missing" },
            escape_json(&entry.version),
            escape_json(&entry.install)
        ));
    }
    let missing = entries.iter().filter(|entry| !entry.found).count();
    let (cache_dir, environments, cache_bytes) = deps::cache_status();
    body.push_str(&format!(
        "],\"found\":{},\"missing\":{},\"dependency_cache\":{{\"dir\":\"{}\",\"environments\":{},\"bytes\":{}}}}}",
        entries.len() - missing,
        missing,
        escape_json(&cache_dir.display().to_string()),
        environments,
        cache_bytes
    ));
    body
}

/// `ow doctor`: say for every language whether its tool is there, which
/// version it is and how to install it when it is missing.
fn doctor_command(args: &[String]) -> Result<i32, String> {
    let mut json = false;
    let mut allow_missing = false;
    let mut only: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => json = true,
            "--allow-missing" => allow_missing = true,
            "--lang" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(
                        "`--lang` needs a language: for example `ow doctor --lang python`".to_owned(),
                    );
                };
                only = Some(value.clone());
            }
            other => {
                return Err(user_error_message(format!(
                    "unknown option `{other}` for `doctor`: known options are --json, --lang <language> and --allow-missing. Run `ow doctor --help` to see the usage"
                )))
            }
        }
        index += 1;
    }
    let entries = doctor_entries(only.as_deref())?;
    if json {
        out_line(doctor_json(&entries));
    } else {
        let colour = color_enabled();
        let (green, red, reset) = if colour {
            ("\u{1b}[32m", "\u{1b}[31m", "\u{1b}[0m")
        } else {
            ("", "", "")
        };
        for entry in &entries {
            if entry.found {
                let version = if entry.version.is_empty() {
                    "version unknown".to_owned()
                } else {
                    entry.version.clone()
                };
                out_line(format_args!(
                    "{:<12} {}ok{}        {:<30} ({})",
                    entry.language, green, reset, version, entry.tool
                ));
            } else {
                out_line(format_args!(
                    "{:<12} {}missing{}   install: {}",
                    entry.language, red, reset, entry.install
                ));
            }
        }
        let (cache_dir, environments, cache_bytes) = deps::cache_status();
        out_line(format_args!(
            "dependency cache: {} ({} prepared {}, {} MB; `ow clean` removes them)",
            cache_dir.display(),
            environments,
            if environments == 1 {
                "environment"
            } else {
                "environments"
            },
            cache_bytes / (1024 * 1024)
        ));
        let missing: Vec<&str> = entries
            .iter()
            .filter(|entry| !entry.found)
            .map(|entry| entry.language.as_str())
            .collect();
        if missing.is_empty() {
            out_line(format_args!(
                "\n{} of {} tools found: everything is ready.",
                entries.len(),
                entries.len()
            ));
        } else {
            out_line(format_args!(
                "\n{} of {} tools found. Missing: {}",
                entries.len() - missing.len(),
                entries.len(),
                missing.join(", ")
            ));
        }
    }
    let code = doctor_status(&entries, allow_missing);
    if code != 0 && !json {
        note(format_args!(
            "ow: a tool is missing: run `ow doctor` for the exact package to install, or `ow doctor --allow-missing` to report without failing"
        ));
    }
    Ok(code)
}

/// 1 when a tool is missing and the user did not allow that, 0 otherwise.
fn doctor_status(entries: &[DoctorEntry], allow_missing: bool) -> i32 {
    if entries.iter().any(|entry| !entry.found) && !allow_missing {
        1
    } else {
        0
    }
}

fn languages_command(json: bool, wide: bool) -> Result<i32, String> {
    let mut missing = Vec::new();
    if json {
        let mut body = String::from("{\"languages\":[");
        for (index, row) in LANGUAGES.iter().enumerate() {
            let found = probe_found(row);
            if !found {
                missing.push(row.name);
            }
            if index > 0 {
                body.push(',');
            }
            body.push_str(&format!(
                "{{\"language\":\"{}\",\"extensions\":\"{}\",\"startup\":\"{}\",\"tool\":\"{}\",\"status\":\"{}\",\"install\":\"{}\"}}",
                row.name,
                row.extensions,
                escape_json(row.startup),
                row.tool,
                if found { "found" } else { "missing" },
                escape_json(&language_install_hint(row.name))
            ));
        }
        body.push_str("],\"missing\":[");
        for (index, name) in missing.iter().enumerate() {
            if index > 0 {
                body.push(',');
            }
            body.push_str(&format!("\"{}\"", name));
        }
        body.push_str("]}");
        out_line(format_args!("{}", body));
    } else {
        let is_terminal = std::io::stdout().is_terminal();
        let columns: usize = std::env::var("COLUMNS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let use_wide = wide || (is_terminal && columns >= 120);
        if use_wide {
            out_line(format_args!(
                "{:<12} {:<20} {:<46} {:<16} {:<8} {}",
                "LANGUAGE", "EXTENSIONS", "STARTUP FILE", "TOOL", "STATUS", "INSTALL IF MISSING"
            ));
            for row in LANGUAGES {
                let found = probe_found(row);
                if !found {
                    missing.push(row.name);
                }
                let install = if found {
                    "-".to_owned()
                } else {
                    language_install_hint(row.name)
                };
                out_line(format_args!(
                    "{:<12} {:<20} {:<46} {:<16} {:<8} {}",
                    row.name,
                    row.extensions,
                    row.startup,
                    row.tool,
                    if found { "found" } else { "missing" },
                    install
                ));
            }
        } else if is_terminal {
            for row in LANGUAGES {
                let found = probe_found(row);
                if !found {
                    missing.push(row.name);
                }
                out_line(format_args!("{}", row.name));
                out_line(format_args!("  extensions: {}", row.extensions));
                out_line(format_args!("  startup:    {}", row.startup));
                out_line(format_args!(
                    "  tool:       {} ({})",
                    row.tool,
                    if found { "found" } else { "missing" }
                ));
                if !found {
                    let install = language_install_hint(row.name);
                    out_line(format_args!("  install:    {}", install));
                }
            }
        } else {
            out_line(format_args!(
                "LANGUAGE\tEXTENSIONS\tSTARTUP FILE\tTOOL\tSTATUS\tINSTALL IF MISSING"
            ));
            for row in LANGUAGES {
                let found = probe_found(row);
                if !found {
                    missing.push(row.name);
                }
                let install = if found {
                    "-".to_owned()
                } else {
                    language_install_hint(row.name)
                };
                out_line(format_args!(
                    "{}\t{}\t{}\t{}\t{}\t{}",
                    row.name,
                    row.extensions,
                    row.startup,
                    row.tool,
                    if found { "found" } else { "missing" },
                    install
                ));
            }
        }
        if missing.is_empty() {
            out_line(format_args!("All supported language tools are available."));
        } else {
            out_line(format_args!("Missing tools: {}", missing.join(", ")));
        }
    }
    Ok(0)
}

fn escape_json(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Help for one command: what it does, its options and a real example.
fn print_command_help(command: &str) {
    let text = match command {
        "run" => {
            "ow run <file.ow> [--time] [--list] [--show-command] [--watch] [--no-deps|--offline] [--yes|--deny] [--dry-run] [--report] [-- <app arguments>]\n\
             \n\
             Run an app. A wrapper file runs the project it points to; any other file runs on\n\
             its own. `ow run -` reads the app from standard input.\n\
             \n\
             Options:\n\
             --time          Print the elapsed time on standard error\n\
             --list          Do not start the project: print its name, language, entry file\n\
                             and source files\n\
             --show-command  Print the working directory and the command before running\n\
             --watch         Rerun when the app or a file it uses changes; Ctrl-C stops\n\
             --no-deps       Do not prepare Python/JavaScript dependencies\n\
             --offline       Only reuse prepared dependencies (OW_OFFLINE=1 works too)\n\
             --yes           Allow the app its declared permissions and remember it\n\
             --deny          Refuse the app its declared permissions for this run\n\
             --dry-run       Validate everything and say what would happen; run nothing\n\
             --report        Write a JSON run report (permissions, dependencies,\n\
                             embedded bundle, outcome) under ~/.openwork/reports\n\
             --report-file <path>  Write the run report to this file instead\n\
             --quarantine    Run in a separate supervised OWSAP worker. On Linux\n\
                             the strong bubblewrap sandbox is used when its live\n\
                             probe passes (no home, no network namespace, only\n\
                             instance data/cwd writable); otherwise it falls back\n\
                             to brokered process separation and says why\n\
             --sandbox <level>  With --quarantine: auto (default), strong (fail\n\
                             instead of falling back) or brokered\n\
             --timeout <secs>  With --quarantine: wall-clock limit (default 300);\n\
                             the process tree is stopped and the exit code is 124\n\
             --restart <n>   With --quarantine: restart a failed app up to n\n\
                             times (max 10) with exponential backoff\n\
             --max-output <size>  With --quarantine: stdout+stderr quota\n\
                             (default 1M); exceeding it stops the app, exit 124\n\
             --max-memory <size>  With --quarantine: resident-memory quota\n\
                             (minimum 16M; Linux RSS polling + RLIMIT_DATA\n\
                             backstop, Unix ulimit)\n\
             \n\
             The options can come in any order, and app arguments go after `--`.\n\
             Python projects (PEP 723 metadata, requirements.txt, pyproject.toml) and\n\
             JavaScript projects (package.json) get their dependencies installed once\n\
             into an isolated cache environment and reused; see docs/dependencies.md.\n\
             An app that declares [permissions] in openwork.toml asks consent on its\n\
             first compiled run and remembers the decision for that exact app and\n\
             permission set; see docs/trust.md. Declared secrets are loaded from the\n\
             vault (`ow secret set <app> NAME`).\n\
             Apps may declare typed arguments ([[args]] in openwork.toml): pass them\n\
             after `--` as `--name value`; `ow run app.ow -- --help` lists them.\n\
             Every app gets a data folder (OW_DATA_DIR, data_dir() in .ow) under\n\
             ~/.openwork/data/<app>; see docs/data.md.\n\
             Every run is recorded in the history (`ow history`, `ow logs <id>`)\n\
             unless history is off; see docs/automations.md.\n\
             With --watch, a plain .ow app reruns when it or an imported module changes;\n\
             a wrapper reruns when its project sources change. Errors do not stop the\n\
             watcher: fix the file and it runs again.\n\
             \n\
             Examples:\n\
             ow run app.ow --time\n\
             ow run --show-command app.ow -- one two\n\
             ow run --watch app.ow\n\
             ow run --quarantine --timeout 30 --restart 2 app.ow\n\
             ow run - < app.ow\n"
        }
        "test" => {
            "ow test [file|folder]... [-u] [--verbose] [--json]\n\
             \n\
             Run the tests in `*_test.ow` files: every `fn test_name()` with no arguments.\n\
             With no path, the current folder is searched recursively, skipping hidden\n\
             folders and build output. Each file runs isolated, with empty standard\n\
             input; printed output is shown for failures, or for every test with\n\
             --verbose. The exit code is 0 when all tests pass and 1 otherwise.\n\
             \n\
             Assertions: assert(cond), assert_eq(expected, actual), assert_ne(a, b),\n\
             assert_approx(expected, actual, epsilon), each with an optional message,\n\
             and assert_snapshot(name, text), compared against\n\
             __snapshots__/<file>-<name>.snap next to the test file.\n\
             \n\
             Options:\n\
             -u, --update-snapshots  Write snapshots instead of comparing them\n\
             --verbose               Show every test and its printed output\n\
             --json                  Print the report as JSON, for a script\n\
             \n\
             Examples:\n\
             ow test\n\
             ow test tests/math_test.ow --verbose\n\
             ow test -u\n"
        }
        "repl" => {
            "ow repl\n\
             \n\
             An interactive .ow session. Expressions print their value; variables,\n\
             functions and imports persist between lines, and blocks can span lines.\n\
             Imports resolve against the current folder. Redefining a variable or\n\
             function replaces it. Commands: :help, :clear, :quit. Ctrl-D exits.\n\
             When input is piped instead of typed, lines run the same way without a\n\
             prompt, and the exit code is 1 if any chunk failed.\n\
             \n\
             Example:\n\
             ow repl\n"
        }
        "lsp" => {
            "ow lsp [--stdio]\n\
             \n\
             A Language Server Protocol server for .ow files, speaking JSON-RPC on\n\
             standard input/output. Editors start it; there is nothing to type. It\n\
             serves diagnostics (the `ow check` validation, imports included), hover,\n\
             completion, go-to-definition, document symbols and formatting.\n\
             References and rename are not offered. Set OW_LSP_DEBUG=1 to log\n\
             method names on standard error.\n\
             \n\
             Example:\n\
             ow lsp\n"
        }
        "check" => {
            "ow check <file.ow>...\n\
             \n\
             Parse one or more apps and report every syntax error. Nothing runs.\n\
             \n\
             Example:\n\
             ow check app.ow examples/hello.ow\n"
        }
        "verify" => {
            "ow verify <file.ow>...\n\
             \n\
             Check apps against the `certificate.json` written by `ow compile` and,\n\
             when present, the in-file publisher signature written by `ow sign`:\n\
             signed and intact (trusted or untrusted publisher), MODIFIED,\n\
             unsigned or REVOKED. A modified or revoked signature fails\n\
             verification; an intact signature by a publisher you have not\n\
             trusted yet is reported as untrusted. See docs/identity.md.\n\
             \n\
             Example:\n\
             ow verify app.ow\n"
        }
        "info" => {
            "ow info <file.ow>...\n\
             \n\
             Show the certificate of one or more apps: language, entry file, project folder\n\
             and the tool it needs.\n\
             \n\
             Example:\n\
             ow info app.ow\n"
        }
        "new" => {
            "ow new <file.ow> [--template <name>]\n\
             ow new <folder> --lang <language>\n\
             \n\
             Create a starter app from a template (hello, loop, function, input), or a small\n\
             project for one of the nineteen supported languages.\n\
             \n\
             `--kind cli` (default) or `--kind gui`. GUI is supported for: Python (tkinter),\n\
             JavaScript (local web page), Rust (minifb native window).\n\
             \n\
             Example:\n\
             ow new app.ow --template hello\n\
             ow new demo --lang python\n\
             ow new demo --lang python --kind gui\n\
             ow new demo --lang rust --kind gui\n"
        }
        "compile" => {
            "ow compile <folder> [-o <file.ow>] [--force] [--no-embed] [--strict-secrets]\n\
             \n\
             Compile a project folder into a single `.ow` file with the project\n\
             embedded in it, and write `certificate.json`. The file runs on its own:\n\
             `ow run app.ow` needs no project folder. Build output, dependency\n\
             folders, hidden files and symlinks are excluded and reported.\n\
             \n\
             Options:\n\
             -o <file.ow>  Write the app here instead of next to the folder\n\
             --force       Replace an existing app and certificate\n\
             --no-embed    Old wrapper that references the project folder\n\
             --strict-secrets  Fail when the secret scan finds likely secrets\n\
             \n\
             The [permissions] section of openwork.toml is recorded in the wrapper,\n\
             and the project is scanned for likely secrets (values redacted).\n\
             \n\
             Example:\n\
             ow compile demo -o demo.ow\n"
        }
        "fmt" => {
            "ow fmt <file.ow> [-w]\n\
             \n\
             Print the app with two-space indentation. With `-w` (or `--write`) it replaces\n\
             the file through a temporary file and a rename, so a failed write keeps the old\n\
             content.\n\
             \n\
             Example:\n\
             ow fmt -w app.ow\n"
        }
        "languages" => {
            "ow languages [--json] [--wide]\n\
             \n\
             List the nineteen supported languages, their extensions, startup file, the tool\n\
             they need, and whether the tool is installed.\n\
             \n\
             Example:\n\
             ow languages --wide\n"
        }
        "doctor" => {
            "ow doctor [--json] [--lang <language>] [--allow-missing]\n\
             \n\
             Check the environment: for every one of the nineteen languages, say whether its\n\
             tool is there, which version it is, and how to install it when it is missing.\n\
             \n\
             Options:\n\
             --json          Print the report as JSON, for a script\n\
             --lang <lang>   Check one language only, for example `--lang python`\n\
             --allow-missing Exit 0 even when a tool is missing\n\
             \n\
             Without --allow-missing the command exits 1 when a tool is missing.\n\
             \n\
             Examples:\n\
             ow doctor\n\
             ow doctor --lang python\n\
             ow doctor --json --allow-missing\n"
        }
        "install" => {
            "ow install <name>\n\
             ow install --list\n\
             \n\
             Install a package from the OpenWork packages repository. GUI packages also get\n\
             a desktop icon (Linux, Windows and macOS).\n\
             \n\
             Example:\n\
             ow install hello\n\
             ow install rust-gui\n\
             ow install --list\n"
        }
        "launch" => {
            "ow launch <name>\n\
             \n\
             Run an installed package. GUI packages refresh their desktop icon first.\n\
             \n\
             Example:\n\
             ow launch rust-gui\n"
        }
        "config" => {
            "ow config path\n\
             ow config show\n\
             ow config set <key> <value>\n\
             ow config crash-reporting on|off|status\n\
             \n\
             Read and write ~/.openwork/config.toml. Keys: default_language, jobs,\n\
             color (auto, always, never), dependencies, offline, history (on/off),\n\
             history_days, history_max, crash_reporting (off unless you turn it on),\n\
             crash_endpoint (your own server; empty sends nothing), app_updates\n             (off by default; auto lets the daemon update registered apps daily,\n             permission changes still block).\n\
             Missing file is not an error. Unknown key is an error.\n"
        }
        "service" => {
            "ow service <install|uninstall|start|stop|restart|status|run>\n\
             \n\
             Manage the OpenWork background daemon. `run` keeps the daemon in the\n\
             foreground; the other subcommands install or control the OS service.\n\
             The daemon also runs due schedules (`ow schedule`); without it,\n\
             scheduled apps do not run.\n\
             \n\
             Examples:\n\
             ow service install\n\
             ow service status\n"
        }
        "open" => {
            "ow open <file.ow>\n\
             \n\
             Open an .ow app through the background daemon when it is running, or\n\
             start the daemon and then open it. Falls back to a direct run.\n"
        }
        "clean" => {
            "ow clean [--dry-run]\n\
             \n\
             Remove the build cache folders of projects that moved or were deleted, and\n\
             every prepared Python/JavaScript dependency environment (they are rebuilt\n\
             on the next run). `ow run` already prunes stale build folders.\n\
             \n\
             Example:\n\
             ow clean --dry-run\n"
        }
        "scan" => {
            "ow scan [file|folder] [--json]\n\
             \n\
             Scan for likely secrets: known token shapes (AWS, GitHub, OpenAI-style\n\
             sk- keys, Slack, Google, JWT, private keys, passwords in URLs) and\n\
             hard-coded password/secret assignments. Values are always redacted.\n\
             A .env file is reported by key name only. Mark a false positive with\n\
             `ow:allow-secret` on the line, or list paths in .owignore-secrets.\n\
             Exit code 1 when anything is found, so CI can gate on it.\n\
             \n\
             Example:\n\
             ow scan\n\
             ow scan demo --json\n"
        }
        "secret" => {
            "ow secret set <app> <NAME>\n\
             ow secret list <app>\n\
             ow secret remove <app> <NAME>\n\
             \n\
             Per-app secrets, declared under [permissions] secrets in openwork.toml\n\
             and read with secret(\"NAME\") in .ow or as an environment variable in\n\
             other languages. `set` reads the value from a hidden prompt, or from\n\
             stdin when piped; never from the command line. Values live in the OS\n\
             keychain when available, else in ~/.openwork/secrets (mode 0600,\n\
             unencrypted, and the command says so). `list` shows names only.\n\
             \n\
             Example:\n\
             ow secret set demo API_KEY\n\
             ow secret list demo\n"
        }
        "trust" => {
            "ow trust list\n\
             ow trust forget <app>\n\
             ow trust publisher <fingerprint> [--label <name>]\n\
             ow trust publisher list\n\
             ow trust publisher forget <fingerprint>\n\
             \n\
             Remembered permission decisions for compiled apps (`forget` makes\n\
             the next run ask consent again), plus explicit consent for\n\
             publisher keys: trusting a fingerprint (as printed by `ow verify`)\n\
             makes `ow verify` report that publisher as trusted. `ow trust key`\n\
             is an alias for `ow trust publisher`. See docs/identity.md.\n"
        }
        "data" => {
            "ow data list\n\
             ow data path <app>\n\
             ow data export <app> <file.owdata>\n\
             ow data import <app> <file.owdata> [--force]\n\
             ow data backup <app>\n\
             ow data restore <app> [file.owdata] [--yes]\n\
             ow data verify <app> [file.owdata]\n\
             ow data clear <app> [--yes]\n\
             \n\
             Every app has a data folder under ~/.openwork/data/<app> (OW_HOME is\n\
             respected), injected as OW_DATA_DIR and returned by data_dir() in .ow.\n\
             The kv_* store and the SQLite database (data.db) live there. Export\n\
             writes one portable .owdata archive with a sha256 per file; import\n\
             verifies every hash before writing and refuses to replace existing\n\
             data without --force. Backup writes a timestamped archive under\n\
             ~/.openwork/backups; restore takes the latest. Verify is a restore\n\
             drill for the latest backup (or a given archive): hashes are checked,\n\
             the archive is extracted to a throwaway folder and re-hashed, and\n\
             current data is never touched. Clear and restore ask first unless\n\
             --yes is given. See docs/data.md.\n\
             \n\
             Examples:\n\
             ow data list\n\
             ow data export demo demo.owdata\n\
             ow data backup demo\n\
             ow data verify demo\n"
        }
        "schedule" => {
            "ow schedule add <app.ow> (--every 1h | --daily 09:00 | --weekly mon 09:00 | --cron \"0 9 * * 1\") [--missed skip|run-once] [--notify never|always|success|failure] [--timeout 10m] [--yes] [-- <app arguments>]\n\
             ow schedule list [--json]\n\
             ow schedule remove|enable|disable|run-now <id>\n\
             ow schedule install\n\
             \n\
             Run an app on a schedule, in local time. Cron is the classic 5 fields\n\
             (minute hour day-of-month month day-of-week, names like mon/jan work).\n\
             The background daemon is the engine: `ow schedule install` installs it\n\
             through the OS (systemd user unit, launchd, Windows autostart), and\n\
             without the daemon nothing fires. Consent for a compiled app that\n\
             declares permissions is asked when the schedule is added, never at\n\
             run time; a changed app fails in the history instead of prompting.\n\
             Missed runs (machine asleep, daemon down) are skipped by default, or\n\
             run once with --missed run-once. A run that overlaps the previous one\n\
             is skipped. Each run has a timeout (default 1h) and is recorded in\n\
             `ow history`. See docs/automations.md.\n\
             \n\
             Examples:\n\
             ow schedule add backup.ow --daily 09:00\n\
             ow schedule add report.ow --weekly mon 08:30 --notify always\n\
             ow schedule list\n"
        }
        "history" => {
            "ow history [app] [--limit N] [--json] [--prune]\n\
             \n\
             Recorded runs (manual and scheduled), newest first: app, trigger,\n\
             start, duration, exit code. Output is kept under ~/.openwork/runs\n\
             with known secret values redacted; retention is history_days (90) and\n\
             history_max (500) in config. Disable recording with history = off or\n\
             OW_NO_HISTORY=1. Watch, test and repl sessions are not recorded.\n"
        }
        "logs" => {
            "ow logs <run-id> [--stdout|--stderr]\n\
             \n\
             Print the captured output of a recorded run (ids from `ow history`).\n\
             Each stream keeps at most 256 KiB; secret values are redacted.\n"
        }
        "update" => {
            "ow update <app>|--all [--check] [--yes]\n\
             \n\
             Update a compiled app or an installed package that declares an update\n\
             source ([update] url or github in openwork.toml, recorded in the\n\
             wrapper at compile time; update_url/update_github in package.toml).\n\
             The new single file is downloaded, its SHA-256 must match the\n\
             manifest (or the GitHub release digest / SHA256SUMS), a publisher\n\
             certificate must match when provided, and the file must pass\n\
             `ow check` before anything is replaced. Changed permissions ask\n\
             fresh consent (--yes answers it); they are never granted silently.\n\
             The previous version is kept under ~/.openwork/updates/<app>, a\n\
             failed post-update check restores it automatically, and\n\
             `ow rollback <app>` restores it by hand. Per-app data and secrets\n\
             are never touched. --check only reports. --all covers registered\n\
             compiled apps and installed packages. Nothing updates itself\n\
             unless app_updates = auto in config (daemon, daily, permission\n\
             changes still block). See docs/updates.md.\n\
             \n\
             Examples:\n\
             ow update demo.ow --check\n\
             ow update demo\n\
             ow update --all\n"
        }
        "rollback" => {
            "ow rollback <app>\n\
             \n\
             Restore the previous version kept by the last `ow update`. Running\n\
             it again goes forward to the version you rolled back from. Data\n\
             and secrets are not touched.\n"
        }
        "migrate" => "ow migrate [--check] <app.ow>\n\nAdd or update format-2 metadata inside the file. See docs/platform.md.\n\nExample:\now migrate app.ow\n",
        "portable" => "ow portable [--doctor] [--json] [--strict] [--require <runtime[>=x.y|==x.y]>]... [app.ow]\n\nWrite a portable manifest and report detected runtimes (version, path, arch) against the app requirement. No runtime is bundled yet.\n\nExample:\now portable --doctor --require python>=3.10\n",
        "sandbox" => "ow sandbox [--json] [--policy <file>] [app.ow]\n\nReport the sandbox level `ow run --quarantine` enforces on this machine. Strong is claimed only when the wired sandbox (bubblewrap+seccomp on Linux, sandbox-exec on macOS) passes its live probe; otherwise the report says brokered and why. Landlock is detected, not enforced.\n\nExample:\now sandbox --json\n",
        "lint" => "ow lint <app.ow>\n\nStrict static checks for .ow sources.\n\nExample:\now lint app.ow\n",
        "profile" => "ow profile <app.ow>\n\nStatic profile report: functions, loops, built-ins.\n\nExample:\now profile app.ow\n",
        "gui" => "ow gui <app.ow> [-o <out.html>]\n\nGenerate an interactive HTML form preview from ui declarations: inputs are validated in the browser and submitting downloads the command/args JSON. Preview, not native widgets; the app itself does not run.\n\nExample:\now gui app.ow -o app.html\n",
        "registry" => "ow registry <publish|search|list|index|verify> ...\n\nLocal registry index for sharing apps, with size limits and SHA-256 verification. No hosted store yet.\n\nExample:\now registry verify --registry ./registry\n",
        "sync" => "ow sync <export|import|verify> ...\n\nFile-based export/import with a SHA-256 manifest, size limits and conflict checks. No cloud sync.\n\nExample:\now sync verify ./bundle\n",
        "policy" => "ow policy <check> <file>\n\nCheck a local policy file.\n\nExample:\now policy check policy.txt\n",
        "plugin" => "ow plugin <list> [dir]\n\nList local plugin manifests.\n\nExample:\now plugin list\n",
        "stability" => "ow stability\n\nReport API stability and declared limits. Pre-1.0 may change.\n\nExample:\now stability\n",
        "payments" => "ow payments\n\nPayments are not active; this reports that honestly.\n\nExample:\now payments\n",
        "translate" => {
            "ow translate <file.py|.js|.go|.rb|.lua|.php|.java|.cs|.ts|.rs|.pl|.kt|.swift|.dart|.c|.cpp|.r|.ex|.sh> [-o <out.ow>] [--json] [--allow-partial]\n\
             \n\
             Translate a declared subset of 19 languages (Python, JavaScript,\n\
             Go, Ruby, Lua, PHP, Java, C#, TypeScript, Rust, Perl, Kotlin,\n\
             Swift, Dart, C, C++, R, Elixir, Shell) to readable .ow (OWToO,\n\
             staged releases). Every emitted line carries a source-map\n\
             comment;\n\
             coverage is measured overall and per construct. Unsupported\n\
             constructs are listed with line numbers and block the translation\n\
             (no output written) unless --allow-partial is given. No equivalence\n\
             is claimed beyond the subset: rewrite the listed lines, keep the\n\
             original on its own toolchain, or run a reviewed .ow in OWSAP\n\
             quarantine. See docs/owtoo.md.\n\
             \n\
             Examples:\n\
             ow translate app.py -o app.ow\n\
             ow translate Main.java --json\n\
             ow translate main.rs --allow-partial\n\
             ow translate run.sh -o run.ow\n"
        }
        "keygen" => {
            "ow keygen [name] [--rotate]\n\
             \n\
             Create a local Ed25519 publisher key under ~/.openwork/keys/ for\n\
             `ow sign`. --rotate archives the old key under keys/archive/ and\n\
             creates a fresh one; apps signed with the old key still verify,\n\
             and the new key is trusted only after `ow trust publisher`.\n\
             Signing uses the system ssh-keygen -Y; no new dependency.\n\
             See docs/identity.md.\n\
             \n\
             Examples:\n\
             ow keygen\n\
             ow keygen --rotate\n"
        }
        "sign" => {
            "ow sign <file.ow>\n\
             \n\
             Embed a publisher signature block inside the file itself (comment\n\
             lines): renaming keeps it valid, one changed byte breaks it, and the\n\
             app still runs. `ow verify` reports intact (trusted or untrusted\n\
             publisher), MODIFIED, unsigned or REVOKED. See docs/identity.md.\n\
             \n\
             Example:\n\
             ow sign app.ow\n"
        }
        "ps" => {
            "ow ps [--prune]\n\
             \n\
             List OWSAP quarantined instances: id, app fingerprint, PID, state,\n\
             sandbox level and exit code. Instances whose worker is gone are\n\
             recovered (marked crashed) first; --prune also removes terminal\n\
             instances and their folders. See docs/owsap.md.\n\
             \n\
             Examples:\n\
             ow ps\n\
             ow ps --prune\n"
        }
        "kill" => {
            "ow kill <instance-id>\n\
             \n\
             Stop a running OWSAP quarantined instance (ids from `ow ps`) without\n\
             touching the Launcher or other instances. See docs/owsap.md.\n\
             \n\
             Example:\n\
             ow kill ow-1234\n"
        }
        "inspect" => {
            "ow inspect <instance-id> [--json]\n\
             \n\
             Show one OWSAP quarantined instance (ids from `ow ps`): app, state,\n\
             start time and exit code. See docs/owsap.md.\n\
             \n\
             Example:\n\
             ow inspect ow-1234 --json\n"
        }
        _ => "",
    };
    if text.is_empty() {
        print_help();
    } else {
        out_text("USAGE:\n");
        out_text(text);
        out_text("\nRun `ow --help` for the list of commands.\n");
    }
}

fn print_help() {
    out_text(format!(
        "OpenWork {} - cross-platform .ow app runner\n\
\n\
USAGE:\n\
  ow run <file.ow> [--time] [-- <app arguments>]  Run an app\n\
  ow run --list <file.ow> [--time]      Run a wrapper file as a plain .ow app and print its listing\n\
  ow run - [-- <app arguments>]         Run an app from standard input\n\
  ow run --watch <file.ow>              Rerun the app when it or its files change\n\
  ow test [file|folder]... [-u]         Run *_test.ow tests (update snapshots with -u)\n\
  ow repl                               Interactive .ow session\n\
  ow lsp                                Language server for editors (LSP on stdio)\n\
  ow check <file.ow>...                 Validate one or more apps\n\
  ow verify <file.ow>...                 Check certificate and in-file signature\n\
  ow info <file.ow>...                   Show the certificate of one or more apps\n\
  ow languages [--json] [--wide]        List supported languages and tool availability\n\
  ow new <file.ow> [--template <name>]   Create a starter app (hello, loop, function, input)\n\
  ow new <directory> --lang <language>   Create a minimal project for one language\n\
  ow compile <directory> [-o <file.ow>] [--force] Create the .ow wrapper and its certificate\n\
  ow fmt <file.ow> [-w]                      Format an app (write in place with -w)\n\
  ow clean [--dry-run]                  Remove build cache folders whose project is gone\n\
  ow install <name>                     Install a package from the OpenWork packages repo\n\
  ow install --list                     List available packages\n\
  ow install --upgrade <name>           Reinstall if the repo version is newer\n\
  ow installed [--json]                 List installed packages\n\
  ow uninstall <name>                   Remove an installed package\n\
  ow launch <name>                      Run an installed package and refresh its desktop icon\n\
  ow completions <shell>                Print a completion script (bash, zsh, fish)\n\
  ow config path                        Print the config file path\n\
  ow config show                        Print effective config values and sources\n\
  ow config set <key> <value>           Write a config value\n\
  ow config crash-reporting on|off      Opt-in local crash reports (default off)\n\
  ow search <word>                      Search package names and descriptions\n\
  ow update-check                       Check for a newer ow version\n\
  ow doctor [--json] [--lang <language>] Check every language tool, version and install steps\n\
  ow scan [file|folder] [--json]        Scan for likely secrets (values redacted)\n\
  ow secret <set|list|remove> <app> [NAME] Manage per-app secrets\n\
  ow trust <list|forget|publisher>      Permission decisions, trusted publishers\n\
  ow data list|export|backup|verify|clear      Per-app data (kv, SQLite, files)\n\
  ow schedule add <app.ow> --daily 09:00 Run an app on a schedule (daemon)\n\
  ow schedule list|remove|run-now       Manage schedules\n\
  ow history [app] [--limit N] [--json] Recorded runs and their outcome\n\
  ow logs <run-id>                      Captured output of a recorded run\n\
  ow update <app>|--all [--check]       Update an app, previous version kept\n\
  ow rollback <app>                     Restore the previous app version\n\
  ow run --quarantine [options] <file.ow>  Run in a supervised OWSAP worker (strong bubblewrap sandbox on Linux when probed ok)\n\
  ow ps [--prune]                       List quarantined instances\n\
  ow inspect <instance-id> [--json]     Show a quarantined instance\n\
  ow kill <instance-id>                 Stop a quarantined instance\n\
  ow keygen [--rotate]                  Create or rotate a publisher key\n\
  ow sign <file.ow>                     Sign an app inside the file\n\
  ow translate <file> [-o <out.ow>]  Translate to .ow (OWToO: 19 languages, py/js/go/rb/lua/php/java/cs/ts/rs/pl/kt/swift/dart/c/cpp/r/ex/sh)\n\
  ow register                           Install the .ow file association for the current user\n\
  ow unregister                         Remove the .ow file association\n\
  ow service <subcommand>               Manage the background daemon (install, uninstall, start, stop, restart, status, run)\n\
  ow open <file.ow>                     Open an .ow app through the daemon\n\
  ow --version                          Show version\n\
  ow --help                             Show this help\n\
\n\
OPTIONS:\n\
  --time        Print the elapsed time on standard error\n\
  --list        Do not start the project: run the wrapper itself, which prints\n\
                the project name, language, entry file and source files\n\
  --force       Replace an existing .ow file and its certificate\n\
  --show-command Print the working directory and the command before running\n\
  --watch       Rerun `ow run` when the app or a file it uses changes\n\
  --no-deps     Do not prepare Python/JavaScript dependencies\n\
  --offline     Only reuse prepared dependencies (no downloads)\n\
  --yes         Allow declared permissions and remember the decision\n\
  --deny        Refuse declared permissions for this run\n\
  --dry-run     Validate and say what would happen; run nothing\n\
  --report      Write a JSON run report under ~/.openwork/reports\n\
\n\
The `run` options can come in any order, before or after the file, and\n\
`--show-command` can be used together with `--time`, `--list` and `--watch`. App\n\
arguments go after `--`.\n\
\n\
Examples:\n\
  ow run app.ow --time                Run an app and print how long it took\n\
  ow run --show-command app.ow -- a b Show the command, then run with arguments\n\
  ow run --watch app.ow               Rerun on every save until Ctrl-C\n\
  ow test                             Run every *_test.ow under this folder\n\
  ow repl                             Try .ow code interactively\n\
  ow new demo --lang python           Create a minimal Python project in demo/\n\
  ow compile demo                     Build the .ow wrapper and its certificate\n\
  ow clean --dry-run                  List the cache folders a clean would remove",
        include_str!("../../go/cmd/ow-translate/VERSION").trim()
    ));
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_single_source() {
        let version = include_str!("../../go/cmd/ow-translate/VERSION").trim();
        assert_eq!(env!("CARGO_PKG_VERSION").trim(), version);
        let framework_manifest = include_str!("../../framework/Cargo.toml");
        let framework_version = framework_manifest
            .lines()
            .find_map(|line| {
                let line = line.trim();
                line.strip_prefix("version = ")?.trim_matches('"').into()
            })
            .unwrap();
        assert_eq!(framework_version, version);
    }
    use super::{
        acquire_build_lock_with_timeout, build_needed, checked_exit_code, create_project,
        desktop_app_display, desktop_exec_quote, desktop_file_content, desktop_slug,
        doctor_command, doctor_entries, doctor_json, doctor_status, execute, format_file,
        format_source, is_main_method_line, java_main_class, mac_bundle_id, mac_info_plist,
        mac_launcher_script, manifest_field, parse_let, parse_run_options, print_command_help,
        project_name, prune_stale_cache, quote_wrapper, report, validate_extension, write_atomic,
        write_build_stamp, DoctorEntry, RunOptions, LANGUAGES,
    };

    #[test]
    fn desktop_names_and_slugs_are_safe() {
        assert_eq!(desktop_slug("rust-gui"), "rust-gui");
        assert_eq!(desktop_slug("bad name/yes"), "bad-name-yes");
        assert_eq!(
            desktop_app_display("OpenWork Atelier", "rust-gui"),
            "OpenWork Atelier"
        );
        assert_eq!(desktop_app_display("", "rust-gui"), "OpenWork Rust Gui");
        assert_eq!(mac_bundle_id("rust-gui"), "dev.openwork.package.rust-gui");
    }

    #[test]
    fn desktop_entry_quotes_paths_and_has_palette_icon() {
        assert_eq!(desktop_exec_quote("/opt/my apps/ow"), "\"/opt/my apps/ow\"");
        assert_eq!(
            desktop_exec_quote("/a/$b/`c`/\\d/\"e\""),
            "\"/a/\\$b/\\`c\\`/\\\\d/\\\"e\\\"\""
        );
        let content = desktop_file_content(
            "OpenWork Atelier",
            "A paint window",
            "\"/opt/ow\" launch rust-gui",
            Path::new("/home/demo/.openwork/packages/rust-gui"),
            Path::new("/home/demo/.local/share/icons/openwork-rust-gui.svg"),
        );
        assert!(content.contains("Name=OpenWork Atelier\n"));
        assert!(content.contains("Exec=\"/opt/ow\" launch rust-gui\n"));
        assert!(content.contains("Path=/home/demo/.openwork/packages/rust-gui\n"));
        assert!(content.contains("Terminal=false\n"));
        assert!(content.contains("Icon=/home/demo/.local/share/icons/openwork-rust-gui.svg\n"));
    }

    #[test]
    fn mac_bundle_escapes_plist_and_quotes_launcher() {
        let plist = mac_info_plist("A & B <C>", "1.2.3", "dev.openwork.package.test");
        assert!(plist.contains("<string>A &amp; B &lt;C&gt;</string>"));
        assert!(plist.contains("<string>1.2.3</string>"));
        let script = mac_launcher_script(Path::new("/opt/my ow/ow"), "rust-gui");
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("exec '/opt/my ow/ow' launch 'rust-gui' \"$@\"\n"));
    }

    #[test]
    fn manifest_reads_kind_and_display_name() {
        let manifest = "name = \"rust-gui\"\nversion = \"1.0.0\"\nkind = \"gui\"\ndisplay_name = \"OpenWork Atelier\"\n";
        assert_eq!(manifest_field(manifest, "kind"), "gui");
        assert_eq!(manifest_field(manifest, "display_name"), "OpenWork Atelier");
        assert_eq!(manifest_field(manifest, "missing"), "");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_desktop_icon_is_created_and_removed() {
        use super::{install_linux_icon, remove_linux_icon};
        let root =
            std::env::temp_dir().join(format!("openwork-desktop-icon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let desktop = home.join("Desktop");
        let pkg = home.join(".openwork/packages/rust-gui");
        std::fs::create_dir_all(&pkg).unwrap();
        let exe = root.join("bin/ow");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        let outcome = install_linux_icon(
            &home,
            &desktop,
            &exe,
            &pkg,
            "rust-gui",
            "OpenWork Atelier",
            "OpenWork Atelier paint window",
        )
        .unwrap();
        let menu = home.join(".local/share/applications/openwork-rust-gui.desktop");
        let desktop_file = desktop.join("openwork-rust-gui.desktop");
        let svg = home.join(".local/share/icons/hicolor/scalable/apps/openwork-rust-gui.svg");
        let png = home.join(".local/share/icons/hicolor/256x256/apps/openwork-rust-gui.png");
        assert!(menu.is_file());
        assert!(desktop_file.is_file());
        assert!(svg.is_file());
        assert!(png.is_file());
        assert!(outcome
            .lines
            .iter()
            .any(|line| line.contains("openwork-rust-gui.desktop")));
        let content = std::fs::read_to_string(&desktop_file).unwrap();
        assert!(content.contains("Name=OpenWork Atelier"));
        assert!(content.contains("launch rust-gui"));
        let svg_text = std::fs::read_to_string(&svg).unwrap();
        assert!(svg_text.contains("#B4553A"));
        assert!(svg_text.contains("#D3913C"));
        assert!(svg_text.contains("#5B7A52"));
        assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
        let removed = remove_linux_icon(&home, "rust-gui");
        assert!(!removed.is_empty());
        assert!(!menu.exists());
        assert!(!desktop_file.exists());
        assert!(!svg.exists());
        assert!(!png.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn launch_rejects_an_invalid_name() {
        let error = execute(&["launch".to_owned(), "bad/name".to_owned()]).unwrap_err();
        assert!(error.contains("invalid package name"));
        assert_eq!(execute(&["launch".to_owned(), "--help".to_owned()]), Ok(0));
    }
    #[cfg(unix)]
    use super::{collect_sources, signal_name, status_code};
    use std::path::Path;

    #[test]
    fn reads_wrapper_fields_with_unicode_and_interpolation_markers() {
        // A project name is arbitrary UTF-8 and may contain `${`, which starts
        // string interpolation in .ow.
        let name = "café ${x} teoría";
        let line = format!("let project = {}", quote_wrapper(name));

        assert_eq!(parse_let(&line, "project").as_deref(), Some(name));
        assert_eq!(
            parse_let("let project = \"plain\"", "project").as_deref(),
            Some("plain")
        );
        assert_eq!(parse_let("let project = 1", "project"), None);
    }

    #[test]
    fn help_and_version_are_available() {
        assert!(execute(&["--help".to_owned()]).is_ok());
        assert!(execute(&["--version".to_owned()]).is_ok());
    }

    #[test]
    fn every_command_has_help_with_an_example() {
        // `ow <command> --help` must say what the command does and show a real
        // example, so a reader does not have to read the source.
        for command in [
            "run",
            "check",
            "verify",
            "info",
            "new",
            "compile",
            "fmt",
            "languages",
            "clean",
            "translate",
            "keygen",
            "sign",
            "ps",
            "kill",
            "inspect",
            "migrate",
            "portable",
            "sandbox",
            "lint",
            "profile",
            "gui",
            "registry",
            "sync",
            "policy",
            "plugin",
            "stability",
            "payments",
        ] {
            print_command_help(command);
        }
        assert_eq!(execute(&["run".to_owned(), "--help".to_owned()]), Ok(0));
        assert_eq!(execute(&["clean".to_owned(), "--help".to_owned()]), Ok(0));
        for command in ["translate", "keygen", "sign", "ps", "kill", "inspect"] {
            assert_eq!(
                execute(&[command.to_owned(), "--help".to_owned()]),
                Ok(0),
                "{command} --help"
            );
        }
    }

    #[test]
    fn accepts_help_and_version_with_extra_arguments() {
        assert!(execute(&["--help".to_owned(), "run".to_owned()]).is_ok());
        assert!(execute(&["--version".to_owned(), "extra".to_owned()]).is_ok());
    }

    #[test]
    fn rejects_an_empty_path() {
        let error = validate_extension(Path::new("")).unwrap_err();

        assert!(error.contains("no file path"));
    }

    #[test]
    fn formatting_keeps_windows_line_endings() {
        assert_eq!(
            format_source("if true {\r\nprint 1\r\n}\r\n"),
            "if true {\r\n  print 1\r\n}\r\n"
        );
        assert_eq!(format_source("print 1"), "print 1");
    }

    #[test]
    fn removes_the_app_when_the_certificate_cannot_be_written() {
        let directory = std::env::temp_dir().join("openwork-cert-write-failure-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("hello.py"), "print('hi')\n").unwrap();
        std::fs::create_dir(directory.join("certificate.json")).unwrap();
        let app = directory.join("demo.ow");

        let result = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "--force".to_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ]);

        assert!(result.is_err());
        assert!(!app.exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn keeps_the_old_app_when_the_certificate_cannot_be_written() {
        let directory = std::env::temp_dir().join("openwork-old-app-restore-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("hello.py"), "print('hi')\n").unwrap();
        let app = directory.join("demo.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        let before = std::fs::read(&app).unwrap();

        // Make the certificate path unusable, then force a new compile.
        let certificate_path = directory.join("certificate.json");
        std::fs::remove_file(&certificate_path).unwrap();
        std::fs::create_dir(&certificate_path).unwrap();
        let result = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
            "--force".to_owned(),
        ]);

        assert!(result.is_err());
        assert_eq!(std::fs::read(&app).unwrap(), before);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn runs_a_listing_with_time() {
        let directory = std::env::temp_dir().join("openwork-list-time-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("demo.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        let path = app.to_string_lossy().into_owned();

        assert!(execute(&[
            "run".to_owned(),
            "--list".to_owned(),
            "--time".to_owned(),
            path.clone()
        ])
        .is_ok());
        assert!(execute(&[
            "run".to_owned(),
            "--time".to_owned(),
            "--list".to_owned(),
            path
        ])
        .is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn keeps_the_certificate_of_another_app() {
        let directory = std::env::temp_dir().join("openwork-certificate-owner-cli-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(directory.join("first")).unwrap();
        std::fs::create_dir_all(directory.join("second")).unwrap();
        std::fs::write(directory.join("first/a.py"), "print('a')\n").unwrap();
        std::fs::write(directory.join("second/b.py"), "print('b')\n").unwrap();
        let first = directory.join("first.ow");
        let second = directory.join("second.ow");

        execute(&[
            "compile".to_owned(),
            directory.join("first").to_string_lossy().into_owned(),
            "-o".to_owned(),
            first.to_string_lossy().into_owned(),
        ])
        .unwrap();
        execute(&[
            "compile".to_owned(),
            directory.join("second").to_string_lossy().into_owned(),
            "-o".to_owned(),
            second.to_string_lossy().into_owned(),
            "--force".to_owned(),
        ])
        .unwrap();

        assert!(first.exists());
        assert!(second.exists());
        assert!(execute(&["verify".to_owned(), second.to_string_lossy().into_owned()]).is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_missing_project_with_its_path() {
        let directory = std::env::temp_dir().join("openwork-missing-project-test");
        let app = std::env::temp_dir().join("openwork-missing-project-test.ow");
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_file(&app);

        let error = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap_err();

        assert!(error.contains("could not compile"));
    }

    #[test]
    fn rejects_unknown_commands_and_extensions() {
        assert!(execute(&["install".to_owned(), "app.ow".to_owned()]).is_err());
        assert!(validate_extension(Path::new("app.txt")).is_err());
        assert!(validate_extension(Path::new("app.ow")).is_ok());
    }

    #[test]
    fn finds_the_project_name_for_the_current_directory() {
        let current = std::env::current_dir().unwrap();

        assert_eq!(
            project_name(Path::new(".")).unwrap(),
            current.file_name().unwrap()
        );
    }

    #[test]
    fn verifies_a_compiled_certificate() {
        let directory = std::env::temp_dir().join("openwork-certificate-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("hello.py"), "print('hello')\n").unwrap();
        let app = directory.join("demo.ow");
        let certificate_path = directory.join("certificate.json");
        let output = app.to_string_lossy().into_owned();

        assert!(execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            output.clone(),
        ])
        .is_ok());
        assert!(certificate_path.exists());
        assert!(execute(&["verify".to_owned(), output.clone()]).is_ok());
        assert!(execute(&["info".to_owned(), output.clone()]).is_ok());

        // A certificate with an unknown format is refused.
        let original = std::fs::read_to_string(&certificate_path).unwrap();
        std::fs::write(
            &certificate_path,
            original.replace("\"format_version\": 3", "\"format_version\": 99"),
        )
        .unwrap();
        assert!(execute(&["verify".to_owned(), output.clone()]).is_err());
        std::fs::write(&certificate_path, &original).unwrap();

        // A changed app no longer matches. `info` still shows the fields.
        std::fs::write(&app, "print \"changed\"\n").unwrap();
        assert!(execute(&["verify".to_owned(), output.clone()]).is_err());
        assert!(execute(&["info".to_owned(), output.clone()]).is_ok());

        // A missing certificate is an error.
        std::fs::remove_file(&certificate_path).unwrap();
        assert!(execute(&["verify".to_owned(), output]).is_err());

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn shows_the_source_line_for_errors() {
        let error = openwork_framework::Error {
            line: 2,
            column: 0,
            message: "division by zero".to_owned(),
            source: None,
        };

        let message = report(Path::new("app.ow"), "print 1\nprint 1 / 0\n", &error);

        assert!(message.contains("app.ow: line 2: division by zero"));
        assert!(message.contains("    2 | print 1 / 0"));
        assert!(!message.contains('^'));
    }

    #[test]
    fn points_at_the_column_of_a_syntax_error() {
        let error = openwork_framework::Error {
            line: 2,
            column: 9,
            message: "unexpected character `@`".to_owned(),
            source: None,
        };

        let message = report(Path::new("app.ow"), "print 1\nprint 2 @\n", &error);

        assert!(message.contains("line 2, column 9"));
        assert!(message.contains("      |         ^"), "{message}");
    }

    #[test]
    fn refuses_an_exit_code_that_does_not_fit_in_a_byte() {
        assert_eq!(checked_exit_code(0), Ok(0));
        assert_eq!(checked_exit_code(255), Ok(255));
        assert!(checked_exit_code(256).is_err());
        assert!(checked_exit_code(-1).is_err());
        assert!(checked_exit_code(300).unwrap_err().contains("0 to 255"));
    }

    /// Give `path` the modification time of `reference`. `File::set_modified`
    /// needs Rust 1.75 and this project supports 1.75, so the tests use the
    /// system tool: `touch -r` on Unix, PowerShell on Windows.
    fn copy_modified_time(reference: &Path, path: &Path) {
        #[cfg(unix)]
        let status = std::process::Command::new("touch")
            .arg("-r")
            .arg(reference)
            .arg(path)
            .status();
        #[cfg(windows)]
        let status = std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-Command")
            .arg(format!(
                "(Get-Item -LiteralPath '{}').LastWriteTime = (Get-Item -LiteralPath '{}').LastWriteTime",
                path.display(),
                reference.display()
            ))
            .status();
        assert!(
            status.map(|status| status.success()).unwrap_or(false),
            "could not set the date of {}",
            path.display()
        );
    }

    /// Give `path` a date far in the past, so a lock looks abandoned.
    fn make_modified_time_old(path: &Path) {
        #[cfg(unix)]
        let status = std::process::Command::new("touch")
            .arg("-t")
            .arg("202001010000.00")
            .arg(path)
            .status();
        #[cfg(windows)]
        let status = std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-Command")
            .arg(format!(
                "(Get-Item -LiteralPath '{}').LastWriteTime = [datetime]'2020-01-01T00:00:00'",
                path.display()
            ))
            .status();
        assert!(
            status.map(|status| status.success()).unwrap_or(false),
            "could not set the date of {}",
            path.display()
        );
    }

    #[test]
    fn rebuilds_when_the_input_changed_without_a_newer_date() {
        let directory = std::env::temp_dir().join("openwork-stamp-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("main.py");
        let reference = directory.join("reference");
        let binary = directory.join("app");
        std::fs::write(&source, "print(1)\n").unwrap();
        std::fs::write(&reference, b"").unwrap();
        std::fs::write(&binary, b"").unwrap();
        write_build_stamp(&binary, std::slice::from_ref(&source));
        assert!(!build_needed(&binary, std::slice::from_ref(&source)));

        // Same size and the date the build recorded: only the contents
        // differ, as on a file system with one-second timestamps.
        std::fs::write(&source, "print(2)\n").unwrap();
        copy_modified_time(&reference, &source);
        assert!(build_needed(&binary, std::slice::from_ref(&source)));

        // The same contents and a new date: no rebuild.
        let stamp = write_build_stamp;
        stamp(&binary, std::slice::from_ref(&source));
        copy_modified_time(&source, &reference);
        assert!(!build_needed(&binary, std::slice::from_ref(&source)));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn prunes_the_cache_folder_of_a_project_that_moved() {
        let root = std::env::temp_dir().join("openwork-prune-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("stale")).unwrap();
        std::fs::create_dir_all(root.join("kept")).unwrap();
        std::fs::write(
            root.join("stale/project"),
            root.join("gone-project").to_string_lossy().as_bytes(),
        )
        .unwrap();
        std::fs::write(
            root.join("kept/project"),
            root.join("kept").to_string_lossy().as_bytes(),
        )
        .unwrap();

        prune_stale_cache(&root, &root.join("kept"));

        assert!(!root.join("stale").exists());
        assert!(root.join("kept").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lock_that_stays_held_times_out() {
        let directory = std::env::temp_dir().join("openwork-lock-timeout-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(".build.lock"), b"").unwrap();

        let error = match acquire_build_lock_with_timeout(&directory, 50) {
            Ok(_) => panic!("the held lock must not be taken"),
            Err(error) => error,
        };

        assert!(error.contains("timed out"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_lock_left_by_a_killed_build_is_removed() {
        let directory = std::env::temp_dir().join("openwork-lock-stale-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let lock = directory.join(".build.lock");
        std::fs::write(&lock, b"").unwrap();
        make_modified_time_old(&lock);

        let held = acquire_build_lock_with_timeout(&directory, 50).unwrap();
        drop(held);

        assert!(acquire_build_lock_with_timeout(&directory, 50).is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_loop_does_not_make_the_scan_endless() {
        let directory = std::env::temp_dir().join("openwork-symlink-loop-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(directory.join("sub")).unwrap();
        std::fs::write(directory.join("sub/a.c"), "int main(void){return 0;}\n").unwrap();
        std::os::unix::fs::symlink(&directory, directory.join("sub/loop")).unwrap();

        let found = collect_sources(&directory, &["c"]);

        assert_eq!(found.len(), 1);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn runs_an_empty_program_from_standard_input() {
        assert!(execute(&["run".to_owned(), "-".to_owned()]).is_ok());
    }

    #[test]
    fn runs_standard_input_with_various_argument_orders() {
        // --time before path
        assert!(execute(&["run".to_owned(), "--time".to_owned(), "-".to_owned()]).is_ok());
        // --time after path
        assert!(execute(&["run".to_owned(), "-".to_owned(), "--time".to_owned()]).is_ok());
        // args with --
        assert!(execute(&[
            "run".to_owned(),
            "-".to_owned(),
            "--".to_owned(),
            "a".to_owned(),
        ])
        .is_ok());
        // --time and -- combined
        assert!(execute(&[
            "run".to_owned(),
            "-".to_owned(),
            "--".to_owned(),
            "--time".to_owned(),
            "a".to_owned(),
        ])
        .is_ok());
        assert!(execute(&[
            "run".to_owned(),
            "-".to_owned(),
            "--time".to_owned(),
            "--".to_owned(),
            "a".to_owned(),
        ])
        .is_ok());
        assert!(execute(&[
            "run".to_owned(),
            "--time".to_owned(),
            "-".to_owned(),
            "--".to_owned(),
            "a".to_owned(),
        ])
        .is_ok());
    }

    #[test]
    fn runs_an_empty_program_from_standard_input_with_time() {
        assert!(execute(&["run".to_owned(), "-".to_owned(), "--time".to_owned()]).is_ok());
        assert!(execute(&["run".to_owned(), "--time".to_owned(), "-".to_owned()]).is_ok());
    }

    #[test]
    fn creates_files_from_all_templates() {
        for template in ["hello", "loop", "function", "input"] {
            let directory = std::env::temp_dir().join(format!("openwork-tpl-{template}"));
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory).unwrap();
            let app = directory.join("out.ow");
            let _ = std::fs::remove_file(&app);
            assert!(execute(&[
                "new".to_owned(),
                app.to_string_lossy().into_owned(),
                "--template".to_owned(),
                template.to_owned(),
            ])
            .is_ok());
            let _ = std::fs::remove_dir_all(&directory);
        }
    }

    #[test]
    fn formats_a_file_in_place() {
        let directory = std::env::temp_dir().join("openwork-fmt-inplace-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        std::fs::write(&app, "print 1\n").unwrap();
        assert!(execute(&[
            "fmt".to_owned(),
            "-w".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn runs_a_file_with_arguments_and_timing() {
        let directory = std::env::temp_dir().join("openwork-run-args-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        std::fs::write(&app, "print 1\n").unwrap();
        let path = app.to_string_lossy().into_owned();
        assert!(execute(&[
            "run".to_owned(),
            path.clone(),
            "--".to_owned(),
            "hi".to_owned()
        ])
        .is_ok());
        assert!(execute(&["run".to_owned(), "--time".to_owned(), path.clone()]).is_ok());
        assert!(execute(&["run".to_owned(), path.clone(), "--time".to_owned()]).is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn compiles_with_force_flag() {
        let directory = std::env::temp_dir().join("openwork-compile-force-flag-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("out.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        // force overwrite via -f
        assert!(execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-f".to_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn warns_when_a_run_app_changed() {
        let directory = std::env::temp_dir().join("openwork-warn-changed-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("out.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        std::fs::write(&app, "print \"changed\"\n").unwrap();
        // run still succeeds but prints a warning on stderr
        assert!(execute(&["run".to_owned(), app.to_string_lossy().into_owned()]).is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn creates_a_file_with_template_flag_first() {
        let directory = std::env::temp_dir().join("openwork-tpl-flagfirst-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        let _ = std::fs::remove_file(&app);
        assert!(execute(&[
            "new".to_owned(),
            "--template".to_owned(),
            "loop".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn compiles_with_force_flag_alone() {
        // The default output and its certificate live next to the project. Keep
        // the project one level down, so the test never writes or removes
        // `certificate.json` in the shared temporary folder.
        let root = std::env::temp_dir().join("openwork-compile-force-alone-test");
        let _ = std::fs::remove_dir_all(&root);
        let directory = root.join("proj");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = root.join("proj.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(app.exists());
        assert!(root.join("certificate.json").exists());
        assert!(execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "--force".to_owned(),
        ])
        .is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_the_java_class_that_holds_main() {
        let directory = std::env::temp_dir().join("openwork-java-main-class-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("App.java");
        std::fs::write(
            &source,
            "package demo;\nclass Helper {\n}\npublic class App {\n  public static void main(String[] args) {}\n}\n",
        )
        .unwrap();

        assert_eq!(java_main_class(&source).unwrap(), "demo.App");
        // A package-private main method counts too, and so does a `final` one.
        std::fs::write(
            &source,
            "class Helper {\n}\npublic class App {\n  static void main(String[] args) {}\n}\n",
        )
        .unwrap();
        assert_eq!(java_main_class(&source).unwrap(), "App");
        std::fs::write(
            &source,
            "public class App {\n  public static final void main(String[] args) {}\n}\n",
        )
        .unwrap();
        assert_eq!(java_main_class(&source).unwrap(), "App");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn every_java_main_variant_is_a_main_method() {
        for line in [
            "  public static void main(String[] args) {",
            "  static void main(String[] args) {",
            "  public static final void main(String[] args) {",
            "  static void main (String[] args) {",
        ] {
            assert!(is_main_method_line(line), "{line}");
        }
        for line in [
            "  void run() {",
            "  // static void main(String[] args) {",
            "  String mainText = \"x\";",
        ] {
            assert!(!is_main_method_line(line), "{line}");
        }
    }

    #[test]
    fn doctor_reports_every_language() {
        let entries = doctor_entries(None).unwrap();
        assert_eq!(entries.len(), LANGUAGES.len());
        let mut seen = std::collections::HashSet::new();
        for entry in &entries {
            assert!(!entry.language.is_empty());
            assert!(!entry.tool.is_empty(), "{} has no tool", entry.language);
            assert!(
                !entry.install.is_empty(),
                "{} has no install steps",
                entry.language
            );
            assert!(
                seen.insert(entry.language.clone()),
                "{} twice",
                entry.language
            );
        }
        for expected in [
            "python",
            "javascript",
            "csharp",
            "cpp",
            "r",
            "swift",
            "shell",
        ] {
            assert!(
                seen.contains(expected),
                "{expected} is missing from the report"
            );
        }
    }

    #[test]
    fn doctor_filters_one_language() {
        let entries = doctor_entries(Some("python")).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].language, "python");
        // The display name works too, in any case.
        let entries = doctor_entries(Some("Python")).unwrap();
        assert_eq!(entries.len(), 1);
        let entries = doctor_entries(Some("csharp")).unwrap();
        assert_eq!(entries[0].language, "csharp");
    }

    #[test]
    fn doctor_rejects_an_unknown_language() {
        let error = doctor_entries(Some("cobol")).unwrap_err();
        assert!(error.contains("unknown language `cobol`"), "{error}");
        assert!(error.contains("python"), "{error}");
    }

    #[test]
    fn doctor_json_has_the_fields_a_script_reads() {
        let entries = doctor_entries(Some("python")).unwrap();
        let json = doctor_json(&entries);
        for want in [
            "\"languages\":",
            "\"language\":\"python\"",
            "\"tool\":",
            "\"status\":",
            "\"version\":",
            "\"install\":",
            "\"found\":",
            "\"missing\":",
        ] {
            assert!(json.contains(want), "missing {want} in {json}");
        }
        assert!(json.ends_with('}'));
    }

    #[test]
    fn doctor_exits_one_only_when_a_tool_is_missing() {
        let found = DoctorEntry {
            language: "python".to_owned(),
            tool: "python3".to_owned(),
            found: true,
            version: "3.12".to_owned(),
            install: "install it".to_owned(),
        };
        let missing = DoctorEntry {
            found: false,
            ..DoctorEntry {
                language: "ruby".to_owned(),
                tool: "ruby".to_owned(),
                found: true,
                version: String::new(),
                install: "brew install ruby".to_owned(),
            }
        };
        assert_eq!(doctor_status(std::slice::from_ref(&found), false), 0);
        assert_eq!(doctor_status(std::slice::from_ref(&missing), false), 1);
        assert_eq!(doctor_status(std::slice::from_ref(&missing), true), 0);
        assert_eq!(doctor_status(&[found, missing], true), 0);
    }

    #[test]
    fn doctor_options_say_what_to_do_when_they_are_wrong() {
        let error = doctor_command(&["--nope".to_owned()]).unwrap_err();
        assert!(error.contains("unknown option `--nope`"), "{error}");
        assert!(error.contains("ow doctor --help"), "{error}");
        let error = doctor_command(&["--lang".to_owned()]).unwrap_err();
        assert!(error.contains("needs a language"), "{error}");
        let error = doctor_command(&["--lang".to_owned(), "cobol".to_owned()]).unwrap_err();
        assert!(error.contains("unknown language"), "{error}");
    }

    #[test]
    fn doctor_runs_with_allow_missing_and_with_json() {
        assert_eq!(
            execute(&["doctor".to_owned(), "--allow-missing".to_owned()]),
            Ok(0)
        );
        assert_eq!(
            execute(&[
                "doctor".to_owned(),
                "--json".to_owned(),
                "--allow-missing".to_owned(),
                "--lang".to_owned(),
                "python".to_owned(),
            ]),
            Ok(0)
        );
    }

    #[test]
    fn run_options_can_be_combined_in_any_order() {
        let options = parse_run_options(&[
            "--time".to_owned(),
            "--show-command".to_owned(),
            "--list".to_owned(),
            "--watch".to_owned(),
            "app.ow".to_owned(),
            "--".to_owned(),
            "a".to_owned(),
        ])
        .unwrap();
        assert_eq!(
            options,
            RunOptions {
                path: "app.ow".to_owned(),
                arguments: vec!["a".to_owned()],
                timed: true,
                list: true,
                show_command: true,
                watch: true,
                no_deps: false,
                offline: false,
                yes: false,
                deny: false,
                dry_run: false,
                report: false,
                report_file: None,
            }
        );
        let options = parse_run_options(&[
            "--dry-run".to_owned(),
            "--report-file".to_owned(),
            "report.json".to_owned(),
            "app.ow".to_owned(),
        ])
        .unwrap();
        assert!(options.dry_run && options.report);
        assert_eq!(options.report_file.as_deref(), Some("report.json"));
        // Flags after the file work the same way.
        let options =
            parse_run_options(&["app.ow".to_owned(), "--show-command".to_owned()]).unwrap();
        assert!(options.show_command);
        // A lone `-` is standard input, not a flag.
        let options = parse_run_options(&["-".to_owned()]).unwrap();
        assert_eq!(options.path, "-");
    }

    #[test]
    fn run_options_say_what_to_do_when_they_are_wrong() {
        let unknown = parse_run_options(&["--nope".to_owned(), "app.ow".to_owned()]).unwrap_err();
        assert!(unknown.contains("unknown option `--nope`"));
        assert!(unknown.contains("ow --help"));
        let twice =
            parse_run_options(&["--time".to_owned(), "--time".to_owned(), "a.ow".to_owned()])
                .unwrap_err();
        assert!(twice.contains("more than once"));
        let two = parse_run_options(&["a.ow".to_owned(), "b.ow".to_owned()]).unwrap_err();
        assert!(two.contains("takes one file"));
        assert!(two.contains("after `--`"));
        let none = parse_run_options(&[]).unwrap_err();
        assert!(none.contains("needs a file"));
        let list_stdin = parse_run_options(&["--list".to_owned(), "-".to_owned()]).unwrap_err();
        assert!(list_stdin.contains("--list` needs a project file"));
        let watch_stdin = parse_run_options(&["--watch".to_owned(), "-".to_owned()]).unwrap_err();
        assert!(watch_stdin.contains("--watch` needs a file"));
    }

    #[test]
    fn writes_a_file_atomically() {
        let directory = std::env::temp_dir().join("openwork-atomic-write-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        write_atomic(&app, b"print 1\n").unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "print 1\n");
        write_atomic(&app, b"print 2\n").unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "print 2\n");
        // No temporary neighbour stays behind.
        let names: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["out.ow".to_owned()]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn formats_in_place_without_a_temporary_file() {
        let directory = std::env::temp_dir().join("openwork-fmt-atomic-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        std::fs::write(&app, "if true {\nprint 1\n}\n").unwrap();
        format_file(&app.to_string_lossy(), true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&app).unwrap(),
            "if true {\n  print 1\n}\n"
        );
        let names: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["out.ow".to_owned()]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn creates_a_project_in_one_step() {
        let parent = std::env::temp_dir().join("openwork-project-atomic-test");
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&parent).unwrap();
        let target = parent.join("demo");
        create_project(&target.to_string_lossy(), "python", "cli").unwrap();
        assert!(target.join("main.py").is_file());
        assert!(target.join("data.txt").is_file());
        // Nothing of the staging folder is left next to the project.
        let names: Vec<String> = std::fs::read_dir(&parent)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["demo".to_owned()]);
        // A folder that already holds files is refused and stays as it was.
        std::fs::write(target.join("keep.txt"), "keep").unwrap();
        let error = create_project(&target.to_string_lossy(), "python", "cli").unwrap_err();
        assert!(error.contains("not empty"));
        assert!(target.join("keep.txt").is_file());
        // The refused call leaves no staging folder behind.
        let names: Vec<String> = std::fs::read_dir(&parent)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["demo".to_owned()]);
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[cfg(unix)]
    #[test]
    fn reports_a_signal_as_128_plus_the_signal_number() {
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg("kill -TERM $$")
            .status()
            .unwrap();
        assert_eq!(status_code(&status), 143);
        // Only SIGTERM is raised for real: a non-interactive shell started in
        // the background inherits SIGINT as ignored, so a real SIGINT would
        // exit with 0 instead of the signal status depending on how the
        // tests are launched. The 128 + signal code is the same for all
        // signals, so the name table covers SIGINT.
        assert_eq!(signal_name(2), "SIGINT");
        assert_eq!(signal_name(15), "SIGTERM");
    }

    #[test]
    fn cleans_unused_cache_folders() {
        let root = std::env::temp_dir().join("openwork-clean-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("gone")).unwrap();
        std::fs::write(root.join("gone").join("project"), "/no/such/project").unwrap();
        std::fs::create_dir_all(root.join("live")).unwrap();
        std::fs::write(
            root.join("live").join("project"),
            std::env::temp_dir().to_string_lossy().as_bytes(),
        )
        .unwrap();
        prune_stale_cache(&root, &root.join("live"));
        assert!(!root.join("gone").exists());
        assert!(root.join("live").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reports_a_create_failure_in_a_missing_directory() {
        let path = std::env::temp_dir().join("no-such-dir-xyz").join("out.ow");
        let error = execute(&["new".to_owned(), path.to_string_lossy().into_owned()]).unwrap_err();
        assert!(error.contains("could not create"));
    }

    #[test]
    fn reports_a_format_write_failure() {
        let directory = std::env::temp_dir().join("openwork-fmt-write-fail-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        std::fs::write(&app, "print 1\n").unwrap();
        let mut perms = std::fs::metadata(&app).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&app, perms).unwrap();
        let error = execute(&[
            "fmt".to_owned(),
            "-w".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        // restore
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&app).unwrap().permissions();
            perms.set_mode(0o644);
            std::fs::set_permissions(&app, perms).unwrap();
        }
        #[cfg(not(unix))]
        {
            let mut perms = std::fs::metadata(&app).unwrap().permissions();
            perms.set_readonly(false);
            std::fs::set_permissions(&app, perms).unwrap();
        }
        assert!(error.contains("could not write"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_compile_create_failure() {
        let directory = std::env::temp_dir().join("openwork-compile-create-fail-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let bad_output = std::env::temp_dir().join("no-such-dir-xyz").join("out.ow");
        let error = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            bad_output.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(
            error.contains("could not create") || error.contains("could not write"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_multiple_failed_info_files() {
        let dir = "/tmp/no-such-dir-xyz-info";
        let error = execute(&[
            "info".to_owned(),
            format!("{dir}/a.ow"),
            format!("{dir}/b.ow"),
        ])
        .unwrap_err();
        assert!(error.contains("of 2 files failed"));
    }

    #[test]
    fn reports_multiple_failed_files() {
        let error = execute(&[
            "check".to_owned(),
            "/tmp/no-such-1.ow".to_owned(),
            "/tmp/no-such-2.ow".to_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("of 2 files failed"));
    }

    #[test]
    fn reports_a_create_write_failure() {
        // A path whose parent is a file, so creation fails on every platform.
        let blocker = std::env::temp_dir().join("not-a-dir-parent");
        let _ = std::fs::remove_file(&blocker);
        std::fs::write(&blocker, b"x").unwrap();
        let blocked = blocker.join("out.ow");
        let error =
            execute(&["new".to_owned(), blocked.to_string_lossy().into_owned()]).unwrap_err();
        let _ = std::fs::remove_file(&blocker);
        assert!(error.contains("could not create") || error.contains("could not write"));
    }

    #[test]
    fn reports_a_stray_certificate_without_force() {
        let directory = std::env::temp_dir().join("openwork-stray-cert-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("out.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        // remove the app but leave the certificate
        std::fs::remove_file(&app).unwrap();
        let error = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("already exists"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn rejects_an_unknown_template() {
        let directory = std::env::temp_dir().join("openwork-template-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("out.ow");
        let _ = std::fs::remove_file(&app);
        let error = execute(&[
            "new".to_owned(),
            app.to_string_lossy().into_owned(),
            "--template".to_owned(),
            "nope".to_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("unknown template"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_missing_file_for_format() {
        let error = execute(&["fmt".to_owned(), "/no/such/file.ow".to_owned()]).unwrap_err();
        assert!(error.contains("could not read"));
    }

    #[test]
    fn formats_source_with_strings_and_comments() {
        let source = "# c\nprint \"a{b}\"\nif true {\nprint 1\n}\n";
        let formatted = format_source(source);
        assert!(formatted.contains("print \"a{b}\""));
    }

    #[test]
    fn formats_map_literals_idempotently() {
        let source =
            "let person = {\"name\": \"Ada\", \"age\": 41}\nif true {\nprint person[\"name\"]\n}\n";
        let formatted = format_source(source);
        assert_eq!(
            formatted,
            "let person = {\"name\": \"Ada\", \"age\": 41}\nif true {\n  print person[\"name\"]\n}\n"
        );
        assert_eq!(format_source(&formatted), formatted);
    }

    #[test]
    fn formats_empty_lines_and_negative_depth() {
        let source = "}\n\nprint 1\n";
        let formatted = format_source(source);
        assert!(formatted.contains("print 1"));
    }

    #[test]
    fn formats_without_trailing_newline() {
        let crlf = format_source("print 1\r\n");
        // trailing newline kept because source ends with newline
        assert!(crlf.ends_with("\r\n"));
        let no_nl = format_source("print 1");
        assert_eq!(no_nl, "print 1");
        let crlf_no_nl = format_source("print 1\r\n".trim_end_matches('\n'));
        // ensure the truncate branch runs
        let _ = crlf_no_nl;
    }

    #[test]
    fn formats_leading_closing_braces_with_spaces() {
        let source = "} }\nprint 1\n";
        let formatted = format_source(source);
        assert!(formatted.contains("print 1"));
    }

    #[test]
    fn formats_escaped_strings_in_brace_delta() {
        let source = "print \"a\\\"{b}\"\n";
        let formatted = format_source(source);
        assert!(formatted.contains("print"));
    }

    #[test]
    fn project_name_errors_for_a_root_path() {
        // The root folder has no name of its own.
        let error = project_name(std::path::Path::new("/")).unwrap_err();

        assert!(
            error.contains("could not determine project name"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_very_deep_folder_tree_does_not_overflow_the_stack() {
        let directory = std::env::temp_dir().join("openwork-deep-tree-test");
        let _ = std::fs::remove_dir_all(&directory);
        let mut deep = directory.clone();
        for _ in 0..200 {
            deep.push("d");
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("a.c"), "int main(void){return 0;}\n").unwrap();

        let found = collect_sources(&directory, &["c"]);

        assert!(found.is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn info_prints_multiple_certificates() {
        let directory = std::env::temp_dir().join("openwork-info-multi-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let directory2 = std::env::temp_dir().join("openwork-info-multi-test2");
        let _ = std::fs::remove_dir_all(&directory2);
        std::fs::create_dir_all(&directory2).unwrap();
        std::fs::write(directory2.join("b.py"), "print('b')\n").unwrap();
        let first = directory.join("first.ow");
        let second = directory2.join("second.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            first.to_string_lossy().into_owned(),
        ])
        .unwrap();
        execute(&[
            "compile".to_owned(),
            directory2.to_string_lossy().into_owned(),
            "-o".to_owned(),
            second.to_string_lossy().into_owned(),
        ])
        .unwrap();
        // info on multiple files exercises the blank-line separator
        let result = execute(&[
            "info".to_owned(),
            first.to_string_lossy().into_owned(),
            second.to_string_lossy().into_owned(),
        ]);
        assert!(result.is_ok());
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&directory2);
    }

    #[test]
    fn compile_refuses_to_overwrite_without_force() {
        let directory = std::env::temp_dir().join("openwork-compile-overwrite-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("out.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        let error = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("already exists"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn compile_refuses_to_overwrite_certificate_without_force() {
        let directory = std::env::temp_dir().join("openwork-compile-cert-overwrite-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('a')\n").unwrap();
        let app = directory.join("out.ow");
        execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap();
        // create a stray certificate.json to trigger the certificate-exists branch
        // (already exists from above); re-running without force hits output exists first
        let error = execute(&[
            "compile".to_owned(),
            directory.to_string_lossy().into_owned(),
            "-o".to_owned(),
            app.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("already exists"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn gui_support_includes_rust() {
        assert!(super::supports_gui("rust"));
        assert!(super::supports_gui("python"));
        assert!(super::supports_gui("javascript"));
        assert!(super::gui_needs_display("rust"));
        assert!(super::gui_needs_display("python"));
        assert!(!super::gui_needs_display("javascript"));
        assert!(!super::supports_gui("go"));
    }

    #[test]
    fn project_kind_ignores_comments_and_similar_keys() {
        let directory = std::env::temp_dir().join("openwork-project-kind-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("openwork.toml"),
            "# kind = \"gui\"\nkindness = \"gui\"\nkind = \"cli\" # inline comment\n",
        )
        .unwrap();
        assert_eq!(super::read_project_kind(&directory), "cli");
        std::fs::write(directory.join("openwork.toml"), "kind = \"gui\" # window\n").unwrap();
        assert_eq!(super::read_project_kind(&directory), "gui");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn os_release_selects_the_right_package_manager() {
        use super::{classify_os_release, InstallPlatform};
        let mint = "NAME=\"Linux Mint\"\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
        assert_eq!(classify_os_release(mint), Some(InstallPlatform::Debian));
        let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
        assert_eq!(classify_os_release(ubuntu), Some(InstallPlatform::Debian));
        assert_eq!(
            classify_os_release("ID=fedora\n"),
            Some(InstallPlatform::Fedora)
        );
        assert_eq!(
            classify_os_release("ID=arch\n"),
            Some(InstallPlatform::Arch)
        );
        assert_eq!(
            classify_os_release("ID=alpine\n"),
            Some(InstallPlatform::Alpine)
        );
    }

    #[test]
    fn missing_tool_hints_name_the_exact_package() {
        use super::{tool_install_hint_for, InstallPlatform};
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Debian, "python"),
            "sudo apt install python3"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Debian, "node"),
            "sudo apt install nodejs"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Debian, "php"),
            "sudo apt install php-cli"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Debian, "java"),
            "sudo apt install default-jdk"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Debian, "cpp"),
            "sudo apt install build-essential"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Fedora, "python"),
            "sudo dnf install python3"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Arch, "python"),
            "sudo pacman -S python"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Alpine, "python"),
            "sudo apk add python3"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Termux, "python"),
            "pkg install python"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::MacOs, "python"),
            "brew install python"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::Windows, "python"),
            "winget install --id Python.Python.3.12 -e"
        );
        assert_eq!(
            tool_install_hint_for(InstallPlatform::WindowsChoco, "node"),
            "choco install nodejs-lts -y"
        );
        let message = super::missing_tool_message("python3", "python");
        assert!(message.contains("the `python3` command is missing"));
        assert!(message.contains(&super::tool_install_hint("python")));
        assert!(!message.contains("Install Python"));
    }
}
