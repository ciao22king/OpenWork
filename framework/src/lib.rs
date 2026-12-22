#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
// A library crate must not stop its host with a panic: return an `Error`
// instead. The tests use `unwrap` and `panic` on purpose, so the attribute is
// off for them, and the runner binary is not covered here.

mod analysis;
mod csv;
mod data;
// The http built-ins are a clear error on wasm32 (no sockets, no
// curl in the browser); the module still compiles there so the
// permission types stay shared.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod http;
mod json;
mod lexer;
#[allow(unsafe_code)]
mod logic;
mod modules;
mod parser;
mod runtime;

use std::fmt;
use std::io::Write;
use std::path::Path;

pub use analysis::{
    analyze_source, builtin_info, builtins, format_source, keyword_info, keywords, Analysis,
    BuiltinInfo, Diagnostic, ImportInfo, KeywordInfo, Symbol, SymbolKind,
};
pub use runtime::{
    notify_desktop, Permissions, RunPermission, Runtime, Session, TestOutcome, TestRun, Value,
    DEFAULT_EXECUTION_LIMIT,
};

/// Parse a JSON text into a [`Value`]: objects become maps, arrays
/// lists, `null` becomes [`Value::Null`]. The same reader the
/// `json_parse` built-in uses, for hosts that record JSON in a
/// wrapper or a manifest.
pub fn parse_json(text: &str) -> Result<Value, Error> {
    json::parse(text, 0)
}

/// Write a [`Value`] as JSON text, the same writer the
/// `json_stringify` built-in uses.
pub fn stringify_json(value: &Value) -> Result<String, Error> {
    json::stringify(value, false, 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    /// Column of the error, counted in characters. Zero when the error has no
    /// position inside a line, such as a runtime error.
    pub column: usize,
    pub message: String,
    /// The file the error happened in, when the program has more than one
    /// file or was loaded from one. `None` for a program compiled from a
    /// bare source string.
    pub source: Option<String>,
}

impl Error {
    pub(crate) fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column: 0,
            message: message.into(),
            source: None,
        }
    }

    pub(crate) fn at(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column,
            message: message.into(),
            source: None,
        }
    }

    /// Name the file this error belongs to, unless it already has one: the
    /// innermost file wins, so an error inside an imported module keeps
    /// pointing at that module as it travels up to the entry file.
    pub(crate) fn in_source(mut self, source: &str) -> Self {
        if self.source.is_none() {
            self.source = Some(source.to_owned());
        }
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(source) = &self.source {
            write!(f, "{source}: ")?;
        }
        if self.column == 0 {
            write!(f, "line {}: {}", self.line, self.message)
        } else {
            write!(
                f,
                "line {}, column {}: {}",
                self.line, self.column, self.message
            )
        }
    }
}

impl std::error::Error for Error {}

/// A compiled program: one module, or several when the entry file imports
/// others. Modules run once each, dependencies first.
pub struct Program {
    pub(crate) graph: modules::ProgramGraph,
}

impl Program {
    /// The files this program was loaded from, entry file first, then its
    /// modules in the order they run. A program compiled from a bare
    /// source string names only what it imported, if anything. A file
    /// watcher uses this to know what to watch.
    pub fn source_files(&self) -> Vec<std::path::PathBuf> {
        let mut files = Vec::new();
        let entry = &self.graph.modules[self.graph.entry];
        if !entry.name.is_empty() {
            files.push(std::path::PathBuf::from(&entry.name));
        }
        for &index in &self.graph.order {
            if index == self.graph.entry {
                continue;
            }
            let name = &self.graph.modules[index].name;
            if !name.is_empty() {
                files.push(std::path::PathBuf::from(name));
            }
        }
        files
    }
}

/// Parse and validate a complete `.ow` program from a source string.
///
/// A source string has no folder of its own, so `import` is refused here:
/// use [`compile_file`] for a program on disk, or [`compile_with_base`] to
/// resolve imports against a folder you choose.
pub fn compile(source: &str) -> Result<Program, Error> {
    // Editors on Windows sometimes save a UTF-8 byte order mark.
    let stripped = source.strip_prefix('\u{feff}').unwrap_or(source);
    let tokens = lexer::lex(stripped)?;
    let statements = parser::parse(tokens)?;
    if let Some(line) = statements.iter().find_map(|statement| match statement {
        parser::Statement::Import { line, .. } => Some(*line),
        _ => None,
    }) {
        return Err(Error::new(
            line,
            "imports need a file: compile the program with compile_file, or give compile_with_base a folder to resolve them against",
        ));
    }
    let graph = modules::load(source, "", Path::new("."), None).map_err(|error| {
        // The loader names the entry file "" in this mode; a bare source
        // string has no file name to report.
        Error {
            source: None,
            ..error
        }
    })?;
    Ok(Program { graph })
}

/// Parse and validate a program from a source string, resolving `import`
/// paths against `base_dir`. `name` is how errors name the entry source,
/// for example `"<stdin>"`.
pub fn compile_with_base(
    source: &str,
    base_dir: impl AsRef<Path>,
    name: &str,
) -> Result<Program, Error> {
    let graph = modules::load(source, name, base_dir.as_ref(), None)?;
    Ok(Program { graph })
}

/// Load, parse and validate a program from a file, following its imports.
pub fn compile_file(path: impl AsRef<Path>) -> Result<Program, Error> {
    let path = path.as_ref();
    let source = std::fs::read_to_string(path).map_err(|error| {
        Error::new(0, format!("could not read {}: {error}", path.display()))
            .in_source(&path.display().to_string())
    })?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let identity = std::fs::canonicalize(path).ok();
    let graph = modules::load(&source, &path.display().to_string(), base_dir, identity)?;
    Ok(Program { graph })
}

/// Load, parse and validate a program from an in-memory bundle of
/// sources, as a compiled single-file app carries: `files` maps
/// normalized relative paths (`main.ow`, `lib/util.ow`) to source text
/// and `entry` names the entry module. Imports resolve inside the
/// bundle and may not leave it; errors name the original file and line.
pub fn compile_embedded(files: &[(String, String)], entry: &str) -> Result<Program, Error> {
    let graph = modules::load_embedded(files, entry)?;
    Ok(Program { graph })
}

/// Validate an embedded bundle without executing it; see
/// [`compile_embedded`].
pub fn check_embedded(files: &[(String, String)], entry: &str) -> Result<(), Error> {
    compile_embedded(files, entry).map(|_| ())
}

/// Validate a source program without executing it.
pub fn check(source: &str) -> Result<(), Error> {
    compile(source).map(|_| ())
}

/// Validate a program file and everything it imports, without executing it.
pub fn check_file(path: impl AsRef<Path>) -> Result<(), Error> {
    compile_file(path).map(|_| ())
}

/// Compile and run a program without command-line arguments.
pub fn run(source: &str, output: &mut (impl Write + Send)) -> Result<(), Error> {
    run_with_args(source, &[], output)
}

/// Compile and run a program with arguments available through `arg(index)`.
/// The program runs on a thread with a large stack; see
/// [`Runtime::execute`].
pub fn run_with_args(
    source: &str,
    args: &[String],
    output: &mut (impl Write + Send),
) -> Result<(), Error> {
    let program = compile(source)?;
    Runtime::default().execute(&program, args, output)
}

#[cfg(test)]
mod tests {
    use super::{
        check, run, run_with_args, Error, Permissions, RunPermission, Runtime, Value,
        DEFAULT_EXECUTION_LIMIT,
    };

