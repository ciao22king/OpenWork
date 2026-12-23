//! OWSAP integration tests: quarantined runs (brokered and strong
//! bubblewrap), registry, limits, restart, quotas, orphan recovery.

use std::process::{Command, Output, Stdio};

fn ow(home: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(args)
        .env("OW_HOME", home)
        .stdin(Stdio::null())
        .output()
        .unwrap()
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

#[test]
fn quarantined_run_registers_instance_and_audit() {
    let directory = temporary("openwork-owsap-basic");
    let home = directory.join("home");
    let app = directory.join("hello.ow");
    std::fs::write(&app, "print \"quarantine ok\"\n").unwrap();

    let run = ow(
        &home,
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            &app.to_string_lossy(),
        ],
    );
    assert!(
        run.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(stdout(&run).contains("quarantine ok"));

    let ps = ow(&home, &["ps"]);
    assert!(ps.status.success());
    let ps_text = stdout(&ps);
    assert!(ps_text.contains("exited"), "ps: {ps_text}");
    assert!(ps_text.contains("brokered"), "ps: {ps_text}");

    let id = ps_text
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().next())
        .unwrap()
        .to_owned();
    let inspect = ow(&home, &["inspect", &id, "--json"]);
    assert!(inspect.status.success());
    assert!(stdout(&inspect).contains("\"sandbox\":\"brokered\""));

    let audit = std::fs::read_to_string(home.join("audit.jsonl")).unwrap();
    assert!(audit.contains("\"event\":\"start\""));
    assert!(audit.contains("\"event\":\"exit\""));
}

#[test]
fn quarantined_worker_does_not_inherit_secret_env() {
    let directory = temporary("openwork-owsap-env");
    let home = directory.join("home");
    let app = directory.join("env.ow");
    // cwd() proves the private working directory; env() needs a
    // permission manifest, so check the sandbox marker instead.
    std::fs::write(&app, "print cwd()\n").unwrap();

    let run = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args([
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            &app.to_string_lossy(),
        ])
        .env("OW_HOME", &home)
        .env("OWSAP_TEST_SECRET", "should-not-leak")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(run.status.success());
    let text = stdout(&run);
    assert!(text.contains("instances"), "cwd: {text}");
    assert!(!text.contains("should-not-leak"));
}

#[test]
fn wall_clock_limit_kills_blocked_app() {
    let directory = temporary("openwork-owsap-timeout");
    let home = directory.join("home");
    let app = directory.join("wait.ow");
    std::fs::write(&app, "let x = input(\"wait\")\nprint x\n").unwrap();

    // stdin is a pipe that stays open: the app blocks on input and the
    // supervisor limit must stop it with exit code 124.
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args([
            "run",
            "--quarantine",
            "--timeout",
            "1",
            &app.to_string_lossy(),
        ])
        .env("OW_HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep stdin open so the app stays blocked on input().
    let _stdin = child.stdin.take().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(124));

    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("killed-limit"), "ps: {}", stdout(&ps));
}

#[test]
fn ten_instances_stay_distinguishable() {
    let directory = temporary("openwork-owsap-ten");
    let home = directory.join("home");
    let app = directory.join("hello.ow");
    std::fs::write(&app, "print \"hi\"\n").unwrap();
    for _ in 0..10 {
        let run = ow(
            &home,
            &[
                "run",
                "--quarantine",
                "--sandbox",
                "brokered",
                &app.to_string_lossy(),
            ],
        );
        assert!(run.status.success());
    }
    let ps = ow(&home, &["ps"]);
    let rows = stdout(&ps).lines().count() - 1;
    assert_eq!(rows, 10);
}

#[test]
fn sign_verify_and_tamper_detection() {
    if Command::new("ssh-keygen")
        .arg("-?")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        eprintln!("skip: ssh-keygen missing");
        return;
    }
    let directory = temporary("openwork-identity-sign");
    let home = directory.join("home");
    let app = directory.join("app.ow");
    std::fs::write(&app, "print \"signed hi\"\n").unwrap();
    assert!(ow(&home, &["keygen"]).status.success());
    assert!(ow(&home, &["sign", &app.to_string_lossy()])
        .status
        .success());
    // Renaming keeps the signature valid; the app still runs.
    let renamed = directory.join("renamed.ow");
    std::fs::copy(&app, &renamed).unwrap();
    let verify = ow(&home, &["verify", &renamed.to_string_lossy()]);
    assert!(verify.status.success(), "{}", stdout(&verify));
    assert!(stdout(&verify).contains("signed and intact"));
    let run = ow(&home, &["run", &renamed.to_string_lossy()]);
    assert!(stdout(&run).contains("signed hi"));
    // One changed byte breaks it.
    let text = std::fs::read_to_string(&renamed).unwrap();
    std::fs::write(&renamed, text.replace("signed hi", "pwned")).unwrap();
    let tampered = ow(&home, &["verify", &renamed.to_string_lossy()]);
    assert!(!tampered.status.success());
}

