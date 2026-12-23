//! Roadmap phases 5-7 (platform B): `ow lint`, `ow profile`, `ow gui`.
//!
//! All three commands are static: they read a `.ow` file and never
//! execute it. They share one small lexer that understands `#`
//! comments, double-quoted strings (including `${...}` interpolation,
//! whose inner code is tokenized as code) and identifiers, so text
//! inside a string or a comment is never mistaken for code, and code
//! inside an interpolation is never mistaken for text.
//!
//! * `ow lint <file.ow>... [--json] [--no-print]` is the strict pass:
//!   `TODO`/`FIXME`/`XXX`/`HACK` markers in comments, leftover debug
//!   `print`s, and simple unused `let` bindings. Exit code 1 when
//!   there is at least one finding, 0 when clean. A debug print is a
//!   `print` whose string literal on the same line contains one of
//!   the words `debug`, `todo`, `fixme`, `xxx` or `hack`, or that
//!   prints a variable named `debug`, `tmp`, `temp`, `debug_*`,
//!   `tmp_*` or `*_debug`; `--no-print` flags every `print` instead.
//!   The unused-`let` check is deliberately simple: a binding counts
//!   as used when its name appears as an identifier anywhere else in
//!   the file (member names after `.` and declaration names after
//!   `let`/`fn`/`for`/`catch`/`as` do not count, and neither does a
//!   reference inside the binding's own initializer). Shadowing can
//!   therefore hide a genuinely unused binding, and a top-level
//!   binding that only an importing module reads is reported; prefix
//!   the name with `_` to mark it intentionally unused.
//! * `ow profile <file.ow> [--json]` reports the shape of the file:
//!   line counts, functions (with parameter counts and recursion),
//!   `while`/`for` loops and their nesting depth, and built-in call
//!   counts. It is a static census, not a runtime profile: nothing
//!   runs, so the counts say what the source contains, not how often
//!   any of it executes. A call to a name the file itself defines
//!   with `fn` counts as a user call, never as a built-in, and a
//!   member call such as `greet.len(...)` is neither.
//! * `ow gui <file.ow> [-o out.html]` renders an interactive HTML
//!   form preview from widget declarations written as comments:
//!
//!   ```text
//!   # ui: label Welcome back
//!   # ui: input email Email | type=email required maxlength=80
//!   # ui: button Save -> save
//!   ```
//!
//!   `label` and `button` take the rest of the line as their text
//!   (optionally double-quoted); a button may end with `-> handler`
//!   naming the `.ow` function it would call. `input` takes a field
//!   name, optional placeholder text and optional validation
//!   attributes after `|` (`type`, `required`, `minlength`,
//!   `maxlength`, `min`, `max`, `pattern`). Unknown widget kinds,
//!   empty texts, duplicate input names and invalid attributes are
//!   errors naming the line. The preview is one self-contained HTML
//!   file: submitting the form validates the inputs in the browser,
//!   then shows and downloads the `ow run` command and args JSON.
//!   The app itself never runs in the browser and no data leaves the
//!   page. Every piece of declaration text is escaped, in element
//!   text, attributes and embedded script data alike. Without `-o`
//!   the HTML goes to standard output, like `ow translate`.
//!
//! Standard library only, no new dependency, MSRV 1.75.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const LINT_USAGE: &str = "usage: ow lint <file.ow>... [--json] [--no-print]";
const PROFILE_USAGE: &str = "usage: ow profile <file.ow> [--json]";
const GUI_USAGE: &str = "usage: ow gui <file.ow> [-o out.html]";

/// Every built-in function, kept in step with `BUILTINS` in
/// `framework/src/analysis.rs` (73 names). `print` is a statement,
/// not a built-in, and is counted separately.
const BUILTINS: &[&str] = &[
    "str",
    "num",
    "upper",
    "lower",
    "trim",
    "len",
    "contains",
    "starts",
    "ends",
    "replace",
    "split",
    "join",
    "index",
    "repeat",
    "sub",
    "append",
    "sort",
    "reverse",
    "put",
    "remove",
    "keys",
    "values",
    "has",
    "merge",
    "json_parse",
    "json_stringify",
    "csv_parse",
    "csv_stringify",
    "abs",
    "sqrt",
    "pow",
    "clamp",
    "min",
    "max",
    "gcd",
    "lcm",
    "random",
    "random_int",
    "now",
    "format_date",
    "format_time",
    "assert",
    "assert_eq",
    "assert_ne",
    "assert_approx",
    "assert_snapshot",
    "arg",
    "args",
    "data_dir",
    "kv_get",
    "kv_set",
    "kv_delete",
    "kv_keys",
    "db_query",
    "db_exec",
    "input",
    "os",
    "home",
    "sep",
    "cwd",
    "env",
    "secret",
    "notify",
    "open",
    "read",
    "asset_text",
    "asset_bytes",
    "assets",
    "write",
    "append_text",
    "http_get",
    "http_post",
    "http_request",
];

const KEYWORDS: &[&str] = &[
    "let", "set", "fn", "return", "if", "else", "while", "for", "in", "break", "continue", "try",
    "catch", "import", "as", "print", "and", "or", "not", "true", "false", "null",
];

fn is_keyword(name: &str) -> bool {
    KEYWORDS.contains(&name)
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Lowercase words of a text: runs of alphanumeric/`_` characters.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(|word| word.to_lowercase())
        .collect()
}

fn read_ow(path: &str) -> Result<String, String> {
    let is_ow = Path::new(path)
        .extension()
        .map(|ext| ext.eq_ignore_ascii_case("ow"))
        .unwrap_or(false);
    if !is_ow {
        return Err(format!("`{path}` is not a `.ow` file"));
    }
    fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Shared lexer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Ident,
    Number,
    Str,
    Punct,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    kind: TokenKind,
    /// Identifier/punctuation as written; for a string, its decoded
    /// text with interpolation parts removed (the interpolated code
    /// is emitted as its own tokens right after the string token).
    text: String,
    line: usize,
    column: usize,
}

impl Token {
    fn is_ident(&self, name: &str) -> bool {
        self.kind == TokenKind::Ident && self.text == name
    }
    fn is_punct(&self, punct: &str) -> bool {
        self.kind == TokenKind::Punct && self.text == punct
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Comment {
    line: usize,
    column: usize,
    /// Text after the `#`, as written.
    text: String,
}

#[derive(Debug, Default)]
struct Lexed {
    tokens: Vec<Token>,
    comments: Vec<Comment>,
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    line_start: usize,
    string_depth: usize,
    out: Lexed,
}

/// Tokenize `.ow` source without validating it. Unterminated strings
/// simply end at the newline or at end of file: these commands report
/// on the file as written, and `ow check` owns syntax errors.
fn lex(source: &str) -> Lexed {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        pos: 0,
        line: 1,
        line_start: 0,
        string_depth: 0,
        out: Lexed::default(),
    };
    lexer.lex_code(false);
    lexer.out
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }
    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
            self.line_start = self.pos;
        }
        Some(ch)
    }
    fn column(&self) -> usize {
        self.pos - self.line_start + 1
    }
    fn push(&mut self, kind: TokenKind, text: String, line: usize, column: usize) {
        self.out.tokens.push(Token {
            kind,
            text,
            line,
            column,
        });
    }

    /// Tokenize code. With `in_interpolation`, stop (without
    /// consuming it) at the `}` that closes the `${...}`, counting
    /// nested braces so map literals inside the expression do not
    /// end it early.
    fn lex_code(&mut self, in_interpolation: bool) {
        let mut brace_depth = 0usize;
        while let Some(ch) = self.peek() {
            let line = self.line;
            let column = self.column();
            match ch {
                '\n' | '\r' | ' ' | '\t' => {
                    self.bump();
                }
                '#' => {
                    self.bump();
                    let start = self.pos;
                    while matches!(self.peek(), Some(c) if c != '\n' && c != '\r') {
                        self.bump();
                    }
                    let text: String = self.chars[start..self.pos].iter().collect();
                    self.out.comments.push(Comment { line, column, text });
                }
                '"' => self.lex_string(),
                '{' => {
                    brace_depth += 1;
                    self.bump();
                    self.push(TokenKind::Punct, "{".to_owned(), line, column);
                }
                '}' => {
                    if in_interpolation && brace_depth == 0 {
                        return;
                    }
                    brace_depth = brace_depth.saturating_sub(1);
                    self.bump();
                    self.push(TokenKind::Punct, "}".to_owned(), line, column);
                }
                _ if ch.is_alphabetic() || ch == '_' => {
                    let start = self.pos;
                    while matches!(self.peek(), Some(c) if c.is_alphanumeric() || c == '_') {
                        self.bump();
                    }
                    let text: String = self.chars[start..self.pos].iter().collect();
                    self.push(TokenKind::Ident, text, line, column);
                }
                _ if ch.is_ascii_digit() => {
                    let start = self.pos;
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            self.bump();
                        } else if c == '.'
                            && matches!(self.peek_at(1), Some(next) if next.is_ascii_digit())
                        {
                            // A decimal point, not the `..` range.
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let text: String = self.chars[start..self.pos].iter().collect();
                    self.push(TokenKind::Number, text, line, column);
                }
                _ => {
                    // Multi-character operators stay one token so
                    // the `.` of `..` or `->` is never read as
                    // member access.
                    let two: String = self.chars.iter().skip(self.pos).take(2).collect::<String>();
                    if ["==", "!=", "<=", ">=", "..", "->"].contains(&two.as_str()) {
                        self.bump();
                        self.bump();
                        self.push(TokenKind::Punct, two, line, column);
                    } else {
                        self.bump();
                        self.push(TokenKind::Punct, ch.to_string(), line, column);
                    }
                }
            }
        }
    }

    /// Tokenize one double-quoted string starting at the opening
    /// quote. The string token is emitted first, then the code of
    /// each `${...}` interpolation as ordinary tokens, so identifier
    /// uses and calls inside an interpolation are visible to lint
    /// and profile while the literal text stays one string token.
    fn lex_string(&mut self) {
        let line = self.line;
        let column = self.column();
        let at = self.out.tokens.len();
        self.push(TokenKind::Str, String::new(), line, column);
        self.bump(); // opening quote
        let mut text = String::new();
        loop {
            match self.peek() {
                None | Some('\n') | Some('\r') => break,
                Some('"') => {
                    self.bump();
                    break;
                }
                Some('\\') => {
                    self.bump();
                    match self.bump() {
                        Some('n') => text.push('\n'),
                        Some('r') => text.push('\r'),
                        Some('t') => text.push('\t'),
                        Some(other) => text.push(other),
                        None => break,
                    }
                }
                Some('$') if self.peek_at(1) == Some('{') => {
                    if self.string_depth >= 32 {
                        // Pathological nesting: keep the rest literal
                        // rather than recursing without bound.
                        text.push_str("${");
                        self.bump();
                        self.bump();
                    } else {
                        self.bump();
                        self.bump();
                        self.string_depth += 1;
                        self.lex_code(true);
                        self.string_depth -= 1;
                        if self.peek() == Some('}') {
                            self.bump();
                        }
                    }
                }
                Some(ch) => {
                    text.push(ch);
                    self.bump();
                }
            }
        }
        self.out.tokens[at].text = text;
    }
}

