mod lexer;
mod parser;
mod runtime;

use std::fmt;
use std::io::Write;

pub use runtime::{Runtime, Value, DEFAULT_EXECUTION_LIMIT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub message: String,
}

impl Error {
    pub(crate) fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

pub struct Program {
    statements: Vec<parser::Statement>,
}

/// Parse and validate a complete `.ow` program.
pub fn compile(source: &str) -> Result<Program, Error> {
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
pub fn run(source: &str, output: &mut impl Write) -> Result<(), Error> {
    run_with_args(source, &[], output)
}

/// Compile and run a program with arguments available through `arg(index)`.
pub fn run_with_args(source: &str, args: &[String], output: &mut impl Write) -> Result<(), Error> {
    let program = compile(source)?;
    Runtime::default().execute(&program, args, output)
}

#[cfg(test)]
mod tests {
    use super::{check, run, run_with_args, Error};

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
        let runtime = super::Runtime::new(4);
        let error = runtime.execute(&program, &[], &mut output).unwrap_err();
        assert!(error.message.contains("execution limit"));
    }

    #[test]
    fn reports_syntax_errors_at_the_source_line() {
        let error = check("# heading\n\nprint \"unterminated").unwrap_err();

        assert_eq!(
            error,
            Error {
                line: 3,
                message: "unterminated string".to_owned()
            }
        );
    }

    #[test]
    fn rejects_excessive_expression_nesting_without_panicking() {
        let unary = format!("print {}true", "!".repeat(129));
        let error = check(&unary).unwrap_err();
        assert!(error.message.contains("expression nesting limit"));

        let binary = format!("print {}", vec!["1"; 130].join(" + "));
        let error = check(&binary).unwrap_err();
        assert!(error.message.contains("expression nesting limit"));
    }
}
