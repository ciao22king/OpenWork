//! Run the real `ow` binary and check its exit code and output.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn ow(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn temporary(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// Windows text mode writes `\r\n` for every newline. Compare lines, not raw
/// bytes, so the same expected text holds on every platform.
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn tool_available(tool: &str, argument: &str) -> bool {
    Command::new(tool)
        .arg(argument)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[test]
fn compiles_and_runs_a_project_with_unicode_and_dollar_braces() {
    if !tool_available("python3", "--version") && !tool_available("python", "--version") {
        eprintln!("skip: python missing");
        return;
    }
    let directory = temporary("openwork-cli-odd-path");
    // `${` starts string interpolation in .ow, and `é` is not ASCII.
    let project = directory.join("café ${x}");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("a${x}.py"), "print('odd path ok')\n").unwrap();
    let app = directory.join("app.ow");

    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    let run = ow(&["run", &app.to_string_lossy()]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "odd path ok\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_failed_compile_does_not_hold_the_build_lock() {
    if !tool_available("cc", "--version") {
        eprintln!("skip: cc missing");
        return;
    }
    let directory = temporary("openwork-cli-stale-lock");
    let project = directory.join("broken");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("main.c"), "int main(void) { this is not C }\n").unwrap();
    let app = directory.join("broken.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    let first = ow(&["run", &app.to_string_lossy()]);
    assert_eq!(first.status.code(), Some(1), "a broken C project must fail");

    let start = std::time::Instant::now();
    let second = ow(&["run", &app.to_string_lossy()]);
    assert_eq!(second.status.code(), Some(1));
    assert!(
        start.elapsed().as_secs() < 120,
        "the second run waited {} s for a lock left by the failed compile",
        start.elapsed().as_secs()
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn reports_a_build_cache_that_cannot_be_created() {
    if !tool_available("cc", "--version") {
        eprintln!("skip: cc missing");
        return;
    }
    let directory = temporary("openwork-cli-bad-cache");
    let project = directory.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("main.c"),
        "#include <stdio.h>\nint main(void) { printf(\"hi\\n\"); return 0; }\n",
    )
    .unwrap();
    let app = directory.join("proj.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    // A file where the temporary folder should be makes the build cache
    // impossible. `ow` must say so at once instead of waiting for a lock.
    let not_a_folder = directory.join("not-a-folder");
    std::fs::write(&not_a_folder, b"x").unwrap();
    let start = std::time::Instant::now();
    let run = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["run", &app.to_string_lossy()])
        .env("TMPDIR", &not_a_folder)
        .env("TMP", &not_a_folder)
        .env("TEMP", &not_a_folder)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        stderr(&run).contains("build cache") || stderr(&run).contains("build lock"),
        "{}",
        stderr(&run)
    );
    assert!(
        start.elapsed().as_secs() < 120,
        "ow waited {} s for an impossible build cache",
        start.elapsed().as_secs()
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn compiles_one_rust_file_for_two_runs_at_the_same_time() {
    if !tool_available("rustc", "--version") {
        eprintln!("skip: rustc missing");
        return;
    }
    let directory = temporary("openwork-cli-rust-concurrent");
    let project = directory.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("main.rs"),
        "fn main() { println!(\"both ok\"); }\n",
    )
    .unwrap();
    let app = directory.join("proj.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    let spawn = || {
        Command::new(env!("CARGO_BIN_EXE_ow"))
            .args(["run", &app.to_string_lossy()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = spawn();
    let second = spawn();
    for child in [first, second] {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(normalize_newlines(&stdout(&output)), "both ok\n");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn no_arguments_shows_the_help_and_succeeds() {
    let output = ow(&[]);

    assert!(output.status.success());
    assert!(stdout(&output).contains("USAGE:"));
    assert!(stdout(&output).contains("ow run <file.ow>"));
}

#[test]
fn an_unknown_command_fails_with_the_usage() {
    let output = ow(&["frobnicate", "app.ow"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("usage: ow <run|check|verify>"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn every_subcommand_shows_the_help() {
    for command in [
        "run", "test", "repl", "check", "verify", "info", "new", "compile", "fmt", "install",
    ] {
        let output = ow(&[command, "--help"]);

        assert!(output.status.success(), "{command}");
        assert!(stdout(&output).contains("USAGE:"), "{command}");
        assert!(stdout(&output).contains("ow --help"), "{command}");
    }
}

#[test]
fn install_rejects_an_invalid_name() {
    let output = ow(&["install", "bad/name"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("invalid package name"));
}

#[test]
fn version_prints_the_program_name() {
    let output = ow(&["--version"]);

    assert!(output.status.success());
    assert_eq!(
        stdout(&output).trim(),
        format!("ow {} (build 1)", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_does_not_print_the_build_number() {
    let output = ow(&["--help"]);
    assert!(output.status.success());
    assert!(!stdout(&output).contains("(build "));
}

#[test]
fn runs_a_valid_file_and_returns_its_output() {
    let directory = temporary("openwork-cli-run-test");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print \"ready\"\n").unwrap();

    let output = ow(&["run", &app.to_string_lossy()]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ready\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn deep_recursion_reports_the_limit_instead_of_crashing() {
    // Regression test: a debug build used to overflow the native stack and
    // die with a segmentation fault before the 384-call limit was reached.
    let directory = temporary("openwork-cli-recursion-test");
    let app = directory.join("app.ow");
    std::fs::write(&app, "fn f(n) {\n  return f(n + 1)\n}\nprint f(0)\n").unwrap();

    let output = ow(&["run", &app.to_string_lossy()]);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("function call depth limit exceeded"),
        "{}",
        stderr(&output)
    );

    // Exactly at the limit still runs: `down(383)` makes 384 calls.
    std::fs::write(
        &app,
        "fn down(n) {\n  if n == 0 { return 0 }\n  return down(n - 1)\n}\nprint down(383)\n",
    )
    .unwrap();
    let output = ow(&["run", &app.to_string_lossy()]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(normalize_newlines(&stdout(&output)), "0\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn runs_a_program_from_standard_input() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["run", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"print 2 * 3\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(output.status.success());
    assert_eq!(stdout(&output), "6\n");
}

#[test]
fn a_missing_file_fails_with_its_path() {
    let output = ow(&["run", "missing.ow"]);

    assert_eq!(output.status.code(), Some(1));
    // The system text after this prefix differs between Unix and Windows.
    assert!(stderr(&output).contains("could not read missing.ow"));
}

#[test]
fn check_reports_a_good_file() {
    let directory = temporary("openwork-cli-check-test");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print 1\n").unwrap();
    let path = app.to_string_lossy().into_owned();

    let output = ow(&["check", &path]);

    assert!(output.status.success());
    assert_eq!(stdout(&output), format!("OK {path}\n"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[cfg(unix)]
#[test]
fn a_file_without_read_permission_fails_with_a_clear_error() {
    use std::os::unix::fs::PermissionsExt;

    let directory = temporary("openwork-cli-unreadable-test");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print 1\n").unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o000)).unwrap();

    // A root user reads the file anyway: then this check cannot run.
    if std::fs::read(&app).is_ok() {
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_dir_all(&directory);
        return;
    }

    let output = ow(&["run", &app.to_string_lossy()]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("could not read"));
    assert!(
        stderr(&output).contains("Permission denied"),
        "{}",
        stderr(&output)
    );

    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn creates_a_starter_app_and_formats_it_in_place() {
    let directory = temporary("openwork-cli-new-test");
    let app = directory.join("app.ow");
    let path = app.to_string_lossy().into_owned();

    let output = ow(&["new", &path, "--template", "loop"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(std::fs::read_to_string(&app)
        .unwrap()
        .contains("for i in 1..6"));

    std::fs::write(&app, "if true {\nprint 1\n}\n").unwrap();
    let output = ow(&["fmt", &path, "-w"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        std::fs::read_to_string(&app).unwrap(),
        "if true {\n  print 1\n}\n"
    );

    let output = ow(&["fmt", &path]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), "if true {\n  print 1\n}\n");

    let output = ow(&["new", &path]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("already exists"),
        "{}",
        stderr(&output)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn compiles_a_python_project_and_shows_its_certificate() {
    let directory = temporary("openwork-cli-compile-test");
    let project = directory.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("hello.py"), "print('hello')\n").unwrap();
    let app = directory.join("demo.ow");
    let path = app.to_string_lossy().into_owned();

    let output = ow(&["compile", &project.to_string_lossy(), "-o", &path]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(app.exists());
    assert!(directory.join("certificate.json").exists());

    let output = ow(&["verify", &path]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("matches its certificate"));

    let output = ow(&["info", &path]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("app:       demo.ow"));
    assert!(stdout(&output).contains("status:    OK, the app matches its certificate"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn passes_arguments_and_reports_the_elapsed_time() {
    let directory = temporary("openwork-cli-time-test");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print arg(0)\n").unwrap();

    let output = ow(&["run", &app.to_string_lossy(), "--time", "--", "Ada"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Ada\n");
    assert!(stderr(&output).contains("elapsed:"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn counts_the_files_that_failed() {
    let directory = temporary("openwork-cli-many-failures-test");
    let first = directory.join("first.ow");
    let second = directory.join("second.ow");
    std::fs::write(&first, "print missing\n").unwrap();
    std::fs::write(&second, "print missing\n").unwrap();

    let output = ow(&["check", &first.to_string_lossy(), &second.to_string_lossy()]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("2 of 2 files failed"),
        "{}",
        stderr(&output)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn completions_scripts_are_nonempty_and_list_commands() {
    for shell in ["bash", "zsh", "fish"] {
        let output = ow(&["completions", shell]);
        assert!(output.status.success(), "{}", stderr(&output));
        let text = stdout(&output);
        assert!(!text.is_empty());
        for command in ["run", "check", "verify", "info", "install", "doctor"] {
            assert!(text.contains(command), "{} missing {}", shell, command);
        }
    }
}

#[test]
fn installed_lists_and_uninstall_unknown_fails() {
    let output = ow(&["uninstall", "definitely-not-installed"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("not installed"));
}

#[test]
fn info_json_parses() {
    let directory = temporary("openwork-cli-infojson-test");
    let project = directory.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("hello.py"), "print('hello')\n").unwrap();
    let app = directory.join("demo.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let output = ow(&["info", "--json", &app.to_string_lossy()]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.trim_start().starts_with('{'));
    assert!(text.contains("\"app\""));
    assert!(text.contains("\"status\""));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cached_build_message_prints_on_second_run() {
    if !tool_available("cc", "--version") {
        eprintln!("skip: cc missing");
        return;
    }
    let directory = temporary("openwork-cli-cachedmsg-test");
    let project = directory.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("main.c"),
        "#include <stdio.h>\nint main(void) { printf(\"hi\\n\"); return 0; }\n",
    )
    .unwrap();
    let app = directory.join("proj.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let first = ow(&["run", &app.to_string_lossy()]);
    assert!(first.status.success(), "{}", stderr(&first));
    let second = ow(&["run", &app.to_string_lossy()]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(
        stderr(&second).contains("reusing cached build"),
        "{}",
        stderr(&second)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn installed_reads_a_temporary_home() {
    let directory = temporary("openwork-cli-installed-test");
    let pkg = directory.join(".openwork").join("packages").join("demo");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.toml"),
        "name = \"demo\"\nversion = \"2.0.0\"\ndescription = \"d\"\nauthor = \"a\"\nentry = \"main.ow\"\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["installed"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("demo 2.0.0"));
    let json = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["installed", "--json"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(json.status.success());
    assert!(stdout(&json).contains("\"name\": \"demo\""));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn launch_missing_package_exits_one_with_message() {
    let directory = temporary("openwork-cli-launch-test");
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["launch", "demo"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("not installed"));
    let help = ow(&["launch", "--help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("ow launch"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn config_path_and_show_work_on_missing_file() {
    let directory = temporary("openwork-cli-config-test");
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["config", "path"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(stdout(&output).contains("config.toml"));
    let show = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["config", "show"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(show.status.success(), "{}", stderr(&show));
    assert!(stdout(&show).contains("from default"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn config_unknown_key_errors() {
    let directory = temporary("openwork-cli-config-unknown");
    let cfgdir = directory.join(".openwork");
    std::fs::create_dir_all(&cfgdir).unwrap();
    std::fs::write(cfgdir.join("config.toml"), "bogus = 1\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["config", "show"])
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("unknown key `bogus`"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn config_precedence_env_over_file() {
    let directory = temporary("openwork-cli-config-prec");
    let cfgdir = directory.join(".openwork");
    std::fs::create_dir_all(&cfgdir).unwrap();
    std::fs::write(cfgdir.join("config.toml"), "jobs = 9\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["config", "show"])
        .env("HOME", &directory)
        .env("OW_JOBS", "42")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("jobs = 42"));
    assert!(stdout(&output).contains("environment variable"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn color_env_controls_escape_codes() {
    let directory = temporary("openwork-cli-color-test");
    let no_color = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["doctor"])
        .env("HOME", &directory)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&no_color.stdout).contains('\u{001b}'));
    let forced = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["doctor"])
        .env("HOME", &directory)
        .env("CLICOLOR_FORCE", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&forced.stdout).contains('\u{001b}'));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn missing_input_file_is_a_clean_error_not_a_panic() {
    let output = ow(&["check", "/tmp/openwork-definitely-missing-file.ow"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(
        !err.contains("panicked") && !err.contains("SIGSEGV"),
        "unexpected panic/signal: {err}"
    );
}

#[test]
fn search_no_match_exits_one_with_ow_prefix() {
    let output = ow(&["search", "zzzzznomatch"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("ow: search:"));
}

#[cfg(unix)]
#[test]
fn search_reports_curl_failures_with_the_search_prefix() {
    use std::os::unix::fs::PermissionsExt;
    let directory = temporary("openwork-cli-search-curl-fail");
    let fake = directory.join("curl");
    std::fs::write(
        &fake,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'curl 8.0.0'; exit 0; fi\necho 'curl: (22) The requested URL returned error: 403' >&2\nexit 22\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        directory.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["search", "zzzzznomatch"])
        .env("PATH", path)
        .env("HOME", &directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let err = stderr(&output);
    assert!(err.starts_with("ow: search:"), "stderr was: {err}");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn update_check_prints_status() {
    let output = ow(&["update-check"]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("up to date") || out.contains("newer version available"));
}

#[test]
fn no_new_raw_user_facing_errors_in_main_rs() {
    let src = include_str!("../src/main.rs");
    let allow = include_str!("raw_allowlist.txt");
    let permanent = include_str!("permanent_allowlist.txt");
    let mut allowed: std::collections::HashSet<String> =
        allow.lines().map(|s| s.trim().to_owned()).collect();
    for line in permanent.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Strip trailing comment.
        let code = trimmed.split("  #").next().unwrap_or(trimmed).trim();
        allowed.insert(code.to_owned());
    }
    let allowed_refs: std::collections::HashSet<&str> =
        allowed.iter().map(|s| s.as_str()).collect();
    for (i, line) in src.lines().enumerate() {
        let s = line.trim();
        let has_helper = s.contains("user_error");
        let is_raw = (!has_helper && s.contains("eprintln!"))
            || (!has_helper && s.contains("Err(format!"))
            || (!has_helper && s.contains("Err(") && s.contains(".into())"));
        if is_raw && !allowed_refs.contains(s) {
            panic!(
                "runner/src/main.rs:{}: new raw user-facing error not in allowlist: {}",
                i + 1,
                s
            );
        }
    }
}

#[test]
fn new_rust_gui_project_and_headless_message() {
    let directory = temporary("openwork-cli-rust-gui");
    let project = directory.join("rustgui");
    let project_arg = project.to_string_lossy().into_owned();
    let output = ow(&["new", &project_arg, "--lang", "rust", "--kind", "gui"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(project.join("openwork.toml")).unwrap();
    assert!(manifest.contains("kind = \"gui\""));
    let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("minifb"), "{cargo}");
    let source = std::fs::read_to_string(project.join("main.rs")).unwrap();
    assert!(source.contains("Window::new"));
    let app = directory.join("rustgui.ow");
    let app_arg = app.to_string_lossy().into_owned();
    let compiled = ow(&["compile", &project_arg, "-o", &app_arg]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    #[cfg(unix)]
    {
        let output = Command::new(env!("CARGO_BIN_EXE_ow"))
            .arg("run")
            .arg(&app)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let combined = format!("{}{}", stdout(&output), stderr(&output));
        assert!(combined.contains("ow: run:"), "stderr was: {combined}");
        assert!(
            combined.contains("no display is available for this GUI app"),
            "stderr was: {combined}"
        );
        assert!(!combined.contains("ow: ow:"), "doubled prefix: {combined}");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn error_messages_have_a_single_ow_prefix() {
    let directory = temporary("openwork-cli-gui-prefix");
    let ow_bin = env!("CARGO_BIN_EXE_ow");

    // A missing file fails at once on every platform and never opens a
    // window, so the single-prefix check stays valid on Windows too.
    let output = Command::new(ow_bin)
        .arg("run")
        .arg(directory.join("missing.ow"))
        .output()
        .unwrap();
    let combined = format!("{}{}", stdout(&output), stderr(&output));
    assert!(
        !combined.contains("ow: ow:"),
        "doubled ow prefix in output: {combined}"
    );
    assert!(
        combined.contains("ow: run:"),
        "expected a single ow prefix: {combined}"
    );

    // The GUI no-display guard only exists on Unix; on Windows the tkinter
    // window would open and hang, so compile and run it only there.
    #[cfg(unix)]
    {
        if tool_available("python3", "--version") || tool_available("python", "--version") {
            let project = directory.join("guiapp");
            std::fs::create_dir_all(&project).unwrap();

            let status = Command::new(ow_bin)
                .args([
                    "new",
                    &project.to_string_lossy(),
                    "--lang",
                    "python",
                    "--kind",
                    "gui",
                ])
                .status()
                .unwrap();
            assert!(status.success());

            let app = directory.join("guiapp.ow");
            let status = Command::new(ow_bin)
                .args([
                    "compile",
                    &project.to_string_lossy(),
                    "-o",
                    &app.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success());

            let output = Command::new(ow_bin)
                .arg("run")
                .arg(&app)
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .output()
                .unwrap();
            let combined = format!("{}{}", stdout(&output), stderr(&output));
            assert!(
                !combined.contains("ow: ow:"),
                "doubled ow prefix in output: {combined}"
            );
            assert!(
                combined.contains("ow: run:"),
                "expected a single ow prefix: {combined}"
            );
        } else {
            eprintln!("skip: python missing");
        }
    }

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn runs_and_checks_a_multi_file_program() {
    let directory = temporary("openwork-cli-modules-test");
    let lib = directory.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(
        lib.join("greet.ow"),
        "let visits = 0\nfn hello(name) {\nset visits = visits + 1\nreturn \"hi \" + name\n}\n",
    )
    .unwrap();
    let main = directory.join("main.ow");
    std::fs::write(
        &main,
        "import \"lib/greet.ow\" as greet\nprint greet.hello(\"Ada\")\nprint greet.visits\n",
    )
    .unwrap();

    let run = ow(&["run", &main.to_string_lossy()]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "hi Ada\n1\n");

    let check = ow(&["check", &main.to_string_lossy()]);
    assert!(check.status.success(), "{}", stderr(&check));

    // A broken module fails the check, naming the module file.
    std::fs::write(lib.join("greet.ow"), "let other = 1\n").unwrap();
    let check = ow(&["check", &main.to_string_lossy()]);
    assert!(!check.status.success());
    assert!(
        stderr(&check).contains("has no function `hello`"),
        "{}",
        stderr(&check)
    );

    // Formatting keeps the import line intact and the result still checks.
    std::fs::write(
        lib.join("greet.ow"),
        "let visits = 0\nfn hello(name) { return \"hi \" + name }\n",
    )
    .unwrap();
    let formatted = ow(&["fmt", &main.to_string_lossy()]);
    assert!(formatted.status.success(), "{}", stderr(&formatted));
    assert!(
        stdout(&formatted).contains("import \"lib/greet.ow\" as greet"),
        "{}",
        stdout(&formatted)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn stdin_imports_resolve_against_the_working_directory() {
    let directory = temporary("openwork-cli-modules-stdin");
    std::fs::write(directory.join("lib.ow"), "let value = 42\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["run", "-"])
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"import \"lib.ow\"\nprint lib.value\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(normalize_newlines(&stdout(&output)), "42\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn compiles_runs_and_moves_a_multi_file_openwork_project() {
    let directory = temporary("openwork-cli-modules-compile");
    let project = directory.join("app");
    let lib = project.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("util.ow"), "fn double(n) { return n * 2 }\n").unwrap();
    std::fs::write(
        project.join("main.ow"),
        "import \"lib/util.ow\" as util\nprint util.double(21)\n",
    )
    .unwrap();
    let app = directory.join("app.ow");

    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let wrapper = std::fs::read_to_string(&app).unwrap();
    assert!(wrapper.contains("let language = \"openwork\""), "{wrapper}");
    assert!(wrapper.contains("lib/util.ow"), "{wrapper}");

    let run = ow(&["run", &app.to_string_lossy()]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "42\n");

    let check = ow(&["check", &app.to_string_lossy()]);
    assert!(check.status.success(), "{}", stderr(&check));
    let verify = ow(&["verify", &app.to_string_lossy()]);
    assert!(verify.status.success(), "{}", stderr(&verify));

    // Moving the whole folder keeps the app working.
    let moved = temporary("openwork-cli-modules-moved");
    let moved_app = moved.join("app.ow");
    std::fs::rename(&app, &moved_app).unwrap();
    std::fs::rename(&project, moved.join("app")).unwrap();
    let run = ow(&["run", &moved_app.to_string_lossy()]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "42\n");

    // The single file carries its modules: breaking the external copy
    // changes nothing until the app is recompiled.
    std::fs::write(
        moved.join("app/lib/util.ow"),
        "fn triple(n) { return n * 3 }\n",
    )
    .unwrap();
    let check = ow(&["check", &moved_app.to_string_lossy()]);
    assert!(check.status.success(), "{}", stderr(&check));
    let run = ow(&["run", &moved_app.to_string_lossy()]);
    assert_eq!(normalize_newlines(&stdout(&run)), "42\n");
    // Recompiling the broken graph is caught at compile time.
    let recompiled = ow(&[
        "compile",
        &moved.join("app").to_string_lossy(),
        "-o",
        &moved_app.to_string_lossy(),
        "--force",
    ]);
    assert!(!recompiled.status.success());
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&moved);
}

#[test]
fn compiling_an_openwork_project_with_a_broken_graph_fails() {
    let directory = temporary("openwork-cli-modules-broken");
    let project = directory.join("app");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("main.ow"), "import \"missing.ow\"\nprint 1\n").unwrap();
    let app = directory.join("app.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(!compiled.status.success());
    assert!(
        stderr(&compiled).contains("cannot find module"),
        "{}",
        stderr(&compiled)
    );
    assert!(!app.exists(), "no wrapper for a broken project");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn test_command_discovers_runs_and_reports() {
    let directory = temporary("openwork-cli-test-command");
    std::fs::create_dir_all(directory.join("lib")).unwrap();
    std::fs::write(
        directory.join("lib/math.ow"),
        "fn double(x) { return x * 2 }\n",
    )
    .unwrap();
    std::fs::write(
        directory.join("math_test.ow"),
        "import \"lib/math.ow\" as math\nfn test_double() {\n  print \"checking\"\n  assert_eq(42, math.double(21))\n  assert_snapshot(\"report\", \"double 21 = 42\\n\")\n}\nfn test_input_is_eof() { assert_eq(\"\", input()) }\n",
    )
    .unwrap();

    // A missing snapshot fails with instructions, then -u creates it.
    let missing = ow(&["test", &directory.to_string_lossy()]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stdout(&missing).contains("FAIL"), "{}", stdout(&missing));
    assert!(
        stdout(&missing).contains("ow test -u"),
        "{}",
        stdout(&missing)
    );
    assert!(
        stdout(&missing).contains("checking"),
        "captured output shows on failure"
    );
    let updated = ow(&["test", "-u", &directory.to_string_lossy()]);
    assert!(updated.status.success(), "{}", stderr(&updated));
    assert!(directory
        .join("__snapshots__/math_test-report.snap")
        .is_file());
    let passing = ow(&["test", "--verbose", &directory.to_string_lossy()]);
    assert!(passing.status.success(), "{}", stdout(&passing));
    assert!(stdout(&passing).contains("2 passed; 0 failed"));
    let json = ow(&["test", "--json", &directory.to_string_lossy()]);
    assert!(json.status.success());
    assert!(stdout(&json).contains("\"passed\":2"), "{}", stdout(&json));

    // A failing assertion reports expected and actual and exits 1.
    std::fs::write(
        directory.join("math_test.ow"),
        "fn test_wrong() { assert_eq(42, 41) }\n",
    )
    .unwrap();
    let failing = ow(&["test", &directory.to_string_lossy()]);
    assert_eq!(failing.status.code(), Some(1));
    assert!(
        stdout(&failing).contains("expected 42, got 41"),
        "{}",
        stdout(&failing)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn repl_runs_piped_lines_and_keeps_state() {
    let directory = temporary("openwork-cli-repl");
    std::fs::create_dir_all(directory.join("lib")).unwrap();
    std::fs::write(
        directory.join("lib/greet.ow"),
        "fn hello(name) { return \"Hello, \" + name }\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .arg("repl")
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            b"let total = 40\ntotal + 2\nfn double(x) {\n  return x * 2\n}\ndouble(total)\nimport \"lib/greet.ow\" as greet\ngreet.hello(\"Ada\")\n:quit\n",
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        normalize_newlines(&stdout(&output)),
        "42\n80\n\"Hello, Ada\"\n"
    );

    // An error in piped input exits 1 but later lines still run.
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .arg("repl")
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"print missing\nprint \"still here\"\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("still here"));
    assert!(stderr(&output).contains("missing"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn watch_reruns_on_change_and_survives_a_syntax_error() {
    use std::io::BufRead;
    use std::sync::mpsc;
    let directory = temporary("openwork-cli-watch");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print \"one\"\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["run", "--watch", &app.to_string_lossy()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (sender, receiver) = mpsc::channel::<String>();
    let stdout_pipe = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout_pipe).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let (err_sender, err_receiver) = mpsc::channel::<String>();
    let stderr_pipe = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr_pipe).lines() {
            let Ok(line) = line else { break };
            if err_sender.send(line).is_err() {
                break;
            }
        }
    });
    let wait_line = |receiver: &mpsc::Receiver<String>, wanted: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match receiver.recv_timeout(remaining) {
                Ok(line) if line.trim() == wanted => return,
                Ok(_) => continue,
                Err(error) => panic!("waiting for {wanted:?}: {error}"),
            }
        }
    };
    wait_line(&receiver, "one");
    // Break it: the watcher reports the error and keeps watching.
    std::fs::write(&app, "print \"broken\n").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut saw_error = false;
    while std::time::Instant::now() < deadline && !saw_error {
        if let Ok(line) = err_receiver.recv_timeout(std::time::Duration::from_secs(1)) {
            saw_error = line.contains("exit code 1");
        }
    }
    assert!(saw_error, "watcher did not report the syntax error");
    std::fs::write(&app, "print \"two\"\n").unwrap();
    wait_line(&receiver, "two");
    child.kill().unwrap();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&directory);
}

fn ow_with_cache(args: &[&str], cache: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(args)
        .env("OW_CACHE_DIR", cache)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Write a minimal local wheel (no network, no build backend) that pip can
/// install offline.
fn write_local_wheel(directory: &std::path::Path, value: &str) {
    let vendor = directory.join("vendor");
    std::fs::create_dir_all(&vendor).unwrap();
    let script = format!(
        "import zipfile\nwith zipfile.ZipFile(r'{}', 'w') as z:\n    z.writestr('owhello/__init__.py', 'VALUE = \"{}\"\\n')\n    z.writestr('owhello-1.0.dist-info/METADATA', 'Metadata-Version: 2.1\\nName: owhello\\nVersion: 1.0\\n')\n    z.writestr('owhello-1.0.dist-info/WHEEL', 'Wheel-Version: 1.0\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')\n    z.writestr('owhello-1.0.dist-info/RECORD', '')\n",
        vendor.join("owhello-1.0-py3-none-any.whl").display(),
        value
    );
    let status = Command::new("python3")
        .args(["-c", &script])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn python_dependencies_are_prepared_once_and_reused_offline() {
    if !tool_available("python3", "--version") {
        eprintln!("skip: python missing");
        return;
    }
    let directory = temporary("openwork-cli-python-deps");
    let project = directory.join("pyproj");
    std::fs::create_dir_all(&project).unwrap();
    write_local_wheel(&project, "hello from local wheel");
    std::fs::write(
        project.join("main.py"),
        "# /// script\n# requires-python = \">=3.9\"\n# dependencies = [\"./vendor/owhello-1.0-py3-none-any.whl\"]\n# ///\nimport owhello\nprint(owhello.VALUE)\n",
    )
    .unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("pyproj.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let wrapper = std::fs::read_to_string(&app).unwrap();
    assert!(
        wrapper.contains("let dependencies = \"python:"),
        "wrapper does not record dependencies: {wrapper}"
    );

    let first = ow_with_cache(&["run", &app.to_string_lossy()], &cache);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(
        normalize_newlines(&stdout(&first)),
        "hello from local wheel\n"
    );
    assert!(
        stderr(&first).contains("installing 1 python dependency"),
        "first run does not announce the install: {}",
        stderr(&first)
    );

    // Second run reuses the environment silently, also offline.
    let second = ow_with_cache(&["run", "--offline", &app.to_string_lossy()], &cache);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(
        !stderr(&second).contains("installing"),
        "second run reinstalls: {}",
        stderr(&second)
    );

    let info = ow_with_cache(&["info", &app.to_string_lossy()], &cache);
    assert!(stdout(&info).contains("deps:"), "{}", stdout(&info));
    assert!(stdout(&info).contains("(embedded)"), "{}", stdout(&info));

    // The single file carries its dependency: changing the local wheel
    // changes nothing until the app is recompiled, and then the new
    // set installs into a fresh environment.
    write_local_wheel(&project, "hello again");
    let third = ow_with_cache(&["run", &app.to_string_lossy()], &cache);
    assert!(third.status.success(), "{}", stderr(&third));
    assert_eq!(
        normalize_newlines(&stdout(&third)),
        "hello from local wheel\n"
    );
    let recompiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
            "--force",
        ],
        &cache,
    );
    assert!(recompiled.status.success(), "{}", stderr(&recompiled));
    let fourth = ow_with_cache(&["run", &app.to_string_lossy()], &cache);
    assert!(fourth.status.success(), "{}", stderr(&fourth));
    assert_eq!(normalize_newlines(&stdout(&fourth)), "hello again\n");
    assert!(stderr(&fourth).contains("installing"));

    // `ow clean` removes the prepared environments.
    let clean = ow_with_cache(&["clean"], &cache);
    assert!(clean.status.success(), "{}", stderr(&clean));
    assert!(stdout(&clean).contains("dependency environments"));
    let deps = cache.join("deps");
    let remaining = std::fs::read_dir(&deps)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with("python-"))
                .count()
        })
        .unwrap_or(0);
    assert_eq!(remaining, 0);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn offline_without_cache_and_no_deps_are_clear() {
    if !tool_available("python3", "--version") {
        eprintln!("skip: python missing");
        return;
    }
    let directory = temporary("openwork-cli-offline-deps");
    let project = directory.join("remote");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("main.py"), "print('hi')\n").unwrap();
    std::fs::write(project.join("requirements.txt"), "requests==2.32.3\n").unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("remote.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    let offline = ow_with_cache(&["run", "--offline", &app.to_string_lossy()], &cache);
    assert_eq!(offline.status.code(), Some(1));
    assert!(
        stderr(&offline).contains("offline mode"),
        "{}",
        stderr(&offline)
    );

    // --no-deps runs with the system interpreter and prepares nothing.
    let no_deps = ow_with_cache(&["run", "--no-deps", &app.to_string_lossy()], &cache);
    assert!(no_deps.status.success(), "{}", stderr(&no_deps));
    assert_eq!(normalize_newlines(&stdout(&no_deps)), "hi\n");
    assert!(!cache.join("deps").exists());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn javascript_dependencies_are_prepared_for_esm() {
    if !tool_available("node", "--version") || !tool_available("npm", "--version") {
        eprintln!("skip: node/npm missing");
        return;
    }
    let directory = temporary("openwork-cli-js-deps");
    let project = directory.join("jsproj");
    let local = project.join("local-left");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::write(
        project.join("package.json"),
        "{\"name\":\"jsproj\",\"private\":true,\"type\":\"module\",\"dependencies\":{\"ow-left\":\"file:./local-left\"}}\n",
    )
    .unwrap();
    std::fs::write(
        project.join("main.js"),
        "import { value } from \"ow-left\";\nconsole.log(value);\n",
    )
    .unwrap();
    std::fs::write(
        local.join("package.json"),
        "{\"name\":\"ow-left\",\"version\":\"1.0.0\",\"type\":\"module\",\"exports\":\"./index.js\"}\n",
    )
    .unwrap();
    std::fs::write(
        local.join("index.js"),
        "export const value = \"hello from local npm package\";\n",
    )
    .unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("jsproj.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));

    let first = ow_with_cache(&["run", &app.to_string_lossy()], &cache);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(
        normalize_newlines(&stdout(&first)),
        "hello from local npm package\n"
    );
    assert!(stderr(&first).contains("installing 1 javascript dependency"));

    let second = ow_with_cache(&["run", "--offline", &app.to_string_lossy()], &cache);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(!stderr(&second).contains("installing"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn single_file_ow_app_runs_alone_with_modules_and_assets() {
    let directory = temporary("openwork-cli-single-file-ow");
    let project = directory.join("demo");
    std::fs::create_dir_all(project.join("lib")).unwrap();
    std::fs::create_dir_all(project.join("assets/data")).unwrap();
    std::fs::write(
        project.join("main.ow"),
        "import \"lib/util.ow\" as util\nprint util.greet(\"Ada\")\nprint asset_text(\"data/words.txt\")\nprint assets()\nprint asset_bytes(\"blob.bin\")\n",
    )
    .unwrap();
    std::fs::write(
        project.join("lib/util.ow"),
        "fn greet(name) {\n  return \"hello \" + name\n}\n",
    )
    .unwrap();
    std::fs::write(project.join("assets/data/words.txt"), "words here").unwrap();
    std::fs::write(project.join("assets/blob.bin"), [0u8, 159, 255, 10]).unwrap();
    std::fs::write(project.join("notes.txt"), "stays behind").unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("demo.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    assert!(
        stdout(&compiled).contains("Embedded 4 files"),
        "{}",
        stdout(&compiled)
    );
    assert!(
        stdout(&compiled).contains("notes.txt"),
        "{}",
        stdout(&compiled)
    );

    // Only the wrapper travels: no project, no certificate.
    let alone = directory.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    let solo = alone.join("demo.ow");
    std::fs::copy(&app, &solo).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = ow_with_cache(&["run", &solo.to_string_lossy()], &cache);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(
        normalize_newlines(&stdout(&run)),
        "hello Ada\nwords here\n[blob.bin, data/words.txt]\n[0, 159, 255, 10]\n"
    );
    for command in ["check", "verify", "info"] {
        let output = ow_with_cache(&[command, &solo.to_string_lossy()], &cache);
        assert!(output.status.success(), "{command}: {}", stderr(&output));
    }
    let info = ow_with_cache(&["info", "--json", &solo.to_string_lossy()], &cache);
    assert!(
        stdout(&info).contains("\"embedded_files\": 4"),
        "{}",
        stdout(&info)
    );

    // A hand-edited payload is refused, not executed.
    let wrapper = std::fs::read_to_string(&solo).unwrap();
    let tampered = wrapper.replacen("d29yZHMgaGVyZQ==", "d29yZHMgaGVyZQ==x", 1);
    assert_ne!(tampered, wrapper);
    std::fs::write(&solo, tampered).unwrap();
    let run = ow_with_cache(&["run", &solo.to_string_lossy()], &cache);
    assert!(!run.status.success());
    assert!(stderr(&run).contains("embedded"), "{}", stderr(&run));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn single_file_python_app_runs_alone_with_local_dependency() {
    if !tool_available("python3", "--version") {
        eprintln!("skip: python missing");
        return;
    }
    let directory = temporary("openwork-cli-single-file-python");
    let project = directory.join("pyapp");
    std::fs::create_dir_all(&project).unwrap();
    write_local_wheel(&project, "hello from embedded wheel");
    std::fs::write(
        project.join("main.py"),
        "# /// script\n# requires-python = \">=3.9\"\n# dependencies = [\"./vendor/owhello-1.0-py3-none-any.whl\"]\n# ///\nimport owhello, pathlib\nprint(owhello.VALUE)\nprint(pathlib.Path('data.txt').read_text().strip())\n",
    )
    .unwrap();
    std::fs::write(project.join("data.txt"), "py data\n").unwrap();
    std::fs::write(project.join(".env"), "SECRET=1\n").unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("pyapp.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    assert!(
        stdout(&compiled).contains(".env (hidden)"),
        "{}",
        stdout(&compiled)
    );
    let wrapper = std::fs::read_to_string(&app).unwrap();
    assert!(
        !wrapper.contains("SECRET"),
        "secret travelled in the wrapper"
    );

    let alone = directory.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    let solo = alone.join("pyapp.ow");
    std::fs::copy(&app, &solo).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = ow_with_cache(&["run", &solo.to_string_lossy()], &cache);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(
        normalize_newlines(&stdout(&run)),
        "hello from embedded wheel\npy data\n"
    );
    // Second run reuses extraction and dependency environment offline.
    let run = ow_with_cache(&["run", "--offline", &solo.to_string_lossy()], &cache);
    assert!(run.status.success(), "{}", stderr(&run));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn single_file_javascript_app_runs_alone_with_local_dependency() {
    if !tool_available("node", "--version") || !tool_available("npm", "--version") {
        eprintln!("skip: node/npm missing");
        return;
    }
    let directory = temporary("openwork-cli-single-file-js");
    let project = directory.join("jsapp");
    std::fs::create_dir_all(project.join("local-left")).unwrap();
    std::fs::write(
        project.join("package.json"),
        "{\"name\":\"jsapp\",\"private\":true,\"type\":\"module\",\"dependencies\":{\"ow-left\":\"file:./local-left\"}}\n",
    )
    .unwrap();
    std::fs::write(
        project.join("local-left/package.json"),
        "{\"name\":\"ow-left\",\"version\":\"1.0.0\",\"type\":\"module\",\"main\":\"index.js\"}\n",
    )
    .unwrap();
    std::fs::write(
        project.join("local-left/index.js"),
        "export const value = \"hello from embedded npm package\";\n",
    )
    .unwrap();
    std::fs::write(
        project.join("main.js"),
        "import { value } from \"ow-left\";\nconsole.log(value);\n",
    )
    .unwrap();
    let cache = directory.join("cache");
    let out = directory.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let app = out.join("jsapp.ow");
    let compiled = ow_with_cache(
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        &cache,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let alone = directory.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    let solo = alone.join("jsapp.ow");
    std::fs::copy(&app, &solo).unwrap();
    std::fs::remove_dir_all(&project).unwrap();
    let run = ow_with_cache(&["run", &solo.to_string_lossy()], &cache);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(
        normalize_newlines(&stdout(&run)),
        "hello from embedded npm package\n"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn no_embed_wrapper_still_references_the_project() {
    let directory = temporary("openwork-cli-no-embed");
    let project = directory.join("demo");
    std::fs::create_dir_all(project.join("assets")).unwrap();
    std::fs::write(project.join("main.ow"), "print asset_text(\"a.txt\")\n").unwrap();
    std::fs::write(project.join("assets/a.txt"), "legacy assets").unwrap();
    let app = directory.join("demo.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
        "--no-embed",
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let wrapper = std::fs::read_to_string(&app).unwrap();
    assert!(!wrapper.contains("embedded_format"), "{wrapper}");
    let run = ow(&["run", &app.to_string_lossy()]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "legacy assets\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn embed_limit_is_a_clear_compile_error() {
    let directory = temporary("openwork-cli-embed-limit");
    let project = directory.join("demo");
    std::fs::create_dir_all(project.join("assets")).unwrap();
    std::fs::write(project.join("main.ow"), "print \"hi\"\n").unwrap();
    std::fs::write(project.join("assets/big.bin"), vec![7u8; 10_000_001]).unwrap();
    let app = directory.join("demo.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(!compiled.status.success());
    assert!(
        stderr(&compiled).contains("limit for one embedded file"),
        "{}",
        stderr(&compiled)
    );
    assert!(!app.exists());
    let _ = std::fs::remove_dir_all(&directory);
}

/// Run `ow` with a throwaway HOME and the file secret backend, so
/// trust state never touches the developer's real vault.
fn ow_trust(home: &std::path::Path, args: &[&str], stdin_data: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ow"));
    command
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("OW_SECRET_BACKEND", "file")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command.spawn().unwrap();
    if let Some(data) = stdin_data {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

#[test]
fn scan_redacts_and_strict_compile_refuses() {
    let directory = temporary("openwork-cli-scan");
    let project = directory.join("leaky");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("main.ow"),
        "let k = \"ghp_0123456789abcdefghij0123456789\"\nprint k\n",
    )
    .unwrap();
    std::fs::write(project.join(".env"), "API_KEY=supersecretvalue1\n").unwrap();

    let scan = ow(&["scan", &project.to_string_lossy()]);
    assert_eq!(scan.status.code(), Some(1));
    let report = stderr(&scan);
    assert!(report.contains("github-token"), "{report}");
    assert!(report.contains("dotenv"), "{report}");
    assert!(report.contains("API_KEY"), "{report}");
    assert!(!report.contains("ghp_0123"), "value leaked: {report}");
    assert!(
        !report.contains("supersecretvalue1"),
        "value leaked: {report}"
    );

    let json = ow(&["scan", &project.to_string_lossy(), "--json"]);
    assert_eq!(json.status.code(), Some(1));
    assert!(stdout(&json).contains("\"rule\":\"github-token\""));

    let app = directory.join("leaky.ow");
    let strict = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
        "--strict-secrets",
    ]);
    assert!(!strict.status.success());
    assert!(stderr(&strict).contains("strict-secrets"));
    assert!(!app.exists());

    // Without --strict-secrets the compile warns but succeeds, and
    // the embedded secret is found again by scanning the wrapper.
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    assert!(stderr(&compiled).contains("likely secret"));
    let rescan = ow(&["scan", &app.to_string_lossy()]);
    assert_eq!(rescan.status.code(), Some(1));
    assert!(stderr(&rescan).contains("main.ow"), "{}", stderr(&rescan));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn permissions_consent_is_remembered_and_secrets_injected() {
    let directory = temporary("openwork-cli-trust");
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = directory.join("demo");
    std::fs::create_dir_all(project.join("data")).unwrap();
    std::fs::write(
        project.join("main.ow"),
        "print read(\"data/note.txt\")\nprint secret(\"API_KEY\")\n",
    )
    .unwrap();
    std::fs::write(project.join("data/note.txt"), "hello-data").unwrap();
    std::fs::write(
        project.join("openwork.toml"),
        "[permissions]\nread = [\"data/**\"]\nsecrets = [\"API_KEY\"]\n",
    )
    .unwrap();
    let app = directory.join("demo.ow");

    // Missing secret is a warning with the command that sets it.
    let set = ow_trust(
        &home,
        &["secret", "set", "demo", "API_KEY"],
        Some("value-123\n"),
    );
    assert!(set.status.success(), "{}", stderr(&set));
    assert!(stderr(&set).contains("unencrypted"), "{}", stderr(&set));
    let list = ow_trust(&home, &["secret", "list", "demo"], None);
    assert_eq!(stdout(&list).trim(), "API_KEY");
    assert!(!stdout(&list).contains("value-123"));

    let compiled = ow_trust(
        &home,
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        None,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let wrapper = std::fs::read_to_string(&app).unwrap();
    assert!(wrapper.contains("let permissions = "), "{wrapper}");
    assert!(!wrapper.contains("value-123"), "secret embedded in wrapper");

    // The app reads data/ next to the single file.
    std::fs::create_dir_all(directory.join("data")).unwrap();
    std::fs::write(directory.join("data/note.txt"), "hello-data").unwrap();

    // Non-TTY without consent: refused with instructions.
    let refused = ow_trust(&home, &["run", &app.to_string_lossy()], None);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("consent"), "{}", stderr(&refused));

    // --deny refuses without recording.
    let denied = ow_trust(&home, &["run", "--deny", &app.to_string_lossy()], None);
    assert!(!denied.status.success());

    // --yes allows, injects the secret, and is remembered.
    let allowed = ow_trust(&home, &["run", "--yes", &app.to_string_lossy()], None);
    assert!(allowed.status.success(), "{}", stderr(&allowed));
    assert_eq!(
        normalize_newlines(&stdout(&allowed)),
        "hello-data\nvalue-123\n"
    );
    let remembered = ow_trust(&home, &["run", &app.to_string_lossy()], None);
    assert!(remembered.status.success(), "{}", stderr(&remembered));

    // info shows the declared permissions.
    let info = ow_trust(&home, &["info", &app.to_string_lossy()], None);
    assert!(
        stdout(&info).contains("secrets:       API_KEY"),
        "{}",
        stdout(&info)
    );
    let info_json = ow_trust(&home, &["info", "--json", &app.to_string_lossy()], None);
    assert!(
        stdout(&info_json).contains("\"permissions\": {"),
        "{}",
        stdout(&info_json)
    );

    // forget asks again.
    let forget = ow_trust(&home, &["trust", "forget", "demo"], None);
    assert!(forget.status.success(), "{}", stderr(&forget));
    let asked = ow_trust(&home, &["run", &app.to_string_lossy()], None);
    assert!(!asked.status.success());

    // Removing the secret makes the next run warn and secret() fail.
    let removed = ow_trust(&home, &["secret", "remove", "demo", "API_KEY"], None);
    assert!(removed.status.success(), "{}", stderr(&removed));
    let missing = ow_trust(&home, &["run", "--yes", &app.to_string_lossy()], None);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("ow secret set demo API_KEY"),
        "{}",
        stderr(&missing)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn plain_ow_permissions_are_enforced_without_consent() {
    let directory = temporary("openwork-cli-plain-perms");
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(directory.join("secret.txt"), "outside").unwrap();
    std::fs::write(
        directory.join("openwork.toml"),
        "[permissions]\nread = [\"data/**\"]\n",
    )
    .unwrap();
    std::fs::write(directory.join("main.ow"), "print read(\"secret.txt\")\n").unwrap();
    let run = ow_trust(
        &home,
        &["run", &directory.join("main.ow").to_string_lossy()],
        None,
    );
    assert!(!run.status.success());
    assert!(
        stderr(&run).contains("permission denied"),
        "{}",
        stderr(&run)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn python_app_gets_declared_secret_and_scrubbed_env() {
    if !tool_available("python3", "--version") && !tool_available("python", "--version") {
        eprintln!("skip: python missing");
        return;
    }
    let directory = temporary("openwork-cli-py-trust");
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = directory.join("pyapp");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("main.py"),
        "import os\nprint(os.environ.get('API_KEY', 'missing'))\nprint(os.environ.get('LEAK_ME', 'scrubbed'))\n",
    )
    .unwrap();
    std::fs::write(
        project.join("openwork.toml"),
        "[permissions]\nsecrets = [\"API_KEY\"]\n",
    )
    .unwrap();
    let set = ow_trust(
        &home,
        &["secret", "set", "pyapp", "API_KEY"],
        Some("py-value\n"),
    );
    assert!(set.status.success(), "{}", stderr(&set));
    let app = directory.join("pyapp.ow");
    let compiled = ow_trust(
        &home,
        &[
            "compile",
            &project.to_string_lossy(),
            "-o",
            &app.to_string_lossy(),
        ],
        None,
    );
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let run = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(["run", "--yes", &app.to_string_lossy()])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("OW_SECRET_BACKEND", "file")
        .env("LEAK_ME", "should-not-pass")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "py-value\nscrubbed\n");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn declared_arguments_and_app_data_round_trip() {
    let directory = temporary("openwork-cli-data-args");
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = directory.join("demo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("openwork.toml"),
        "kind = \"cli\"\n[permissions]\nread = []\nwrite = []\nenv = []\n[[args]]\nname = \"count\"\ntype = \"number\"\ndefault = 3\n[[args]]\nname = \"mode\"\ntype = \"choice\"\nchoices = [\"fast\", \"slow\"]\nrequired = true\n",
    )
    .unwrap();
    std::fs::write(
        project.join("main.ow"),
        "print arg(\"count\")\nprint arg(\"mode\")\nlet n = kv_get(\"runs\", 0) + 1\nkv_set(\"runs\", n)\nprint n\nprint env(\"OW_ARG_MODE\")\n",
    )
    .unwrap();
    let ow = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ow"))
            .args(args)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("OW_HOME", home.join(".openwork"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let app = directory.join("demo.ow");
    let compiled = ow(&[
        "compile",
        &project.to_string_lossy(),
        "-o",
        &app.to_string_lossy(),
    ]);
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    let info = ow(&["info", "--json", &app.to_string_lossy()]);
    assert!(info.status.success(), "{}", stderr(&info));
    assert!(stdout(&info).contains("\"arguments\""), "{}", stdout(&info));
    assert!(stdout(&info).contains("\"data_dir\""), "{}", stdout(&info));
    let run = ow(&[
        "run",
        "--yes",
        &app.to_string_lossy(),
        "--",
        "--mode",
        "fast",
    ]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(normalize_newlines(&stdout(&run)), "3\nfast\n1\nfast\n");
    // Required argument missing and bad choice are clear errors.
    let missing = ow(&["run", &app.to_string_lossy()]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("is required"),
        "{}",
        stderr(&missing)
    );
    let bad = ow(&["run", &app.to_string_lossy(), "--", "--mode", "medium"]);
    assert!(!bad.status.success());
    assert!(
        stderr(&bad).contains("must be one of fast, slow"),
        "{}",
        stderr(&bad)
    );
    // Export, clear, restore through ow data.
    let archive = directory.join("demo.owdata");
    let exported = ow(&["data", "export", "demo", &archive.to_string_lossy()]);
    assert!(exported.status.success(), "{}", stderr(&exported));
    let cleared = ow(&["data", "clear", "demo", "--yes"]);
    assert!(cleared.status.success(), "{}", stderr(&cleared));
    let imported = ow(&["data", "import", "demo", &archive.to_string_lossy()]);
    assert!(imported.status.success(), "{}", stderr(&imported));
    let rerun = ow(&["run", &app.to_string_lossy(), "--", "--mode", "slow"]);
    assert!(rerun.status.success(), "{}", stderr(&rerun));
    assert!(
        normalize_newlines(&stdout(&rerun)).contains("\n2\n"),
        "kv counter survived export/import: {}",
        stdout(&rerun)
    );
    let _ = std::fs::remove_dir_all(&directory);
}