/// True when token `i` is a plain identifier use: not a member name
/// after `.` and not a declaration name after `let`/`fn`/`for`/
/// `catch`/`as`.
fn is_plain_ident(tokens: &[Token], i: usize) -> bool {
    if tokens[i].kind != TokenKind::Ident {
        return false;
    }
    if i == 0 {
        return true;
    }
    let prev = &tokens[i - 1];
    if prev.is_punct(".") {
        return false;
    }
    !(prev.kind == TokenKind::Ident
        && ["let", "fn", "for", "catch", "as"].contains(&prev.text.as_str()))
}

// ---------------------------------------------------------------------------
// ow lint
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LintFinding {
    pub file: String,
    pub line: usize,
    pub column: usize,
    /// One of `todo`, `debug-print`, `unused-let`.
    pub rule: &'static str,
    pub message: String,
}

const TODO_MARKERS: &[&str] = &["todo", "fixme", "xxx", "hack"];
const DEBUG_MARKERS: &[&str] = &["debug", "todo", "fixme", "xxx", "hack"];

fn is_debug_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower == "debug"
        || lower == "tmp"
        || lower == "temp"
        || lower.starts_with("debug_")
        || lower.starts_with("tmp_")
        || lower.ends_with("_debug")
}

/// Index just past a `let` initializer that starts after the `=` at
/// token `eq`. The initializer ends at a statement keyword or `}` at
/// bracket depth zero, or at a token on a later line when the
/// previous token cannot continue the expression.
fn initializer_end(tokens: &[Token], eq: usize) -> usize {
    let mut depth = 0usize;
    let mut i = eq + 1;
    while i < tokens.len() {
        let token = &tokens[i];
        if depth == 0 && i > eq + 1 {
            if token.is_punct("}")
                || (token.kind == TokenKind::Ident
                    && [
                        "let", "set", "print", "return", "if", "while", "for", "fn", "try",
                        "break", "continue", "import", "else", "catch",
                    ]
                    .contains(&token.text.as_str()))
            {
                break;
            }
            let prev = &tokens[i - 1];
            let continues = prev.kind == TokenKind::Punct
                && [
                    "+", "-", "*", "/", "%", "=", "==", "!=", "<", "<=", ">", ">=", ",", ".", "..",
                    "(", "[", "{",
                ]
                .contains(&prev.text.as_str())
                || prev.is_ident("and")
                || prev.is_ident("or")
                || prev.is_ident("not");
            if token.line > prev.line && !continues {
                break;
            }
        }
        if token.kind == TokenKind::Punct {
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        i += 1;
    }
    i
}

/// Run the strict lint rules over one source. Findings are sorted by
/// line, then column, then rule.
pub(crate) fn lint_source(file: &str, source: &str, no_print: bool) -> Vec<LintFinding> {
    let lexed = lex(source);
    let tokens = &lexed.tokens;
    let mut findings = Vec::new();
    let mut add = |line: usize, column: usize, rule: &'static str, message: String| {
        findings.push(LintFinding {
            file: file.to_owned(),
            line,
            column,
            rule,
            message,
        });
    };

    // TODO-style markers in comments (never in string literals).
    for comment in &lexed.comments {
        if let Some(marker) = words(&comment.text)
            .iter()
            .find(|word| TODO_MARKERS.contains(&word.as_str()))
        {
            add(
                comment.line,
                comment.column,
                "todo",
                format!("unresolved {} marker in comment", marker.to_uppercase()),
            );
        }
    }

    // Debug prints (or every print under --no-print).
    for i in 0..tokens.len() {
        if !tokens[i].is_ident("print") || !is_plain_ident(tokens, i) {
            continue;
        }
        if no_print {
            add(
                tokens[i].line,
                tokens[i].column,
                "debug-print",
                "print statement (--no-print)".to_owned(),
            );
            continue;
        }
        // Scan the rest of the print statement: same line, stopping
        // at a closing brace or the next statement at depth zero.
        let mut marker: Option<String> = None;
        let mut depth = 0usize;
        let mut j = i + 1;
        while j < tokens.len() && tokens[j].line == tokens[i].line {
            let token = &tokens[j];
            if depth == 0
                && (token.is_punct("}")
                    || (token.kind == TokenKind::Ident
                        && ["print", "return", "let", "set", "if", "while", "for", "fn"]
                            .contains(&token.text.as_str())))
            {
                break;
            }
            if token.kind == TokenKind::Punct {
                match token.text.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            if token.kind == TokenKind::Str {
                if let Some(found) = words(&token.text)
                    .iter()
                    .find(|word| DEBUG_MARKERS.contains(&word.as_str()))
                {
                    marker = Some(found.clone());
                    break;
                }
            }
            j += 1;
        }
        if let Some(found) = marker {
            add(
                tokens[i].line,
                tokens[i].column,
                "debug-print",
                format!("debug print left in the code (marker `{found}`)"),
            );
        } else if let Some(next) = tokens.get(i + 1) {
            if next.kind == TokenKind::Ident && is_debug_name(&next.text) {
                add(
                    tokens[i].line,
                    tokens[i].column,
                    "debug-print",
                    format!("debug print left in the code (`{}`)", next.text),
                );
            }
        }
    }

    // Simple unused `let` bindings.
    for i in 0..tokens.len() {
        if !tokens[i].is_ident("let") || !is_plain_ident(tokens, i) {
            continue;
        }
        let Some(name_token) = tokens.get(i + 1) else {
            continue;
        };
        if name_token.kind != TokenKind::Ident
            || is_keyword(&name_token.text)
            || name_token.text.starts_with('_')
        {
            continue;
        }
        let name = name_token.text.clone();
        let end = match tokens.get(i + 2) {
            Some(eq) if eq.is_punct("=") => initializer_end(tokens, i + 2),
            _ => i + 2,
        };
        let used = (0..tokens.len()).any(|k| {
            !(i + 1..end).contains(&k) && tokens[k].is_ident(&name) && is_plain_ident(tokens, k)
        });
        if !used {
            add(
                name_token.line,
                name_token.column,
                "unused-let",
                format!("unused binding `{name}`; use it, remove it, or rename it to `_{name}`"),
            );
        }
    }

    findings.sort_by(|a, b| (a.line, a.column, a.rule).cmp(&(b.line, b.column, b.rule)));
    findings
}

fn lint_json(files: usize, findings: &[LintFinding]) -> String {
    let items: Vec<String> = findings
        .iter()
        .map(|finding| {
            format!(
                "{{\"file\":\"{}\",\"line\":{},\"column\":{},\"rule\":\"{}\",\"message\":\"{}\"}}",
                json_escape(&finding.file),
                finding.line,
                finding.column,
                finding.rule,
                json_escape(&finding.message)
            )
        })
        .collect();
    format!("{{\"files\":{files},\"findings\":[{}]}}\n", items.join(","))
}

/// `ow lint <file.ow>... [--json] [--no-print]`
pub(crate) fn lint_command(args: &[String]) -> Result<i32, String> {
    let mut paths: Vec<&str> = Vec::new();
    let mut json = false;
    let mut no_print = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--no-print" => no_print = true,
            "-h" | "--help" => {
                println!("{LINT_USAGE}");
                println!("strict checks: TODO markers, debug prints, unused let bindings");
                return Ok(0);
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option `{flag}`\n{LINT_USAGE}"));
            }
            path => paths.push(path),
        }
    }
    if paths.is_empty() {
        return Err(LINT_USAGE.to_owned());
    }
    let mut findings = Vec::new();
    for path in &paths {
        let source = read_ow(path)?;
        findings.extend(lint_source(path, &source, no_print));
    }
    if json {
        print!("{}", lint_json(paths.len(), &findings));
    } else {
        for finding in &findings {
            println!(
                "{}:{}:{}: [{}] {}",
                finding.file, finding.line, finding.column, finding.rule, finding.message
            );
        }
        if findings.is_empty() {
            println!("lint: no findings in {} file(s)", paths.len());
        } else {
            println!(
                "lint: {} finding(s) in {} file(s)",
                findings.len(),
                paths.len()
            );
        }
    }
    Ok(if findings.is_empty() { 0 } else { 1 })
}

