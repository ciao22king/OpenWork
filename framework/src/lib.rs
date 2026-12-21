#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]
// A library crate must not stop its host with a panic: return an `Error`
// instead. The tests use `unwrap` and `panic` on purpose, so the attribute is
// off for them, and the runner binary is not covered here.

mod lexer;
#[allow(unsafe_code)]
mod logic;
mod parser;
mod runtime;

use std::fmt;
use std::io::Write;

pub use runtime::{Runtime, Value, DEFAULT_EXECUTION_LIMIT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    /// Column of the error, counted in characters. Zero when the error has no
    /// position inside a line, such as a runtime error.
    pub column: usize,
    pub message: String,
}

impl Error {
    pub(crate) fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column: 0,
            message: message.into(),
        }
    }

    pub(crate) fn at(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

pub struct Program {
    statements: Vec<parser::Statement>,
}

/// Parse and validate a complete `.ow` program.
pub fn compile(source: &str) -> Result<Program, Error> {
    // Editors on Windows sometimes save a UTF-8 byte order mark.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let tokens = lexer::lex(source)?;
    let statements = parser::parse(tokens)?;
    parser::validate(&statements)?;
    Ok(Program { statements })
}

/// Validate a source program without executing it.
pub fn check(source: &str) -> Result<(), Error> {
    compile(source).map(|_| ())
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
    use super::{check, run, run_with_args, Error, Runtime, Value, DEFAULT_EXECUTION_LIMIT};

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
            "`len` expects a string or list argument"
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
        assert_eq!(error_of("print 1[0]").message, "expected a list or string");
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
                super::Runtime::default()
                    .with_input(Box::new(std::io::Cursor::new(b"")))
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
}
