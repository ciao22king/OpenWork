//! Static analysis for editors: structured diagnostics, the symbols a
//! source defines, and the built-in/keyword tables hover and completion
//! need. This is what `ow lsp` serves; it never executes the program.

use std::path::Path;

use crate::lexer::{lex, TokenKind};
use crate::Error;

/// One problem found by [`analyze_source`]. Line and column are 1-based,
/// the column counted in characters; column 0 means no column is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub message: String,
    /// The file the problem belongs to, when it is not the analyzed
    /// source itself (an imported module).
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Variable,
    Import,
}

/// One name a source defines. Line and column are 1-based, the column
/// counted in characters and pointing at the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
    pub column: usize,
    /// For a function, its parameter list as written (`a, b = 1`); for an
    /// import, the imported path; empty for a variable.
    pub detail: String,
    /// True for a top-level definition: what a module exports and what
    /// document symbols list. Parameters and locals are not symbols.
    pub top_level: bool,
}

/// One `import` in a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportInfo {
    pub alias: String,
    pub path: String,
    pub line: usize,
    pub column: usize,
}

/// The result of [`analyze_source`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    pub imports: Vec<ImportInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinInfo {
    pub name: &'static str,
    pub signature: &'static str,
    pub detail: &'static str,
    pub category: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeywordInfo {
    pub name: &'static str,
    pub detail: &'static str,
}

/// Every built-in function, kept in step with `docs/language.md`, the
/// arity table in the parser and the VS Code extension table.
pub fn builtins() -> &'static [BuiltinInfo] {
    BUILTINS
}

pub fn builtin_info(name: &str) -> Option<&'static BuiltinInfo> {
    BUILTINS.iter().find(|entry| entry.name == name)
}

pub fn keywords() -> &'static [KeywordInfo] {
    KEYWORDS
}

pub fn keyword_info(name: &str) -> Option<&'static KeywordInfo> {
    KEYWORDS.iter().find(|entry| entry.name == name)
}

/// Analyze a source without executing it: the same validation `ow check`
/// runs (imports resolved against `base_dir` when given, so a problem in
/// an imported module is reported with that module as its source), plus
/// the symbols and imports the source defines. Symbols come from the
/// token stream, so they are available even while the source has a
/// syntax error further down.
pub fn analyze_source(source: &str, base_dir: Option<&Path>, name: &str) -> Analysis {
    let stripped = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut analysis = scan_symbols(stripped);
    let checked = match base_dir {
        Some(base) => crate::compile_with_base(source, base, name).map(|_| ()),
        None => crate::compile(source).map(|_| ()),
    };
    if let Err(error) = checked {
        analysis.diagnostics.push(diagnostic_of(error, name));
    }
    analysis
}

fn diagnostic_of(error: Error, name: &str) -> Diagnostic {
    let source = match error.source {
        Some(source) if source != name => Some(source),
        _ => None,
    };
    Diagnostic {
        line: error.line.max(1),
        column: error.column,
        message: error.message,
        source,
    }
}