// ---------------------------------------------------------------------------
// ow profile
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FunctionInfo {
    pub name: String,
    pub line: usize,
    pub params: usize,
    pub recursive: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProfileReport {
    pub file: String,
    pub bytes: usize,
    pub lines: usize,
    pub code_lines: usize,
    pub comment_lines: usize,
    pub blank_lines: usize,
    pub functions: Vec<FunctionInfo>,
    pub while_loops: usize,
    pub for_loops: usize,
    pub max_loop_depth: usize,
    pub max_brace_depth: usize,
    pub branches: usize,
    pub lets: usize,
    pub sets: usize,
    pub prints: usize,
    pub returns: usize,
    pub imports: usize,
    /// Built-in call counts, most called first, then by name.
    pub builtin_calls: Vec<(String, usize)>,
    pub builtin_total: usize,
    pub user_calls: usize,
    pub member_calls: usize,
    pub unknown_calls: usize,
    pub notes: Vec<String>,
}

/// Index of the token matching the opener at `open`, if any.
fn matching(tokens: &[Token], open: usize, opener: &str, closer: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        if token.is_punct(opener) {
            depth += 1;
        } else if token.is_punct(closer) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Static census of one source; the program is not run.
pub(crate) fn profile_source(file: &str, source: &str) -> ProfileReport {
    let lexed = lex(source);
    let tokens = &lexed.tokens;
    let mut report = ProfileReport {
        file: file.to_owned(),
        bytes: source.len(),
        lines: source.lines().count(),
        ..ProfileReport::default()
    };

    let code_lines: BTreeSet<usize> = tokens.iter().map(|t| t.line).collect();
    let comment_lines: BTreeSet<usize> = lexed.comments.iter().map(|c| c.line).collect();
    report.code_lines = code_lines.len();
    report.comment_lines = comment_lines.difference(&code_lines).count();
    report.blank_lines = report
        .lines
        .saturating_sub(code_lines.union(&comment_lines).count());

    // Functions first: their names decide user vs built-in calls.
    let mut defined: BTreeSet<String> = BTreeSet::new();
    for i in 0..tokens.len() {
        if !tokens[i].is_ident("fn") || !is_plain_ident(tokens, i) {
            continue;
        }
        let (Some(name), Some(paren)) = (tokens.get(i + 1), tokens.get(i + 2)) else {
            continue;
        };
        if name.kind != TokenKind::Ident || !paren.is_punct("(") {
            continue;
        }
        let close = matching(tokens, i + 2, "(", ")").unwrap_or(tokens.len());
        let mut params = 0usize;
        let mut depth = 0usize;
        let mut segment_has_token = false;
        for token in &tokens[i + 3..close.min(tokens.len())] {
            if token.kind == TokenKind::Punct {
                match token.text.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = depth.saturating_sub(1),
                    "," if depth == 0 => {
                        if segment_has_token {
                            params += 1;
                        }
                        segment_has_token = false;
                        continue;
                    }
                    _ => {}
                }
            }
            segment_has_token = true;
        }
        if segment_has_token {
            params += 1;
        }
        // Recursion: a call to itself inside its own body braces.
        let mut recursive = false;
        if let Some(brace) = (close..tokens.len()).find(|&k| tokens[k].is_punct("{")) {
            let end = matching(tokens, brace, "{", "}").unwrap_or(tokens.len());
            recursive = (brace..end).any(|k| {
                tokens[k].is_ident(&name.text)
                    && is_plain_ident(tokens, k)
                    && tokens.get(k + 1).is_some_and(|t| t.is_punct("("))
            });
        }
        defined.insert(name.text.clone());
        report.functions.push(FunctionInfo {
            name: name.text.clone(),
            line: name.line,
            params,
            recursive,
        });
    }

    // Keyword statements, loops and nesting.
    let mut brace_stack: Vec<bool> = Vec::new();
    let mut pending_loops = 0usize;
    let mut paren_depth = 0usize;
    for i in 0..tokens.len() {
        let token = &tokens[i];
        if token.kind == TokenKind::Punct {
            match token.text.as_str() {
                "(" | "[" => paren_depth += 1,
                ")" | "]" => paren_depth = paren_depth.saturating_sub(1),
                "{" => {
                    // A brace inside parentheses is a map literal,
                    // not the block a pending loop is waiting for.
                    let is_loop = paren_depth == 0 && pending_loops > 0;
                    if is_loop {
                        pending_loops -= 1;
                    }
                    brace_stack.push(is_loop);
                    report.max_brace_depth = report.max_brace_depth.max(brace_stack.len());
                    let loop_depth = brace_stack.iter().filter(|&&is_loop| is_loop).count();
                    report.max_loop_depth = report.max_loop_depth.max(loop_depth);
                }
                "}" => {
                    brace_stack.pop();
                }
                _ => {}
            }
            continue;
        }
        if token.kind != TokenKind::Ident || !is_plain_ident(tokens, i) {
            continue;
        }
        match token.text.as_str() {
            "while" => {
                report.while_loops += 1;
                pending_loops += 1;
            }
            "for" => {
                report.for_loops += 1;
                pending_loops += 1;
            }
            "if" => report.branches += 1,
            "let" => report.lets += 1,
            "set" => report.sets += 1,
            "print" => report.prints += 1,
            "return" => report.returns += 1,
            "import" => report.imports += 1,
            _ => {}
        }
    }

    // Call sites.
    let mut builtin_counts: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..tokens.len() {
        let token = &tokens[i];
        if token.kind != TokenKind::Ident || !tokens.get(i + 1).is_some_and(|t| t.is_punct("(")) {
            continue;
        }
        if i > 0 && tokens[i - 1].is_punct(".") {
            report.member_calls += 1;
            continue;
        }
        if !is_plain_ident(tokens, i) || is_keyword(&token.text) {
            continue;
        }
        if defined.contains(&token.text) {
            report.user_calls += 1;
        } else if BUILTINS.contains(&token.text.as_str()) {
            *builtin_counts.entry(token.text.clone()).or_insert(0) += 1;
            report.builtin_total += 1;
        } else {
            report.unknown_calls += 1;
        }
    }
    let mut builtin_calls: Vec<(String, usize)> = builtin_counts.into_iter().collect();
    builtin_calls.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    report.builtin_calls = builtin_calls;

    // Notes worth a second look, all derived from the census above.
    if report.max_loop_depth >= 2 {
        report.notes.push(format!(
            "loops nest {} deep; work in the innermost loop runs multiplicatively",
            report.max_loop_depth
        ));
    }
    let recursive: Vec<&str> = report
        .functions
        .iter()
        .filter(|function| function.recursive)
        .map(|function| function.name.as_str())
        .collect();
    if !recursive.is_empty() {
        report
            .notes
            .push(format!("recursive function(s): {}", recursive.join(", ")));
    }
    let network: Vec<&str> = report
        .builtin_calls
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| name.starts_with("http_"))
        .collect();
    if !network.is_empty() {
        report
            .notes
            .push(format!("uses network built-ins: {}", network.join(", ")));
    }
    if report.builtin_calls.iter().any(|(name, _)| name == "input") {
        report.notes.push("reads standard input (input)".to_owned());
    }
    report
}