    #[test]
    fn runs_variables_expressions_and_escaped_strings() {
        let source = r#"
# A complete one-file app
let greeting = "Hello"
let total = 2 + 3 * 4
print greeting
print total
print "OpenWork\n!"
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "Hello\n14\nOpenWork\n!\n"
        );
    }

    #[test]
    fn supports_if_else_and_while_with_mutable_variables() {
        let source = r#"
let count = 0
while count < 3 {
  print count
  set count = count + 1
}
if count == 3 {
  print "finished"
} else {
  print "unexpected"
}
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "0\n1\n2\nfinished\n");
    }

    #[test]
    fn supports_arguments_and_string_builtins() {
        let args = vec!["OpenWork".to_owned()];
        let mut output = Vec::new();

        run_with_args(
            "print arg(0)\nprint len(\"é🙂\")\nprint str(true)",
            &args,
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "OpenWork\n2\ntrue\n");
    }

    #[test]
    fn handles_unicode_and_windows_line_endings() {
        let mut output = Vec::new();

        run(
            "print \"é🙂\"\r\n# comment with Unicode: 🐛\r\nprint 2",
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "é🙂\n2\n");
    }

    #[test]
    fn check_rejects_undefined_variables_and_invalid_assignment() {
        let error = check("set missing = 1").unwrap_err();
        assert_eq!(error.line, 1);
        assert!(error.message.contains("not defined"));

        let error = check("print missing").unwrap_err();
        assert!(error.message.contains("not defined"));
    }

    #[test]
    fn supports_text_number_and_math_builtins() {
        let source = r#"
print upper("openwork")
print lower("OpenWork")
print trim("  ready  ")
print num(" 42 ") + 1
print contains("OpenWork", "Work")
print contains("OpenWork", "work")
print abs(-7)
print min(3, 8)
print max(3, 8)
print starts("OpenWork", "Open")
print ends("OpenWork", "Work")
print replace("a-b-c", "-", "+")
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "OPENWORK\nopenwork\nready\n43\ntrue\nfalse\n7\n3\n8\ntrue\ntrue\na+b+c\n"
        );
    }

    #[test]
    fn reads_input_with_and_without_a_prompt() {
        let program = super::compile(
            "let name = input(\"Name: \")\nprint \"Hello, \" + name + \"!\"\nprint input()\n",
        )
        .unwrap();
        let mut output = Vec::new();
        let mut runtime =
            super::Runtime::default().with_input(Box::new(std::io::Cursor::new(b"Ada\nsecond\n")));

        runtime.execute(&program, &[], &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "Hello, Ada!\nsecond\n");
    }

    #[test]
    fn rejects_unknown_functions_and_bad_arguments() {
        let error = check("print mystery(1)").unwrap_err();
        assert!(error.message.contains("unknown function"));

        let error = check("print len(1, 2)").unwrap_err();
        assert!(error.message.contains("expects 1 argument"));

        let error = check("print contains(\"a\")").unwrap_err();
        assert!(error.message.contains("expects 2 arguments"));

        let error = check("print input(1, 2)").unwrap_err();
        assert!(error.message.contains("expects 0 or 1 argument"));
    }

    #[test]
    fn rejects_parser_errors() {
        // duplicate function definition
        assert!(check("fn f() { }\nfn f() { }").is_err());
        // duplicate parameter
        assert!(check("fn f(x, x) { }").is_err());
        // variable already defined in block
        assert!(check("let x = 1\nlet x = 2").is_err());
        // duplicate parameter in validation
        assert!(check("fn f(x) { let x = 1\nprint x }").is_err());
        // unexpected closing brace
        assert!(check("print 1\n}").is_err());
        // missing separator between statements
        assert!(check("print 1 print 2").is_err());
        // expected a statement
        assert!(check("123").is_err());
        // unknown statement
        assert!(check("foo 1").is_err());
        // expected variable name
        assert!(check("let 1 = 2").is_err());
        // expected loop variable
        assert!(check("for 1 in 1..2 { print 1 }").is_err());
        // expected in
        assert!(check("for i 1..2 { print i }").is_err());
        // expected function name
        assert!(check("fn 1() { }").is_err());
        // duplicate parameter at parse time
        assert!(check("fn f(x, x) { }").is_err());
        // expected parameter name
        assert!(check("fn f(1) { }").is_err());
        // return without value inside a function
        assert!(check("fn f() { return }\nprint f()").is_ok());
        // expected an expression
        assert!(check("print (").is_err());
        // unclosed paren
        assert!(check("print (1 + 2").is_err());
        // empty list
        assert!(check("print []").is_ok());
        // expected an expression
        assert!(check("print @").is_err());
        // consume failure: missing opening paren
        assert!(check("fn f { }").is_err());
        // block nesting limit
        let mut deep = String::new();
        for _ in 0..130 {
            deep.push_str("if true {");
        }
        for _ in 0..130 {
            deep.push('}');
        }
        assert!(check(&deep).is_err());
        // expression nesting limit
        let mut expr = String::new();
        for _ in 0..130 {
            expr.push('(');
        }
        expr.push('1');
        for _ in 0..130 {
            expr.push(')');
        }
        assert!(check(&format!("print {expr}")).is_err());
    }

    #[test]
    fn rejects_text_that_is_not_a_number() {
        let mut output = Vec::new();

        let error = run("print num(\"abc\")", &mut output).unwrap_err();

        assert!(error.message.contains("cannot read `abc` as a number"));
    }

    #[test]
    fn supports_functions_and_recursion() {
        let source = r#"
fn double(x) {
  return x * 2
}
fn add(a, b) {
  return a + b
}
fn fact(n) {
  if n <= 1 { return 1 }
  return n * fact(n - 1)
}
print double(5)
print add(3, 4)
print double(add(1, 2))
print fact(6)
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "10\n7\n6\n720\n");
    }

    #[test]
    fn supports_lists_and_indexing() {
        let source = r#"
let xs = [1, 2, 3]
print xs
print len(xs)
print xs[1]
print xs[0] + xs[2]
let ys = append(xs, 4)
print ys
print xs
print [1, 2] == [1, 2]
print "abc"[1]
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "[1, 2, 3]\n3\n2\n4\n[1, 2, 3, 4]\n[1, 2, 3]\ntrue\nb\n"
        );
    }

    #[test]
    fn supports_break_and_continue() {
        let source = r#"
let i = 0
while i < 6 {
  set i = i + 1
  if i == 2 {
    continue
  }
  if i == 5 {
    break
  }
  print i
}
print "done"
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "1\n3\n4\ndone\n");
    }

    #[test]
    fn supports_for_loops() {
        let source = r#"
for i in 0..5 {
  print i
}
let total = 0
for i in 1..10 {
  if i > 4 { break }
  set total = total + i
}
print total
for i in 0..6 {
  if i % 2 == 0 { continue }
  print i
}
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "0\n1\n2\n3\n4\n10\n1\n3\n5\n"
        );
    }

    #[test]
    fn rejects_for_loop_with_bad_range() {
        let mut output = Vec::new();
        let error = run("for i in \"a\"..5 { print i }", &mut output).unwrap_err();
        assert!(error.message.contains("number"));
    }

    #[test]
    fn supports_math_helpers_pow_clamp_sqrt() {
        let mut output = Vec::new();

        run(
            r#"
print pow(2, 10)
print clamp(5, 0, 3)
print sqrt(16)
"#,
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "1024\n3\n4\n");
    }

    #[test]
    fn supports_text_helpers_index_repeat_sub() {
        let mut output = Vec::new();

        run(
            r#"
print index("banana", "na")
print index("banana", "zz")
print repeat("ab", 3)
print sub("hello", 1, 3)
"#,
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "2\n-1\nababab\nell\n");
    }

    #[test]
    fn rejects_break_and_continue_outside_a_loop() {
        let error = check("break").unwrap_err();
        assert!(error.message.contains("only allowed inside a loop"));

        let error = check("continue").unwrap_err();
        assert!(error.message.contains("only allowed inside a loop"));

        let error = check("if true {\n  break\n}").unwrap_err();
        assert!(error.message.contains("only allowed inside a loop"));
    }

    #[test]
    fn keeps_outer_scopes_intact_after_continue() {
        let source = r#"
let total = 0
let i = 0
while i < 3 {
  set i = i + 1
  if true {
    set total = total + 10
    continue
  }
}
print total
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "30\n");
    }

    #[test]
    fn variables_declared_in_blocks_do_not_escape() {
        let error = check("if true {\n let local = 1\n}\nprint local").unwrap_err();
        assert_eq!(error.line, 4);
    }

    #[test]
    fn reports_runtime_type_and_execution_limit_errors() {
        let mut output = Vec::new();
        let error = run("print 1 / 0", &mut output).unwrap_err();
        assert!(error.message.contains("division by zero"));

        let program = super::compile("while true {\n}\n").unwrap();
        let mut runtime = super::Runtime::new(4);
        let error = runtime.execute(&program, &[], &mut output).unwrap_err();
        assert!(error.message.contains("execution limit"));
    }

    #[test]
    fn rejects_a_range_that_cannot_finish() {
        let mut output = Vec::new();

        let error = run("for i in 0..2000000 {\n}\n", &mut output).unwrap_err();
        assert!(
            error.message.contains("range is too large"),
            "{}",
            error.message
        );

        let mut output = Vec::new();
        run("for i in 0..3 {\n  print i\n}\n", &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "0\n1\n2\n");
    }

    #[test]
    fn reports_syntax_errors_at_the_source_line() {
        let error = check("# heading\n\nprint \"unterminated").unwrap_err();

        assert_eq!(error, Error::at(3, 7, "unterminated string"));
    }

    #[test]
    fn supports_else_if_chains() {
        let source = r#"
let n = 2
if n == 1 {
  print "one"
} else if n == 2 {
  print "two"
} else if n == 3 {
  print "three"
} else {
  print "many"
}
if n == 1 {
  print "first"
} else if n > 1 {
  print "bigger"
}
"#;
        let mut output = Vec::new();

        run(source, &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "two\nbigger\n");
    }

    #[test]
    fn reports_the_current_platform_and_paths() {
        let mut output = Vec::new();

        run(
            "print os()\nprint sep()\nprint len(home()) > 0\nprint len(cwd()) > 0",
            &mut output,
        )
        .unwrap();

        let text = String::from_utf8(output).unwrap();
        let mut lines = text.lines();
        assert!(matches!(
            lines.next().unwrap(),
            "windows" | "macos" | "linux" | "android" | "unknown"
        ));
        assert!(matches!(lines.next().unwrap(), "/" | "\\"));
        assert_eq!(lines.next().unwrap(), "true");
        assert_eq!(lines.next().unwrap(), "true");
    }

    #[test]
    fn ignores_a_utf8_byte_order_mark() {
        let mut output = Vec::new();

        run("\u{feff}print \"ready\"", &mut output).unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "ready\n");
    }

    #[test]
    fn rejects_out_of_range_text_helpers_without_panicking() {
        let mut output = Vec::new();

        let error = run(
            "print sub(\"hi\", 10000000000000000000, 10000000000000000000)",
            &mut output,
        )
        .unwrap_err();
        assert!(error.message.contains("outside the text"));

        let error = run("print repeat(\"x\", 1000000000000000000)", &mut output).unwrap_err();
        assert!(error.message.contains("too large"));

        let error = run("print [1, 2][-1]", &mut output).unwrap_err();
        assert!(error.message.contains("non-negative integer"));
        assert!(!error.message.contains("`arg`"));
    }

    #[test]
    fn rejects_integer_helpers_out_of_range() {
        let mut output = Vec::new();

        let error = run("print lcm(9007199254740992, 9007199254740991)", &mut output).unwrap_err();
        assert!(error.message.contains("outside the supported range"));

        let error = run("print gcd(9223372036854775808, 2)", &mut output).unwrap_err();
        assert!(error.message.contains("outside the supported range"));

        run("print gcd(12, 18)\nprint lcm(4, 6)", &mut output).unwrap();
    }

    #[test]
    fn rejects_misplaced_control_flow() {
        let error = check("return 1").unwrap_err();
        assert!(error.message.contains("only allowed inside a function"));

        let error = check("while true {\n  fn f() {\n    break\n  }\n}").unwrap_err();
        assert!(error.message.contains("only allowed inside a loop"));

        let error = check("fn f() {\n  continue\n}").unwrap_err();
        assert!(error.message.contains("only allowed inside a loop"));

        let source = "while true {\n  fn f() {\n    return 1\n  }\n  break\n}\n";
        check(source).unwrap();
    }

    #[test]
    fn lets_user_functions_replace_builtin_names() {
        let mut output = Vec::new();

        run(
            "fn len(a, b) { return a + b }\nprint len(1, 2)",
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "3\n");
    }

    #[test]
    fn rejects_excessive_expression_nesting_without_panicking() {
        let unary = format!("print {}true", "!".repeat(129));
        let error = check(&unary).unwrap_err();
        assert!(error.message.contains("expression nesting limit"));
    }

    #[test]
    fn accepts_a_long_flat_chain() {
        // `1 + 1 + ...` is a chain, not nesting: the terms sit side by side and
        // the old limit of 128 refused it for no good reason.
        let source = format!("print {}", vec!["1"; 300].join(" + "));
        check(&source).unwrap();
        let mut output = Vec::new();
        run(&source, &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "300\n");
    }

    #[test]
    fn refuses_an_absurdly_long_chain_with_a_clear_error() {
        let source = format!("print {}", vec!["1"; 5000].join(" + "));
        let error = check(&source).unwrap_err();
        assert!(error.message.contains("expression nesting limit"));
    }

    #[test]
    fn error_text_shows_the_column_when_it_is_known() {
        let error = Error::new(3, "bad input");
        assert_eq!(error.to_string(), "line 3: bad input");
        let error = Error::at(3, 5, "bad input");
        assert_eq!(error.to_string(), "line 3, column 5: bad input");
    }

    #[test]
    fn shows_error_and_value_text() {
        let value = Value::List(vec![
            Value::Number(1.0),
            Value::String("a".to_owned()),
            Value::Boolean(true),
        ]);
        assert_eq!(value.to_string(), "[1, a, true]");
    }

    #[test]
    fn exposes_the_default_execution_limit() {
        assert_eq!(DEFAULT_EXECUTION_LIMIT, 1_000_000);
    }

    #[test]
    fn accepts_empty_programs() {
        check("").unwrap();
        let mut output = Vec::new();

        run("", &mut output).unwrap();

        assert!(output.is_empty());
    }

    #[test]
    fn runs_a_program_twice_on_the_same_runtime() {
        let program = super::compile("let x = 1\nprint x\n").unwrap();
        let mut runtime = Runtime::new(10);
        let mut first = Vec::new();
        let mut second = Vec::new();

        runtime.execute(&program, &[], &mut first).unwrap();
        runtime.execute(&program, &[], &mut second).unwrap();

        assert_eq!(String::from_utf8(first).unwrap(), "1\n");
        assert_eq!(String::from_utf8(second).unwrap(), "1\n");
    }

    #[test]
    fn reads_environment_variables() {
        let mut output = Vec::new();

        run(
            "print env(\"OPENWORK_TEST_MISSING_VARIABLE\") == \"\"",
            &mut output,
        )
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), "true\n");
    }

    fn countdown(depth: usize) -> String {
        format!(
            "fn down(n) {{\n  if n == 0 {{ return 0 }}\n  return down(n - 1)\n}}\nprint down({depth})"
        )
    }

    // These run on the test thread on purpose, with no large-stack helper:
    // a debug build used to overflow a normal stack well below the limit
    // and crash the process instead of reporting the error. `execute` now
    // provides the large stack itself.
    #[test]
    fn supports_deep_recursion_below_the_limit() {
        assert_eq!(run_output(&countdown(200)), "0\n");
        // The limit is 384 calls, and `down(383)` makes exactly 384.
        assert_eq!(run_output(&countdown(383)), "0\n");
    }

    #[test]
    fn reports_one_call_past_the_limit_without_a_stack_crash() {
        let error = run(&countdown(384), &mut Vec::new()).unwrap_err();
        assert_eq!(error.line, 3);
        assert_eq!(error.message, "function call depth limit exceeded");
    }

    #[test]
    fn runs_open_with_a_host_function() {
        let program = super::compile("print open(\"notes.txt\")").unwrap();
        let mut output = Vec::new();
        let mut runtime = Runtime::new(10).with_opener(|_| true);
        runtime.execute(&program, &[], &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "true\n");

        let mut output = Vec::new();
        let mut runtime = Runtime::new(10).with_opener(|path| path == "notes.txt");
        runtime.execute(&program, &[], &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "true\n");
    }

    #[test]
    fn rejects_a_non_text_path_for_open() {
        assert_eq!(
            error_of("print open(1)").message,
            "`open` expects a string argument"
        );
    }

    struct BrokenReader;

    impl std::io::Read for BrokenReader {
        fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("input closed"))
        }
    }

    impl std::io::BufRead for BrokenReader {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            Err(std::io::Error::other("input closed"))
        }

        fn consume(&mut self, _count: usize) {}
    }

    struct BrokenWriter;

    impl std::io::Write for BrokenWriter {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("output closed"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn reports_a_closed_input_reader() {
        let program = super::compile("print input()").unwrap();
        let mut runtime = Runtime::new(10).with_input(Box::new(BrokenReader));
        let error = runtime.execute(&program, &[], &mut Vec::new()).unwrap_err();
        assert_eq!(error.line, 1);
        assert_eq!(error.message, "could not read input: input closed");
    }

    #[test]
    fn reports_a_print_that_cannot_be_written() {
        let program = super::compile("print 1").unwrap();
        let mut runtime = Runtime::new(10);
        let error = runtime
            .execute(&program, &[], &mut BrokenWriter)
            .unwrap_err();
        assert_eq!(error.line, 1);
        assert_eq!(error.message, "could not write output: output closed");
    }

    #[test]
    fn reports_a_set_to_an_undefined_variable() {
        assert_eq!(error_of("set x = 1").message, "variable `x` is not defined");
    }

    #[test]
    fn reports_an_undefined_variable_in_an_expression() {
        assert_eq!(error_of("print x").message, "variable `x` is not defined");
    }

    #[test]
    fn short_circuits_and_without_evaluating_the_right_side() {
        assert_eq!(run_output("print (false and (1 / 0 == 1))"), "false\n");
    }

    #[test]
    fn short_circuits_or_without_evaluating_the_right_side() {
        assert_eq!(run_output("print (true or (1 / 0 == 1))"), "true\n");
    }

    #[test]
    fn returns_zero_from_a_bare_return() {
        let source = "fn f() {\n  return\n}\nprint f()\n";
        assert_eq!(run_output(source), "0\n");
    }

    #[test]
    fn returns_zero_from_a_function_without_return() {
        let source = "fn f() {\n  print 1\n}\nprint f()\n";
        assert_eq!(run_output(source), "1\n0\n");
    }

    #[test]
    fn propagates_a_return_from_a_while_loop() {
        let source = "fn f() {\n  let i = 0\n  while i < 3 {\n    set i = i + 1\n    if i == 2 { return i }\n  }\n  return 0\n}\nprint f()\n";
        assert_eq!(run_output(source), "2\n");
    }

    #[test]
    fn propagates_a_return_from_a_for_loop() {
        let source = "fn f() {\n  for i in 1..4 {\n    if i == 2 { return i }\n  }\n  return 0\n}\nprint f()\n";
        assert_eq!(run_output(source), "2\n");
    }

    #[test]
    fn reports_type_errors_for_builtins() {
        assert_eq!(
            error_of("print len(42)").message,
            "`len` expects a string, list, or map argument"
        );
        assert_eq!(
            error_of("print (1 + \"a\")").message,
            "`+` expects two numbers or two strings"
        );
        assert_eq!(error_of("print foo()").message, "unknown function `foo`");
    }

    #[test]
    fn evaluates_non_short_circuit_boolean_operators() {
        assert_eq!(run_output("print (true and (1 == 1))"), "true\n");
        assert_eq!(run_output("print (false or (1 == 1))"), "true\n");
        assert_eq!(run_output("print (1 != 2)"), "true\n");
    }

    #[test]
    fn strips_a_carriage_return_from_input() {
        let program = super::compile("print input()\n").unwrap();
        let mut output = Vec::new();
        let mut runtime =
            super::Runtime::default().with_input(Box::new(std::io::Cursor::new(b"Ada\r\n")));
        runtime.execute(&program, &[], &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "Ada\n");
    }

    #[test]
    fn finds_an_empty_part_at_the_start() {
        assert_eq!(run_output("print index(\"abc\", \"\")"), "0\n");
    }

    #[test]
    fn reads_an_empty_string_from_input_at_eof() {
        // The empty reader is injected on purpose: reading the test
        // runner's real stdin would block the whole suite whenever stdin
        // is open and not at EOF, as it is in a terminal or an IDE.
        let program = super::compile("print input()\n").unwrap();
        let mut output = Vec::new();
        let mut runtime = super::Runtime::default().with_input(Box::new(std::io::Cursor::new(b"")));
        runtime.execute(&program, &[], &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "\n");
    }

    #[test]
    fn reports_numeric_domain_errors_with_the_reason() {
        assert_eq!(
            error_of("print gcd(-5, 10)").message,
            "`gcd` expects non-negative integers"
        );
        assert_eq!(
            error_of("print lcm(4, -6)").message,
            "`lcm` expects non-negative integers"
        );
        assert_eq!(
            error_of("print gcd(1.5, 2)").message,
            "`gcd` expects non-negative integers"
        );
        assert_eq!(
            error_of("print clamp(5, 3, 1)").message,
            "`clamp` minimum is greater than maximum"
        );
        assert_eq!(
            error_of("print sqrt(-1)").message,
            "`sqrt` expects a non-negative number"
        );
        assert_eq!(
            error_of("print pow(0, -1)").message,
            "`pow` cannot raise zero to a negative exponent"
        );
    }

    #[test]
    fn prints_negative_zero_as_zero() {
        let mut output = Vec::new();
        run(
            "print -0\nprint 0 * -1\nprint str(-0)\nprint min(-0, 0)",
            &mut output,
        )
        .unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "0\n0\n0\n0\n");
    }

    #[test]
    fn keeps_whole_numbers_exact_up_to_two_to_the_fifty_third() {
        let mut output = Vec::new();
        run(
            "print 9007199254740992 + 0\nprint 0 - 9007199254740992\nprint 4503599627370496 * 2\nprint 9007199254740992 / 2\nprint 9007199254740992 % 3",
            &mut output,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "9007199254740992\n-9007199254740992\n9007199254740992\n4503599627370496\n2\n"
        );
    }

    #[test]
    fn reports_number_overflow_at_the_extremes() {
        let large = "9".repeat(308);
        let mut output = Vec::new();
        run(&format!("print {large} * 0"), &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "0\n");

        for source in [
            format!("print {large} * 10"),
            format!("print -{large} * 10"),
        ] {
            assert_eq!(
                error_of(&source).message,
                "numeric result is outside the supported range"
            );
        }
    }

    #[test]
    fn rejects_arithmetic_between_wrong_types() {
        for source in [
            "print \"a\" - 1",
            "print [1] - [2]",
            "print \"a\" * 2",
            "print \"a\" / 2",
            "print 1 % \"2\"",
            "print -\"a\"",
        ] {
            assert_eq!(error_of(source).message, "expected a number", "{source}");
        }
        assert_eq!(error_of("print !1").message, "expected a boolean value");
        assert_eq!(
            error_of("print true < false").message,
            "comparison expects two numbers or two strings"
        );
    }

    #[test]
    fn reports_index_and_argument_errors() {
        assert_eq!(
            error_of("print arg(0)").message,
            "argument index 0 is out of range"
        );
        for source in [
            "print arg(-1)",
            "print arg(1.5)",
            "print \"ab\"[-1]",
            "print \"ab\"[1.5]",
            "print [1][100000000000000000000]",
        ] {
            assert_eq!(
                error_of(source).message,
                "index must be a non-negative integer",
                "{source}"
            );
        }
        assert_eq!(
            error_of("print \"ab\"[2]").message,
            "string index 2 is out of range"
        );
        assert_eq!(
            error_of("print [1][5]").message,
            "list index 5 is out of range"
        );
        assert_eq!(
            error_of("print 1[0]").message,
            "expected a list, map, or string"
        );
    }

    #[test]
    fn reports_function_arity_errors_at_the_call_line() {
        let error = error_of("fn f(a) { return a }\nprint f()");
        assert_eq!(error.line, 2);
        assert_eq!(error.message, "function `f` expects 1 argument");

        let error = error_of("fn f(a) { return a }\nprint f(1, 2)");
        assert_eq!(error.line, 2);
        assert_eq!(error.message, "function `f` expects 1 argument");
    }

    #[test]
    fn supports_default_parameter_values() {
        assert_eq!(
            run_output("fn f(a, b = 10) { return a + b }\nprint f(5)\n"),
            "15\n"
        );
        assert_eq!(
            run_output("fn f(a, b = 10) { return a + b }\nprint f(5, 3)\n"),
            "8\n"
        );
    }

    #[test]
    fn default_parameter_is_evaluated_per_call() {
        assert_eq!(
            run_output(
                "let x = 5\nfn f(a, b = x + 1) { return a + b }\nset x = 100\nprint f(1)\nprint f(1)\n"
            ),
            "102\n102\n"
        );
    }

    #[test]
    fn validates_default_parameter_values() {
        // A default value is checked like any other expression, so a bad call
        // inside it fails before the program runs and cannot panic.
        let error = check("fn f(a = len()) { return a }").unwrap_err();
        assert!(error.message.contains("expects 1 argument"), "{}", error);

        let error = check("fn f(a = missing) { return a }").unwrap_err();
        assert!(error.message.contains("not defined"), "{}", error);

        assert!(check("fn f(a = 1) { return a }").is_ok());
        assert!(check("fn f(a, b = a + 1) { return b }").is_ok());
    }

    #[test]
    fn default_parameter_can_use_an_earlier_parameter() {
        assert_eq!(
            run_output("fn f(a, b = a * 2) { return a + b }\nprint f(3)\n"),
            "9\n"
        );
    }

    #[test]
    fn reports_missing_required_parameter() {
        let error = error_of("fn f(a, b = 10) { return a + b }\nprint f()");
        assert_eq!(error.line, 2);
        assert_eq!(error.message, "function `f` is missing argument `a`");
    }

    #[test]
    fn rejects_default_before_required_parameter() {
        let error = check("fn f(a = 1, b) { return a + b }").unwrap_err();
        assert!(error.message.contains("without a default cannot follow"));
    }

    #[test]
    fn reports_too_many_arguments_with_default_params() {
        let error = error_of("fn f(a, b = 10) { return a + b }\nprint f(1, 2, 3)");
        assert_eq!(error.line, 2);
        assert_eq!(error.message, "function `f` expects at most 2 arguments");
    }

    #[test]
    fn try_catches_runtime_error() {
        assert_eq!(
            run_output("try { print 1 / 0 } catch e { print \"caught: \" + e }\n"),
            "caught: division by zero\n"
        );
    }

    #[test]
    fn try_skips_catch_on_success() {
        assert_eq!(
            run_output("try { print \"ok\" } catch e { print \"should not run\" }\n"),
            "ok\n"
        );
    }

    #[test]
    fn try_catches_error_from_called_function() {
        assert_eq!(
            run_output(
                "fn f() { return 1 / 0 }\ntry { print f() } catch e { print \"caught: \" + e }\n"
            ),
            "caught: division by zero\n"
        );
    }

    #[test]
    fn nested_try_propagates_to_outer() {
        assert_eq!(
            run_output("try { try { print 1 / 0 } catch e { print \"inner: \" + e; print 1 / 0 } } catch e { print \"outer: \" + e }\n"),
            "inner: division by zero\nouter: division by zero\n"
        );
    }

    #[test]
    fn error_in_catch_stops_program() {
        let mut output = Vec::new();
        assert!(run("try { print 1 / 0 } catch e { print 1 / 0 }\n", &mut output).is_err());
    }

    #[test]
    fn try_catch_message_for_num_and_index() {
        assert_eq!(
            run_output("try { print num(\"abc\") } catch e { print e }\n"),
            "`num` cannot read `abc` as a number\n"
        );
        assert_eq!(
            run_output("try { print [1, 2][5] } catch e { print e }\n"),
            "list index 5 is out of range\n"
        );
        let out = run_output("try { print read(\"nope.txt\") } catch e { print e }\n");
        assert!(out.contains("`read` cannot read `nope.txt`"));
    }

    #[test]
    fn try_catch_returns_value_from_branch() {
        assert_eq!(
            run_output("fn f() { try { return 10 } catch e { return 20 } }\nprint f()\n"),
            "10\n"
        );
        assert_eq!(
            run_output("fn f() { try { print 1 / 0 } catch e { return 20 } }\nprint f()\n"),
            "20\n"
        );
    }

    #[test]
    fn try_without_catch_is_syntax_error() {
        assert!(check("try { print 1 }").is_err());
    }

    #[test]
    fn catch_without_try_is_syntax_error() {
        assert!(check("catch e { print e }").is_err());
    }

    #[test]
    fn catch_without_try_message() {
        let error = check("catch e { print e }").unwrap_err();
        assert!(error.message.contains("must follow a `try"));
    }

    #[test]
    fn try_without_catch_message() {
        let error = check("try { print 1 }").unwrap_err();
        assert!(error.message.contains("missing `catch` block"));
    }

    #[test]
    fn reports_runtime_and_syntax_errors_with_correct_lines() {
        assert_eq!(error_of("print 1\nprint 1 / 0").line, 2);
        assert_eq!(error_of("print 1\nprint num(\"abc\")").line, 2);
        assert_eq!(error_of("print 1\nprint [1, 2][5]").line, 2);
        assert_eq!(error_of("print 1\nprint read(\"nope.txt\")").line, 2);
        assert_eq!(error_of("print 1\nprint x").line, 2);
        assert_eq!(error_of("print 1\nprint (1 + 2").line, 2);
        assert_eq!(error_of("print 1\nfor i in 1..3 print i").line, 2);
        assert_eq!(
            error_of("fn f(a) { return a }\nprint 1\nprint f(1, 2)").line,
            3
        );
    }

    #[test]
    fn rejects_bad_builtin_arguments_with_clear_messages() {
        assert_eq!(
            error_of("print append(1, 2)").message,
            "`append` expects a list as its first argument"
        );
        assert_eq!(
            error_of("print repeat(\"x\", -1)").message,
            "`repeat` count must be a non-negative integer"
        );
        assert_eq!(
            error_of("print sub(\"abc\", 1, 1.5)").message,
            "`sub` start and length must be non-negative integers"
        );
        assert_eq!(
            error_of("print num(\"inf\")").message,
            "`num` cannot read `inf` as a number"
        );
        assert_eq!(
            error_of("print upper(1)").message,
            "`upper` expects a string argument"
        );
        assert_eq!(
            error_of("print abs(\"1\")").message,
            "`abs` expects a number argument"
        );
    }

    #[test]
    fn reports_division_and_remainder_by_zero() {
        for source in ["print 1 / 0", "print 1 % 0", "print 1 / -0", "print 0 / 0"] {
            assert_eq!(error_of(source).message, "division by zero", "{source}");
        }
    }

    #[test]
    fn compares_strings_and_mixed_values() {
        let mut output = Vec::new();
        run(
            "print \"a\" < \"b\"\nprint \"b\" >= \"b\"\nprint \"10\" < \"9\"\nprint 1 == \"1\"\nprint [1, [2]] == [1, [2]]\nprint [1] == \"1\"",
            &mut output,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "true\ntrue\ntrue\nfalse\ntrue\nfalse\n"
        );
    }

    #[test]
    fn reports_lexer_errors_through_check() {
        assert_eq!(
            check("print 1 @ 2").unwrap_err().message,
            "unexpected character `@`"
        );
        assert_eq!(
            check("print \"a\\q\"").unwrap_err().message,
            "unsupported string escape"
        );
        assert_eq!(
            check("print \"a\n\"").unwrap_err().message,
            "string cannot contain a raw newline"
        );
    }

    fn error_of(source: &str) -> Error {
        let mut output = Vec::new();
        run(source, &mut output).unwrap_err()
    }

    #[test]
    fn contains_and_index_work_on_lists() {
        assert_eq!(run_output("print contains([1, 2, 3], 2)\n"), "true\n");
        assert_eq!(run_output("print contains([1, 2, 3], 9)\n"), "false\n");
        assert_eq!(run_output("print index([1, 2, 3], 2)\n"), "1\n");
        assert_eq!(run_output("print index([1, 2, 3], 9)\n"), "-1\n");
        assert_eq!(run_output("print index([], 1)\n"), "-1\n");
    }

    #[test]
    fn contains_and_index_compare_nested_lists_by_value() {
        assert_eq!(
            run_output("print contains([[1, 2], [3]], [1, 2])\n"),
            "true\n"
        );
        assert_eq!(run_output("print index([[1, 2], [3]], [3])\n"), "1\n");
    }

    #[test]
    fn contains_and_index_reject_wrong_types() {
        let mut output = Vec::new();
        assert!(run("print contains(1, 2)\n", &mut output).is_err());
        let mut output = Vec::new();
        assert!(run("print index(1, 2)\n", &mut output).is_err());
    }

    fn run_output(source: &str) -> String {
        let mut output = Vec::new();
        run(source, &mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn input_prompt_does_not_pollute_stdout() {
        let program = super::compile("let x = input(\"prompt: \")\n").unwrap();
        let mut output = Vec::new();
        let mut runtime =
            super::Runtime::default().with_input(Box::new(std::io::Cursor::new(b"Ada\n")));
        runtime.execute(&program, &[], &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "");
    }

    #[test]
    fn join_strings() {
        let source = r#"print join(["a", "b", "c"], ",")"#;
        assert_eq!(run_output(source), "a,b,c\n");
    }

    #[test]
    fn join_numbers() {
        let source = r#"print join([1, 2, 3], "-")"#;
        assert_eq!(run_output(source), "1-2-3\n");
    }

    #[test]
    fn join_empty() {
        let source = r#"print join([], ",")"#;
        assert_eq!(run_output(source), "\n");
    }

    #[test]
    fn join_single() {
        let source = r#"print join(["only"], ",")"#;
        assert_eq!(run_output(source), "only\n");
    }

    #[test]
    fn split_normal() {
        let source = r#"print split("a,b,c", ",")"#;
        assert_eq!(run_output(source), "[a, b, c]\n");
    }

    #[test]
    fn split_no_separator_splits_on_whitespace() {
        let source = r#"print split("a  b\tc")"#;
        assert_eq!(run_output(source), "[a, b, c]\n");
    }

    #[test]
    fn split_empty_string() {
        let source = r#"print split("")"#;
        assert_eq!(run_output(source), "[]\n");
    }

    #[test]
    fn split_repeated_separator() {
        let source = r#"print split("a,,b", ",")"#;
        assert_eq!(run_output(source), "[a, , b]\n");
    }

    #[test]
    fn split_empty_separator_errors() {
        let source = r#"print split("abc", "")"#;
        let error = error_of(source);
        assert!(error.message.contains("separator"));
    }

    #[test]
    fn for_over_number_list() {
        let source = r#"
let total = 0
for x in [1, 2, 3, 4] {
  set total = total + x
}
print total
"#;
        assert_eq!(run_output(source), "10\n");
    }

    #[test]
    fn for_over_string_list() {
        let source = r#"
for x in ["a", "b", "c"] {
  print x
}
"#;
        assert_eq!(run_output(source), "a\nb\nc\n");
    }

    #[test]
    fn for_over_empty_list_does_not_run() {
        let source = r#"
let count = 0
for x in [] {
  set count = count + 1
}
print count
"#;
        assert_eq!(run_output(source), "0\n");
    }

    #[test]
    fn for_over_nested_list() {
        let source = r#"
for row in [[1, 2], [3, 4]] {
  print row[0] + row[1]
}
"#;
        assert_eq!(run_output(source), "3\n7\n");
    }

    #[test]
    fn for_loop_variable_can_be_reassigned() {
        let source = r#"
let sum = 0
for x in [1, 2, 3] {
  set x = x * 2
  set sum = sum + x
}
print sum
"#;
        assert_eq!(run_output(source), "12\n");
    }

    #[test]
    fn read_returns_file_contents() {
        let path = std::env::temp_dir().join("openwork-read-normal.txt");
        std::fs::write(&path, "hello\nworld").unwrap();
        let source = format!(
            "print read(\"{}\")",
            path.display().to_string().replace("\\", "/")
        );
        assert_eq!(run_output(&source), "hello\nworld\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_returns_empty_file() {
        let path = std::env::temp_dir().join("openwork-read-empty.txt");
        std::fs::write(&path, "").unwrap();
        let source = format!(
            "print read(\"{}\")",
            path.display().to_string().replace("\\", "/")
        );
        assert_eq!(run_output(&source), "\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_missing_file_errors() {
        let path = std::env::temp_dir().join("openwork-read-missing.txt");
        let _ = std::fs::remove_file(&path);
        let source = format!(
            "print read(\"{}\")",
            path.display().to_string().replace("\\", "/")
        );
        let error = error_of(&source);
        assert!(error.message.contains("cannot read"));
        assert!(error
            .message
            .contains(&path.display().to_string().replace("\\", "/")));
    }

    #[test]
    fn read_directory_errors() {
        let path = std::env::temp_dir().join("openwork-read-dir");
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        let source = format!(
            "print read(\"{}\")",
            path.display().to_string().replace("\\", "/")
        );
        let error = error_of(&source);
        assert!(error.message.contains("cannot read"));
        let _ = std::fs::remove_dir_all(&path);
    }

    /// The ```ow blocks of a document, in order.
    fn ow_blocks(text: &str) -> Vec<String> {
        let mut blocks: Vec<String> = Vec::new();
        let mut in_block = false;
        let mut current = String::new();
        let mut lang = String::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("```") {
                if !in_block {
                    lang = rest.trim().to_owned();
                    in_block = true;
                    current.clear();
                } else {
                    if lang == "ow" {
                        blocks.push(current.clone());
                    }
                    in_block = false;
                }
            } else if in_block {
                current.push_str(line);
                current.push('\n');
            }
        }
        blocks
    }

    /// Every ```ow block in README.md, CHANGELOG.md and docs/*.md must compile
    /// and run. A document that drifts away from the language turns CI red.
    #[test]
    fn doc_examples_compile_and_run() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let mut files = vec![format!("{root}/README.md"), format!("{root}/CHANGELOG.md")];
        let mut docs: Vec<std::path::PathBuf> = std::fs::read_dir(format!("{root}/docs"))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
            .collect();
        docs.sort();
        files.extend(docs.iter().map(|path| path.display().to_string()));

        let mut total = 0;
        for file in &files {
            let text =
                std::fs::read_to_string(file).unwrap_or_else(|e| panic!("cannot read {file}: {e}"));
            for (index, block) in ow_blocks(&text).iter().enumerate() {
                total += 1;
                let program = super::compile(block).unwrap_or_else(|e| {
                    panic!("{file}: example {index} does not compile: {e}\n---\n{block}")
                });
                let mut output = Vec::new();
                // An empty input reader, never the test runner's stdin: a
                // document example that calls `input()` must not block the
                // suite waiting for a line nobody will type.
                // A throwaway data folder and one declared argument,
                // so data/argument examples run without touching real
                // app data.
                let data_dir = std::env::temp_dir()
                    .join(format!("openwork-doc-examples-{}", std::process::id()));
                super::Runtime::default()
                    .with_input(Box::new(std::io::Cursor::new(b"")))
                    .with_data_dir(data_dir)
                    .with_typed_args([("count".to_owned(), super::Value::Number(3.0))])
                    .execute(&program, &[], &mut output)
                    .unwrap_or_else(|e| {
                        panic!("{file}: example {index} does not run: {e}\n---\n{block}")
                    });
            }
        }
        assert!(
            total >= 17,
            "only {total} ow examples found in the documents"
        );
    }

    #[test]
    fn interp_variable_and_number() {
        assert_eq!(
            run_output(
                "let name = \"Ada\"\nprint \"good morning ${name}, you have ${1 + 2} messages\"\n"
            ),
            "good morning Ada, you have 3 messages\n"
        );
    }

    #[test]
    fn interp_function() {
        assert_eq!(run_output("print \"x ${upper(\"hi\")} y\"\n"), "x HI y\n");
    }

    #[test]
    fn interp_two() {
        assert_eq!(run_output("print \"${1} and ${2}\"\n"), "1 and 2\n");
    }

    #[test]
    fn interp_literal_dollar() {
        assert_eq!(run_output("print \"cost $5\"\n"), "cost $5\n");
    }

    #[test]
    fn interp_escaped_brace() {
        assert_eq!(run_output("print \"a \\${b} c\"\n"), "a ${b} c\n");
    }

    #[test]
    fn interp_empty_is_error() {
        assert!(run("print \"x ${} y\"\n", &mut Vec::new()).is_err());
    }

    #[test]
    fn interp_no_change_without_brace() {
        assert_eq!(run_output("print \"no interp here\"\n"), "no interp here\n");
    }

    #[test]
    fn interp_in_catch() {
        let source = "try { print num(\"x\") } catch e { print \"err: ${e}\" }\n";
        assert!(run_output(source).contains("err:"));
    }

    #[test]
    fn maps_hold_values_in_insertion_order() {
        let source = r#"
let person = {"name": "Ada", "age": 41, "tags": ["math", "code"], "address": {"city": "Turin"}}
print person["name"]
print person["age"] + 1
print person["tags"][1]
print person["address"]["city"]
print keys(person)
print values(person)
print len(person)
print has(person, "age")
print contains(person, "missing")
for key in person { print key }
print person
print {}
print len({})
"#;
        assert_eq!(
            run_output(source),
            "Ada\n42\ncode\nTurin\n[name, age, tags, address]\n[Ada, 41, [math, code], {\"city\": Turin}]\n4\ntrue\nfalse\nname\nage\ntags\naddress\n{\"name\": Ada, \"age\": 41, \"tags\": [math, code], \"address\": {\"city\": Turin}}\n{}\n0\n"
        );
    }

    #[test]
    fn put_remove_and_merge_return_new_maps() {
        let source = r#"
let base = {"a": 1, "b": 2}
let grown = put(base, "c", 3)
let updated = put(grown, "a", 10)
print base
print grown
print updated
print keys(updated)
print remove(updated, "b")
print remove(updated, "missing")
print merge({"a": 1, "b": 2}, {"b": 20, "c": 30})
print {"a": 1, "b": 2} == {"b": 2, "a": 1}
print {"a": 1} == {"a": 2}
print {"a": 1} != [1]
let dup = {"a": 1, "b": 2, "a": 3}
print dup
print keys(dup)
"#;
        assert_eq!(
            run_output(source),
            "{\"a\": 1, \"b\": 2}\n{\"a\": 1, \"b\": 2, \"c\": 3}\n{\"a\": 10, \"b\": 2, \"c\": 3}\n[a, b, c]\n{\"a\": 10, \"c\": 3}\n{\"a\": 10, \"b\": 2, \"c\": 3}\n{\"a\": 1, \"b\": 20, \"c\": 30}\ntrue\nfalse\ntrue\n{\"a\": 3, \"b\": 2}\n[a, b]\n"
        );
    }

    #[test]
    fn map_errors_are_clear() {
        assert_eq!(
            error_of("let m = {\"a\": 1}\nprint m[\"b\"]\n").message,
            "map has no key `b`"
        );
        assert_eq!(
            error_of("let m = {\"a\": 1}\nprint m[0]\n").message,
            "map index must be a string key"
        );
        assert!(error_of("print put([1], \"a\", 2)\n")
            .message
            .contains("expects a map"));
        assert!(error_of("print keys(42)\n")
            .message
            .contains("expects a map"));
        assert!(error_of("let m = {a: 1}\n")
            .message
            .contains("map keys must be strings"));
        assert!(error_of("let m = {\"a\" 1}\n")
            .message
            .contains("expected `:`"));
        // A missing key can be caught like any other runtime error.
        assert_eq!(
            run_output("try { print {\"a\": 1}[\"b\"] } catch e { print e }\n"),
            "map has no key `b`\n"
        );
    }

    #[test]
    fn null_is_a_value() {
        let source = r#"
print null
print null == null
print null == 0
print null != false
print [1, null, "x"]
print {"a": null}
print "value: ${null}"
"#;
        assert_eq!(
            run_output(source),
            "null\ntrue\nfalse\ntrue\n[1, null, x]\n{\"a\": null}\nvalue: null\n"
        );
        assert!(error_of("print null + 1\n").message.contains("expects"));
        assert!(error_of("if null { print 1 }\n")
            .message
            .contains("boolean"));
    }

    #[test]
    fn json_round_trips() {
        let source = r#"
let data = json_parse("{\"name\": \"Ada\", \"scores\": [10, 2.5, -3], \"ok\": true, \"note\": null}")
print data["name"]
print data["scores"][1]
print data["ok"]
print data["note"]
print json_stringify(data)
print json_stringify({"a": [1, 2], "b": {"c": "x\ny\"z\\"}})
print json_stringify([1, "two", true, null], true)
print json_parse(json_stringify(data)) == data
print json_parse("  [ 1 , 2 ]  ")
print json_parse("\"a\\u00e9\\ud83d\\ude42\"")
print json_parse("1e3") + json_parse("-0.5")
print json_parse("{\"a\": 1, \"a\": 2}")
"#;
        assert_eq!(
            run_output(source),
            "Ada\n2.5\ntrue\nnull\n{\"name\":\"Ada\",\"scores\":[10,2.5,-3],\"ok\":true,\"note\":null}\n{\"a\":[1,2],\"b\":{\"c\":\"x\\ny\\\"z\\\\\"}}\n[\n  1,\n  \"two\",\n  true,\n  null\n]\ntrue\n[1, 2]\naé🙂\n999.5\n{\"a\": 2}\n"
        );
    }

    #[test]
    fn json_errors_carry_a_position() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\":}",
            "{a: 1}",
            "'single'",
            "01",
            "1.",
            "tru",
            "\"unterminated",
            "\"bad \\q escape\"",
            "\"\\ud800 lone\"",
            "\"\\udc00 lone\"",
            "[1] extra",
            "1e999",
        ] {
            let source = format!("print json_parse({bad:?})\n");
            let error = error_of(&source);
            assert!(
                error.message.contains("json_parse"),
                "input {bad:?} gave: {}",
                error.message
            );
        }
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(error_of(&format!("print json_parse({deep:?})\n"))
            .message
            .contains("nested too deeply"));
        assert!(error_of("print json_stringify(1, \"yes\")\n")
            .message
            .contains("true or false"));
        // JSON errors are catchable.
        assert!(
            run_output("try { print json_parse(\"nope\") } catch e { print e }\n")
                .contains("json_parse")
        );
    }

    #[test]
    fn csv_round_trips_with_headers_and_delimiters() {
        let source = r#"
let rows = csv_parse("name;age\nAda;41\n\"Bo, Jr.\";7\n", {"delimiter": ";", "headers": true})
print rows[0]["name"]
print rows[1]["name"]
print num(rows[1]["age"]) + 1
print csv_stringify(rows)
print csv_parse(csv_stringify([["a,b", "c"], ["d", "e\"f"]]))[1][1]
print csv_parse("")
print len(csv_parse("a,b\r\n1,2\r\n"))
"#;
        assert_eq!(
            run_output(source),
            "Ada\nBo, Jr.\n8\nname,age\nAda,41\n\"Bo, Jr.\",7\n\ne\"f\n[]\n2\n"
        );
        // A user function may still replace the built-in name.
        assert_eq!(
            run_output("fn csv_parse(text) { return \"shadowed\" }\nprint csv_parse(\"a\")\n"),
            "shadowed\n"
        );
        for bad in [
            "print csv_parse(\"\\\"open\")\n",
            "print csv_parse(\"a\", {\"delimiter\": \";;\"})\n",
            "print csv_parse(\"a\", {\"sep\": \";\"})\n",
            "print csv_stringify([[1], {\"a\": 2}])\n",
            "print csv_stringify([[[1]]])\n",
        ] {
            let error = error_of(bad);
            assert!(
                error.message.contains("csv_"),
                "{bad} gave: {}",
                error.message
            );
        }
    }

    #[test]
    fn write_and_append_text_round_trip_through_read() {
        let dir = std::env::temp_dir().join(format!("openwork-stdlib-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.txt");
        let path_text = path.display().to_string().replace('\\', "/");
        let source = format!(
            "print write(\"{path_text}\", \"hello\")\n\
             print append_text(\"{path_text}\", \" world\\n\")\n\
             print read(\"{path_text}\")\n\
             print write(\"{path_text}\", \"again\")\n\
             print read(\"{path_text}\")\n"
        );
        assert_eq!(run_output(&source), "5\n7\nhello world\n\n5\nagain\n");
        // A missing parent folder is a catchable error, not a new tree.
        let missing = format!("{path_text}-missing-dir/note.txt");
        let caught = run_output(&format!(
            "try {{ print write(\"{missing}\", \"x\") }} catch e {{ print \"caught\" }}\n"
        ));
        assert_eq!(caught, "caught\n");
        assert!(!std::path::Path::new(&missing).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sort_and_reverse_lists() {
        let source = r#"
print sort([3, 1, 2, 1])
print sort(["pear", "apple", "Apple"])
print sort([])
print sort([7])
print reverse([1, 2, 3])
print reverse([])
let xs = [2, 1]
print sort(xs)
print xs
"#;
        assert_eq!(
            run_output(source),
            "[1, 1, 2, 3]\n[Apple, apple, pear]\n[]\n[7]\n[3, 2, 1]\n[]\n[1, 2]\n[2, 1]\n"
        );
        assert!(error_of("print sort([1, \"two\"])\n")
            .message
            .contains("list of numbers or a list of strings"));
        assert!(error_of("print sort([true, false])\n")
            .message
            .contains("list of numbers"));
        assert!(error_of("print reverse(\"abc\")\n")
            .message
            .contains("expects a list"));
    }

    #[test]
    fn random_is_seeded_and_in_range() {
        let program = super::compile(
            "print random_int(1, 6)\nprint random_int(1, 6)\nprint random_int(5, 5)\nlet r = random()\nprint r >= 0 and r < 1\n",
        )
        .unwrap();
        let run_seeded = |seed: u64| {
            let mut output = Vec::new();
            super::Runtime::default()
                .with_random_seed(seed)
                .execute(&program, &[], &mut output)
                .unwrap();
            String::from_utf8(output).unwrap()
        };
        // Same seed, same sequence; the dice stay in range.
        assert_eq!(run_seeded(42), run_seeded(42));
        let lines: Vec<String> = run_seeded(42).lines().map(str::to_owned).collect();
        for line in &lines[..2] {
            let value: i64 = line.parse().unwrap();
            assert!((1..=6).contains(&value), "dice out of range: {value}");
        }
        assert_eq!(lines[2], "5");
        assert_eq!(lines[3], "true");
        // Unseeded values are still in range.
        assert_eq!(
            run_output(
                "let r = random()\nprint r >= 0 and r < 1\nprint random_int(-3, -1) >= -3\n"
            ),
            "true\ntrue\n"
        );
        assert!(error_of("print random_int(6, 1)\n")
            .message
            .contains("greater than maximum"));
        assert!(error_of("print random_int(1.5, 6)\n")
            .message
            .contains("whole-number"));
    }

    #[test]
    fn datetime_formats_utc_dates_and_times() {
        let source = r#"
print format_date(0)
print format_time(0)
print format_date(951782400)
print format_date(1709164800)
print format_time(3661)
print format_date(-86400)
print format_time(-1)
print format_date(253402300799)
print now() > 1700000000
"#;
        assert_eq!(
            run_output(source),
            "1970-01-01\n00:00:00\n2000-02-29\n2024-02-29\n01:01:01\n1969-12-31\n23:59:59\n9999-12-31\ntrue\n"
        );
        assert!(error_of("print format_date(253402300800)\n")
            .message
            .contains("outside the supported range"));
        assert!(error_of("print format_time(\"noon\")\n")
            .message
            .contains("expects a number"));
    }

    #[test]
    fn new_builtins_check_arity_and_can_be_shadowed() {
        assert!(error_of("print put({\"a\": 1}, \"b\")\n")
            .message
            .contains("expects 3 arguments"));
        assert!(error_of("print random(1)\n")
            .message
            .contains("expects 0 arguments"));
        assert!(error_of("print json_stringify()\n")
            .message
            .contains("expects 1 or 2 arguments"));
        // Like every built-in, a user function with the same name wins.
        assert_eq!(
            run_output("fn sort(xs) { return \"mine\" }\nprint sort([2, 1])\n"),
            "mine\n"
        );
    }

    /// A throwaway folder of `.ow` files for the module tests.
    struct Project(std::path::PathBuf);

    impl Project {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "openwork-modules-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            for (relative, source) in files {
                let path = dir.join(relative);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, source).unwrap();
            }
            Self(dir)
        }

        fn run(&self, entry: &str) -> Result<String, Error> {
            let program = super::compile_file(self.0.join(entry))?;
            let mut output = Vec::new();
            super::Runtime::default().execute(&program, &[], &mut output)?;
            Ok(String::from_utf8(output).unwrap())
        }

        fn error(&self, entry: &str) -> Error {
            self.run(entry).unwrap_err()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn modules_import_functions_and_variables() {
        let project = Project::new(
            "basic",
            &[
                (
                    "main.ow",
                    "import \"lib/util.ow\" as util\nprint util.greet(\"Ada\")\nprint util.answer\n",
                ),
                (
                    "lib/util.ow",
                    "let answer = 42\nfn greet(name) { return \"hi \" + name }\n",
                ),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "hi Ada\n42\n");
    }

    #[test]
    fn modules_default_alias_and_nested_parent_paths() {
        let project = Project::new(
            "nested",
            &[
                ("main.ow", "import \"lib/deep/mod.ow\"\nprint mod.value\n"),
                (
                    "lib/deep/mod.ow",
                    "import \"../shared.ow\"\nlet value = shared.base + 1\n",
                ),
                ("lib/shared.ow", "let base = 41\n"),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "42\n");
    }

    #[test]
    fn modules_run_once_in_a_diamond() {
        let project = Project::new(
            "diamond",
            &[
                (
                    "main.ow",
                    "import \"a.ow\"\nimport \"b.ow\"\nimport \"counter.ow\"\nprint counter.count\n",
                ),
                ("a.ow", "import \"counter.ow\"\nprint \"a \" + str(counter.bump())\n"),
                ("b.ow", "import \"counter.ow\"\nprint \"b \" + str(counter.bump())\n"),
                (
                    "counter.ow",
                    "print \"counter starts\"\nlet count = 0\nfn bump() { set count = count + 1\nreturn count }\n",
                ),
            ],
        );
        assert_eq!(
            project.run("main.ow").unwrap(),
            "counter starts\na 1\nb 2\n2\n"
        );
    }

    #[test]
    fn modules_keep_namespaces_apart() {
        let project = Project::new(
            "isolation",
            &[
                (
                    "main.ow",
                    "import \"lib.ow\"\nlet secret = \"main\"\nprint lib.reveal()\nprint secret\nprint lib.secret\n",
                ),
                (
                    "lib.ow",
                    "let secret = \"lib\"\nfn reveal() { return secret }\n",
                ),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "lib\nmain\nlib\n");
    }

    #[test]
    fn modules_do_not_see_caller_locals() {
        let project = Project::new(
            "caller",
            &[
                (
                    "main.ow",
                    "import \"lib.ow\"\nfn run() {\nlet x = \"caller\"\nreturn lib.read()\n}\nprint run()\n",
                ),
                ("lib.ow", "let x = \"lib\"\nfn read() { return x }\n"),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "lib\n");
    }

    #[test]
    fn module_functions_can_shadow_builtins_locally() {
        let project = Project::new(
            "shadow",
            &[
                (
                    "main.ow",
                    "import \"lib.ow\"\nprint lib.len([1])\nprint len([1, 2])\n",
                ),
                ("lib.ow", "fn len(xs) { return 99 }\n"),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "99\n2\n");
    }

    #[test]
    fn import_cycles_show_the_chain() {
        let project = Project::new(
            "cycle",
            &[
                ("main.ow", "import \"a.ow\"\n"),
                ("a.ow", "import \"b.ow\"\n"),
                ("b.ow", "import \"a.ow\"\n"),
            ],
        );
        let error = project.error("main.ow");
        assert!(error.message.contains("import cycle"), "{}", error.message);
        assert!(error.message.contains("a.ow"), "{}", error.message);
        assert!(error.message.contains("b.ow"), "{}", error.message);
        assert!(error.source.unwrap().ends_with("b.ow"));
    }

    #[test]
    fn missing_module_and_bad_paths_are_clear_errors() {
        let project = Project::new("missing", &[("main.ow", "import \"nope.ow\"\nprint 1\n")]);
        let error = project.error("main.ow");
        assert!(
            error.message.contains("cannot find module"),
            "{}",
            error.message
        );
        assert_eq!(error.line, 1);

        for (source, expected) in [
            ("import \"/etc/passwd.ow\"\n", "must be relative"),
            (
                "import \"lib/util.txt\" as util\n",
                "must name a `.ow` file",
            ),
            ("import \"\"\n", "import path is empty"),
        ] {
            let project = Project::new("badpath", &[("main.ow", source)]);
            let error = project.error("main.ow");
            assert!(
                error.message.contains(expected),
                "{} vs {expected}",
                error.message
            );
        }
    }

    #[test]
    fn import_collisions_are_errors_not_shadowing() {
        for (main, expected) in [
            (
                "import \"lib.ow\"\nlet lib = 1\n",
                "collides with a name defined in this module",
            ),
            (
                "import \"lib.ow\"\nfn lib() { return 1 }\n",
                "collides with a name defined in this module",
            ),
            (
                "import \"lib.ow\" as lib\nimport \"other.ow\" as lib\n",
                "is already used",
            ),
            ("import \"lib.ow\" as len\n", "reserved name"),
        ] {
            let project = Project::new(
                "collision",
                &[
                    ("main.ow", main),
                    ("lib.ow", "let x = 1\n"),
                    ("other.ow", "let y = 2\n"),
                ],
            );
            let error = project.error("main.ow");
            assert!(
                error.message.contains(expected),
                "{} vs {expected}",
                error.message
            );
        }
    }

    #[test]
    fn module_member_errors_are_checked() {
        for (main, expected) in [
            (
                "import \"lib.ow\"\nprint lib.nope\n",
                "has no variable or function",
            ),
            ("import \"lib.ow\"\nprint lib.nope()\n", "has no function"),
            ("import \"lib.ow\"\nprint lib.x()\n", "is a variable"),
            ("import \"lib.ow\"\nprint lib.f\n", "is a function"),
            ("import \"lib.ow\"\nprint lib\n", "is a module, not a value"),
            (
                "import \"lib.ow\"\nprint lib()\n",
                "is a module, not a function",
            ),
            (
                "import \"lib.ow\"\nprint lib.f(1, 2)\n",
                "expects 1 argument",
            ),
        ] {
            let project = Project::new(
                "members",
                &[
                    ("main.ow", main),
                    ("lib.ow", "let x = 1\nfn f(a) { return a }\n"),
                ],
            );
            let error = project.error("main.ow");
            assert!(
                error.message.contains(expected),
                "{} vs {expected}",
                error.message
            );
        }
    }

    #[test]
    fn errors_inside_a_module_name_that_file() {
        let project = Project::new(
            "moduleerror",
            &[
                ("main.ow", "import \"lib.ow\"\nprint lib.boom()\n"),
                ("lib.ow", "fn boom() {\nlet xs = [1]\nreturn xs[5]\n}\n"),
            ],
        );
        let error = project.error("main.ow");
        assert!(
            error.source.as_deref().unwrap().ends_with("lib.ow"),
            "{error}"
        );
        assert_eq!(error.line, 3);
        assert!(format!("{error}").contains("lib.ow: line 3"), "{error}");
    }

    #[test]
    fn syntax_errors_inside_a_module_name_that_file() {
        let project = Project::new(
            "modulesyntax",
            &[("main.ow", "import \"lib.ow\"\n"), ("lib.ow", "let x = \n")],
        );
        let error = project.error("main.ow");
        assert!(
            error.source.as_deref().unwrap().ends_with("lib.ow"),
            "{error}"
        );
    }

    #[test]
    fn member_access_reads_maps_and_locals_shadow_aliases() {
        assert_eq!(
            run_output("let person = {\"name\": \"Ada\"}\nprint person.name\n"),
            "Ada\n"
        );
        assert!(error_of("let person = {}\nprint person.name\n")
            .message
            .contains("map has no key"));
        let project = Project::new(
            "localshadow",
            &[
                (
                    "main.ow",
                    "import \"lib.ow\"\nfn show() {\nlet lib = {\"name\": \"local\"}\nreturn lib.name\n}\nprint show()\nprint lib.name\n",
                ),
                ("lib.ow", "let name = \"module\"\n"),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "local\nmodule\n");
    }

    #[test]
    fn imports_are_top_level_and_hoisted() {
        let project = Project::new(
            "hoisted",
            &[
                (
                    "main.ow",
                    "fn main() { return lib.value }\nimport \"lib.ow\"\nprint main()\n",
                ),
                ("lib.ow", "let value = 7\n"),
            ],
        );
        assert_eq!(project.run("main.ow").unwrap(), "7\n");
        assert!(error_of("if true {\nimport \"lib.ow\"\n}\n")
            .message
            .contains("top level"));
    }

    #[test]
    fn bare_source_imports_point_at_the_file_api() {
        let error = error_of("import \"lib.ow\"\nprint 1\n");
        assert!(error.message.contains("compile_file"), "{}", error.message);
        assert!(error.source.is_none());
    }

    #[test]
    fn import_depth_is_limited() {
        let mut files: Vec<(String, String)> = Vec::new();
        for index in 0..40 {
            files.push((
                format!("m{index}.ow"),
                format!("import \"m{}.ow\"\n", index + 1),
            ));
        }
        files.push(("m40.ow".to_owned(), "let x = 1\n".to_owned()));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(name, source)| (name.as_str(), source.as_str()))
            .collect();
        let project = Project::new("depth", &refs);
        let error = project.error("m0.ow");
        assert!(error.message.contains("deeper than"), "{}", error.message);
    }

    #[test]
    fn check_file_validates_the_whole_graph() {
        let project = Project::new(
            "checkgraph",
            &[
                ("main.ow", "import \"lib.ow\"\nprint lib.x\n"),
                ("lib.ow", "let x = 1\n"),
            ],
        );
        assert!(super::check_file(project.0.join("main.ow")).is_ok());
        std::fs::write(project.0.join("lib.ow"), "let y = 1\n").unwrap();
        let error = super::check_file(project.0.join("main.ow")).unwrap_err();
        assert!(
            error.message.contains("has no variable"),
            "{}",
            error.message
        );
    }
    #[test]
    fn embedded_bundle_runs_modules_and_assets_without_disk() {
        let files = vec![
            (
                "main.ow".to_owned(),
                "import \"lib/util.ow\" as util\nprint util.greet(\"Ada\")\nprint asset_text(\"data/words.txt\")\nprint assets()\nprint asset_bytes(\"blob.bin\")\n".to_owned(),
            ),
            (
                "lib/util.ow".to_owned(),
                "fn greet(name) {\n  return \"hello \" + name\n}\n".to_owned(),
            ),
        ];
        let program = super::compile_embedded(&files, "main.ow").unwrap();
        let mut output = Vec::new();
        Runtime::default()
            .with_assets([
                ("data/words.txt".to_owned(), b"words here".to_vec()),
                ("blob.bin".to_owned(), vec![0, 159, 255, 10]),
            ])
            .execute(&program, &[], &mut output)
            .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "hello Ada\nwords here\n[blob.bin, data/words.txt]\n[0, 159, 255, 10]\n"
        );
        // Imports may not leave the bundle, and missing modules name
        // the importing file.
        let escaping = vec![(
            "main.ow".to_owned(),
            "import \"../outside.ow\"\n".to_owned(),
        )];
        let error = match super::compile_embedded(&escaping, "main.ow") {
            Ok(_) => panic!("escaping import compiled"),
            Err(error) => error,
        };
        assert_eq!(error.source.as_deref(), Some("main.ow"));
        // Asset names may not escape the assets folder.
        let error = error_of("print asset_text(\"../secret.txt\")\n");
        assert!(error.message.contains("assets folder"), "{}", error.message);
    }

    #[test]
    fn permissions_deny_undeclared_access_and_allow_declared() {
        let dir = std::env::temp_dir().join("openwork-permissions-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/note.txt"), "inside").unwrap();
        std::fs::write(dir.join("outside.txt"), "outside").unwrap();
        let previous = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        let permissions = Permissions {
            read: vec!["data/**".to_owned(), "assets/**".to_owned()],
            write: vec!["out/**".to_owned()],
            env: vec!["OW_PERM_TEST".to_owned()],
            secrets: vec!["API_KEY".to_owned()],
            ..Permissions::default()
        };
        std::env::set_var("OW_PERM_TEST", "yes");
        std::env::set_var("OW_PERM_OTHER", "no");
        let run_with = |source: &str| {
            let program = super::compile(source).unwrap();
            let mut output = Vec::new();
            let result = Runtime::default()
                .with_permissions(permissions.clone())
                .with_secrets([("API_KEY".to_owned(), "s3cr3t-value".to_owned())])
                .with_assets([("words.txt".to_owned(), b"asset words".to_vec())])
                .execute(&program, &[], &mut output);
            (result, String::from_utf8(output).unwrap())
        };
        let (result, output) = run_with(
            "print read(\"data/note.txt\")\nprint env(\"OW_PERM_TEST\")\nprint secret(\"API_KEY\")\nprint asset_text(\"words.txt\")\n",
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(output, "inside\nyes\ns3cr3t-value\nasset words\n");
        for source in [
            "print read(\"outside.txt\")\n",
            "print read(\"data/../outside.txt\")\n",
            "print env(\"OW_PERM_OTHER\")\n",
            "print secret(\"OTHER_KEY\")\n",
            "print write(\"evil.txt\", \"x\")\n",
            "print open(\"data/note.txt\")\n",
        ] {
            let (result, _) = run_with(source);
            let error = result.unwrap_err();
            assert!(
                error.message.contains("permission denied"),
                "{source}: {}",
                error.message
            );
        }
        // Declared but not set: a clear error naming the command.
        let program = super::compile("print secret(\"API_KEY\")\n").unwrap();
        let mut output = Vec::new();
        let error = Runtime::default()
            .with_permissions(permissions.clone())
            .execute(&program, &[], &mut output)
            .unwrap_err();
        assert!(error.message.contains("ow secret set"), "{}", error.message);
        // No permissions at all stays the legacy unrestricted runtime.
        let mut output = Vec::new();
        super::run("print env(\"OW_PERM_OTHER\")\n", &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "no\n");
        // run = true lets open() through.
        let program = super::compile("print open(\"data/note.txt\")\n").unwrap();
        let mut output = Vec::new();
        Runtime::default()
            .with_permissions(Permissions {
                run: RunPermission::Allow,
                ..Permissions::default()
            })
            .with_opener(|_| true)
            .execute(&program, &[], &mut output)
            .unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "true\n");
        std::env::set_current_dir(previous).unwrap();
        std::env::remove_var("OW_PERM_TEST");
        std::env::remove_var("OW_PERM_OTHER");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_builtins_talk_to_a_local_server_and_respect_net_permissions() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                // Read the head, then the JSON body of the POST.
                loop {
                    let count = stream.read(&mut buffer).unwrap_or(0);
                    if count == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..count]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if text.contains("\r\n\r\n")
                        && (!text.starts_with("POST") || text.contains("\"name\""))
                    {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                let response = if text.starts_with("POST") {
                    assert!(text.contains("Content-Type: application/json"), "{text}");
                    assert!(text.contains("Authorization: Bearer test-token"), "{text}");
                    "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 14\r\n\r\n{\"saved\":true}"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 14\r\n\r\n{\"hello\":\"ow\"}"
                };
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let source = format!(
            "let reply = http_get(\"http://127.0.0.1:{port}/greet\")\nprint reply[\"status\"]\nprint json_parse(reply[\"body\"])[\"hello\"]\nprint reply[\"headers\"][\"content-type\"]\nlet saved = http_post(\"http://127.0.0.1:{port}/save\", \"\", {{\"json\": {{\"name\": \"Ada\"}}, \"headers\": {{\"Authorization\": \"Bearer test-token\"}}}})\nprint saved[\"status\"]\n"
        );
        // http_post with an empty positional body plus json would be a
        // double body; use http_request for the JSON call instead.
        let source = source.replace(
            &format!("http_post(\"http://127.0.0.1:{port}/save\", \"\", "),
            &format!("http_request(\"POST\", \"http://127.0.0.1:{port}/save\", "),
        );
        let program = super::compile(&source).unwrap();
        let mut output = Vec::new();
        Runtime::default()
            .with_permissions(Permissions {
                net: vec!["127.0.0.1".to_owned()],
                ..Permissions::default()
            })
            .execute(&program, &[], &mut output)
            .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "200\now\napplication/json\n201\n"
        );
        // Without the net declaration the same call is denied, and the
        // error is catchable from .ow.
        let denied = format!(
            "try {{\n  let reply = http_get(\"http://127.0.0.1:{port}/greet\")\n  print \"not reached\"\n}} catch error {{\n  print contains(error, \"permission denied\")\n}}\n"
        );
        let program = super::compile(&denied).unwrap();
        let mut output = Vec::new();
        Runtime::default()
            .with_permissions(Permissions::default())
            .execute(&program, &[], &mut output)
            .unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "true\n");
    }

    #[test]
    fn assertions_pass_and_report_expected_and_actual() {
        assert_eq!(
            run_output(
                "assert(1 < 2)\nassert_eq(42, 40 + 2)\nassert_ne(\"a\", \"b\")\nassert_approx(0.3, 0.1 + 0.2, 0.001)\nprint \"ok\"\n"
            ),
            "ok\n"
        );
        let error = error_of("assert_eq(42, 41, \"the answer\")\n");
        assert_eq!(error.line, 1);
        assert!(
            error.message.contains("expected 42, got 41: the answer"),
            "{}",
            error.message
        );
        let error = error_of("assert_eq(\"1\", 1)\n");
        assert!(
            error.message.contains("expected \"1\", got 1"),
            "{}",
            error.message
        );
        assert!(error_of("assert(false)\n")
            .message
            .contains("assertion failed"));
        assert!(error_of("assert_ne(2, 2)\n").message.contains("differ"));
        assert!(error_of("assert_approx(1, 2, 0.5)\n")
            .message
            .contains("within 0.5"));
        assert!(error_of("assert(1)\n").message.contains("true or false"));
        // A call can stand alone as a statement, discarding its value.
        assert_eq!(run_output("fn greet() { print \"hi\" }\ngreet()\n"), "hi\n");
    }

    #[test]
    fn execute_tests_runs_each_test_and_captures_output() {
        let program = super::compile(
            "print \"setup\"\nfn helper() { return 2 }\nfn test_adds() { print \"inside\" \n assert_eq(4, helper() + 2) }\nfn test_fails() { assert_eq(1, 2) }\nfn test_after_failure() { assert(true) }\nfn test_needs_arg(x) { assert(true) }\n",
        )
        .unwrap();
        let run = super::Runtime::default()
            .with_input(Box::new(std::io::Cursor::new(Vec::new())))
            .execute_tests(&program, &[])
            .unwrap();
        assert_eq!(run.setup_output, "setup\n");
        let names: Vec<&str> = run.outcomes.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "test_adds",
                "test_fails",
                "test_after_failure",
                "test_needs_arg"
            ]
        );
        assert!(run.outcomes[0].passed);
        assert_eq!(run.outcomes[0].output, "inside\n");
        assert!(!run.outcomes[1].passed);
        assert!(run.outcomes[1]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("expected 1, got 2"));
        assert!(run.outcomes[2].passed, "a failure does not stop the rest");
        assert!(!run.outcomes[3].passed);
        assert!(run.outcomes[3]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("must take no arguments"));
    }

    #[test]
    fn snapshots_are_created_compared_and_diffed() {
        let dir = std::env::temp_dir().join(format!("openwork-snapshots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = "fn test_report() { assert_snapshot(\"report\", \"one\\ntwo\\n\") }\n";
        let program = super::compile(source).unwrap();
        // Missing snapshot fails with instructions.
        let run = super::Runtime::default()
            .with_snapshots(dir.clone(), "sample_test", false)
            .execute_tests(&program, &[])
            .unwrap();
        assert!(!run.outcomes[0].passed);
        assert!(run.outcomes[0]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("ow test -u"));
        // Update writes it; then it compares clean.
        let run = super::Runtime::default()
            .with_snapshots(dir.clone(), "sample_test", true)
            .execute_tests(&program, &[])
            .unwrap();
        assert!(run.outcomes[0].passed);
        assert_eq!(
            std::fs::read_to_string(dir.join("sample_test-report.snap")).unwrap(),
            "one\ntwo\n"
        );
        let run = super::Runtime::default()
            .with_snapshots(dir.clone(), "sample_test", false)
            .execute_tests(&program, &[])
            .unwrap();
        assert!(run.outcomes[0].passed);
        // A changed output diffs.
        let changed = super::compile(
            "fn test_report() { assert_snapshot(\"report\", \"one\\nthree\\n\") }\n",
        )
        .unwrap();
        let run = super::Runtime::default()
            .with_snapshots(dir.clone(), "sample_test", false)
            .execute_tests(&changed, &[])
            .unwrap();
        let message = &run.outcomes[0].error.as_ref().unwrap().message;
        assert!(message.contains("- two"), "{message}");
        assert!(message.contains("+ three"), "{message}");
        // Outside a test run there is nowhere for snapshots to live.
        assert!(error_of("assert_snapshot(\"x\", \"y\")\n")
            .message
            .contains("ow test"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_keeps_variables_functions_and_imports() {
        let project = Project::new(
            "session",
            &[(
                "lib.ow",
                "let visits = 0\nfn hello(name) { set visits = visits + 1\n return \"Hello, \" + name }\n",
            )],
        );
        let mut session = super::Session::new(project.0.clone());
        let mut output = Vec::new();
        assert_eq!(session.eval("let total = 40", &mut output).unwrap(), None);
        assert_eq!(
            session.eval("total + 2", &mut output).unwrap(),
            Some(Value::Number(42.0))
        );
        session
            .eval("fn double(x) {\n  return x * 2\n}", &mut output)
            .unwrap();
        assert_eq!(
            session.eval("double(total)", &mut output).unwrap(),
            Some(Value::Number(80.0))
        );
        // Redefinition replaces, in the REPL only.
        session.eval("let total = 1", &mut output).unwrap();
        session
            .eval("fn double(x) { return x * 3 }", &mut output)
            .unwrap();
        assert_eq!(
            session.eval("double(total)", &mut output).unwrap(),
            Some(Value::Number(3.0))
        );
        session.eval("import \"lib.ow\"", &mut output).unwrap();
        assert_eq!(
            session.eval("lib.hello(\"Ada\")", &mut output).unwrap(),
            Some(Value::String("Hello, Ada".to_owned()))
        );
        assert_eq!(
            session.eval("lib.visits", &mut output).unwrap(),
            Some(Value::Number(1.0))
        );
        // Re-importing does not run the module again.
        session.eval("import \"lib.ow\"", &mut output).unwrap();
        assert_eq!(
            session.eval("lib.visits", &mut output).unwrap(),
            Some(Value::Number(1.0))
        );
        // Errors do not end the session or lose definitions.
        assert!(session.eval("print missing", &mut output).is_err());
        assert_eq!(
            session.eval("total", &mut output).unwrap(),
            Some(Value::Number(1.0))
        );
        session.eval("print total", &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "1\n");
        session.clear();
        assert!(session.eval("total", &mut Vec::new()).is_err());
    }
}
