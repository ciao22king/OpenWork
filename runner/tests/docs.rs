//! Run the commands and the expected outputs of the documents.
//!
//! A reader copies these blocks, so a wrong command or a wrong expected
//! output must break CI, not a user. The blocks that build or install the
//! project are skipped on purpose and the reason is printed.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn ow() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ow"))
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Return the body of every code block whose tag is exactly `tag`.
fn blocks(text: &str, tag: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut tag_now = String::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("```") {
            if inside {
                if tag_now == tag {
                    found.push(std::mem::take(&mut current));
                }
                inside = false;
            } else {
                tag_now = rest.trim().to_owned();
                current.clear();
                inside = true;
            }
        } else if inside {
            current.push_str(line);
            current.push('\n');
        }
    }
    found
}

/// One section of `docs/examples.md`: the shell block and the output it promises.
struct Example {
    heading: String,
    command: String,
    expected: String,
}

fn language_examples(text: &str) -> Vec<Example> {
    let mut examples = Vec::new();
    let mut heading = String::new();
    let mut command: Option<String> = None;
    let mut current = String::new();
    let mut tag = String::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            if !inside && command.is_none() {
                heading = rest.trim().to_owned();
            }
        }
        if let Some(rest) = line.strip_prefix("```") {
            if inside {
                inside = false;
                if tag == "sh" {
                    command = Some(std::mem::take(&mut current));
                } else if tag == "text" {
                    if let Some(cmd) = command.take() {
                        examples.push(Example {
                            heading: heading.clone(),
                            command: cmd,
                            expected: std::mem::take(&mut current),
                        });
                    }
                }
            } else {
                tag = rest.trim().to_owned();
                current.clear();
                inside = true;
            }
        } else if inside {
            current.push_str(line);
            current.push('\n');
        }
    }
    examples
}

/// The tool that `ow` needs for a section, and the value of `--lang`.
fn language_info(heading: &str) -> Option<(&'static str, &'static str)> {
    Some(match heading {
        "Python" => ("python3", "python"),
        "JavaScript" => ("node", "javascript"),
        "TypeScript" => ("tsc", "typescript"),
        "Ruby" => ("ruby", "ruby"),
        "Perl" => ("perl", "perl"),
        "PHP" => ("php", "php"),
        "Java" => ("javac", "java"),
        "Kotlin" => ("kotlinc", "kotlin"),
        "C#" => ("dotnet", "csharp"),
        "Swift" => ("swift", "swift"),
        "Dart" => ("dart", "dart"),
        "Go" => ("go", "go"),
        "C" => ("cc", "c"),
        "C++" => ("c++", "cpp"),
        "Rust" => ("cargo", "rust"),
        "Lua" => ("lua", "lua"),
        "R" => ("Rscript", "r"),
        "Elixir" => ("elixir", "elixir"),
        "Shell" => ("bash", "shell"),
        _ => return None,
    })
}

fn tool_present(tool: &str) -> bool {
    let (candidates, argument): (Vec<&str>, &str) = match tool {
        "lua" => (vec!["lua", "lua5.4", "lua5.3"], "--version"),
        "python3" => (vec!["python3", "python"], "--version"),
        "go" => (vec!["go"], "version"),
        "cargo" => (vec!["cargo"], "--version"),
        other => (vec![other], "--version"),
    };
    candidates.iter().any(|candidate| {
        Command::new(candidate)
            .arg(argument)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

/// A tool listed in `OW_REQUIRE_TOOLS` must be installed: CI sets it so a
/// missing tool fails the build instead of quietly skipping a document.
fn required_tool(tool: &str) -> bool {
    std::env::var("OW_REQUIRE_TOOLS")
        .map(|list| list.split(',').any(|item| item.trim() == tool))
        .unwrap_or(false)
}

fn path_with_ow() -> String {
    let bin = ow();
    let bin = bin.parent().expect("the ow binary has a folder");
    format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

fn run_commands(dir: &Path, command: &str) -> std::process::Output {
    Command::new("sh")
        .arg("-e")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env("PATH", path_with_ow())
        .output()
        .expect("could not start sh")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The README shows commands, not the files they use. Prepare those files so
/// the block can run exactly as it is written.
fn prepare_readme_folder(dir: &Path) {
    copy_tree(&root().join("examples"), &dir.join("examples"));
    std::fs::copy(dir.join("examples/arguments.ow"), dir.join("arguments.ow")).unwrap();
    std::fs::copy(dir.join("examples/hello.ow"), dir.join("app.ow")).unwrap();
}

#[test]
fn readme_commands_run() {
    assert!(tool_present("python3"), "the README block needs Python 3");
    let text = std::fs::read_to_string(root().join("README.md")).unwrap();
    let mut ran = 0;
    for block in blocks(&text, "sh") {
        if block.trim_start().starts_with("cargo ") {
            eprintln!("skip: a block that builds the workspace (the Rust jobs run it)");
            continue;
        }
        if block.contains("./setup.sh") || block.contains("curl -fsSL") {
            eprintln!("skip: a block that installs ow (the setup job runs it)");
            continue;
        }
        assert!(
            block.contains("ow new hello.ow"),
            "this shell block is not classified:\n{block}"
        );
        let dir = temp("ow-docs-readme");
        prepare_readme_folder(&dir);
        let output = run_commands(&dir, &block);
        assert!(
            output.status.success(),
            "the README commands failed:\nstdout:\n{}\nstderr:\n{}\nblock:\n{block}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        ran += 1;
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert_eq!(ran, 1, "the README runner block was not found");
}

#[test]
fn language_examples_print_the_documented_output() {
    let text = std::fs::read_to_string(root().join("docs/examples.md")).unwrap();
    let examples = language_examples(&text);
    assert!(
        examples.len() >= 19,
        "only {} examples found in docs/examples.md",
        examples.len()
    );
    let total = examples.len();
    let mut checked = 0;
    for example in examples {
        let (tool, language) = language_info(&example.heading)
            .unwrap_or_else(|| panic!("unknown section `{}`", example.heading));
        if !tool_present(tool) {
            if required_tool(tool) {
                panic!("{tool} is required by OW_REQUIRE_TOOLS but is missing");
            }
            eprintln!("skip: {} ({tool} missing)", example.heading);
            continue;
        }
        assert!(
            example.command.contains(&format!("--lang {language}")),
            "{}: the block does not create a {language} project",
            example.heading
        );
        let lines: Vec<&str> = example
            .command
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let (last, rest) = lines.split_last().expect("a block holds one command");
        let dir = temp(&format!("ow-docs-{language}"));
        let before = run_commands(&dir, &rest.join("\n"));
        assert!(
            before.status.success(),
            "{}: the setup commands failed:\n{}",
            example.heading,
            String::from_utf8_lossy(&before.stderr)
        );
        let after = run_commands(&dir, last);
        assert!(
            after.status.success(),
            "{}: `{}` failed:\n{}",
            example.heading,
            last,
            String::from_utf8_lossy(&after.stderr)
        );
        let expected = example.expected.trim_end_matches('\n');
        let actual = String::from_utf8_lossy(&after.stdout).replace("\r\n", "\n");
        assert_eq!(
            actual.trim_end_matches('\n'),
            expected,
            "{}: the documented output differs",
            example.heading
        );
        checked += 1;
        let _ = std::fs::remove_dir_all(&dir);
    }
    // A tool in OW_REQUIRE_TOOLS fails the test when it is missing, so the
    // examples that need Dart, Kotlin or Swift skip only when the job does not
    // promise them; their own jobs run them.
    eprintln!("checked {checked} of {total} documented examples");
}