fn profile_json(report: &ProfileReport) -> String {
    let functions: Vec<String> = report
        .functions
        .iter()
        .map(|function| {
            format!(
                "{{\"name\":\"{}\",\"line\":{},\"params\":{},\"recursive\":{}}}",
                json_escape(&function.name),
                function.line,
                function.params,
                function.recursive
            )
        })
        .collect();
    let builtins: Vec<String> = report
        .builtin_calls
        .iter()
        .map(|(name, count)| format!("{{\"name\":\"{}\",\"calls\":{count}}}", json_escape(name)))
        .collect();
    let notes: Vec<String> = report
        .notes
        .iter()
        .map(|note| format!("\"{}\"", json_escape(note)))
        .collect();
    format!(
        "{{\"file\":\"{}\",\"bytes\":{},\"lines\":{},\"code_lines\":{},\"comment_lines\":{},\
         \"blank_lines\":{},\"functions\":[{}],\"while_loops\":{},\"for_loops\":{},\
         \"max_loop_depth\":{},\"max_brace_depth\":{},\"branches\":{},\"lets\":{},\"sets\":{},\
         \"prints\":{},\"returns\":{},\"imports\":{},\"builtin_calls\":[{}],\"builtin_total\":{},\
         \"user_calls\":{},\"member_calls\":{},\"unknown_calls\":{},\"notes\":[{}]}}\n",
        json_escape(&report.file),
        report.bytes,
        report.lines,
        report.code_lines,
        report.comment_lines,
        report.blank_lines,
        functions.join(","),
        report.while_loops,
        report.for_loops,
        report.max_loop_depth,
        report.max_brace_depth,
        report.branches,
        report.lets,
        report.sets,
        report.prints,
        report.returns,
        report.imports,
        builtins.join(","),
        report.builtin_total,
        report.user_calls,
        report.member_calls,
        report.unknown_calls,
        notes.join(",")
    )
}

fn print_profile(report: &ProfileReport) {
    println!(
        "profile: {} (static analysis; the program was not run)",
        report.file
    );
    println!(
        "lines: {} total, {} code, {} comment, {} blank; {} bytes",
        report.lines, report.code_lines, report.comment_lines, report.blank_lines, report.bytes
    );
    let recursive = report.functions.iter().filter(|f| f.recursive).count();
    println!(
        "functions: {} ({} recursive)",
        report.functions.len(),
        recursive
    );
    for function in &report.functions {
        println!(
            "  fn {}({} param(s)) line {}{}",
            function.name,
            function.params,
            function.line,
            if function.recursive {
                ", recursive"
            } else {
                ""
            }
        );
    }
    println!(
        "loops: {} while, {} for; max loop nesting {}; max brace depth {}",
        report.while_loops, report.for_loops, report.max_loop_depth, report.max_brace_depth
    );
    println!(
        "statements: {} let, {} set, {} print, {} return, {} if, {} import",
        report.lets, report.sets, report.prints, report.returns, report.branches, report.imports
    );
    println!(
        "built-in calls: {} total across {} built-in(s)",
        report.builtin_total,
        report.builtin_calls.len()
    );
    for (name, count) in &report.builtin_calls {
        println!("  {name}: {count}");
    }
    println!(
        "other calls: {} user function, {} member, {} unknown",
        report.user_calls, report.member_calls, report.unknown_calls
    );
    if !report.notes.is_empty() {
        println!("notes:");
        for note in &report.notes {
            println!("  - {note}");
        }
    }
}

/// `ow profile <file.ow> [--json]`
pub(crate) fn profile_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<&str> = None;
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                println!("{PROFILE_USAGE}");
                println!("static census of functions, loops and built-in calls; nothing runs");
                return Ok(0);
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option `{flag}`\n{PROFILE_USAGE}"));
            }
            candidate => {
                if path.is_some() {
                    return Err(format!("profile takes one file\n{PROFILE_USAGE}"));
                }
                path = Some(candidate);
            }
        }
    }
    let Some(path) = path else {
        return Err(PROFILE_USAGE.to_owned());
    };
    let source = read_ow(path)?;
    let report = profile_source(path, &source);
    if json {
        print!("{}", profile_json(&report));
    } else {
        print_profile(&report);
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// ow gui
// ---------------------------------------------------------------------------

/// Bounds for a preview form: enough for a real form, small enough
/// that a hostile or accidental declaration list cannot produce a
/// multi-megabyte HTML file or an unbounded args payload.
const MAX_GUI_WIDGETS: usize = 200;
const MAX_GUI_TEXT_CHARS: usize = 500;
const MAX_GUI_SOURCE_BYTES: u64 = 1_000_000;
const DEFAULT_GUI_MAXLENGTH: usize = 1000;
const MAX_GUI_MAXLENGTH: usize = 10_000;

const GUI_INPUT_TYPES: &[&str] = &[
    "text", "email", "number", "password", "tel", "url", "date", "checkbox",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UiWidget {
    Label {
        text: String,
        line: usize,
    },
    Button {
        text: String,
        handler: Option<String>,
        line: usize,
    },
    Input {
        name: String,
        placeholder: String,
        /// One of `GUI_INPUT_TYPES`; rendered as the HTML `type`.
        input_type: String,
        required: bool,
        minlength: Option<usize>,
        maxlength: Option<usize>,
        /// `min`/`max` for number and date inputs, kept as the
        /// validated literal so rendering never reformats it.
        min: Option<String>,
        max: Option<String>,
        /// HTML `pattern` (implicitly anchored by the browser).
        pattern: Option<String>,
        line: usize,
    },
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        let inner = &text[1..text.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        text.to_owned()
    }
}

fn check_gui_text(line: usize, what: &str, text: &str) -> Result<(), String> {
    if text.chars().count() > MAX_GUI_TEXT_CHARS {
        return Err(format!(
            "line {line}: `# ui:` {what} is longer than {MAX_GUI_TEXT_CHARS} characters"
        ));
    }
    Ok(())
}

/// Validation attributes for one input, from the part after `|`:
/// `# ui: input email Email | type=email required maxlength=80`.
/// Unknown or duplicated attributes are errors, never ignored, and
/// attribute/type combinations HTML would silently drop (such as
/// `maxlength` on a number input) are rejected with the line number.
#[derive(Default)]
struct InputAttrs {
    input_type: Option<String>,
    required: bool,
    minlength: Option<usize>,
    maxlength: Option<usize>,
    min: Option<String>,
    max: Option<String>,
    pattern: Option<String>,
}

fn parse_input_attrs(line: usize, text: &str) -> Result<InputAttrs, String> {
    let mut attrs = InputAttrs::default();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for token in text.split_whitespace() {
        let (key, value) = match token.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (token, None),
        };
        if !seen.insert(key) {
            return Err(format!(
                "line {line}: duplicate `# ui: input` attribute `{key}`"
            ));
        }
        let need_value = || -> Result<&str, String> {
            value.filter(|value| !value.is_empty()).ok_or_else(|| {
                format!("line {line}: `# ui: input` attribute `{key}` needs a value, for example `{key}=...`")
            })
        };
        match key {
            "required" => {
                if value.is_some() {
                    return Err(format!(
                        "line {line}: `required` takes no value; write just `required`"
                    ));
                }
                attrs.required = true;
            }
            "type" => {
                let value = need_value()?;
                if !GUI_INPUT_TYPES.contains(&value) {
                    return Err(format!(
                        "line {line}: unknown input type `{value}`; use one of {}",
                        GUI_INPUT_TYPES.join(", ")
                    ));
                }
                attrs.input_type = Some(value.to_owned());
            }
            "minlength" | "maxlength" => {
                let value = need_value()?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| format!("line {line}: `{key}={value}` is not a whole number"))?;
                if parsed > MAX_GUI_MAXLENGTH {
                    return Err(format!(
                        "line {line}: `{key}={parsed}` is more than the {MAX_GUI_MAXLENGTH} limit"
                    ));
                }
                if key == "minlength" {
                    attrs.minlength = Some(parsed);
                } else {
                    attrs.maxlength = Some(parsed);
                }
            }
            "min" | "max" => {
                let value = need_value()?.to_owned();
                if key == "min" {
                    attrs.min = Some(value);
                } else {
                    attrs.max = Some(value);
                }
            }
            "pattern" => {
                let value = need_value()?;
                if value.chars().count() > 200 {
                    return Err(format!(
                        "line {line}: `pattern` is longer than 200 characters"
                    ));
                }
                attrs.pattern = Some(value.to_owned());
            }
            other => {
                return Err(format!(
                    "line {line}: unknown `# ui: input` attribute `{other}`; use type, required, minlength, maxlength, min, max or pattern"
                ));
            }
        }
    }
    // Cross-checks that need the final type.
    let input_type = attrs.input_type.as_deref().unwrap_or("text");
    let text_like = matches!(input_type, "text" | "email" | "password" | "tel" | "url");
    if (attrs.minlength.is_some() || attrs.maxlength.is_some()) && !text_like {
        return Err(format!(
            "line {line}: minlength/maxlength do not apply to type={input_type} inputs"
        ));
    }
    if attrs.pattern.is_some() && !text_like {
        return Err(format!(
            "line {line}: pattern does not apply to type={input_type} inputs"
        ));
    }
    if let (Some(minlength), Some(maxlength)) = (attrs.minlength, attrs.maxlength) {
        if minlength > maxlength {
            return Err(format!(
                "line {line}: minlength={minlength} is more than maxlength={maxlength}"
            ));
        }
    }
    if attrs.min.is_some() || attrs.max.is_some() {
        match input_type {
            "number" => {
                let mut bounds = Vec::new();
                for bound in [&attrs.min, &attrs.max].into_iter().flatten() {
                    let parsed: f64 = bound
                        .parse()
                        .map_err(|_| format!("line {line}: min/max `{bound}` is not a number"))?;
                    if !parsed.is_finite() {
                        return Err(format!(
                            "line {line}: min/max `{bound}` is not a finite number"
                        ));
                    }
                    bounds.push(parsed);
                }
                if bounds.len() == 2 && bounds[0] > bounds[1] {
                    return Err(format!(
                        "line {line}: min={} is more than max={}",
                        attrs.min.as_deref().unwrap_or_default(),
                        attrs.max.as_deref().unwrap_or_default()
                    ));
                }
            }
            "date" => {
                for bound in [&attrs.min, &attrs.max].into_iter().flatten() {
                    if !valid_gui_date(bound) {
                        return Err(format!(
                            "line {line}: min/max `{bound}` is not a date (YYYY-MM-DD)"
                        ));
                    }
                }
                if let (Some(min), Some(max)) = (&attrs.min, &attrs.max) {
                    if min > max {
                        return Err(format!("line {line}: min={min} is after max={max}"));
                    }
                }
            }
            other => {
                return Err(format!(
                    "line {line}: min/max only apply to type=number or type=date inputs, not type={other}"
                ));
            }
        }
    }
    Ok(attrs)
}

