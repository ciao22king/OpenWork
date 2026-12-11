use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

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
        [command, path] if command == "run" && path == "-" => run_standard_input(&[], false),
        [command, flag, path] if command == "run" && flag == "--time" && path == "-" => {
            run_standard_input(&[], true)
        }
        [command, path, flag] if command == "run" && path == "-" && flag == "--time" => {
            run_standard_input(&[], true)
        }
        [command, path, separator, program_args @ ..]
            if command == "run" && path == "-" && separator == "--" =>
        {
            run_standard_input(program_args, false)
        }
        [command, path, separator, flag, program_args @ ..]
            if command == "run" && path == "-" && separator == "--" && flag == "--time" =>
        {
            run_standard_input(program_args, true)
        }
        [command, flag, path, separator, program_args @ ..]
            if command == "run" && flag == "--time" && path == "-" && separator == "--" =>
        {
            run_standard_input(program_args, true)
        }
        [command, path] if command == "run" => run_file(path, &[], false),
        [command, flag, path] if command == "run" && flag == "--time" => run_file(path, &[], true),
        [command, path, flag] if command == "run" && flag == "--time" => run_file(path, &[], true),
        [command, path, separator, program_args @ ..] if command == "run" && separator == "--" => {
            run_file(path, program_args, false)
        }
        [command, path, flag, separator, program_args @ ..]
            if command == "run" && flag == "--time" && separator == "--" =>
        {
            run_file(path, program_args, true)
        }
        [command, path, separator, flag, program_args @ ..]
            if command == "run" && separator == "--" && flag == "--time" =>
        {
            run_file(path, program_args, true)
        }
        [command, files @ ..] if command == "check" && !files.is_empty() => check_files(files),
        [command, path] if command == "new" => create_file(path, "hello"),
        [command, path, flag, name]
            if command == "new" && (flag == "--template" || flag == "-t") =>
        {
            create_file(path, name)
        }
        [command, flag, name, path]
            if command == "new" && (flag == "--template" || flag == "-t") =>
        {
            create_file(path, name)
        }
        [command, path] if command == "fmt" => format_file(path, false),
        [command, flag, path] if command == "fmt" && (flag == "-w" || flag == "--write") => {
            format_file(path, true)
        }
        [command, directory] if command == "compile" => compile_directory(directory, None, false),
        [command, directory, flag]
            if command == "compile" && (flag == "--force" || flag == "-f") =>
        {
            compile_directory(directory, None, true)
        }
        [command, directory, flag, output] if command == "compile" && flag == "-o" => {
            compile_directory(directory, Some(output), false)
        }
        [command, directory, flag, output, force]
            if command == "compile" && flag == "-o" && (force == "--force" || force == "-f") =>
        {
            compile_directory(directory, Some(output), true)
        }
        [command, directory, force, flag, output]
            if command == "compile" && (force == "--force" || force == "-f") && flag == "-o" =>
        {
            compile_directory(directory, Some(output), true)
        }
        _ => Err("usage: ow <run|check|new> <file.ow> [-- <app arguments>]\n\
             \u{20}      ow run - [-- <app arguments>]\n\
             \u{20}      ow check <file.ow>...\n\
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

fn run_writing(source: &str, path: &Path, args: &[String]) -> Result<(), String> {
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    let result = openwork_framework::run_with_args(source, args, &mut output);
    let flushed = output.flush();
    result.map_err(|error| report(path, source, &error))?;
    flushed.map_err(|error| format!("could not write output: {error}"))
}

fn run_file(path: &str, args: &[String], timed: bool) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path)?;
    if timed {
        let start = Instant::now();
        let result = run_writing(&source, path, args);
        eprintln!("elapsed: {} ms", start.elapsed().as_millis());
        result
    } else {
        run_writing(&source, path, args)
    }
}

fn run_standard_input(args: &[String], timed: bool) -> Result<(), String> {
    let mut source = String::new();
    io::stdin()
        .read_to_string(&mut source)
        .map_err(|error| format!("could not read standard input: {error}"))?;
    if timed {
        let start = Instant::now();
        let result = run_writing(&source, Path::new("<stdin>"), args);
        eprintln!("elapsed: {} ms", start.elapsed().as_millis());
        result
    } else {
        run_writing(&source, Path::new("<stdin>"), args)
    }
}

fn check_files(paths: &[String]) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths {
        match check_one(path) {
            Ok(()) => println!("OK {path}"),
            Err(message) => errors.push(message),
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    if errors.len() == 1 {
        return Err(errors.remove(0));
    }
    for message in &errors {
        eprintln!("ow: {message}");
    }
    Err(format!("{} of {} files failed", errors.len(), paths.len()))
}

fn check_one(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path)?;
    openwork_framework::check(&source).map_err(|error| report(path, &source, &error))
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
    let mut message = format!("{}: {error}", path.display());
    if let Some(line) = source.lines().nth(error.line.saturating_sub(1)) {
        message.push_str(&format!("\n{:>5} | {}", error.line, line));
    }
    message
}