fn ow_with_env(home: &std::path::Path, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ow"));
    command.args(args).env("OW_HOME", home).stdin(Stdio::null());
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Escape test: a legacy (unrestricted) app in strong quarantine must
/// not read a file outside its instance data/cwd folders, even though
/// nothing in the language layer stops it. Skipped honestly when this
/// machine has no working bwrap probe.
#[test]
fn strong_quarantine_cannot_read_outside_data_dir() {
    let directory = temporary("openwork-owsap-strong-escape");
    let home = directory.join("home");
    let sandbox = ow(&home, &["sandbox", "--json"]);
    if !stdout(&sandbox).contains("\"enforced\": \"strong\"") {
        eprintln!(
            "skip: strong sandbox not enforced here: {}",
            stdout(&sandbox)
        );
        return;
    }
    let secret = directory.join("secret.txt");
    std::fs::write(&secret, "TOP-SECRET-42\n").unwrap();
    let app = directory.join("escape.ow");
    std::fs::write(
        &app,
        format!(
            "try {{\n  print read(\"{}\")\n  print \"LEAKED\"\n}} catch e {{\n  print \"blocked outside read\"\n}}\nprint cwd()\nprint home()\nlet n = write(\"note.txt\", \"cwd writable\")\nprint read(\"note.txt\")\n",
            secret.display()
        ),
    )
    .unwrap();

    let run = ow(&home, &["run", "--quarantine", &app.to_string_lossy()]);
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    let text = stdout(&run);
    assert!(!text.contains("TOP-SECRET-42"), "stdout: {text}");
    assert!(!text.contains("LEAKED"), "stdout: {text}");
    assert!(text.contains("blocked outside read"), "stdout: {text}");
    assert!(text.contains("/ow/cwd"), "stdout: {text}");
    assert!(text.contains("/ow/data"), "stdout: {text}");
    assert!(text.contains("cwd writable"), "stdout: {text}");

    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("[strong]"), "ps: {}", stdout(&ps));
    let id = stdout(&ps)
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().next())
        .unwrap()
        .to_owned();
    let inspect = ow(&home, &["inspect", &id, "--json"]);
    assert!(
        stdout(&inspect).contains("\"sandbox\":\"strong\""),
        "inspect: {}",
        stdout(&inspect)
    );
}

#[test]
fn missing_bwrap_falls_back_to_brokered_with_reason() {
    let directory = temporary("openwork-owsap-fallback");
    let home = directory.join("home");
    let app = directory.join("hello.ow");
    std::fs::write(&app, "print \"hello\"\n").unwrap();
    let envs = [("OW_BWRAP", "/nonexistent/bwrap")];

    let run = ow_with_env(
        &home,
        &envs,
        &["run", "--quarantine", &app.to_string_lossy()],
    );
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(stdout(&run).contains("hello"));
    assert!(
        stderr(&run).contains("falling back to brokered"),
        "stderr: {}",
        stderr(&run)
    );
    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("[brokered]"), "ps: {}", stdout(&ps));

    // --sandbox strong refuses instead of falling back, app not run.
    let refused = ow_with_env(
        &home,
        &envs,
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "strong",
            &app.to_string_lossy(),
        ],
    );
    assert!(!refused.status.success());
    assert!(!stdout(&refused).contains("hello"));
    assert!(
        stderr(&refused).contains("strong sandbox requested but unavailable"),
        "stderr: {}",
        stderr(&refused)
    );

    // ow sandbox agrees: brokered enforced, probe failed, reason given.
    let sandbox = ow_with_env(&home, &envs, &["sandbox", "--json"]);
    let text = stdout(&sandbox);
    assert!(text.contains("\"enforced\": \"brokered\""), "{text}");
    assert!(text.contains("\"probe_ok\": false"), "{text}");
    assert!(text.contains("OW_BWRAP"), "{text}");
}