fn valid_gui_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<u32> { text.get(range)?.parse().ok() };
    match (digits(0..4), digits(5..7), digits(8..10)) {
        (Some(_), Some(month), Some(day)) => (1..=12).contains(&month) && (1..=31).contains(&day),
        _ => false,
    }
}

/// Parse `# ui:` widget declarations from comment lines. A `# ui:`
/// inside a string literal is not a declaration. Errors name the
/// line and the problem.
pub(crate) fn parse_ui_widgets(source: &str) -> Result<Vec<UiWidget>, String> {
    let lexed = lex(source);
    let mut widgets = Vec::new();
    let mut input_names: BTreeSet<String> = BTreeSet::new();
    for comment in &lexed.comments {
        let text = comment.text.trim();
        let Some(rest) = text
            .get(..3)
            .filter(|head| head.eq_ignore_ascii_case("ui:"))
            .map(|_| text[3..].trim())
        else {
            continue;
        };
        let line = comment.line;
        if widgets.len() >= MAX_GUI_WIDGETS {
            return Err(format!(
                "line {line}: more than {MAX_GUI_WIDGETS} `# ui:` declarations; the preview form is capped"
            ));
        }
        let (kind, remainder) = match rest.split_once(char::is_whitespace) {
            Some((kind, remainder)) => (kind.to_lowercase(), remainder.trim()),
            None => (rest.to_lowercase(), ""),
        };
        match kind.as_str() {
            "label" | "button" => {
                if remainder.is_empty() {
                    return Err(format!(
                        "line {line}: `# ui: {kind}` needs text, for example `# ui: {kind} Hello`"
                    ));
                }
                if kind == "label" {
                    let text = unquote(remainder);
                    check_gui_text(line, "label", &text)?;
                    widgets.push(UiWidget::Label { text, line });
                } else {
                    // A trailing `-> handler` names the function the
                    // button would call; anything else stays text.
                    let (label, handler) = match remainder.rfind("->") {
                        Some(at)
                            if is_identifier(remainder[at + 2..].trim())
                                && !remainder[..at].trim().is_empty() =>
                        {
                            (
                                remainder[..at].trim(),
                                Some(remainder[at + 2..].trim().to_owned()),
                            )
                        }
                        _ => (remainder, None),
                    };
                    let text = unquote(label);
                    check_gui_text(line, "button", &text)?;
                    widgets.push(UiWidget::Button {
                        text,
                        handler,
                        line,
                    });
                }
            }
            "input" => {
                // `# ui: input <name> [placeholder] [| attributes]`
                let (declaration, attr_text) = match remainder.split_once('|') {
                    Some((declaration, attrs)) => (declaration.trim(), attrs.trim()),
                    None => (remainder, ""),
                };
                let (name, placeholder) = match declaration.split_once(char::is_whitespace) {
                    Some((name, placeholder)) => (name, placeholder.trim()),
                    None => (declaration, ""),
                };
                if !is_identifier(name) || is_keyword(name) {
                    return Err(format!(
                        "line {line}: `# ui: input` needs a field name first, \
                         for example `# ui: input name Your name`"
                    ));
                }
                if !input_names.insert(name.to_owned()) {
                    return Err(format!(
                        "line {line}: duplicate `# ui: input {name}` field name"
                    ));
                }
                let placeholder = if placeholder.is_empty() {
                    name.to_owned()
                } else {
                    unquote(placeholder)
                };
                check_gui_text(line, "input placeholder", &placeholder)?;
                let attrs = parse_input_attrs(line, attr_text)?;
                let input_type = attrs.input_type.unwrap_or_else(|| "text".to_owned());
                let text_like = matches!(
                    input_type.as_str(),
                    "text" | "email" | "password" | "tel" | "url"
                );
                widgets.push(UiWidget::Input {
                    name: name.to_owned(),
                    placeholder,
                    input_type,
                    required: attrs.required,
                    minlength: attrs.minlength,
                    // A default cap bounds the generated payload even
                    // when the declaration sets no maxlength.
                    maxlength: if text_like {
                        Some(attrs.maxlength.unwrap_or(DEFAULT_GUI_MAXLENGTH))
                    } else {
                        None
                    },
                    min: attrs.min,
                    max: attrs.max,
                    pattern: attrs.pattern,
                    line,
                });
            }
            "" => {
                return Err(format!(
                    "line {line}: `# ui:` needs a widget kind: label, input or button"
                ));
            }
            other => {
                return Err(format!(
                    "line {line}: unknown `# ui:` widget `{other}`; use label, input or button"
                ));
            }
        }
    }
    Ok(widgets)
}

/// JSON for embedding in the preview's `<script>`: `json_escape` plus
/// `<`, `>` and `&` as unicode escapes, so declaration text can never
/// close the script element or start markup.
fn script_json_string(text: &str) -> String {
    format!(
        "\"{}\"",
        json_escape(text)
            .replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('&', "\\u0026")
    )
}

