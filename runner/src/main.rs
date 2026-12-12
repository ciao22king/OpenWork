use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

mod certificate;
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
    let args = match collect_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("ow: {message}");
            return ExitCode::FAILURE;
        }
    };
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ow: {message}");
            ExitCode::FAILURE
        }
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
                return Err(format!(
                    "argument {} is not valid UTF-8: {} (use a path with valid UTF-8)",
                    index + 1,
                    raw.to_string_lossy()
                ));
            }
        }
    }
    Ok(args)
}

fn execute(args: &[String]) -> Result<(), String> {
    match args {
        [] => {
            print_help();
            Ok(())
        }
        // `ow --help sunset` and `ow --version now` still show help and
        // version: a flag after them must not turn the command into an error.
        [command, ..] if command == "--help" || command == "-h" => {
            print_help();
            Ok(())
        }
        [command, ..] if command == "--version" || command == "-V" => {
            out_line(format_args!("ow {}", env!("CARGO_PKG_VERSION")));
            Ok(())
        }
        [command, flag, ..]
            if (flag == "--help" || flag == "-h")
                && matches!(
                    command.as_str(),
                    "run" | "check" | "verify" | "info" | "new" | "compile" | "fmt"
                ) =>
        {
            print_help();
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
        [command, path, flag, separator, program_args @ ..]
            if command == "run" && path == "-" && flag == "--time" && separator == "--" =>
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
        [command, path, flag] if command == "fmt" && (flag == "-w" || flag == "--write") => {
            format_file(path, true)
        }
        [command, files @ ..] if command == "verify" && !files.is_empty() => verify_files(files),
        [command, files @ ..] if command == "info" && !files.is_empty() => info_files(files),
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
        _ => Err(
            "usage: ow <run|check|verify> <file.ow> [-- <app arguments>]\n\
             \u{20}      ow run - [-- <app arguments>]\n\
             \u{20}      ow check <file.ow>...\n\
             \u{20}      ow verify <file.ow>...\n\
             \u{20}      ow info <file.ow>...\n\
             \u{20}      ow compile <directory> [-o <output.ow>]"
                .to_owned(),
        ),
    }
}

fn validate_extension(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("no file path given: pass a file that ends with `.ow`".to_owned());
    }
    if path.extension().and_then(|extension| extension.to_str()) != Some("ow") {
        return Err(format!(
            "expected a file that ends with `.ow`: {}",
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
    match flushed {
        Ok(()) => Ok(()),
        // The reader went away, as in `ow run app.ow | head`. Not an error.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(format!("could not write output: {error}")),
    }
}

/// Print one line on standard output. A closed pipe, as in `ow check app.ow |
/// head`, is not an error: the user asked for less output.
fn out_line(text: impl std::fmt::Display) {
    let _ = writeln!(io::stdout(), "{text}");
}

/// Print text without a closing newline, and ignore a closed pipe.
fn out_text(text: impl std::fmt::Display) {
    let _ = write!(io::stdout(), "{text}");
}

fn run_file(path: &str, args: &[String], timed: bool) -> Result<(), String> {
    let path = Path::new(path);
    let source = read_source(path)?;
    warn_when_changed(path);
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

/// Print a warning on standard error when the app has a certificate that no
/// longer matches. The app still runs: the certificate only gives advice.
fn warn_when_changed(path: &Path) {
    // A `certificate.json` for another app in the same folder is not a
    // problem for this app: only the certificate that names it can warn.
    if certificate::belongs_to(path) {
        if let Err(message) = certificate::verify(path) {
            eprintln!("ow: warning: {message}");
        }
    }
}

/// Turn the collected messages into the result of a command that handles many
/// files.
fn finish(mut errors: Vec<String>, total: usize) -> Result<(), String> {
    if errors.is_empty() {
        return Ok(());
    }
    if errors.len() == 1 {
        return Err(errors.remove(0));
    }
    for message in &errors {
        eprintln!("ow: {message}");
    }
    Err(format!("{} of {total} files failed", errors.len()))
}

fn check_files(paths: &[String]) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths {
        match check_one(path) {
            Ok(()) => out_line(format_args!("OK {path}")),
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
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
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "{} already exists: choose another name or remove it",
                    path.display()
                )
            } else {
                format!("could not create {}: {error}", path.display())
            }
        })?;
    file.write_all(starter.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    out_line(format_args!("Created {}", path.display()));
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
        out_line(format_args!("Formatted {}", path.display()));
    } else {
        out_text(&formatted);
    }
    Ok(())
}

fn format_source(source: &str) -> String {
    // Keep the line endings the file already uses, so `fmt -w` on Windows
    // does not rewrite every line of the file.
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut output = String::with_capacity(source.len());
    let mut depth: i32 = 0;
    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            output.push_str(newline);
            continue;
        }
        let leading_closes = leading_closing_braces(trimmed);
        let line_depth = (depth - leading_closes).max(0);
        for _ in 0..line_depth {
            output.push_str("  ");
        }
        output.push_str(trimmed);
        output.push_str(newline);
        depth += brace_delta(trimmed);
        if depth < 0 {
            depth = 0;
        }
    }
    if !source.ends_with('\n') {
        if output.ends_with("\r\n") {
            output.truncate(output.len() - 2);
        } else if output.ends_with('\n') {
            output.pop();
        }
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
    let generated = translator::create_wrapper(directory)
        .map_err(|error| format!("could not compile {}: {error}", directory.display()))?;
    openwork_framework::check(&generated)
        .map_err(|error| format!("generated wrapper is not valid .ow: {error}"))?;

    let project = project_name(directory)?.to_string_lossy().into_owned();
    let output_path = match output {
        Some(path) => Path::new(path).to_owned(),
        None => directory.with_file_name(format!("{project}.ow")),
    };
    validate_extension(&output_path)?;
    let app = output_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let certificate_path = certificate::path_for(&output_path);
    if !force {
        if output_path.exists() {
            return Err(format!(
                "{} already exists: use `--force` to overwrite it",
                output_path.display()
            ));
        }
        if certificate_path.exists() {
            return Err(format!(
                "{} already exists: use `--force` to overwrite it",
                certificate_path.display()
            ));
        }
    }
    if force {
        // Do not quietly break another app in the same folder.
        if let Ok(existing) = certificate::Certificate::read(&certificate_path) {
            if existing.app != app {
                return Err(format!(
                    "{} is the certificate of `{}`: use `-o` to write the new app in another folder",
                    certificate_path.display(),
                    existing.app
                ));
            }
        }
        let _ = fs::remove_file(&output_path);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output_path)
        .map_err(|error| format!("could not create {}: {error}", output_path.display()))?;
    file.write_all(generated.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
    drop(file);

    let signed = certificate::Certificate::new(&app, &project, generated.as_bytes());
    if let Err(error) = fs::write(&certificate_path, signed.to_json()) {
        // Do not leave a `.ow` file that no certificate describes.
        let _ = fs::remove_file(&output_path);
        return Err(format!(
            "could not write {}: {error}",
            certificate_path.display()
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
    Ok(())
}

fn verify_files(paths: &[String]) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths {
        let path = Path::new(path);
        match validate_extension(path).and_then(|()| certificate::verify(path)) {
            Ok(message) => out_line(format_args!("OK {message}")),
            Err(message) => errors.push(message),
        }
    }
    finish(errors, paths.len())
}

/// Print the certificate of each app, and whether the app still matches it.
fn info_files(paths: &[String]) -> Result<(), String> {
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
    let path = Path::new(path);
    validate_extension(path)?;
    let certificate = certificate::Certificate::read(&certificate::path_for(path))?;
    let mut text = String::new();
    text.push_str(&format!("app:       {}\n", certificate.app));
    text.push_str(&format!("project:   {}\n", certificate.project));
    text.push_str(&format!("size:      {} bytes\n", certificate.size));
    text.push_str(&format!("sha256:    {}\n", certificate.sha256));
    text.push_str(&format!("created:   {}\n", certificate.created));
    text.push_str(&format!("built by:  ow {}\n", certificate.built_by));
    text.push_str(&format!("signature: {}\n", certificate.signature));
    match certificate::check(path) {
        Ok(_) => text.push_str("status:    OK, the app matches its certificate\n"),
        Err(message) => text.push_str(&format!("status:    NOT OK ({message})\n")),
    }
    Ok(text)
}

fn print_help() {
    out_text(format!(
        "OpenWork {} - cross-platform .ow app runner\n\
\n\
USAGE:\n\
  ow run <file.ow> [-- <app arguments>]  Run an app\n\
  ow run - [-- <app arguments>]         Run an app from standard input\n\
  ow check <file.ow>...                 Validate one or more apps\n\
  ow verify <file.ow>...                 Check apps against their certificate.json\n\
  ow info <file.ow>...                   Show the certificate of one or more apps\n\
  ow new <file.ow> [--template <name>]   Create a starter app (hello, loop, function, input)\n\
  ow compile <directory> [-o <file.ow>] [--force] Create the .ow wrapper and its certificate\n\
  ow fmt <file.ow> [-w]                      Format an app (write in place with -w)\n\
  ow --version                          Show version\n\
  ow --help                             Show this help",
        env!("CARGO_PKG_VERSION")
    ));
}

#[cfg(test)]
mod tests {
    use super::{execute, format_source, project_name, report, validate_extension};
    use std::path::Path;

    #[test]
    fn help_and_version_are_available() {
        assert!(execute(&["--help".to_owned()]).is_ok());
        assert!(execute(&["--version".to_owned()]).is_ok());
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
        let error = execute(&[
            "compile".to_owned(),
            directory.join("second").to_string_lossy().into_owned(),
            "-o".to_owned(),
            second.to_string_lossy().into_owned(),
            "--force".to_owned(),
        ])
        .unwrap_err();

        assert!(error.contains("certificate of `first.ow`"), "{error}");
        assert!(first.exists());
        assert!(!second.exists());
        assert!(execute(&["verify".to_owned(), first.to_string_lossy().into_owned()]).is_ok());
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
            original.replace("\"format_version\": 2", "\"format_version\": 99"),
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
            message: "division by zero".to_owned(),
        };

        let message = report(Path::new("app.ow"), "print 1\nprint 1 / 0\n", &error);

        assert!(message.contains("app.ow: line 2: division by zero"));
        assert!(message.contains("    2 | print 1 / 0"));
    }
}