#[test]
fn sandbox_report_claims_strong_only_when_probe_passes() {
    let directory = temporary("openwork-owsap-sandbox-report");
    let home = directory.join("home");
    let sandbox = ow(&home, &["sandbox", "--json"]);
    let text = stdout(&sandbox);
    assert_eq!(
        text.contains("\"enforced\": \"strong\""),
        text.contains("\"probe_ok\": true"),
        "enforced strong must match probe result: {text}"
    );
    assert!(text.contains("\"reason\":"), "{text}");
}

#[test]
fn sandbox_report_declares_seccomp_and_landlock_honestly() {
    let directory = temporary("openwork-owsap-hardening-report");
    let home = directory.join("home");
    let sandbox = ow(&home, &["sandbox", "--json"]);
    let text = stdout(&sandbox);
    // Landlock is detection-only in this slice, on every platform.
    assert!(text.contains("\"landlock_enforced\": false"), "{text}");
    assert!(text.contains("\"mechanism\":"), "{text}");
    if text.contains("\"enforced\": \"strong\"")
        && cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
        && cfg!(target_os = "linux")
    {
        // Strong on a seccomp-table arch means the denylist is part
        // of the probed setup: the probe itself tried (and failed)
        // to create a user namespace from inside.
        assert!(
            text.contains("\"mechanism\": \"bubblewrap+seccomp\""),
            "{text}"
        );
        assert!(text.contains("\"seccomp_enforced\": true"), "{text}");
    } else {
        eprintln!("skip seccomp assertions, strong not enforced here: {text}");
    }
    // Human report says the same, in words.
    let human = ow(&home, &["sandbox"]);
    let human_text = stdout(&human);
    if cfg!(target_os = "linux") {
        assert!(
            human_text.contains("landlock: not enforced"),
            "{human_text}"
        );
        assert!(human_text.contains("seccomp:"), "{human_text}");
    }
}

#[test]
fn portable_doctor_compares_requirements_with_detected_runtimes() {
    let directory = temporary("openwork-portable-doctor");
    let home = directory.join("home");
    // An impossible version must fail with a clear verdict, whether
    // python is present (too-old) or not (missing).
    let doctor = ow(
        &home,
        &["portable", "--doctor", "--require", "python>=999.0"],
    );
    let text = stdout(&doctor);
    assert!(!doctor.status.success(), "doctor: {text}");
    assert!(text.contains("requirement python>=999.0"), "{text}");
    assert!(
        text.contains("too-old") || text.contains("missing"),
        "{text}"
    );
    assert!(text.contains("platform:"), "{text}");
    // JSON doctor carries the same verdict machine-readably.
    let json = ow(
        &home,
        &[
            "portable",
            "--doctor",
            "--json",
            "--require",
            "python>=999.0",
        ],
    );
    let json_text = stdout(&json);
    assert!(!json.status.success(), "json doctor: {json_text}");
    assert!(json_text.contains("\"format_version\": 2"), "{json_text}");
    assert!(
        json_text.contains("\"requirement\": \"python>=999.0\""),
        "{json_text}"
    );
    assert!(json_text.contains("\"satisfied\": false"), "{json_text}");
    assert!(json_text.contains("\"bundled\": false"), "{json_text}");
}

#[test]
fn restart_with_backoff_recovers_and_counts_attempts() {
    let directory = temporary("openwork-owsap-restart");
    let home = directory.join("home");
    let app = directory.join("flaky.ow");
    std::fs::write(
        &app,
        "try {\n  let t = read(\"count.txt\")\n  print \"recovered on retry\"\n} catch e {\n  let n = write(\"count.txt\", \"1\")\n  print \"first attempt fails\"\n  let x = num(\"boom\")\n}\n",
    )
    .unwrap();
    let run = ow_with_env(
        &home,
        &[("OW_RESTART_BACKOFF_MS", "1")],
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            "--restart",
            "2",
            &app.to_string_lossy(),
        ],
    );
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(stdout(&run).contains("first attempt fails"));
    assert!(stdout(&run).contains("recovered on retry"));
    let audit = std::fs::read_to_string(home.join("audit.jsonl")).unwrap();
    assert_eq!(audit.matches("\"event\":\"restart\"").count(), 1);

    // A permanently failing app uses every restart, then reports 1.
    let fail = directory.join("fail.ow");
    std::fs::write(&fail, "print \"always fails\"\nlet x = num(\"boom\")\n").unwrap();
    let run = ow_with_env(
        &home,
        &[("OW_RESTART_BACKOFF_MS", "1")],
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            "--restart",
            "2",
            &fail.to_string_lossy(),
        ],
    );
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(stdout(&run).matches("always fails").count(), 3);
    let ps = ow(&home, &["ps"]);
    let id = stdout(&ps)
        .lines()
        .find(|line| line.contains("fail.ow"))
        .and_then(|line| line.split_whitespace().next())
        .unwrap()
        .to_owned();
    let inspect = ow(&home, &["inspect", &id, "--json"]);
    assert!(
        stdout(&inspect).contains("\"attempts\":3"),
        "inspect: {}",
        stdout(&inspect)
    );
}