/// Render the interactive HTML preview: a real `<form>` whose inputs
/// carry the declared validation attributes. Submitting validates in
/// the browser (native constraints plus a whitespace-only check for
/// required text fields), then generates the `ow run` command and
/// args JSON, shows both, and downloads the JSON. The app itself
/// never runs in the browser and no data leaves the page. Every piece
/// of declaration text is escaped, in element text, in attributes and
/// in the embedded script data alike. Colors follow the OpenWork
/// palette from `docs/gui.md`.
pub(crate) fn render_gui_html(title: &str, app_file: &str, widgets: &[UiWidget]) -> String {
    let title_html = html_escape(title);
    let mut body = String::new();
    let mut inputs_json = Vec::new();
    let mut has_button = false;
    for widget in widgets {
        let line = match widget {
            UiWidget::Label { line, .. }
            | UiWidget::Button { line, .. }
            | UiWidget::Input { line, .. } => *line,
        };
        body.push_str(&format!(
            "      <!-- # ui: declaration at line {line} -->\n"
        ));
        match widget {
            UiWidget::Label { text, .. } => {
                body.push_str(&format!(
                    "      <p class=\"label\">{}</p>\n",
                    html_escape(text)
                ));
            }
            UiWidget::Button { text, handler, .. } => {
                has_button = true;
                let handler = match handler {
                    Some(name) => format!(" data-handler=\"{}\"", html_escape(name)),
                    None => String::new(),
                };
                body.push_str(&format!(
                    "      <button type=\"submit\"{handler}>{}</button>\n",
                    html_escape(text)
                ));
            }
            UiWidget::Input {
                name,
                placeholder,
                input_type,
                required,
                minlength,
                maxlength,
                min,
                max,
                pattern,
                ..
            } => {
                inputs_json.push(format!(
                    "{{\"name\":{},\"type\":{},\"required\":{}}}",
                    script_json_string(name),
                    script_json_string(input_type),
                    required
                ));
                let id = html_escape(&format!("ow-{name}"));
                let placeholder_html = html_escape(placeholder);
                let mut attrs = String::new();
                if *required {
                    attrs.push_str(" required");
                }
                if let Some(minlength) = minlength {
                    attrs.push_str(&format!(" minlength=\"{minlength}\""));
                }
                if let Some(maxlength) = maxlength {
                    attrs.push_str(&format!(" maxlength=\"{maxlength}\""));
                }
                if let Some(min) = min {
                    attrs.push_str(&format!(" min=\"{}\"", html_escape(min)));
                }
                if let Some(max) = max {
                    attrs.push_str(&format!(" max=\"{}\"", html_escape(max)));
                }
                if let Some(pattern) = pattern {
                    attrs.push_str(&format!(" pattern=\"{}\"", html_escape(pattern)));
                }
                if input_type == "checkbox" {
                    body.push_str(&format!(
                        "      <div class=\"field checkbox\">\n        <input id=\"{id}\" name=\"{}\" type=\"checkbox\"{attrs}>\n        <label for=\"{id}\">{placeholder_html}</label>\n      </div>\n",
                        html_escape(name)
                    ));
                } else {
                    body.push_str(&format!(
                        "      <div class=\"field\">\n        <label for=\"{id}\">{placeholder_html}</label>\n        <input id=\"{id}\" name=\"{}\" type=\"{}\" placeholder=\"{placeholder_html}\" autocomplete=\"off\"{attrs}>\n      </div>\n",
                        html_escape(name),
                        html_escape(input_type)
                    ));
                }
            }
        }
    }
    if !has_button {
        body.push_str("      <button type=\"submit\">Run</button>\n");
    }
    let download_name = format!(
        "{}-args.json",
        app_file
            .strip_suffix(".ow")
            .unwrap_or(app_file)
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>()
    );
    let preview_data = format!(
        "{{\"app\":{},\"title\":{},\"inputs\":[{}]}}",
        script_json_string(app_file),
        script_json_string(title),
        inputs_json.join(",")
    );
    format!(
        "<!DOCTYPE html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\n\
         <title>{title_html} - OpenWork preview</title>\n\
         <style>\n\
         body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; \
         background: #FBF7F2; color: #241C16; \
         font-family: system-ui, -apple-system, \"Segoe UI\", sans-serif; }}\n\
         main {{ width: min(26rem, calc(100vw - 2rem)); margin: 2rem 0; padding: 1.5rem; \
         background: #FFFFFF; border: 1px solid #E7DCCB; border-radius: 1rem; \
         box-shadow: 0 0.5rem 2rem rgba(36, 28, 22, 0.08); }}\n\
         h1 {{ margin: 0 0 1rem; font-size: 1.4rem; }}\n\
         h2 {{ margin: 1rem 0 0.4rem; font-size: 1rem; }}\n\
         .label {{ margin: 0.75rem 0; }}\n\
         .field {{ margin: 0.75rem 0; }}\n\
         .field label {{ display: block; margin-bottom: 0.3rem; font-size: 0.9rem; }}\n\
         .field input {{ box-sizing: border-box; width: 100%; padding: 0.55rem 0.7rem; \
         border: 1px solid #CBBFA9; border-radius: 0.5rem; font: inherit; }}\n\
         .field.checkbox {{ display: flex; align-items: center; gap: 0.5rem; }}\n\
         .field.checkbox input {{ width: auto; }}\n\
         .field.checkbox label {{ display: inline; margin: 0; }}\n\
         button {{ margin: 0.75rem 0.5rem 0.75rem 0; padding: 0.55rem 1.1rem; border: 0; \
         border-radius: 0.5rem; background: #B4553A; color: #FFFFFF; font: inherit; \
         cursor: pointer; }}\n\
         button:hover {{ background: #9C4630; }}\n\
         pre {{ overflow-x: auto; padding: 0.7rem; border: 1px solid #E7DCCB; \
         border-radius: 0.5rem; background: #FBF7F2; font-size: 0.85rem; }}\n\
         footer {{ margin-top: 1.25rem; font-size: 0.8rem; color: #7A6A58; }}\n\
         @media (prefers-color-scheme: dark) {{\n\
         body {{ background: #241C16; color: #FBF7F2; }}\n\
         main {{ background: #32261D; border-color: #4A382A; }}\n\
         .field input {{ background: #241C16; color: #FBF7F2; border-color: #5C4736; }}\n\
         pre {{ background: #241C16; border-color: #4A382A; }}\n\
         footer {{ color: #C9B8A3; }}\n\
         }}\n\
         </style>\n\
         </head>\n\
         <body>\n\
         <main>\n\
         <h1>{title_html}</h1>\n\
         <form id=\"ow-form\">\n\
         {body}\
         </form>\n\
         <section id=\"ow-result\" hidden>\n\
         <h2>Command</h2>\n\
         <pre id=\"ow-command\"></pre>\n\
         <h2>Args JSON</h2>\n\
         <pre id=\"ow-json\"></pre>\n\
         <p><a id=\"ow-download\" href=\"#\" download=\"{download_name}\">Download args JSON</a></p>\n\
         </section>\n\
         <footer>Interactive preview generated by <code>ow gui</code>: submitting \
         validates the form and downloads the command/args JSON. The app itself \
         does not run in the browser and nothing is sent anywhere.</footer>\n\
         </main>\n\
         <script>\n\
         \"use strict\";\n\
         const OW_PREVIEW = {preview_data};\n\
         function owShellQuote(value) {{\n\
         \x20 if (/^[A-Za-z0-9_@%+=:,./-]+$/.test(value)) return value;\n\
         \x20 return \"'\" + value.replace(/'/g, \"'\\\\''\") + \"'\";\n\
         }}\n\
         function owBuildPayload(entries, handler, action) {{\n\
         \x20 const args = {{}};\n\
         \x20 const command = [\"ow\", \"run\", OW_PREVIEW.app, \"--\"];\n\
         \x20 for (const entry of entries) {{\n\
         \x20   args[entry.name] = entry.value;\n\
         \x20   if (entry.type === \"checkbox\") {{\n\
         \x20     if (entry.value) command.push(\"--\" + entry.name);\n\
         \x20   }} else if (entry.value !== \"\" && entry.value !== null) {{\n\
         \x20     command.push(\"--\" + entry.name, String(entry.value));\n\
         \x20   }}\n\
         \x20 }}\n\
         \x20 return {{\n\
         \x20   app: OW_PREVIEW.app,\n\
         \x20   handler: handler || null,\n\
         \x20   action: action || null,\n\
         \x20   args: args,\n\
         \x20   command: command,\n\
         \x20   command_line: command.map(owShellQuote).join(\" \")\n\
         \x20 }};\n\
         }}\n\
         if (typeof document !== \"undefined\") {{\n\
         \x20 const form = document.getElementById(\"ow-form\");\n\
         \x20 form.addEventListener(\"input\", (event) => {{\n\
         \x20   if (event.target && event.target.setCustomValidity) event.target.setCustomValidity(\"\");\n\
         \x20 }});\n\
         \x20 form.addEventListener(\"submit\", (event) => {{\n\
         \x20   event.preventDefault();\n\
         \x20   const entries = [];\n\
         \x20   for (const spec of OW_PREVIEW.inputs) {{\n\
         \x20     const field = form.elements[spec.name];\n\
         \x20     field.setCustomValidity(\"\");\n\
         \x20     let value;\n\
         \x20     if (spec.type === \"checkbox\") {{\n\
         \x20       value = field.checked;\n\
         \x20     }} else if (spec.type === \"number\") {{\n\
         \x20       value = field.value === \"\" ? null : Number(field.value);\n\
         \x20       if (value !== null && !Number.isFinite(value)) field.setCustomValidity(\"Enter a number.\");\n\
         \x20     }} else {{\n\
         \x20       value = field.value;\n\
         \x20       if (spec.required && spec.type !== \"password\" && value.trim() === \"\") {{\n\
         \x20         field.setCustomValidity(\"This field is required.\");\n\
         \x20       }}\n\
         \x20     }}\n\
         \x20     entries.push({{ name: spec.name, type: spec.type, value: value }});\n\
         \x20   }}\n\
         \x20   if (!form.reportValidity()) return;\n\
         \x20   const submitter = event.submitter || null;\n\
         \x20   const handler = submitter && submitter.dataset ? submitter.dataset.handler : null;\n\
         \x20   const action = handler || (submitter ? submitter.textContent.trim() : null);\n\
         \x20   const payload = owBuildPayload(entries, handler, action);\n\
         \x20   const json = JSON.stringify(payload, null, 2) + \"\\n\";\n\
         \x20   document.getElementById(\"ow-command\").textContent = payload.command_line;\n\
         \x20   document.getElementById(\"ow-json\").textContent = json;\n\
         \x20   const link = document.getElementById(\"ow-download\");\n\
         \x20   if (link.dataset.url) URL.revokeObjectURL(link.dataset.url);\n\
         \x20   link.dataset.url = URL.createObjectURL(new Blob([json], {{ type: \"application/json\" }}));\n\
         \x20   link.href = link.dataset.url;\n\
         \x20   document.getElementById(\"ow-result\").hidden = false;\n\
         \x20   link.click();\n\
         \x20 }});\n\
         }}\n\
         </script>\n\
         </body>\n\
         </html>\n"
    )
}

