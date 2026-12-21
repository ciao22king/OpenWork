//! `ow lsp`: a Language Server Protocol server over stdio.
//!
//! JSON-RPC with `Content-Length` framing, hand-written on the framework
//! JSON reader/writer, so the runner needs no new dependency. It serves
//! diagnostics (the real `ow check` validation, imports included), hover,
//! completion, definition, document symbols and formatting. References
//! and rename are not offered: they are absent from the capabilities.
//! Positions are UTF-16 code units, as the protocol requires; the
//! framework counts columns in characters, so conversion happens here.
//! Logging goes to stderr and only with `OW_LSP_DEBUG` set.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use openwork_framework::{
    analyze_source, builtin_info, builtins, format_source, keyword_info, keywords, parse_json,
    stringify_json, Symbol, SymbolKind, Value,
};

/// Largest single JSON-RPC message accepted (16 MiB): a document that big
/// is not an `.ow` app, and an unbounded length must not exhaust memory.
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

pub fn lsp_command(args: &[String]) -> Result<i32, String> {
    match args {
        [] => {}
        [flag] if flag == "--stdio" => {}
        _ => {
            return Err(
                "usage: ow lsp [--stdio] (the server speaks LSP on standard input/output)"
                    .to_owned(),
            )
        }
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut server = Server::new(std::env::var_os("OW_LSP_DEBUG").is_some());
    Ok(server.run(BufReader::new(stdin.lock()), stdout.lock()))
}

struct Server {
    debug: bool,
    initialized: bool,
    shutdown: bool,
    documents: HashMap<String, String>,
    /// Extra URIs each document last published diagnostics for (imported
    /// modules), so they can be cleared when the problem goes away.
    reported: HashMap<String, HashSet<String>>,
}

impl Server {
    fn new(debug: bool) -> Self {
        Self {
            debug,
            initialized: false,
            shutdown: false,
            documents: HashMap::new(),
            reported: HashMap::new(),
        }
    }

    fn log(&self, message: &str) {
        if self.debug {
            eprintln!("ow lsp: {message}");
        }
    }

    /// Serve until `exit` or EOF. Exit code 0 after a clean
    /// shutdown/exit sequence, 1 otherwise, as the protocol asks.
    fn run<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> i32 {
        loop {
            let body = match read_message(&mut reader) {
                Ok(Some(body)) => body,
                Ok(None) => break,
                Err(message) => {
                    self.log(&message);
                    break;
                }
            };
            let message = match parse_json(&body) {
                Ok(message) => message,
                Err(_) => {
                    let _ = write_message(
                        &mut writer,
                        &error_response(Value::Null, -32700, "parse error"),
                    );
                    continue;
                }
            };
            let mut outgoing = Vec::new();
            let exit = self.handle(&message, &mut outgoing);
            for response in &outgoing {
                if write_message(&mut writer, response).is_err() {
                    return 1;
                }
            }
            if exit {
                return if self.shutdown { 0 } else { 1 };
            }
        }
        if self.shutdown {
            0
        } else {
            1
        }
    }

    /// Handle one message, appending responses/notifications. Returns
    /// true on `exit`.
    fn handle(&mut self, message: &Value, outgoing: &mut Vec<Value>) -> bool {
        let method = get_str(message, "method").unwrap_or("");
        let id = get(message, "id").cloned();
        let params = get(message, "params").cloned().unwrap_or(Value::Null);
        self.log(method);
        if method == "exit" {
            return true;
        }
        if !self.initialized && method != "initialize" {
            if let Some(id) = id {
                outgoing.push(error_response(id, -32002, "server not initialized"));
            }
            return false;
        }
        match method {
            "initialize" => {
                self.initialized = true;
                if let Some(id) = id {
                    outgoing.push(result_response(id, initialize_result()));
                }
            }
            "initialized"
            | "$/cancelRequest"
            | "workspace/didChangeConfiguration"
            | "workspace/didChangeWatchedFiles" => {}
            "shutdown" => {
                self.shutdown = true;
                if let Some(id) = id {
                    outgoing.push(result_response(id, Value::Null));
                }
            }
            "textDocument/didOpen" => {
                if let Some(document) = get(&params, "textDocument") {
                    if let (Some(uri), Some(text)) =
                        (get_str(document, "uri"), get_str(document, "text"))
                    {
                        self.documents.insert(uri.to_owned(), text.to_owned());
                        self.publish_diagnostics(uri, outgoing);
                    }
                }
            }
            "textDocument/didChange" => {
                let uri = get(&params, "textDocument")
                    .and_then(|document| get_str(document, "uri"))
                    .map(str::to_owned);
                let text = match get(&params, "contentChanges") {
                    Some(Value::List(changes)) => changes
                        .last()
                        .and_then(|change| get_str(change, "text"))
                        .map(str::to_owned),
                    _ => None,
                };
                if let (Some(uri), Some(text)) = (uri, text) {
                    self.documents.insert(uri.clone(), text);
                    self.publish_diagnostics(&uri, outgoing);
                }
            }
            "textDocument/didSave" => {
                if let Some(uri) = get(&params, "textDocument")
                    .and_then(|document| get_str(document, "uri"))
                    .map(str::to_owned)
                {
                    if let Some(text) = get_str(&params, "text") {
                        self.documents.insert(uri.clone(), text.to_owned());
                    }
                    self.publish_diagnostics(&uri, outgoing);
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = get(&params, "textDocument")
                    .and_then(|document| get_str(document, "uri"))
                    .map(str::to_owned)
                {
                    self.documents.remove(&uri);
                    outgoing.push(diagnostics_notification(&uri, Vec::new()));
                    if let Some(extra) = self.reported.remove(&uri) {
                        for other in extra {
                            if other != uri {
                                outgoing.push(diagnostics_notification(&other, Vec::new()));
                            }
                        }
                    }
                }
            }
            "textDocument/hover" => self.reply(id, outgoing, self.hover(&params)),
            "textDocument/completion" => self.reply(id, outgoing, self.completion(&params)),
            "textDocument/definition" => self.reply(id, outgoing, self.definition(&params)),
            "textDocument/documentSymbol" => {
                self.reply(id, outgoing, self.document_symbols(&params))
            }
            "textDocument/formatting" => self.reply(id, outgoing, self.formatting(&params)),
            _ => {
                if let Some(id) = id {
                    outgoing.push(error_response(
                        id,
                        -32601,
                        &format!("method not found: {method}"),
                    ));
                }
            }
        }
        false
    }

    fn reply(&self, id: Option<Value>, outgoing: &mut Vec<Value>, result: Value) {
        if let Some(id) = id {
            outgoing.push(result_response(id, result));
        }
    }

    fn document(&self, params: &Value) -> Option<(String, &str)> {
        let uri = get(params, "textDocument").and_then(|doc| get_str(doc, "uri"))?;
        let text = self.documents.get(uri)?;
        Some((uri.to_owned(), text))
    }

    fn publish_diagnostics(&mut self, uri: &str, outgoing: &mut Vec<Value>) {
        let Some(text) = self.documents.get(uri).cloned() else {
            return;
        };
        let path = uri_to_path(uri);
        let (base, name) = match &path {
            Some(path) => (
                path.parent().map(Path::to_path_buf),
                path.display().to_string(),
            ),
            None => (None, uri.to_owned()),
        };
        let analysis = analyze_source(&text, base.as_deref(), &name);
        let mut by_uri: HashMap<String, Vec<Value>> = HashMap::new();
        by_uri.insert(uri.to_owned(), Vec::new());
        for diagnostic in &analysis.diagnostics {
            let (target_uri, target_text) = match &diagnostic.source {
                Some(source) => {
                    let module_path = resolve_source_path(source, base.as_deref());
                    let module_uri = path_to_uri(&module_path);
                    let module_text = self
                        .documents
                        .get(&module_uri)
                        .cloned()
                        .or_else(|| std::fs::read_to_string(&module_path).ok())
                        .unwrap_or_default();
                    (module_uri, module_text)
                }
                None => (uri.to_owned(), text.clone()),
            };
            let line_text = line_of(&target_text, diagnostic.line);
            let start = char_column_to_utf16(line_text, diagnostic.column.max(1));
            let range = range_value(
                diagnostic.line.saturating_sub(1),
                start,
                diagnostic.line.saturating_sub(1),
                start + 1,
            );
            by_uri.entry(target_uri).or_default().push(obj(vec![
                ("range", range),
                ("severity", num(1.0)),
                ("source", text_value("ow")),
                ("message", text_value(&diagnostic.message)),
            ]));
        }
        let previous = self.reported.remove(uri).unwrap_or_default();
        for old in &previous {
            if !by_uri.contains_key(old) {
                outgoing.push(diagnostics_notification(old, Vec::new()));
            }
        }
        self.reported
            .insert(uri.to_owned(), by_uri.keys().cloned().collect());
        for (target, diagnostics) in by_uri {
            outgoing.push(diagnostics_notification(&target, diagnostics));
        }
    }

    fn hover(&self, params: &Value) -> Value {
        let Some((uri, text)) = self.document(params) else {
            return Value::Null;
        };
        let Some(word) = word_at(text, params) else {
            return Value::Null;
        };
        let contents = if let Some(alias) = &word.alias {
            match self.module_symbol(&uri, text, alias, &word.name) {
                Some((_, symbol)) => symbol_hover(&symbol),
                None => return Value::Null,
            }
        } else if let Some(builtin) = builtin_info(&word.name) {
            format!(
                "```openwork\n{}\n```\n\n{}\n\n_{} built-in_",
                builtin.signature, builtin.detail, builtin.category
            )
        } else if let Some(keyword) = keyword_info(&word.name) {
            format!("```openwork\n{}\n```\n\n{}", keyword.name, keyword.detail)
        } else {
            let analysis = analyze_source(text, None, &uri);
            match analysis
                .symbols
                .iter()
                .rev()
                .find(|symbol| symbol.name == word.name)
            {
                Some(symbol) => symbol_hover(symbol),
                None => return Value::Null,
            }
        };
        obj(vec![
            (
                "contents",
                obj(vec![
                    ("kind", text_value("markdown")),
                    ("value", text_value(&contents)),
                ]),
            ),
            ("range", word.range),
        ])
    }

    fn completion(&self, params: &Value) -> Value {
        let Some((uri, text)) = self.document(params) else {
            return Value::List(Vec::new());
        };
        // Member completion: `alias.` or `alias.part` before the cursor.
        if let Some(alias) = member_alias_at(text, params) {
            let items = self
                .module_exports(&uri, text, &alias)
                .into_iter()
                .map(|symbol| {
                    completion_item(
                        &symbol.name,
                        symbol_kind_number(&symbol),
                        &symbol_detail(&symbol),
                        None,
                    )
                })
                .collect();
            return Value::List(items);
        }
        let mut items = Vec::new();
        for builtin in builtins() {
            let params_list = signature_params(builtin.signature);
            let snippet = if params_list.is_empty() {
                format!("{}()$0", builtin.name)
            } else {
                let placeholders: Vec<String> = params_list
                    .iter()
                    .enumerate()
                    .map(|(index, param)| format!("${{{}:{}}}", index + 1, param))
                    .collect();
                format!("{}({})$0", builtin.name, placeholders.join(", "))
            };
            items.push(completion_item(
                builtin.name,
                3.0,
                builtin.signature,
                Some((&snippet, builtin.detail)),
            ));
        }
        for keyword in keywords() {
            items.push(completion_item(
                keyword.name,
                14.0,
                "keyword",
                Some((keyword.name, keyword.detail)),
            ));
        }
        let analysis = analyze_source(text, None, &uri);
        let mut seen = HashSet::new();
        for symbol in &analysis.symbols {
            if seen.insert(symbol.name.clone()) {
                items.push(completion_item(
                    &symbol.name,
                    symbol_kind_number(symbol),
                    &symbol_detail(symbol),
                    None,
                ));
            }
        }
        Value::List(items)
    }

    fn definition(&self, params: &Value) -> Value {
        let Some((uri, text)) = self.document(params) else {
            return Value::Null;
        };
        let Some(word) = word_at(text, params) else {
            return Value::Null;
        };
        if let Some(alias) = &word.alias {
            return match self.module_symbol(&uri, text, alias, &word.name) {
                Some((module_uri, symbol)) => location(&module_uri, &symbol, None),
                None => Value::Null,
            };
        }
        let analysis = analyze_source(text, None, &uri);
        // An import alias jumps to the module file itself.
        if let Some(import) = analysis
            .imports
            .iter()
            .find(|import| import.alias == word.name)
        {
            if let Some(module_path) = self.import_path(&uri, &import.path) {
                return obj(vec![
                    ("uri", text_value(&path_to_uri(&module_path))),
                    ("range", range_value(0, 0, 0, 0)),
                ]);
            }
        }
        match analysis
            .symbols
            .iter()
            .find(|symbol| symbol.name == word.name && symbol.kind != SymbolKind::Import)
        {
            Some(symbol) => location(&uri, symbol, Some(text)),
            None => Value::Null,
        }
    }

    fn document_symbols(&self, params: &Value) -> Value {
        let Some((uri, text)) = self.document(params) else {
            return Value::List(Vec::new());
        };
        let analysis = analyze_source(text, None, &uri);
        let symbols = analysis
            .symbols
            .iter()
            .filter(|symbol| symbol.top_level)
            .map(|symbol| {
                let line_text = line_of(text, symbol.line);
                let start = char_column_to_utf16(line_text, symbol.column);
                let end = start + utf16_len(&symbol.name);
                let line_index = symbol.line.saturating_sub(1);
                obj(vec![
                    ("name", text_value(&symbol.name)),
                    ("detail", text_value(&symbol_detail(symbol))),
                    ("kind", num(document_symbol_kind(symbol))),
                    (
                        "range",
                        range_value(line_index, 0, line_index, utf16_len(line_text)),
                    ),
                    (
                        "selectionRange",
                        range_value(line_index, start, line_index, end),
                    ),
                ])
            })
            .collect();
        Value::List(symbols)
    }

    fn formatting(&self, params: &Value) -> Value {
        let Some((_, text)) = self.document(params) else {
            return Value::List(Vec::new());
        };
        let formatted = format_source(text);
        if formatted == text {
            return Value::List(Vec::new());
        }
        let lines: Vec<&str> = text.lines().collect();
        let last_line = lines.len().saturating_sub(1);
        let last_column = lines.last().map(|line| utf16_len(line)).unwrap_or(0);
        // A trailing newline puts the end on the line after the last text.
        let (end_line, end_column) = if text.ends_with('\n') {
            (lines.len(), 0)
        } else {
            (last_line, last_column)
        };
        Value::List(vec![obj(vec![
            ("range", range_value(0, 0, end_line, end_column)),
            ("newText", text_value(&formatted)),
        ])])
    }

    fn import_path(&self, uri: &str, import: &str) -> Option<PathBuf> {
        let document_path = uri_to_path(uri)?;
        let base = document_path.parent()?;
        Some(base.join(import))
    }

    fn module_exports(&self, uri: &str, text: &str, alias: &str) -> Vec<Symbol> {
        let analysis = analyze_source(text, None, uri);
        let Some(import) = analysis.imports.iter().find(|import| import.alias == alias) else {
            return Vec::new();
        };
        let Some(module_path) = self.import_path(uri, &import.path) else {
            return Vec::new();
        };
        let module_uri = path_to_uri(&module_path);
        let module_text = match self.documents.get(&module_uri) {
            Some(open) => open.clone(),
            None => match std::fs::read_to_string(&module_path) {
                Ok(read) => read,
                Err(_) => return Vec::new(),
            },
        };
        analyze_source(&module_text, None, &module_uri)
            .symbols
            .into_iter()
            .filter(|symbol| symbol.top_level && symbol.kind != SymbolKind::Import)
            .collect()
    }

    fn module_symbol(
        &self,
        uri: &str,
        text: &str,
        alias: &str,
        name: &str,
    ) -> Option<(String, Symbol)> {
        let analysis = analyze_source(text, None, uri);
        let import = analysis
            .imports
            .iter()
            .find(|import| import.alias == alias)?;
        let module_path = self.import_path(uri, &import.path)?;
        let module_uri = path_to_uri(&module_path);
        let symbol = self
            .module_exports(uri, text, alias)
            .into_iter()
            .find(|symbol| symbol.name == name)?;
        Some((module_uri, symbol))
    }
}

fn initialize_result() -> Value {
    obj(vec![
        (
            "capabilities",
            obj(vec![
                ("textDocumentSync", num(1.0)),
                ("hoverProvider", Value::Boolean(true)),
                (
                    "completionProvider",
                    obj(vec![(
                        "triggerCharacters",
                        Value::List(vec![text_value(".")]),
                    )]),
                ),
                ("definitionProvider", Value::Boolean(true)),
                ("documentSymbolProvider", Value::Boolean(true)),
                ("documentFormattingProvider", Value::Boolean(true)),
                ("positionEncoding", text_value("utf-16")),
            ]),
        ),
        (
            "serverInfo",
            obj(vec![
                ("name", text_value("ow lsp")),
                (
                    "version",
                    text_value(include_str!("../../go/cmd/ow-translate/VERSION").trim()),
                ),
            ]),
        ),
    ])
}

fn symbol_hover(symbol: &Symbol) -> String {
    match symbol.kind {
        SymbolKind::Function => format!("```openwork\nfn {}({})\n```", symbol.name, symbol.detail),
        SymbolKind::Variable => format!("```openwork\nlet {}\n```", symbol.name),
        SymbolKind::Import => format!(
            "```openwork\nimport \"{}\" as {}\n```",
            symbol.detail, symbol.name
        ),
    }
}

fn symbol_detail(symbol: &Symbol) -> String {
    match symbol.kind {
        SymbolKind::Function => format!("fn {}({})", symbol.name, symbol.detail),
        SymbolKind::Variable => "variable".to_owned(),
        SymbolKind::Import => format!("import \"{}\"", symbol.detail),
    }
}

/// CompletionItemKind: Function 3, Variable 6, Module 9.
fn symbol_kind_number(symbol: &Symbol) -> f64 {
    match symbol.kind {
        SymbolKind::Function => 3.0,
        SymbolKind::Variable => 6.0,
        SymbolKind::Import => 9.0,
    }
}

/// SymbolKind: Function 12, Variable 13, Module 2.
fn document_symbol_kind(symbol: &Symbol) -> f64 {
    match symbol.kind {
        SymbolKind::Function => 12.0,
        SymbolKind::Variable => 13.0,
        SymbolKind::Import => 2.0,
    }
}

fn completion_item(
    label: &str,
    kind: f64,
    detail: &str,
    snippet_and_docs: Option<(&str, &str)>,
) -> Value {
    let mut entries = vec![
        ("label", text_value(label)),
        ("kind", num(kind)),
        ("detail", text_value(detail)),
    ];
    if let Some((snippet, docs)) = snippet_and_docs {
        entries.push(("insertText", text_value(snippet)));
        entries.push(("insertTextFormat", num(2.0)));
        entries.push((
            "documentation",
            obj(vec![
                ("kind", text_value("markdown")),
                ("value", text_value(docs)),
            ]),
        ));
    }
    obj(entries)
}

fn signature_params(signature: &str) -> Vec<String> {
    let Some(open) = signature.find('(') else {
        return Vec::new();
    };
    let Some(close) = signature.rfind(')') else {
        return Vec::new();
    };
    if close <= open + 1 {
        return Vec::new();
    }
    // `arg(index) / arg(name)` offers the first form.
    signature[open + 1..close]
        .split(',')
        .map(|part| part.trim().trim_end_matches('?').trim().to_owned())
        .filter(|part| !part.is_empty() && !part.contains(['(', ')', '/']))
        .collect()
}

fn location(uri: &str, symbol: &Symbol, text: Option<&str>) -> Value {
    let line_text = text.map(|text| line_of(text, symbol.line)).unwrap_or("");
    let start = if line_text.is_empty() {
        symbol.column.saturating_sub(1)
    } else {
        char_column_to_utf16(line_text, symbol.column)
    };
    let line_index = symbol.line.saturating_sub(1);
    obj(vec![
        ("uri", text_value(uri)),
        (
            "range",
            range_value(
                line_index,
                start,
                line_index,
                start + utf16_len(&symbol.name),
            ),
        ),
    ])
}

struct Word {
    name: String,
    alias: Option<String>,
    range: Value,
}

/// The identifier at the request position, with the import alias when it
/// is written `alias.name`.
fn word_at(text: &str, params: &Value) -> Option<Word> {
    let (line_index, character) = position(params)?;
    let line = text.lines().nth(line_index)?;
    let byte = utf16_to_byte(line, character);
    let bytes = line.as_bytes();
    let mut start = byte.min(bytes.len());
    while start > 0 && is_identifier_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = byte.min(bytes.len());
    while end < bytes.len() && is_identifier_byte(bytes[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let name = line[start..end].to_owned();
    let alias = if start >= 2 && bytes[start - 1] == b'.' {
        let mut alias_start = start - 1;
        while alias_start > 0 && is_identifier_byte(bytes[alias_start - 1]) {
            alias_start -= 1;
        }
        if alias_start < start - 1 {
            Some(line[alias_start..start - 1].to_owned())
        } else {
            None
        }
    } else {
        None
    };
    Some(Word {
        name,
        alias,
        range: range_value(
            line_index,
            utf16_len(&line[..start]),
            line_index,
            utf16_len(&line[..end]),
        ),
    })
}

/// The alias when the cursor sits after `alias.` or `alias.part`.
fn member_alias_at(text: &str, params: &Value) -> Option<String> {
    let (line_index, character) = position(params)?;
    let line = text.lines().nth(line_index)?;
    let byte = utf16_to_byte(line, character).min(line.len());
    let before = &line[..byte];
    let mut start = before.len();
    while start > 0 && is_identifier_byte(before.as_bytes()[start - 1]) {
        start -= 1;
    }
    if start == 0 || before.as_bytes()[start - 1] != b'.' {
        return None;
    }
    let mut alias_start = start - 1;
    while alias_start > 0 && is_identifier_byte(before.as_bytes()[alias_start - 1]) {
        alias_start -= 1;
    }
    if alias_start == start - 1 {
        return None;
    }
    Some(before[alias_start..start - 1].to_owned())
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn position(params: &Value) -> Option<(usize, usize)> {
    let position = get(params, "position")?;
    let line = get_num(position, "line")?;
    let character = get_num(position, "character")?;
    Some((line.max(0.0) as usize, character.max(0.0) as usize))
}

fn line_of(text: &str, line: usize) -> &str {
    text.lines().nth(line.saturating_sub(1)).unwrap_or("")
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Framework column (1-based, in characters) to a UTF-16 offset.
fn char_column_to_utf16(line: &str, column: usize) -> usize {
    line.chars()
        .take(column.saturating_sub(1))
        .map(char::len_utf16)
        .sum()
}

/// UTF-16 offset in a line to a byte index, clamped to a char boundary.
fn utf16_to_byte(line: &str, character: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        if units >= character {
            return byte;
        }
        units += ch.len_utf16();
        if units > character {
            return byte;
        }
    }
    line.len()
}

fn resolve_source_path(source: &str, base: Option<&Path>) -> PathBuf {
    let path = Path::new(source);
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(base) = base {
        base.join(path)
    } else {
        path.to_path_buf()
    }
}

/// `file://` URI to a path, percent-decoded. Other schemes return None:
/// untitled buffers still get hover/completion, just no import checks.
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = if let Some(after_host) = rest.strip_prefix("localhost") {
        after_host
    } else if rest.starts_with('/') {
        rest
    } else {
        // file://host/path: only the local host is meaningful here.
        return None;
    };
    let decoded = percent_decode(rest);
    // Windows drive: /C:/Users/... -> C:\Users\...
    let decoded = if decoded.len() >= 3
        && decoded.as_bytes()[0] == b'/'
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        decoded[1..].to_owned()
    } else {
        decoded
    };
    Some(PathBuf::from(decoded))
}

fn path_to_uri(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    let text = if text.len() >= 2 && text.as_bytes()[1] == b':' {
        format!("/{text}")
    } else {
        text
    };
    format!("file://{}", percent_encode(&text))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && (bytes[index + 1] as char).is_ascii_hexdigit()
            && (bytes[index + 2] as char).is_ascii_hexdigit()
        {
            let hex = &text[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'.' | b'-' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ---- JSON-RPC framing and value helpers --------------------------------

fn read_message<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| format!("could not read headers: {error}"))?;
        if read == 0 {
            return Ok(None);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let Some(length) = content_length else {
        return Err("message without a Content-Length header".to_owned());
    };
    if length > MAX_MESSAGE {
        return Err(format!("message of {length} bytes is too large"));
    }
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|error| format!("could not read message body: {error}"))?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

fn write_message<W: Write>(writer: &mut W, message: &Value) -> Result<(), String> {
    let body = stringify_json(message).map_err(|error| error.message)?;
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .and_then(|()| writer.write_all(body.as_bytes()))
        .and_then(|()| writer.flush())
        .map_err(|error| format!("could not write message: {error}"))
}

fn result_response(id: Value, result: Value) -> Value {
    obj(vec![
        ("jsonrpc", text_value("2.0")),
        ("id", id),
        ("result", result),
    ])
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    obj(vec![
        ("jsonrpc", text_value("2.0")),
        ("id", id),
        (
            "error",
            obj(vec![
                ("code", num(code as f64)),
                ("message", text_value(message)),
            ]),
        ),
    ])
}

fn diagnostics_notification(uri: &str, diagnostics: Vec<Value>) -> Value {
    obj(vec![
        ("jsonrpc", text_value("2.0")),
        ("method", text_value("textDocument/publishDiagnostics")),
        (
            "params",
            obj(vec![
                ("uri", text_value(uri)),
                ("diagnostics", Value::List(diagnostics)),
            ]),
        ),
    ])
}

fn obj(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn text_value(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn num(value: f64) -> Value {
    Value::Number(value)
}

fn range_value(start_line: usize, start: usize, end_line: usize, end: usize) -> Value {
    obj(vec![
        (
            "start",
            obj(vec![
                ("line", num(start_line as f64)),
                ("character", num(start as f64)),
            ]),
        ),
        (
            "end",
            obj(vec![
                ("line", num(end_line as f64)),
                ("character", num(end as f64)),
            ]),
        ),
    ])
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Map(entries) => entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, entry)| entry),
        _ => None,
    }
}

fn get_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

fn get_num(value: &Value, key: &str) -> Option<f64> {
    match get(value, key) {
        Some(Value::Number(number)) => Some(*number),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    }

    fn run_session(input: &str) -> (i32, Vec<Value>) {
        let mut server = Server::new(false);
        let mut output = Vec::new();
        let code = server.run(Cursor::new(input.as_bytes().to_vec()), &mut output);
        let mut reader = BufReader::new(Cursor::new(output));
        let mut messages = Vec::new();
        while let Ok(Some(body)) = read_message(&mut reader) {
            messages.push(parse_json(&body).unwrap());
        }
        (code, messages)
    }

    #[test]
    fn framing_round_trip_and_bad_json() {
        let input = format!(
            "{}{}{}{}",
            frame("not json"),
            frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#),
            frame(r#"{"jsonrpc":"2.0","method":"exit"}"#),
        );
        let (code, messages) = run_session(&input);
        assert_eq!(code, 0);
        assert_eq!(messages.len(), 3);
        assert_eq!(
            get(&messages[0], "error").and_then(|error| get_num(error, "code")),
            Some(-32700.0)
        );
        let capabilities = get(&messages[1], "result")
            .and_then(|result| get(result, "capabilities"))
            .unwrap();
        assert!(get(capabilities, "hoverProvider").is_some());
        assert!(get(capabilities, "referencesProvider").is_none());
        assert!(get(capabilities, "renameProvider").is_none());
    }

    #[test]
    fn exit_without_shutdown_is_one() {
        let (code, _) = run_session(&frame(r#"{"jsonrpc":"2.0","method":"exit"}"#));
        assert_eq!(code, 1);
    }

    #[test]
    fn unknown_method_and_uninitialized_are_clean_errors() {
        let input = format!(
            "{}{}{}{}",
            frame(r#"{"jsonrpc":"2.0","id":1,"method":"textDocument/hover","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/references","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","method":"exit"}"#),
        );
        let (_, messages) = run_session(&input);
        let codes: Vec<Option<f64>> = messages
            .iter()
            .map(|message| get(message, "error").and_then(|error| get_num(error, "code")))
            .collect();
        assert_eq!(codes, vec![Some(-32002.0), None, Some(-32601.0)]);
    }

    #[test]
    fn diagnostics_hover_completion_definition_formatting() {
        let source = "fn greet(name) {\nprint name\n}\nlet total = greet(\"Ada\")\nprint json_parse(\"{}\")\nlet broken = \n";
        let open = format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///tmp/app.ow","languageId":"openwork","version":1,"text":{}}}}}}}"#,
            stringify_json(&text_value(source)).unwrap()
        );
        let input = format!(
            "{}{}{}{}{}{}{}",
            frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
            frame(&open),
            frame(
                r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///tmp/app.ow"},"position":{"line":4,"character":8}}}"#
            ),
            frame(
                r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///tmp/app.ow"},"position":{"line":5,"character":0}}}"#
            ),
            frame(
                r#"{"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///tmp/app.ow"},"position":{"line":3,"character":13}}}"#
            ),
            frame(
                r#"{"jsonrpc":"2.0","id":5,"method":"textDocument/formatting","params":{"textDocument":{"uri":"file:///tmp/app.ow"},"options":{"tabSize":2,"insertSpaces":true}}}"#
            ),
            frame(r#"{"jsonrpc":"2.0","id":6,"method":"shutdown"}"#),
        );
        let input = format!("{input}{}", frame(r#"{"jsonrpc":"2.0","method":"exit"}"#));
        let (code, messages) = run_session(&input);
        assert_eq!(code, 0);
        // initialize, publishDiagnostics, hover, completion, definition,
        // formatting, shutdown
        assert_eq!(messages.len(), 7);
        let diagnostics = get(&messages[1], "params")
            .and_then(|params| get(params, "diagnostics"))
            .unwrap();
        match diagnostics {
            Value::List(list) => {
                assert_eq!(list.len(), 1);
                assert_eq!(get_str(&list[0], "source"), Some("ow"));
            }
            other => panic!("diagnostics not a list: {other:?}"),
        }
        let hover = get(&messages[2], "result")
            .and_then(|result| get(result, "contents"))
            .and_then(|contents| get_str(contents, "value"))
            .unwrap();
        assert!(hover.contains("json_parse(text)"), "{hover}");
        match get(&messages[3], "result") {
            Some(Value::List(items)) => {
                assert!(items.len() > 90);
                assert!(items
                    .iter()
                    .any(|item| get_str(item, "label") == Some("greet")));
            }
            other => panic!("completion not a list: {other:?}"),
        }
        let definition = get(&messages[4], "result").unwrap();
        assert_eq!(get_str(definition, "uri"), Some("file:///tmp/app.ow"));
        let start = get(definition, "range")
            .and_then(|range| get(range, "start"))
            .unwrap();
        assert_eq!(get_num(start, "line"), Some(0.0));
        assert_eq!(get_num(start, "character"), Some(3.0));
        match get(&messages[5], "result") {
            Some(Value::List(edits)) => {
                assert_eq!(edits.len(), 1);
                let new_text = get_str(&edits[0], "newText").unwrap();
                assert!(new_text.contains("  print name"), "{new_text}");
            }
            other => panic!("formatting not a list: {other:?}"),
        }
    }

    #[test]
    fn utf16_positions_with_non_ascii() {
        // "é" is one UTF-16 unit, "😀" is two.
        let line = "let café = \"😀\"";
        assert_eq!(utf16_len(line), 15);
        assert_eq!(char_column_to_utf16(line, 9), 8);
        assert_eq!(utf16_to_byte(line, 8), "let café".len());
        assert_eq!(utf16_to_byte(line, 14), line.len() - 1);
        assert_eq!(utf16_to_byte(line, 15), line.len());
        let params = parse_json(r#"{"position":{"line":0,"character":8}}"#).unwrap();
        // Identifier scanning is ASCII; the word before é is `caf`.
        let word = word_at("print json_parse(x) # café", &params).unwrap();
        assert_eq!(word.name, "json_parse");
    }

    #[test]
    fn uri_round_trip() {
        let path = uri_to_path("file:///home/user/my%20app/main.ow").unwrap();
        assert_eq!(path, PathBuf::from("/home/user/my app/main.ow"));
        assert_eq!(path_to_uri(&path), "file:///home/user/my%20app/main.ow");
        assert_eq!(
            uri_to_path("file:///C:/Users/ada/app.ow"),
            Some(PathBuf::from("C:/Users/ada/app.ow"))
        );
        assert!(uri_to_path("untitled:Untitled-1").is_none());
    }
}
