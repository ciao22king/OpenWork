use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const TRANSLATOR: &str = "ow-translate";

/// Create the `.ow` wrapper for a project.
///
/// The Go translator `ow-translate` scans the project with goroutines and
/// builds the text. Rust only starts that process and reads its output.
pub(super) fn create_wrapper(root: &Path) -> Result<String, String> {
    let program = resolve_translator();
    run_translator(&program, root)
}

/// Prefer `OW_TRANSLATOR`, then a sibling of the `ow` binary, then `PATH`.
fn resolve_translator() -> PathBuf {
    if let Some(path) = env::var_os("OW_TRANSLATOR") {
        return PathBuf::from(path);
    }
    if let Ok(current) = env::current_exe() {
        if let Some(directory) = current.parent() {
            let candidate = directory.join(translator_name());
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(translator_name())
}

pub(super) fn run_translator(program: &Path, root: &Path) -> Result<String, String> {
    let output = Command::new(program).arg(root).output().map_err(|error| {
        format!(
            "could not start the Go translator `{}`: {error}\n\
             build it with: cd go && go build -o ../target/release/ ./cmd/ow-translate",
            program.display()
        )
    })?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if message.is_empty() {
            format!("the Go translator `{}` failed", program.display())
        } else {
            message
        });
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("the Go translator returned invalid UTF-8: {error}"))
}

fn translator_name() -> String {
    if cfg!(windows) {
        format!("{TRANSLATOR}.exe")
    } else {
        TRANSLATOR.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::run_translator;
    use std::path::Path;

    #[test]
    fn reports_a_missing_translator_with_a_build_hint() {
        let missing = Path::new("definitely-missing-openwork-translator");

        let error = run_translator(missing, Path::new(".")).unwrap_err();

        assert!(error.contains("could not start the Go translator"));
        assert!(error.contains("cmd/ow-translate"));
    }
}
