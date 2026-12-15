//! Helpers shared by the integration test files.

use std::process::Command;

/// Return true when `tool` can be invoked with its real version flag.
///
/// Each tool has its own flag: `go` uses `version`, `lua` uses `-v`,
/// `kotlinc` uses `-version`; everything else uses `--version`.
#[allow(dead_code)]
pub fn tool_present(tool: &str) -> bool {
    let (candidates, argument): (Vec<&str>, &str) = match tool {
        "lua" => (vec!["lua", "lua5.4", "lua5.3"], "-v"),
        "python3" => (vec!["python3", "python"], "--version"),
        "go" => (vec!["go"], "version"),
        "cargo" => (vec!["cargo"], "--version"),
        "kotlinc" => (vec!["kotlinc"], "-version"),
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
/// missing tool fails the build instead of quietly skipping a test.
pub fn required_tool(tool: &str) -> bool {
    std::env::var("OW_REQUIRE_TOOLS")
        .map(|list| list.split(',').any(|item| item.trim() == tool))
        .unwrap_or(false)
}