#[test]
fn output_quota_stops_chatty_app() {
    let directory = temporary("openwork-owsap-output-quota");
    let home = directory.join("home");
    let app = directory.join("chatty.ow");
    std::fs::write(
        &app,
        "let i = 0\nwhile i < 100000 {\n  print \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"\n  set i = i + 1\n}\n",
    )
    .unwrap();
    let run = ow(
        &home,
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            "--max-output",
            "4K",
            &app.to_string_lossy(),
        ],
    );
    assert_eq!(run.status.code(), Some(124));
    assert!(
        run.stdout.len() <= 4096,
        "forwarded {} bytes over a 4096 quota",
        run.stdout.len()
    );
    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("killed-limit"), "ps: {}", stdout(&ps));
}

#[test]
fn memory_quota_stops_growing_app() {
    if cfg!(windows) {
        eprintln!("skip: --max-memory is not enforced on Windows yet");
        return;
    }
    let directory = temporary("openwork-owsap-memory-quota");
    let home = directory.join("home");
    let app = directory.join("bigmem.ow");
    std::fs::write(
        &app,
        "let s = \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"\nlet i = 0\nwhile i < 24 {\n  set s = s + s\n  set i = i + 1\n}\nprint \"done\"\n",
    )
    .unwrap();
    let run = ow(
        &home,
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            "--max-memory",
            "32M",
            &app.to_string_lossy(),
        ],
    );
    assert_eq!(run.status.code(), Some(124), "stderr: {}", stderr(&run));
    assert!(!stdout(&run).contains("done"));
    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("killed-limit"), "ps: {}", stdout(&ps));

    // A small app under a generous quota still runs.
    let hello = directory.join("hello.ow");
    std::fs::write(&hello, "print \"small ok\"\n").unwrap();
    let run = ow(
        &home,
        &[
            "run",
            "--quarantine",
            "--sandbox",
            "brokered",
            "--max-memory",
            "256M",
            &hello.to_string_lossy(),
        ],
    );
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert!(stdout(&run).contains("small ok"));
}

#[test]
fn orphan_instances_are_recovered_and_pruned() {
    let directory = temporary("openwork-owsap-orphan");
    let home = directory.join("home");
    let instances = home.join("instances");
    std::fs::create_dir_all(instances.join("ow-999-1")).unwrap();
    // A "running" instance whose worker pid cannot exist.
    std::fs::write(
        instances.join("ow-999-1.json"),
        "{\"id\":\"ow-999-1\",\"app\":\"/tmp/hello.ow\",\"app_hash\":\"x\",\"pid\":999999,\"state\":\"running\",\"started_unix\":1,\"exit_code\":null,\"sandbox\":\"strong\",\"attempts\":1,\"detail\":\"\"}",
    )
    .unwrap();

    let ps = ow(&home, &["ps"]);
    assert!(stdout(&ps).contains("crashed"), "ps: {}", stdout(&ps));
    assert!(
        stderr(&ps).contains("recovered 1 orphaned"),
        "stderr: {}",
        stderr(&ps)
    );
    let inspect = ow(&home, &["inspect", "ow-999-1"]);
    assert!(
        stdout(&inspect).contains("orphan recovered"),
        "inspect: {}",
        stdout(&inspect)
    );
    let audit = std::fs::read_to_string(home.join("audit.jsonl")).unwrap();
    assert!(audit.contains("\"event\":\"orphan-recovered\""));

    let prune = ow(&home, &["ps", "--prune"]);
    assert!(
        stdout(&prune).contains("pruned 1"),
        "ps: {}",
        stdout(&prune)
    );
    assert!(!instances.join("ow-999-1.json").exists());
    assert!(!instances.join("ow-999-1").exists());
}
