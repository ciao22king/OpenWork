//! Integration tests for the four new project languages.

use std::io::Write;
use std::process::{Command, Stdio};

fn ow() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_ow"))
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(path: &std::path::Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn run_ow(args: &[&str]) -> std::process::Output {
    Command::new(ow()).args(args).output().unwrap()
}

fn run_ow_env(args: &[&str], path_env: &str) -> std::process::Output {
    Command::new(ow())
        .args(args)
        .env("PATH", path_env)
        .output()
        .unwrap()
}

/// Windows text mode writes `\r\n` for every newline. Compare lines, not raw
/// bytes, so the same expected text holds on every platform.
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// A tool listed in `OW_REQUIRE_TOOLS` must be installed: CI sets it so a
/// missing tool fails the build instead of quietly skipping a language test.
fn required_tool(tool: &str) -> bool {
    std::env::var("OW_REQUIRE_TOOLS")
        .map(|list| list.split(',').any(|item| item.trim() == tool))
        .unwrap_or(false)
}

macro_rules! skip_if_missing {
    ($tool:expr, $arg:expr) => {
        let ok = Command::new($tool)
            .arg($arg)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            if required_tool($tool) {
                panic!("{} is required by OW_REQUIRE_TOOLS but is missing", $tool);
            }
            eprintln!("skip: {} missing", $tool);
            return;
        }
    };
}

