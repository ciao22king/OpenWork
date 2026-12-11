use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

mod translate;

const STARTER: &str = "# My OpenWork app\n\
let greeting = \"Hello from OpenWork!\"\n\
print greeting\n";

fn main() -> ExitCode {
    match execute(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ow: {message}");
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[String]) -> Result<(), String> {
    match args {
        [] => {
            print_help();
            Ok(())
        }
        [command] if command == "--help" || command == "-h" => {
            print_help();
            Ok(())
        }
        [command] if command == "--version" || command == "-V" => {
            println!("ow {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [command, path] if command == "run" => run_file(path, &[]),
        [command, path, separator, program_args @ ..] if command == "run" && separator == "--" => {
            run_file(path, program_args)
        }
        [command, path] if command == "check" => check_file(path),
        [command, path] if command == "new" => create_file(path),
        [command, directory] if command == "compile" => compile_directory(directory, None),
        [command, directory, flag, output] if command == "compile" && flag == "-o" => {
            compile_directory(directory, Some(output))
        }
        _ => Err("usage: ow <run|check|new> <file.ow> [-- <app arguments>]\n\
             \u{20}      ow compile <directory> [-o <output.ow>]"
            .to_owned()),
    }
}

fn validate_extension(path: &Path) -> Result<(), String> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("ow") {
        return Err(format!(
            "expected a file with the `.ow` extension: {}",
            path.display()
        ));
    }
    Ok(())
}

fn read_source(path: &Path) -> Result<String, String> {
    validate_extension(path)?;
    fs::read_to_string(path).map_err(|error| format!("could not read {}: {error}", path.display()))
}

fn run_file(path: &str, args: &[String]) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path)?;
    openwork_framework::run_with_args(&source, args, &mut io::stdout().lock())
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn check_file(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path)?;
    openwork_framework::check(&source).map_err(|error| format!("{}: {error}", path.display()))?;
    println!("OK {}", path.display());
    Ok(())
}

fn create_file(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    validate_extension(path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    file.write_all(STARTER.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    println!("Created {}", path.display());
    Ok(())
}

fn compile_directory(directory: &str, output: Option<&str>) -> Result<(), String> {
    let directory = Path::new(directory);
    let generated = translate::translate_directory(directory)?;
    openwork_framework::check(&generated)
        .map_err(|error| format!("translated program is not valid .ow: {error}"))?;

    let output_path = match output {
        Some(path) => Path::new(path).to_owned(),
        None => {
            let name = directory.file_name().ok_or_else(|| {
                format!("could not determine project name: {}", directory.display())
            })?;
            directory.with_file_name(name).with_extension("ow")
        }
    };
    validate_extension(&output_path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output_path)
        .map_err(|error| format!("could not create {}: {error}", output_path.display()))?;
    file.write_all(generated.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
    println!(
        "Compiled {} -> {}",
        directory.display(),
        output_path.display()
    );
    Ok(())
}

fn print_help() {
    println!(
        "OpenWork {} - cross-platform .ow app runner\n\
\n\
USAGE:\n\
  ow run <file.ow> [-- <app arguments>]  Run an app\n\
  ow check <file.ow>                    Validate an app\n\
  ow new <file.ow>                      Create a starter app\n\
  ow compile <directory> [-o <file.ow>] Translate a supported project to .ow\n\
  ow --version                          Show version\n\
  ow --help                             Show this help",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use super::{execute, validate_extension};
    use std::path::Path;

    #[test]
    fn help_and_version_are_available() {
        assert!(execute(&["--help".to_owned()]).is_ok());
        assert!(execute(&["--version".to_owned()]).is_ok());
    }

    #[test]
    fn rejects_unknown_commands_and_extensions() {
        assert!(execute(&["install".to_owned(), "app.ow".to_owned()]).is_err());
        assert!(validate_extension(Path::new("app.txt")).is_err());
        assert!(validate_extension(Path::new("app.ow")).is_ok());
    }
}