/// `ow gui <file.ow> [-o out.html]`
pub(crate) fn gui_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<&str> = None;
    let mut output: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                if output.is_some() {
                    return Err(format!("output given twice\n{GUI_USAGE}"));
                }
                let Some(value) = args.get(i + 1) else {
                    return Err(format!("`-o` needs an output path\n{GUI_USAGE}"));
                };
                output = Some(value.clone());
                i += 2;
            }
            "-h" | "--help" => {
                println!("{GUI_USAGE}");
                println!(
                    "render `# ui: label|input|button` comment declarations as an interactive HTML form preview"
                );
                println!(
                    "inputs accept validation attributes after `|`, for example `# ui: input email Email | type=email required`"
                );
                return Ok(0);
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option `{flag}`\n{GUI_USAGE}"));
            }
            candidate => {
                if path.is_some() {
                    return Err(format!("gui takes one file\n{GUI_USAGE}"));
                }
                path = Some(candidate);
                i += 1;
            }
        }
    }
    let Some(path) = path else {
        return Err(GUI_USAGE.to_owned());
    };
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.len() > MAX_GUI_SOURCE_BYTES {
            return Err(format!(
                "{path} is {} bytes, more than the {MAX_GUI_SOURCE_BYTES} byte limit for a GUI preview source",
                metadata.len()
            ));
        }
    }
    let source = read_ow(path)?;
    let widgets = parse_ui_widgets(&source).map_err(|e| format!("{path}: {e}"))?;
    if widgets.is_empty() {
        return Err(format!(
            "{path}: no `# ui:` declarations found; add lines such as \
             `# ui: label Hello`, `# ui: input name Your name` or \
             `# ui: button Save -> save`"
        ));
    }
    let title = Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("OpenWork app");
    let app_file = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("app.ow");
    let html = render_gui_html(title, app_file, &widgets);
    match output {
        Some(out) => {
            fs::write(&out, &html).map_err(|e| format!("cannot write {out}: {e}"))?;
            println!(
                "wrote {out} ({} widget(s), interactive preview)",
                widgets.len()
            );
        }
        None => print!("{html}"),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(findings: &[LintFinding]) -> Vec<&'static str> {
        findings.iter().map(|finding| finding.rule).collect()
    }

    #[test]
    fn builtin_table_matches_the_framework_count() {
        assert_eq!(BUILTINS.len(), 73);
        let unique: BTreeSet<&&str> = BUILTINS.iter().collect();
        assert_eq!(unique.len(), BUILTINS.len());
    }

    #[test]
    fn lexer_separates_strings_comments_and_interpolation() {
        let lexed = lex("let x = 1 # TODO here\nprint \"TODO ${len(x)} # not a comment\"\n");
        assert_eq!(lexed.comments.len(), 1);
        let idents: Vec<&str> = lexed
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Ident)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(idents, ["let", "x", "print", "len", "x"]);
        let strings: Vec<&str> = lexed
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Str)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(strings, ["TODO  # not a comment"]);
    }

    #[test]
    fn lint_flags_todo_markers_in_comments_only() {
        let source = "# TODO: finish this\nprint \"TODO in a string is a debug print\"\n# a todoist list is fine\n";
        let findings = lint_source("app.ow", source, false);
        assert_eq!(rules(&findings), ["todo", "debug-print"]);
        assert_eq!(findings[0].line, 1);
        assert!(findings[0].message.contains("TODO"));
    }

    #[test]
    fn lint_flags_debug_prints_and_no_print_flags_all() {
        let source = "print \"hello\"\nprint \"debug: value is \" + str(1)\nlet tmp_value = 2\nprint tmp_value\n";
        let findings = lint_source("app.ow", source, false);
        assert_eq!(rules(&findings), ["debug-print", "debug-print"]);
        assert_eq!(findings[0].line, 2);
        assert_eq!(findings[1].line, 4);
        let strict = lint_source("app.ow", "print \"hello\"\nprint 1\n", true);
        assert_eq!(strict.len(), 2);
        assert!(lint_source("app.ow", "print \"hello\"\n", false).is_empty());
    }

    #[test]
    fn lint_unused_let_simple_cases() {
        // Used later, used in interpolation, `_` prefix: all clean.
        let clean = "let a = 1\nlet _ignored = 2\nlet b = 3\nprint a\nprint \"b=${b}\"\n";
        assert!(lint_source("app.ow", clean, false).is_empty());
        // Never used, self-reference in the initializer, and a member
        // name with the same spelling do not count as uses.
        let dirty =
            "let unused = 1\nlet selfish = selfish + 1\nlet visits = 0\nprint greet.visits\n";
        let findings = lint_source("app.ow", dirty, false);
        assert_eq!(rules(&findings), ["unused-let", "unused-let", "unused-let"]);
        assert_eq!(findings[0].line, 1);
        assert!(findings[0].message.contains("`unused`"));
        // One-line block: the use after the initializer still counts.
        let one_line = "fn f() { let x = 1 return x }\nprint f()\n";
        assert!(lint_source("app.ow", one_line, false).is_empty());
    }

    #[test]
    fn profile_counts_functions_loops_and_builtins() {
        let source = "\
# a small app
fn fact(n) {
  if n <= 1 { return 1 }
  return n * fact(n - 1)
}
fn greet(name, title = \"Mr.\") {
  return title + \" \" + name
}
let xs = [1, 2, 3]
for x in xs {
  while x > 10 {
    print len(str(x))
  }
}
print greet(\"Ada\")
print greet.len(xs)
";
        let report = profile_source("app.ow", source);
        assert_eq!(report.functions.len(), 2);
        assert_eq!(report.functions[0].name, "fact");
        assert_eq!(report.functions[0].params, 1);
        assert!(report.functions[0].recursive);
        assert_eq!(report.functions[1].params, 2);
        assert!(!report.functions[1].recursive);
        assert_eq!(report.for_loops, 1);
        assert_eq!(report.while_loops, 1);
        assert_eq!(report.max_loop_depth, 2);
        assert_eq!(report.branches, 1);
        assert_eq!(report.prints, 3);
        // len and str are built-ins; the recursive fact call and the
        // greet call are user calls, and greet.len is a member call,
        // none of them counted as built-ins.
        assert_eq!(report.builtin_total, 2);
        assert_eq!(
            report.builtin_calls,
            [("len".to_owned(), 1), ("str".to_owned(), 1)]
        );
        assert_eq!(report.user_calls, 2);
        assert_eq!(report.member_calls, 1);
        assert_eq!(report.comment_lines, 1);
        assert!(report.notes.iter().any(|note| note.contains("nest 2")));
        assert!(report.notes.iter().any(|note| note.contains("fact")));
        let json = profile_json(&report);
        assert!(json.contains("\"max_loop_depth\":2"));
        assert!(json.contains("\"name\":\"fact\""));
    }

    #[test]
    fn profile_shadowed_builtin_counts_as_user_call() {
        let source = "fn len(x) { return 0 }\nprint len([1])\nprint upper(\"a\")\n";
        let report = profile_source("app.ow", source);
        assert_eq!(report.user_calls, 1);
        assert_eq!(report.builtin_calls, [("upper".to_owned(), 1)]);
    }

    #[test]
    fn gui_parses_declarations_and_ignores_strings() {
        let source = "\
# ui: label Welcome back
print \"# ui: label not a widget\"
# ui: input name Your name
# ui: input city
# ui: button \"Save now\" -> save
# ui: button Cancel
let name = input(\"Name: \")
";
        let widgets = parse_ui_widgets(source).expect("widgets");
        assert_eq!(widgets.len(), 5);
        assert_eq!(
            widgets[0],
            UiWidget::Label {
                text: "Welcome back".to_owned(),
                line: 1
            }
        );
        assert_eq!(
            widgets[1],
            UiWidget::Input {
                name: "name".to_owned(),
                placeholder: "Your name".to_owned(),
                input_type: "text".to_owned(),
                required: false,
                minlength: None,
                maxlength: Some(DEFAULT_GUI_MAXLENGTH),
                min: None,
                max: None,
                pattern: None,
                line: 3
            }
        );
        assert_eq!(
            widgets[3],
            UiWidget::Button {
                text: "Save now".to_owned(),
                handler: Some("save".to_owned()),
                line: 5
            }
        );
        assert_eq!(
            widgets[4],
            UiWidget::Button {
                text: "Cancel".to_owned(),
                handler: None,
                line: 6
            }
        );
    }

    #[test]
    fn gui_rejects_bad_declarations_with_line_numbers() {
        let unknown = parse_ui_widgets("# ui: slider Volume\n").unwrap_err();
        assert!(
            unknown.contains("line 1") && unknown.contains("slider"),
            "{unknown}"
        );
        let empty = parse_ui_widgets("print 1\n# ui: label\n").unwrap_err();
        assert!(empty.contains("line 2"), "{empty}");
        let duplicate = parse_ui_widgets("# ui: input name A\n# ui: input name B\n").unwrap_err();
        assert!(
            duplicate.contains("line 2") && duplicate.contains("duplicate"),
            "{duplicate}"
        );
        let bad_name = parse_ui_widgets("# ui: input 9lives Name\n").unwrap_err();
        assert!(bad_name.contains("line 1"), "{bad_name}");
    }

    #[test]
    fn gui_html_escapes_everything() {
        let widgets = parse_ui_widgets(
            "# ui: label <script>alert(\"x\")</script> & more\n\
             # ui: input name \" onmouseover=\"evil\n\
             # ui: button <b>Go</b> -> go\n",
        )
        .expect("widgets");
        let html = render_gui_html("<title>", "app.ow", &widgets);
        assert!(html.contains("&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; more"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("placeholder=\"&quot; onmouseover=&quot;evil\""));
        assert!(html.contains("data-handler=\"go\""));
        assert!(html.contains("&lt;b&gt;Go&lt;/b&gt;"));
        assert!(html.contains("<title>&lt;title&gt; - OpenWork preview</title>"));
        // Exactly one script element: the preview's own. Declaration
        // text inside its data is unicode-escaped, never raw markup.
        assert_eq!(html.matches("<script>").count(), 1);
        assert_eq!(html.matches("</script>").count(), 1);
        assert!(html.contains("Content-Security-Policy"));
    }

    #[test]
    fn gui_input_validation_attributes_parse_and_render() {
        let widgets = parse_ui_widgets(
            "# ui: input email Email address | type=email required maxlength=80\n\
             # ui: input age Age | type=number min=0 max=120\n\
             # ui: input code Code | pattern=[A-Z]{3}-[0-9]{2} minlength=6\n\
             # ui: input agree I agree | type=checkbox required\n\
             # ui: button Save -> save\n",
        )
        .expect("widgets");
        match &widgets[0] {
            UiWidget::Input {
                input_type,
                required,
                maxlength,
                ..
            } => {
                assert_eq!(input_type, "email");
                assert!(*required);
                assert_eq!(*maxlength, Some(80));
            }
            other => panic!("expected input, got {other:?}"),
        }
        let html = render_gui_html("demo", "demo.ow", &widgets);
        assert!(html.contains("type=\"email\""));
        assert!(html.contains("required"));
        assert!(html.contains("maxlength=\"80\""));
        assert!(html.contains("type=\"number\""));
        assert!(html.contains("min=\"0\""));
        assert!(html.contains("max=\"120\""));
        assert!(html.contains("pattern=\"[A-Z]{3}-[0-9]{2}\""));
        assert!(html.contains("minlength=\"6\""));
        assert!(html.contains("type=\"checkbox\""));
        // Submit generates the command/args JSON and downloads it.
        assert!(html.contains("<form id=\"ow-form\">"));
        assert!(html.contains("owBuildPayload"));
        assert!(html.contains("command_line"));
        assert!(html.contains("createObjectURL"));
        assert!(html.contains("download=\"demo-args.json\""));
        assert!(html.contains("\"app\":\"demo.ow\""));
        assert!(html.contains("reportValidity"));
        // No declared button: a default submit button appears.
        let no_button = parse_ui_widgets("# ui: input name Name\n").expect("widgets");
        let html = render_gui_html("demo", "demo.ow", &no_button);
        assert!(html.contains("<button type=\"submit\">Run</button>"));
        assert!(html.contains("maxlength=\"1000\""));
    }

    #[test]
    fn gui_rejects_invalid_validation_attributes() {
        for (source, needle) in [
            ("# ui: input a A | type=slider\n", "unknown input type"),
            (
                "# ui: input a A | bogus=1\n",
                "unknown `# ui: input` attribute",
            ),
            ("# ui: input a A | required required\n", "duplicate"),
            (
                "# ui: input a A | type=number maxlength=3\n",
                "do not apply",
            ),
            (
                "# ui: input a A | min=5 max=2 type=number\n",
                "more than max",
            ),
            (
                "# ui: input a A | minlength=9 maxlength=2\n",
                "more than maxlength",
            ),
            ("# ui: input a A | type=date min=2026-13-01\n", "not a date"),
            ("# ui: input a A | min=1\n", "only apply"),
            ("# ui: input a A | maxlength=99999\n", "limit"),
            ("# ui: input a A | required=yes\n", "takes no value"),
        ] {
            let error = parse_ui_widgets(source).unwrap_err();
            assert!(
                error.contains("line 1") && error.contains(needle),
                "{source}: {error}"
            );
        }
        // Widget count is capped.
        let many = "# ui: label x\n".repeat(MAX_GUI_WIDGETS + 1);
        assert!(parse_ui_widgets(&many).unwrap_err().contains("capped"));
    }

    #[test]
    fn commands_reject_bad_arguments() {
        assert!(lint_command(&[]).unwrap_err().contains("usage: ow lint"));
        assert!(lint_command(&["--nope".to_owned()])
            .unwrap_err()
            .contains("unknown option"));
        assert!(lint_command(&["app.py".to_owned()])
            .unwrap_err()
            .contains("not a `.ow` file"));
        assert!(profile_command(&["a.ow".to_owned(), "b.ow".to_owned()])
            .unwrap_err()
            .contains("one file"));
        assert!(gui_command(&["app.ow".to_owned(), "-o".to_owned()])
            .unwrap_err()
            .contains("needs an output path"));
        assert_eq!(lint_command(&["--help".to_owned()]).unwrap(), 0);
        assert_eq!(profile_command(&["--help".to_owned()]).unwrap(), 0);
        assert_eq!(gui_command(&["--help".to_owned()]).unwrap(), 0);
    }

    fn temp_ow(name: &str, source: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "ow-platform-b-test-{}-{name}.ow",
            std::process::id()
        ));
        fs::write(&path, source).expect("write temp .ow");
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn commands_run_against_real_files() {
        let clean = temp_ow("clean", "let x = 1\nprint x\n");
        assert_eq!(lint_command(std::slice::from_ref(&clean)).unwrap(), 0);
        assert_eq!(profile_command(std::slice::from_ref(&clean)).unwrap(), 0);
        assert_eq!(
            profile_command(&[clean.clone(), "--json".to_owned()]).unwrap(),
            0
        );
        let _ = fs::remove_file(&clean);

        let dirty = temp_ow("dirty", "# TODO later\nlet unused = 1\n");
        assert_eq!(lint_command(std::slice::from_ref(&dirty)).unwrap(), 1);
        let _ = fs::remove_file(&dirty);

        let app = temp_ow(
            "gui",
            "# ui: label Hi\n# ui: button Go -> go\nprint \"hi\"\n",
        );
        let out = format!("{app}.html");
        assert_eq!(
            gui_command(&[app.clone(), "-o".to_owned(), out.clone()]).unwrap(),
            0
        );
        let html = fs::read_to_string(&out).expect("html written");
        assert!(html.contains("<p class=\"label\">Hi</p>"));
        assert!(html.contains("data-handler=\"go\""));
        assert!(html.contains("<form id=\"ow-form\">"));
        assert!(html.contains("type=\"submit\""));
        let _ = fs::remove_file(&out);
        let _ = fs::remove_file(&app);

        let plain = temp_ow("plain", "print \"hi\"\n");
        let error = gui_command(std::slice::from_ref(&plain)).unwrap_err();
        assert!(error.contains("no `# ui:` declarations"), "{error}");
        let _ = fs::remove_file(&plain);
    }
}