#[test]
fn swift_ignores_package_swift() {
    // No Swift toolchain is needed: this checks the startup file choice.
    let d = temp("nl-swift-package");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("Package.swift"), "// swift-tools-version:5.9\n");
    write_file(&p.join("Sources/App/main.swift"), "print(\"hi\")\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let list = run_ow(&["run", "--list", &d.join("proj.ow").to_string_lossy()]);
    assert!(list.status.success());
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("Sources/App/main.swift"), "{text}");
    assert!(!text.contains("Package.swift"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

// ---------- Perl ----------
#[test]
fn perl_normal() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.pl"), "my $name = @ARGV ? $ARGV[0] : \"world\";\nprint \"Hello, $name!\\n\";\nopen my $fh, '<', 'data.txt' or die $!;\nprint do { local $/; <$fh> };\nclose $fh;\n");
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_args() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.pl"),
        "print \"arg=\" . ($ARGV[0] // \"\") . \"\\n\";\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "Ada"]);
    assert!(r.status.success());
    assert_eq!(String::from_utf8_lossy(&r.stdout), "arg=Ada\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_exit_code() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.pl"), "exit 7;\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_stdin() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.pl"),
        "my $line = <STDIN>; print \"got=$line\";\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_subdir_startup() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("src/main.pl"), "print \"subdir ok\\n\";\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout), "subdir ok\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_missing_tool() {
    let d = temp("nl-perl-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.pl"), "print \"hi\\n\";\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("perl"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn perl_ambiguous() {
    skip_if_missing!("perl", "--version");
    let d = temp("nl-perl-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("a.pl"), "print \"a\\n\";\n");
    write_file(&p.join("b.pl"), "print \"b\\n\";\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

// ---------- TypeScript ----------
#[test]
fn typescript_normal() {
    skip_if_missing!("tsc", "--version");
    skip_if_missing!("node", "--version");
    let d = temp("nl-ts-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.ts"), "// @ts-nocheck\nconst fs = require(\"fs\");\nconst who = process.argv[2] || \"world\";\nconsole.log(`Hello, ${who}!`);\nprocess.stdout.write(fs.readFileSync(\"data.txt\", \"utf8\"));\n");
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_args() {
    skip_if_missing!("tsc", "--version");
    let d = temp("nl-ts-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.ts"),
        "// @ts-nocheck\nconsole.log(\"arg=\" + (process.argv[2] || \"\"));\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "Ada"]);
    assert!(r.status.success());
    assert_eq!(String::from_utf8_lossy(&r.stdout), "arg=Ada\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_exit_code() {
    skip_if_missing!("tsc", "--version");
    let d = temp("nl-ts-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.ts"), "// @ts-nocheck\nprocess.exit(7);\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_compile_error() {
    skip_if_missing!("tsc", "--version");
    let d = temp("nl-ts-ce");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.ts"), "// @ts-nocheck\nconst x = ;\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(!r.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_missing_tool() {
    let d = temp("nl-ts-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.ts"), "// @ts-nocheck\nconsole.log(\"hi\");\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("tsc"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_ambiguous() {
    skip_if_missing!("tsc", "--version");
    let d = temp("nl-ts-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("a.ts"), "console.log(\"a\");\n");
    write_file(&p.join("b.ts"), "console.log(\"b\");\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

// ---------- Dart ----------
#[test]
fn dart_normal() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.dart"), "import 'dart:io';\nvoid main(List<String> args) {\n  final name = args.isNotEmpty ? args[0] : 'world';\n  print('Hello, $name!');\n  stdout.write(File('data.txt').readAsStringSync());\n}\n");
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_args() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.dart"),
        "void main(List<String> args) { print('arg=' + (args.isNotEmpty ? args[0] : '')); }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "Ada"]);
    assert!(r.status.success());
    assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "arg=Ada");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_exit_code() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.dart"),
        "void main(List<String> args) { exitCode = 7; }\nimport 'dart:io';\n",
    );
    // simpler: use a top-level import
    write_file(
        &p.join("main.dart"),
        "import 'dart:io';\nvoid main(List<String> args) { exit(7); }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_missing_tool() {
    let d = temp("nl-dart-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.dart"),
        "void main(List<String> args) { print('hi'); }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("dart"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_ambiguous() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("a.dart"),
        "void main(List<String> args) { print('a'); }\n",
    );
    write_file(
        &p.join("b.dart"),
        "void main(List<String> args) { print('b'); }\n",
    );
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_subdir_startup() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("bin/main.dart"),
        "import 'dart:io';\nvoid main(List<String> args) { print('subdir ok'); }\n",
    );
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "subdir ok");
    let _ = std::fs::remove_dir_all(&d);
}

// ---------- Kotlin ----------
#[test]
fn kotlin_normal() {
    skip_if_missing!("kotlinc", "-version");
    skip_if_missing!("java", "-version");
    let d = temp("nl-kt-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("Main.kt"), "import java.io.File\nfun main(args: Array<String>) {\n    val name = if (args.isNotEmpty()) args[0] else \"world\"\n    println(\"Hello, $name!\")\n    print(File(\"data.txt\").readText())\n}\n");
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_args() {
    skip_if_missing!("kotlinc", "-version");
    let d = temp("nl-kt-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("Main.kt"), "fun main(args: Array<String>) { println(\"arg=\" + (if (args.isNotEmpty()) args[0] else \"\")) }\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "Ada"]);
    assert!(r.status.success());
    assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "arg=Ada");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_exit_code() {
    skip_if_missing!("kotlinc", "-version");
    let d = temp("nl-kt-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("Main.kt"),
        "fun main(args: Array<String>) { System.exit(7) }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_compile_error() {
    skip_if_missing!("kotlinc", "-version");
    let d = temp("nl-kt-ce");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("Main.kt"),
        "fun main(args: Array<String>) { val x: Int = \"bad\" }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(!r.status.success());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_two_files() {
    skip_if_missing!("kotlinc", "-version");
    let d = temp("nl-kt-two");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("Helper.kt"),
        "fun greet(name: String): String = \"Hello, $name!\"\n",
    );
    write_file(&p.join("Main.kt"), "import java.io.File\nfun main(args: Array<String>) {\n    val name = if (args.isNotEmpty()) args[0] else \"world\"\n    println(greet(name))\n    print(File(\"data.txt\").readText())\n}\n");
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_missing_tool() {
    let d = temp("nl-kt-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("Main.kt"),
        "fun main(args: Array<String>) { println(\"hi\") }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("kotlin"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_ambiguous() {
    skip_if_missing!("kotlinc", "-version");
    let d = temp("nl-kt-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("A.kt"),
        "fun main(args: Array<String>) { println(\"a\") }\n",
    );
    write_file(
        &p.join("B.kt"),
        "fun main(args: Array<String>) { println(\"b\") }\n",
    );
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_stdin() {
    skip_if_missing!("tsc", "--version");
    skip_if_missing!("node", "--version");
    let d = temp("nl-ts-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.ts"),
        "// @ts-nocheck\nconst fs = require(\"fs\");\nconst line = fs.readFileSync(0, \"utf8\");\nprocess.stdout.write(\"got=\" + line);\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn typescript_subdir_startup() {
    skip_if_missing!("tsc", "--version");
    skip_if_missing!("node", "--version");
    let d = temp("nl-ts-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("src/main.ts"),
        "// @ts-nocheck\nconsole.log(\"subdir ok\");\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout), "subdir ok\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn dart_stdin() {
    skip_if_missing!("dart", "--version");
    let d = temp("nl-dart-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.dart"),
        "import 'dart:io';\nvoid main() {\n  print('got=${stdin.readLineSync()}');\n}\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_stdin() {
    skip_if_missing!("kotlinc", "-version");
    skip_if_missing!("java", "-version");
    let d = temp("nl-kt-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("Main.kt"),
        "fun main() { println(\"got=\" + readLine()) }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn kotlin_subdir_startup() {
    skip_if_missing!("kotlinc", "-version");
    skip_if_missing!("java", "-version");
    let d = temp("nl-kt-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("src/Main.kt"),
        "fun main() { println(\"subdir ok\") }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout), "subdir ok\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_normal() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.swift"),
        "import Foundation\nlet args = CommandLine.arguments\nlet name = args.count > 1 ? args[1] : \"world\"\nprint(\"Hello, \\(name)!\")\nlet data = try String(contentsOfFile: \"data.txt\", encoding: .utf8)\nprint(data, terminator: \"\")\n",
    );
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_args() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.swift"),
        "print(CommandLine.arguments.dropFirst().first ?? \"none\")\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "x", "y"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&r.stdout)),
        "x\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_exit_code() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    // `exit` needs Foundation on Linux, and Foundation also provides it on
    // macOS.
    write_file(&p.join("main.swift"), "import Foundation\nexit(7)\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_stdin() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.swift"),
        "import Foundation\nif let line = readLine() { print(\"got=\\(line)\") }\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_subdir_startup() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("src/main.swift"), "print(\"subdir ok\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout), "subdir ok\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_missing_tool() {
    let d = temp("nl-swift-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.swift"), "print(\"hi\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("swift"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn swift_ambiguous() {
    skip_if_missing!("swift", "--version");
    let d = temp("nl-swift-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("a.swift"), "print(\"a\")\n");
    write_file(&p.join("b.swift"), "print(\"b\")\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_normal() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.R"),
        "args <- commandArgs(trailingOnly = TRUE)\nname <- if (length(args) > 0) args[1] else \"world\"\ncat(sprintf(\"Hello, %s!\\n\", name))\ncat(readLines(\"data.txt\", warn = FALSE), sep = \"\\n\")\n",
    );
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&r.stdout)),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_args() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.R"),
        "args <- commandArgs(trailingOnly = TRUE)\ncat(args[1], \"\\n\", sep = \"\")\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "x", "y"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&r.stdout)),
        "x\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_exit_code() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.R"), "quit(status = 7)\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_stdin() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.R"),
        "line <- readLines(file(\"stdin\"), 1)\ncat(sprintf(\"got=%s\\n\", line))\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&out.stdout)),
        "got=hello\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_subdir_startup() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("src/main.R"), "cat(\"subdir ok\\n\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&r.stdout)),
        "subdir ok\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_missing_tool() {
    let d = temp("nl-r-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.R"), "cat(\"hi\\n\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("Rscript"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn r_ambiguous() {
    skip_if_missing!("Rscript", "--version");
    let d = temp("nl-r-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("a.R"), "cat(\"a\\n\")\n");
    write_file(&p.join("b.R"), "cat(\"b\\n\")\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_normal() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-normal");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.exs"),
        "name =\n  case System.argv() do\n    [n | _] -> n\n    _ -> \"world\"\n  end\n\nIO.puts(\"Hello, #{name}!\")\nIO.write(File.read!(\"data.txt\"))\n",
    );
    write_file(&p.join("data.txt"), "hello from data.txt\n");
    let c = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "ciao"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r.stdout),
        "Hello, ciao!\nhello from data.txt\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_args() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-args");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.exs"),
        "IO.puts(Enum.at(System.argv(), 0, \"none\"))\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy(), "--", "x", "y"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        normalize_newlines(&String::from_utf8_lossy(&r.stdout)),
        "x\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_exit_code() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-exit");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.exs"), "System.halt(7)\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert_eq!(r.status.code(), Some(7));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_stdin() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-stdin");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(
        &p.join("main.exs"),
        "line = IO.gets(\"\")\nIO.puts(\"got=#{String.trim(line)}\")\n",
    );
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let mut child = Command::new(ow())
        .args(["run", &d.join("proj.ow").to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got=hello\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_subdir_startup() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-subdir");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("src/main.exs"), "IO.puts(\"subdir ok\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow(&["run", &d.join("proj.ow").to_string_lossy()]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(String::from_utf8_lossy(&r.stdout), "subdir ok\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_missing_tool() {
    let d = temp("nl-ex-missing");
    let empty = d.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.exs"), "IO.puts(\"hi\")\n");
    write_file(&p.join("data.txt"), "");
    let _ = run_ow(&[
        "compile",
        &p.to_string_lossy(),
        "-o",
        &d.join("proj.ow").to_string_lossy(),
    ]);
    let r = run_ow_env(
        &["run", &d.join("proj.ow").to_string_lossy()],
        &empty.to_string_lossy(),
    );
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("elixir"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_ambiguous() {
    skip_if_missing!("elixir", "--version");
    let d = temp("nl-ex-ambig");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("a.exs"), "IO.puts(\"a\")\n");
    write_file(&p.join("b.exs"), "IO.puts(\"b\")\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("cannot determine"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn elixir_ex_only() {
    let d = temp("nl-ex-exonly");
    let p = d.join("proj");
    std::fs::create_dir_all(&p).unwrap();
    write_file(&p.join("main.ex"), "IO.puts(\"hi\")\n");
    write_file(&p.join("data.txt"), "");
    let c = run_ow(&["compile", &p.to_string_lossy()]);
    assert!(!c.status.success());
    assert!(String::from_utf8_lossy(&c.stderr).contains("compiled .ex files are not supported"));
    let _ = std::fs::remove_dir_all(&d);
}