/// The symbols and imports of a source, from its tokens. A source that
/// does not lex yields whatever was scanned before the bad token is not
/// attempted: lexing is all-or-nothing, so a lex error means no symbols
/// (the diagnostic still reports the error).
fn scan_symbols(source: &str) -> Analysis {
    let mut analysis = Analysis::default();
    let tokens = match lex(source) {
        Ok(tokens) => tokens,
        Err(_) => return analysis,
    };
    let mut depth: i32 = 0;
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match &token.kind {
            TokenKind::LeftBrace => depth += 1,
            TokenKind::RightBrace => depth = (depth - 1).max(0),
            TokenKind::Identifier(word) => match word.as_str() {
                "fn" => {
                    if let Some(name_token) = tokens.get(index + 1) {
                        if let TokenKind::Identifier(name) = &name_token.kind {
                            analysis.symbols.push(Symbol {
                                name: name.clone(),
                                kind: SymbolKind::Function,
                                line: name_token.line,
                                column: name_token.column,
                                detail: parameter_list(
                                    source,
                                    name_token.line,
                                    name_token.column + name.chars().count(),
                                ),
                                top_level: depth == 0,
                            });
                        }
                    }
                }
                "let" => {
                    if let Some(name_token) = tokens.get(index + 1) {
                        if let TokenKind::Identifier(name) = &name_token.kind {
                            analysis.symbols.push(Symbol {
                                name: name.clone(),
                                kind: SymbolKind::Variable,
                                line: name_token.line,
                                column: name_token.column,
                                detail: String::new(),
                                top_level: depth == 0,
                            });
                        }
                    }
                }
                "import" if depth == 0 => {
                    if let Some(path_token) = tokens.get(index + 1) {
                        if let TokenKind::String(path) = &path_token.kind {
                            let (alias, alias_token) = match (
                                tokens.get(index + 2),
                                tokens.get(index + 3),
                            ) {
                                (Some(as_token), Some(alias_token)) if matches!(&as_token.kind, TokenKind::Identifier(w) if w == "as") => {
                                    match &alias_token.kind {
                                        TokenKind::Identifier(alias) => {
                                            (alias.clone(), Some(alias_token.clone()))
                                        }
                                        _ => (file_stem(path), None),
                                    }
                                }
                                _ => (file_stem(path), None),
                            };
                            let (line, column) = match &alias_token {
                                Some(token) => (token.line, token.column),
                                None => (path_token.line, path_token.column),
                            };
                            analysis.imports.push(ImportInfo {
                                alias: alias.clone(),
                                path: path.clone(),
                                line,
                                column,
                            });
                            analysis.symbols.push(Symbol {
                                name: alias,
                                kind: SymbolKind::Import,
                                line,
                                column,
                                detail: path.clone(),
                                top_level: true,
                            });
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
        index += 1;
    }
    analysis
}

fn file_stem(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.strip_suffix(".ow").unwrap_or(base).to_owned()
}

/// The parameter list after a function name, as written on that line:
/// the text between the first `(` at or after `column` and its `)`.
fn parameter_list(source: &str, line: usize, column: usize) -> String {
    let Some(text) = source.lines().nth(line.saturating_sub(1)) else {
        return String::new();
    };
    let rest: String = text.chars().skip(column.saturating_sub(1)).collect();
    let Some(open) = rest.find('(') else {
        return String::new();
    };
    let Some(close) = rest[open..].find(')') else {
        return String::new();
    };
    rest[open + 1..open + close].trim().to_owned()
}

/// Format a source the way `ow fmt` does: two-space indentation by brace
/// depth, the file's own line endings kept.
pub fn format_source(source: &str) -> String {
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
            output.truncate(output.len() - 1);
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

pub(crate) const BUILTINS: &[BuiltinInfo] = &[
    BuiltinInfo { name: "str", signature: "str(value)", detail: "The value as text.", category: "Text" },
    BuiltinInfo { name: "num", signature: "num(text)", detail: "The text as a number; an error if it is not a number.", category: "Text" },
    BuiltinInfo { name: "upper", signature: "upper(text)", detail: "Text in upper case.", category: "Text" },
    BuiltinInfo { name: "lower", signature: "lower(text)", detail: "Text in lower case.", category: "Text" },
    BuiltinInfo { name: "trim", signature: "trim(text)", detail: "Text without leading and trailing spaces.", category: "Text" },
    BuiltinInfo { name: "len", signature: "len(value)", detail: "Characters of a text, elements of a list, or entries of a map.", category: "Text" },
    BuiltinInfo { name: "contains", signature: "contains(container, part)", detail: "True if the text, list, or map contains the part, value, or key.", category: "Text" },
    BuiltinInfo { name: "starts", signature: "starts(text, prefix)", detail: "True if the text starts with the prefix.", category: "Text" },
    BuiltinInfo { name: "ends", signature: "ends(text, suffix)", detail: "True if the text ends with the suffix.", category: "Text" },
    BuiltinInfo { name: "replace", signature: "replace(text, from, to)", detail: "Text with every occurrence of `from` changed to `to`.", category: "Text" },
    BuiltinInfo { name: "split", signature: "split(text, separator?)", detail: "List of parts; without a separator it splits on whitespace.", category: "Text" },
    BuiltinInfo { name: "join", signature: "join(list, separator)", detail: "Text built by joining the elements with the separator.", category: "Text" },
    BuiltinInfo { name: "index", signature: "index(container, part)", detail: "Position of the part or value, or -1 when absent.", category: "Text" },
    BuiltinInfo { name: "repeat", signature: "repeat(text, count)", detail: "The text repeated count times.", category: "Text" },
    BuiltinInfo { name: "sub", signature: "sub(text, start, length)", detail: "Length characters of the text from start.", category: "Text" },
    BuiltinInfo { name: "append", signature: "append(list, value)", detail: "A new list with the value at the end.", category: "Lists" },
    BuiltinInfo { name: "sort", signature: "sort(list)", detail: "A new list in ascending order (all numbers or all texts, stable).", category: "Lists" },
    BuiltinInfo { name: "reverse", signature: "reverse(list)", detail: "A new list in reverse order.", category: "Lists" },
    BuiltinInfo { name: "put", signature: "put(map, key, value)", detail: "A new map with key set to value; the original is unchanged.", category: "Maps" },
    BuiltinInfo { name: "remove", signature: "remove(map, key)", detail: "A new map without key (unchanged if the key is absent).", category: "Maps" },
    BuiltinInfo { name: "keys", signature: "keys(map)", detail: "List of keys, in insertion order.", category: "Maps" },
    BuiltinInfo { name: "values", signature: "values(map)", detail: "List of values, in insertion order.", category: "Maps" },
    BuiltinInfo { name: "has", signature: "has(map, key)", detail: "True if the map has the key.", category: "Maps" },
    BuiltinInfo { name: "merge", signature: "merge(a, b)", detail: "A new map with both; on a shared key, b wins.", category: "Maps" },
    BuiltinInfo { name: "json_parse", signature: "json_parse(text)", detail: "The value the JSON describes: objects become maps, arrays become lists.", category: "JSON" },
    BuiltinInfo { name: "json_stringify", signature: "json_stringify(value, pretty?)", detail: "JSON text; pretty indents with two spaces.", category: "JSON" },
    BuiltinInfo { name: "csv_parse", signature: "csv_parse(text, options?)", detail: "Rows of a CSV text as lists of texts; options: delimiter (one character), headers (true returns maps).", category: "CSV" },
    BuiltinInfo { name: "csv_stringify", signature: "csv_stringify(rows, options?)", detail: "CSV text from a list of lists or a list of maps (first map keys become the header). Option: delimiter.", category: "CSV" },
    BuiltinInfo { name: "abs", signature: "abs(number)", detail: "Absolute value.", category: "Numbers" },
    BuiltinInfo { name: "sqrt", signature: "sqrt(number)", detail: "Square root; an error for a negative number.", category: "Numbers" },
    BuiltinInfo { name: "pow", signature: "pow(base, exponent)", detail: "Base raised to the exponent.", category: "Numbers" },
    BuiltinInfo { name: "clamp", signature: "clamp(value, min, max)", detail: "Value limited to the range.", category: "Numbers" },
    BuiltinInfo { name: "min", signature: "min(a, b)", detail: "The smaller of the two numbers.", category: "Numbers" },
    BuiltinInfo { name: "max", signature: "max(a, b)", detail: "The larger of the two numbers.", category: "Numbers" },
    BuiltinInfo { name: "gcd", signature: "gcd(a, b)", detail: "Greatest common divisor.", category: "Numbers" },
    BuiltinInfo { name: "lcm", signature: "lcm(a, b)", detail: "Least common multiple.", category: "Numbers" },
    BuiltinInfo { name: "random", signature: "random()", detail: "A number from 0 (included) to 1 (excluded). Not cryptographic.", category: "Numbers" },
    BuiltinInfo { name: "random_int", signature: "random_int(min, max)", detail: "A whole number from min to max, both included. Not cryptographic.", category: "Numbers" },
    BuiltinInfo { name: "now", signature: "now()", detail: "Current Unix epoch seconds.", category: "Dates" },
    BuiltinInfo { name: "format_date", signature: "format_date(epoch)", detail: "UTC date as YYYY-MM-DD.", category: "Dates" },
    BuiltinInfo { name: "format_time", signature: "format_time(epoch)", detail: "UTC time as HH:MM:SS.", category: "Dates" },
    BuiltinInfo { name: "assert", signature: "assert(condition, message?)", detail: "True, or an error when the condition is false. For `ow test`.", category: "Testing" },
    BuiltinInfo { name: "assert_eq", signature: "assert_eq(expected, actual, message?)", detail: "True, or an error showing expected and actual. For `ow test`.", category: "Testing" },
    BuiltinInfo { name: "assert_ne", signature: "assert_ne(a, b, message?)", detail: "True, or an error when the values are equal. For `ow test`.", category: "Testing" },
    BuiltinInfo { name: "assert_approx", signature: "assert_approx(expected, actual, epsilon, message?)", detail: "True when the difference is within epsilon. For `ow test`.", category: "Testing" },
    BuiltinInfo { name: "assert_snapshot", signature: "assert_snapshot(name, text, message?)", detail: "Compares text with the snapshot file next to the test. Only under `ow test`.", category: "Testing" },
    BuiltinInfo { name: "arg", signature: "arg(index) / arg(name)", detail: "Positional argument by index, or declared [[args]] argument by name, typed.", category: "Running" },
    BuiltinInfo { name: "args", signature: "args()", detail: "Positional command-line arguments as a list of texts.", category: "Running" },
    BuiltinInfo { name: "data_dir", signature: "data_dir()", detail: "The app's own data folder (~/.openwork/data/<app>), created on first use.", category: "Running" },
    BuiltinInfo { name: "kv_get", signature: "kv_get(key, default?)", detail: "Value from the per-app key/value store, or the default.", category: "Running" },
    BuiltinInfo { name: "kv_set", signature: "kv_set(key, value)", detail: "Store a JSON value in the per-app key/value store.", category: "Running" },
    BuiltinInfo { name: "kv_delete", signature: "kv_delete(key)", detail: "Delete a key from the per-app store; true if it existed.", category: "Running" },
    BuiltinInfo { name: "kv_keys", signature: "kv_keys(prefix?)", detail: "Keys of the per-app store, optionally by prefix.", category: "Running" },
    BuiltinInfo { name: "db_query", signature: "db_query(sql, params?)", detail: "SQLite query on the app database; rows as a list of maps. Params bind ? or @name.", category: "Running" },
    BuiltinInfo { name: "db_exec", signature: "db_exec(sql, params?)", detail: "SQLite statements in one transaction; returns changes and last_insert_rowid.", category: "Running" },
    BuiltinInfo { name: "input", signature: "input(prompt?)", detail: "One line from standard input; the prompt goes to standard error.", category: "Running" },
    BuiltinInfo { name: "os", signature: "os()", detail: "The current operating system.", category: "Running" },
    BuiltinInfo { name: "home", signature: "home()", detail: "The user's home folder.", category: "Running" },
    BuiltinInfo { name: "sep", signature: "sep()", detail: "The system path separator.", category: "Running" },
    BuiltinInfo { name: "cwd", signature: "cwd()", detail: "The current working directory.", category: "Running" },
    BuiltinInfo { name: "env", signature: "env(name)", detail: "Value of the environment variable, or empty text.", category: "Running" },
    BuiltinInfo { name: "secret", signature: "secret(name)", detail: "Value of the app secret declared in [permissions] secrets, set with ow secret set.", category: "Running" },
    BuiltinInfo { name: "notify", signature: "notify(title, body)", detail: "Desktop notification; true if shown. Needs notify = true in [permissions] when the app declares them. Failure is false, never an error.", category: "Running" },
    BuiltinInfo { name: "open", signature: "open(path)", detail: "True if the system opened the file or folder.", category: "Running" },
    BuiltinInfo { name: "read", signature: "read(path)", detail: "File contents as text.", category: "Running" },
    BuiltinInfo { name: "asset_text", signature: "asset_text(name)", detail: "The named assets/ file as text, embedded in a compiled single-file app.", category: "Running" },
    BuiltinInfo { name: "asset_bytes", signature: "asset_bytes(name)", detail: "The named assets/ file as a list of byte numbers.", category: "Running" },
    BuiltinInfo { name: "assets", signature: "assets()", detail: "Sorted list of asset names available to this app.", category: "Running" },
    BuiltinInfo { name: "write", signature: "write(path, text)", detail: "Creates or replaces the file; returns bytes written.", category: "Running" },
    BuiltinInfo { name: "append_text", signature: "append_text(path, text)", detail: "Adds text to the end of the file; returns bytes written.", category: "Running" },
    BuiltinInfo { name: "http_get", signature: "http_get(url, options?)", detail: "HTTP GET; returns {status, headers, body, url}. Options: headers, body, json, timeout_ms. Host must be declared in [permissions] net when the app declares permissions. Not available in the web playground.", category: "Network" },
    BuiltinInfo { name: "http_post", signature: "http_post(url, body, options?)", detail: "HTTP POST with a text body; returns {status, headers, body, url}. Options: headers, json, timeout_ms. Host must be declared in [permissions] net when the app declares permissions.", category: "Network" },
    BuiltinInfo { name: "http_request", signature: "http_request(method, url, options?)", detail: "HTTP request with any method; returns {status, headers, body, url}. Options: headers, body, json, timeout_ms. Redirects are followed and re-checked against [permissions] net.", category: "Network" },
];

pub(crate) const KEYWORDS: &[KeywordInfo] = &[
    KeywordInfo {
        name: "let",
        detail: "Declare a variable in the current block.",
    },
    KeywordInfo {
        name: "set",
        detail: "Update an existing variable.",
    },
    KeywordInfo {
        name: "fn",
        detail: "Define a function; parameters may have default values.",
    },
    KeywordInfo {
        name: "return",
        detail: "Return a value from the function.",
    },
    KeywordInfo {
        name: "if",
        detail: "Run a block when the condition is true; `else` is optional.",
    },
    KeywordInfo {
        name: "else",
        detail: "The block that runs when the `if` condition is false.",
    },
    KeywordInfo {
        name: "while",
        detail: "Repeat a block while the condition is true.",
    },
    KeywordInfo {
        name: "for",
        detail: "Walk a range (`0..5`), a list, the characters of a text, or the keys of a map.",
    },
    KeywordInfo {
        name: "in",
        detail: "Part of `for name in values`.",
    },
    KeywordInfo {
        name: "break",
        detail: "Leave the innermost loop.",
    },
    KeywordInfo {
        name: "continue",
        detail: "Skip to the next loop iteration.",
    },
    KeywordInfo {
        name: "try",
        detail: "Run a block; a runtime error jumps to `catch`.",
    },
    KeywordInfo {
        name: "catch",
        detail: "`catch name` binds the error message as text.",
    },
    KeywordInfo {
        name: "import",
        detail: "`import \"lib/util.ow\" as util` brings in another .ow file under a name.",
    },
    KeywordInfo {
        name: "as",
        detail: "Name an import: `import \"lib/util.ow\" as util`.",
    },
    KeywordInfo {
        name: "print",
        detail: "Write a value to standard output.",
    },
    KeywordInfo {
        name: "and",
        detail: "Boolean and.",
    },
    KeywordInfo {
        name: "or",
        detail: "Boolean or.",
    },
    KeywordInfo {
        name: "not",
        detail: "Boolean not.",
    },
    KeywordInfo {
        name: "true",
        detail: "Boolean true.",
    },
    KeywordInfo {
        name: "false",
        detail: "Boolean false.",
    },
    KeywordInfo {
        name: "null",
        detail: "The absence of a value; it only equals itself.",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_imports_and_diagnostics() {
        let source = "import \"lib/util.ow\" as util\nlet total = 0\nfn add(a, b = 1) {\n  let inner = a + b\n  return inner\n}\nprint util.greet(\"Ada\")\n";
        let analysis = analyze_source(source, None, "app.ow");
        assert_eq!(analysis.imports.len(), 1);
        assert_eq!(analysis.imports[0].alias, "util");
        assert_eq!(analysis.imports[0].path, "lib/util.ow");
        let names: Vec<(&str, bool)> = analysis
            .symbols
            .iter()
            .map(|symbol| (symbol.name.as_str(), symbol.top_level))
            .collect();
        assert_eq!(
            names,
            vec![
                ("util", true),
                ("total", true),
                ("add", true),
                ("inner", false)
            ]
        );
        let add = &analysis.symbols[2];
        assert_eq!((add.line, add.column), (3, 4));
        assert_eq!(add.detail, "a, b = 1");
        // No base folder: the import itself is the diagnostic.
        assert_eq!(analysis.diagnostics.len(), 1);
    }

    #[test]
    fn syntax_error_is_a_positioned_diagnostic() {
        let analysis = analyze_source("let x = \n", None, "app.ow");
        assert_eq!(analysis.diagnostics.len(), 1);
        assert_eq!(analysis.diagnostics[0].line, 1);
        assert!(analysis.diagnostics[0].column >= 1);
        assert!(analysis.diagnostics[0].source.is_none());
    }

    #[test]
    fn builtin_and_keyword_tables_are_complete() {
        assert_eq!(builtins().len(), 73);
        assert_eq!(keywords().len(), 22);
        assert_eq!(
            builtin_info("http_get").map(|entry| entry.category),
            Some("Network")
        );
        assert!(builtin_info("nope").is_none());
        for entry in builtins() {
            assert!(crate::parser::is_builtin(entry.name), "{}", entry.name);
        }
    }

    #[test]
    fn format_matches_ow_fmt() {
        assert_eq!(
            format_source("fn f() {\nprint 1\n}\n"),
            "fn f() {\n  print 1\n}\n"
        );
        assert_eq!(format_source("print 1"), "print 1");
    }
}
