//! A small JSON reader and writer, written by hand so the framework needs
//! no new dependency. It follows RFC 8259: objects become maps (insertion
//! order kept, a repeated key keeps its first position and takes the last
//! value), arrays become lists, and `null` becomes [`Value::Null`].

use crate::runtime::Value;
use crate::Error;

/// Largest JSON text `json_parse` accepts, matching the text limits the
/// runtime already uses (`repeat`, `write`).
pub(crate) const MAX_JSON_LENGTH: usize = 10_000_000;

/// Deepest nesting `json_parse` accepts. The parser is recursive, so this
/// also bounds the native stack it can use.
const MAX_JSON_DEPTH: usize = 128;

/// Parse a JSON text into a value. `line` is the `.ow` line of the call, so
/// errors point at the program; the message carries the position inside
/// the JSON text.
pub(crate) fn parse(text: &str, line: usize) -> Result<Value, Error> {
    if text.len() > MAX_JSON_LENGTH {
        return Err(Error::new(line, "`json_parse` input is too large"));
    }
    let mut parser = Parser {
        bytes: text.as_bytes(),
        text,
        pos: 0,
        line,
    };
    parser.skip_whitespace();
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.pos != parser.bytes.len() {
        return Err(parser.error("unexpected text after the JSON value"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    pos: usize,
    line: usize,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> Error {
        // Position inside the JSON text, counted in characters, so a user
        // can find the bad spot in their data file.
        let before = &self.text[..self.pos.min(self.text.len())];
        let json_line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .map(|tail| tail.chars().count() + 1)
            .unwrap_or(1);
        Error::new(
            self.line,
            format!("`json_parse` error at JSON line {json_line}, column {column}: {message}"),
        )
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, Error> {
        if depth > MAX_JSON_DEPTH {
            return Err(self.error("JSON is nested too deeply"));
        }
        match self.peek() {
            Some(b'{') => self.parse_object(depth),
            Some(b'[') => self.parse_array(depth),
            Some(b'"') => Ok(Value::String(self.parse_string()?)),
            Some(b't') => self.parse_keyword("true", Value::Boolean(true)),
            Some(b'f') => self.parse_keyword("false", Value::Boolean(false)),
            Some(b'n') => self.parse_keyword("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err(self.error("expected a JSON value")),
            None => Err(self.error("unexpected end of JSON input")),
        }
    }

    fn parse_keyword(&mut self, keyword: &str, value: Value) -> Result<Value, Error> {
        if self.text[self.pos..].starts_with(keyword) {
            self.pos += keyword.len();
            Ok(value)
        } else {
            Err(self.error("expected a JSON value"))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, Error> {
        self.pos += 1; // {
        let mut entries: Vec<(String, Value)> = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Map(entries));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a string key in the JSON object"));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.error("expected `:` after the JSON object key"));
            }
            self.pos += 1;
            self.skip_whitespace();
            let value = self.parse_value(depth + 1)?;
            // A repeated key keeps its first position and takes the last
            // value, as most JSON readers do.
            if let Some(entry) = entries.iter_mut().find(|(k, _)| *k == key) {
                entry.1 = value;
            } else {
                entries.push((key, value));
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Map(entries));
                }
                _ => return Err(self.error("expected `,` or `}` in the JSON object")),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, Error> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::List(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.parse_value(depth + 1)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::List(items));
                }
                _ => return Err(self.error("expected `,` or `]` in the JSON array")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, Error> {
        self.pos += 1; // opening quote
        let mut result = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error("unterminated JSON string"));
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(result);
                }
                b'\\' => {
                    self.pos += 1;
                    self.parse_escape(&mut result)?;
                }
                0x00..=0x1f => {
                    return Err(self.error("control character in a JSON string must be escaped"));
                }
                _ => {
                    // Copy one whole UTF-8 character. The input is a &str,
                    // so the bytes are valid UTF-8 by construction.
                    let rest = &self.text[self.pos..];
                    let Some(character) = rest.chars().next() else {
                        return Err(self.error("unterminated JSON string"));
                    };
                    result.push(character);
                    self.pos += character.len_utf8();
                }
            }
        }
    }

    fn parse_escape(&mut self, result: &mut String) -> Result<(), Error> {
        let Some(byte) = self.peek() else {
            return Err(self.error("unterminated JSON string escape"));
        };
        self.pos += 1;
        match byte {
            b'"' => result.push('"'),
            b'\\' => result.push('\\'),
            b'/' => result.push('/'),
            b'b' => result.push('\u{0008}'),
            b'f' => result.push('\u{000c}'),
            b'n' => result.push('\n'),
            b'r' => result.push('\r'),
            b't' => result.push('\t'),
            b'u' => {
                let first = self.parse_hex4()?;
                if (0xd800..0xdc00).contains(&first) {
                    // High surrogate: a low surrogate must follow as \uXXXX.
                    if self.peek() == Some(b'\\') && self.bytes.get(self.pos + 1) == Some(&b'u') {
                        self.pos += 2;
                        let second = self.parse_hex4()?;
                        if !(0xdc00..0xe000).contains(&second) {
                            return Err(self.error("invalid low surrogate in a JSON string"));
                        }
                        let combined = 0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00);
                        match char::from_u32(combined) {
                            Some(character) => result.push(character),
                            None => {
                                return Err(self.error("invalid unicode escape in a JSON string"))
                            }
                        }
                    } else {
                        return Err(self.error("unpaired high surrogate in a JSON string"));
                    }
                } else if (0xdc00..0xe000).contains(&first) {
                    return Err(self.error("unpaired low surrogate in a JSON string"));
                } else {
                    match char::from_u32(first) {
                        Some(character) => result.push(character),
                        None => return Err(self.error("invalid unicode escape in a JSON string")),
                    }
                }
            }
            _ => return Err(self.error("unsupported escape in a JSON string")),
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u32, Error> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let Some(byte) = self.peek() else {
                return Err(self.error("unterminated unicode escape in a JSON string"));
            };
            let digit = match byte {
                b'0'..=b'9' => u32::from(byte - b'0'),
                b'a'..=b'f' => u32::from(byte - b'a') + 10,
                b'A'..=b'F' => u32::from(byte - b'A') + 10,
                _ => return Err(self.error("invalid unicode escape in a JSON string")),
            };
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, Error> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        // Integer part: a single zero, or a non-zero digit then digits.
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error("invalid JSON number")),
        }
        // Fraction part.
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("invalid JSON number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        // Exponent part.
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("invalid JSON number"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = &self.text[start..self.pos];
        match text.parse::<f64>() {
            Ok(value) if value.is_finite() => Ok(Value::Number(value)),
            _ => Err(self.error("JSON number is outside the supported range")),
        }
    }
}

/// Write a value as JSON text. `pretty` indents with two spaces. Numbers
/// must be finite: the runtime never produces NaN or infinity, and a host
/// that builds such a value by hand gets an error instead of invalid JSON.
pub(crate) fn stringify(value: &Value, pretty: bool, line: usize) -> Result<String, Error> {
    let mut output = String::new();
    write_value(value, pretty, 0, &mut output, line)?;
    if output.len() > MAX_JSON_LENGTH {
        return Err(Error::new(line, "`json_stringify` result is too large"));
    }
    Ok(output)
}

fn write_value(
    value: &Value,
    pretty: bool,
    depth: usize,
    output: &mut String,
    line: usize,
) -> Result<(), Error> {
    if depth > MAX_JSON_DEPTH {
        return Err(Error::new(
            line,
            "`json_stringify` value is nested too deeply",
        ));
    }
    match value {
        Value::Null => output.push_str("null"),
        Value::Boolean(flag) => output.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            if !number.is_finite() {
                return Err(Error::new(
                    line,
                    "`json_stringify` cannot write a number that is not finite",
                ));
            }
            if *number == 0.0 {
                output.push('0');
            } else {
                output.push_str(&format!("{number}"));
            }
        }
        Value::String(text) => write_string(text, output),
        Value::List(items) => {
            if items.is_empty() {
                output.push_str("[]");
                return Ok(());
            }
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                if pretty {
                    output.push('\n');
                    push_indent(output, depth + 1);
                }
                write_value(item, pretty, depth + 1, output, line)?;
            }
            if pretty {
                output.push('\n');
                push_indent(output, depth);
            }
            output.push(']');
        }
        Value::Map(entries) => {
            if entries.is_empty() {
                output.push_str("{}");
                return Ok(());
            }
            output.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                if pretty {
                    output.push('\n');
                    push_indent(output, depth + 1);
                }
                write_string(key, output);
                output.push(':');
                if pretty {
                    output.push(' ');
                }
                write_value(item, pretty, depth + 1, output, line)?;
            }
            if pretty {
                output.push('\n');
                push_indent(output, depth);
            }
            output.push('}');
        }
    }
    Ok(())
}

fn push_indent(output: &mut String, depth: usize) {
    for _ in 0..depth {
        output.push_str("  ");
    }
}

fn write_string(text: &str, output: &mut String) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            character if (character as u32) < 0x20 => {
                output.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => output.push(character),
        }
    }
    output.push('"');
}