fn create_file(path: &str, template: &str) -> Result<(), String> {
    let path = Path::new(path);
    validate_extension(path)?;
    let starter = starter_for(template)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    file.write_all(starter.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    println!("Created {}", path.display());
    Ok(())
}

fn starter_for(template: &str) -> Result<&'static str, String> {
    match template {
        "hello" => Ok(STARTER),
        "loop" => Ok(LOOP_STARTER),
        "function" => Ok(FUNCTION_STARTER),
        "input" => Ok(INPUT_STARTER),
        other => Err(format!(
            "unknown template `{other}` (use hello, loop, function, or input)"
        )),
    }
}

fn format_file(path: &str, write: bool) -> Result<(), String> {
    let path = Path::new(path);
    validate_extension(path)?;
    let source = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let formatted = format_source(&source);
    if write {
        fs::write(path, &formatted)
            .map_err(|error| format!("could not write {}: {error}", path.display()))?;
        println!("Formatted {}", path.display());
    } else {
        print!("{}", formatted);
    }
    Ok(())
}

fn format_source(source: &str) -> String {
    let mut output = String::new();
    let mut depth: i32 = 0;
    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            output.push('\n');
            continue;
        }
        let leading_closes = leading_closing_braces(trimmed);
        let line_depth = (depth - leading_closes).max(0);
        for _ in 0..line_depth {
            output.push_str("  ");
        }
        output.push_str(trimmed);
        output.push('\n');
        depth += brace_delta(trimmed);
        if depth < 0 {
            depth = 0;
        }
    }
    if !source.ends_with('\n') && output.ends_with('\n') {
        output.pop();
    }
    output
}

fn leading_closing_braces(text: &str) -> i32 {
    let mut count = 0;
    for character in text.chars() {
        if character == '}' {
            count += 1;
        } else if character == ' ' {
            continue;
        } else {
            break;
        }
    }
    count
}

fn brace_delta(text: &str) -> i32 {
    let mut delta = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_comment = false;
    for character in text.chars() {
        if in_comment {
            continue;
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '#' => in_comment = true,
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn compile_directory(directory: &str, output: Option<&str>, force: bool) -> Result<(), String> {
    let directory = Path::new(directory);
    let generated = translator::create_wrapper(directory)?;
    openwork_framework::check(&generated)
        .map_err(|error| format!("generated wrapper is not valid .ow: {error}"))?;

    let output_path = match output {
        Some(path) => Path::new(path).to_owned(),
        None => {
            let name = project_name(directory)?;
            directory.with_file_name(format!("{}.ow", name.to_string_lossy()))
        }
    };
    validate_extension(&output_path)?;
    if force {
        let _ = fs::remove_file(&output_path);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output_path)
        .map_err(|error| format!("could not create {}: {error}", output_path.display()))?;
    file.write_all(generated.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
    println!(
        "Created {} for {}",
        output_path.display(),
        directory.display()
    );
    Ok(())
}

fn print_help() {
    println!(
        "OpenWork {} - cross-platform .ow app runner\n\
\n\
USAGE:\n\
  ow run <file.ow> [-- <app arguments>]  Run an app\n\
  ow run - [-- <app arguments>]         Run an app from standard input\n\
  ow check <file.ow>...                 Validate one or more apps\n\
  ow new <file.ow> [--template <name>]   Create a starter app (hello, loop, function, input)\n\
  ow compile <directory> [-o <file.ow>] [--force] Create the .ow wrapper for a project\n\
  ow fmt <file.ow> [-w]                      Format an app (write in place with -w)\n\
  ow --version                          Show version\n\
  ow --help                             Show this help",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use super::{execute, project_name, report, validate_extension};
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

    #[test]
    fn finds_the_project_name_for_the_current_directory() {
        let current = std::env::current_dir().unwrap();

        assert_eq!(
            project_name(Path::new(".")).unwrap(),
            current.file_name().unwrap()
        );
    }

    #[test]
    fn shows_the_source_line_for_errors() {
        let error = openwork_framework::Error {
            line: 2,
            message: "division by zero".to_owned(),
        };

        let message = report(Path::new("app.ow"), "print 1\nprint 1 / 0\n", &error);

        assert!(message.contains("app.ow: line 2: division by zero"));
        assert!(message.contains("    2 | print 1 / 0"));
    }
}
