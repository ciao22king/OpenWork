use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StringSegment {
    Text(String),
    Expr(Vec<Token>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    Identifier(String),
    Number(f64),
    String(String),
    Interpolated(Vec<StringSegment>),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Equal,
    EqualEqual,
    Bang,
    BangEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    LeftParen,
    LeftBracket,
    RightBracket,
    RightParen,
    LeftBrace,
    RightBrace,
    Comma,
    Colon,
    Dot,
    DotDot,
    Semicolon,
    Newline,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

/// Column of a byte index, counted in characters from the start of its line.
fn column_at(source: &str, index: usize) -> usize {
    let index = index.min(source.len());
    let line_start = source[..index].rfind('\n').map(|at| at + 1).unwrap_or(0);
    source[line_start..index].chars().count() + 1
}

pub(crate) fn lex(source: &str) -> Result<Vec<Token>, Error> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    let mut line = 1;

    while index < bytes.len() {
        let start = index;
        let column = column_at(source, start);
        match bytes[index] {
            b' ' | b'\t' => index += 1,
            b'\r' | b'\n' => {
                if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Newline,
                    line,
                    column,
                });
                line += 1;
                index += 1;
            }
            b'#' => {
                while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
                    index += 1;
                }
            }
            b'"' => {
                let (kind, next_index) = lex_string(source, index, line)?;
                tokens.push(Token { kind, line, column });
                index = next_index;
            }
            b'0'..=b'9' => {
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if bytes.get(index) == Some(&b'.')
                    && bytes.get(index + 1).is_some_and(u8::is_ascii_digit)
                {
                    index += 1;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                }
                // `1.2.3` is a typo, not member access on a number.
                if bytes.get(index) == Some(&b'.')
                    && bytes.get(index + 1).is_some_and(u8::is_ascii_digit)
                {
                    return Err(Error::at(
                        line,
                        column + (index - start),
                        "unexpected character `.`",
                    ));
                }
                let number = source[start..index]
                    .parse::<f64>()
                    .map_err(|_| Error::at(line, column, "invalid number"))?;
                if !number.is_finite() {
                    return Err(Error::at(
                        line,
                        column,
                        "number is outside the supported range",
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::Number(number),
                    line,
                    column,
                });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
                {
                    index += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Identifier(source[start..index].to_owned()),
                    line,
                    column,
                });
            }
            b'+' => push(&mut tokens, TokenKind::Plus, line, column, &mut index),
            b'-' => push(&mut tokens, TokenKind::Minus, line, column, &mut index),
            b'*' => push(&mut tokens, TokenKind::Star, line, column, &mut index),
            b'/' => push(&mut tokens, TokenKind::Slash, line, column, &mut index),
            b'%' => push(&mut tokens, TokenKind::Percent, line, column, &mut index),
            b'(' => push(&mut tokens, TokenKind::LeftParen, line, column, &mut index),
            b')' => push(&mut tokens, TokenKind::RightParen, line, column, &mut index),
            b'[' => push(
                &mut tokens,
                TokenKind::LeftBracket,
                line,
                column,
                &mut index,
            ),
            b']' => push(
                &mut tokens,
                TokenKind::RightBracket,
                line,
                column,
                &mut index,
            ),
            b'{' => push(&mut tokens, TokenKind::LeftBrace, line, column, &mut index),
            b'}' => push(&mut tokens, TokenKind::RightBrace, line, column, &mut index),
            b',' => push(&mut tokens, TokenKind::Comma, line, column, &mut index),
            b':' => push(&mut tokens, TokenKind::Colon, line, column, &mut index),
            b';' => push(&mut tokens, TokenKind::Semicolon, line, column, &mut index),
            b'=' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::EqualEqual
                } else {
                    TokenKind::Equal
                };
                push(&mut tokens, kind, line, column, &mut index);
            }
            b'!' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::BangEqual
                } else {
                    TokenKind::Bang
                };
                push(&mut tokens, kind, line, column, &mut index);
            }
            b'<' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::LessEqual
                } else {
                    TokenKind::Less
                };
                push(&mut tokens, kind, line, column, &mut index);
            }
            b'>' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::GreaterEqual
                } else {
                    TokenKind::Greater
                };
                push(&mut tokens, kind, line, column, &mut index);
            }
            b'.' if bytes.get(index + 1) == Some(&b'.') => {
                tokens.push(Token {
                    kind: TokenKind::DotDot,
                    line,
                    column,
                });
                index += 2;
            }
            b'.' => push(&mut tokens, TokenKind::Dot, line, column, &mut index),
            _ => {
                let Some(character) = char_at(source, index) else {
                    return Err(Error::at(line, column, "unexpected end of input"));
                };
                return Err(Error::at(
                    line,
                    column,
                    format!("unexpected character `{character}`"),
                ));
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        column: column_at(source, source.len()),
    });
    Ok(tokens)
}

/// The character at `index`. The callers keep the index inside the text, so a
/// `None` here is a bug that becomes an error, never a panic.
fn char_at(source: &str, index: usize) -> Option<char> {
    source[index..].chars().next()
}

fn push(tokens: &mut Vec<Token>, kind: TokenKind, line: usize, column: usize, index: &mut usize) {
    tokens.push(Token { kind, line, column });
    *index += 1;
}

fn lex_string(source: &str, start: usize, line: usize) -> Result<(TokenKind, usize), Error> {
    let mut segments: Vec<StringSegment> = Vec::new();
    let mut current = String::new();
    let mut interpolated = false;
    let base = start + 1;
    let n = source.len();
    let mut i = base;
    while i < n {
        let Some(ch) = char_at(source, i) else {
            return Err(Error::at(line, column_at(source, i), "unterminated string"));
        };
        if ch == '"' {
            if interpolated {
                if !current.is_empty() {
                    segments.push(StringSegment::Text(std::mem::take(&mut current)));
                }
                if segments.is_empty() {
                    segments.push(StringSegment::Text(String::new()));
                }
                return Ok((TokenKind::Interpolated(segments), i + 1));
            }
            return Ok((TokenKind::String(current), i + 1));
        }
        if ch == '\n' || ch == '\r' {
            return Err(Error::at(
                line,
                column_at(source, i),
                "string cannot contain a raw newline",
            ));
        }
        if ch == '\\' {
            // escape
            let next_start = i + ch.len_utf8();
            if next_start >= n {
                return Err(Error::at(
                    line,
                    column_at(source, i),
                    "unterminated string escape",
                ));
            }
            let Some(next) = char_at(source, next_start) else {
                return Err(Error::at(
                    line,
                    column_at(source, i),
                    "unterminated string escape",
                ));
            };
            match next {
                '"' => {
                    current.push('"');
                    i = next_start + next.len_utf8();
                }
                '\\' => {
                    current.push('\\');
                    i = next_start + next.len_utf8();
                }
                'n' => {
                    current.push('\n');
                    i = next_start + next.len_utf8();
                }
                'r' => {
                    current.push('\r');
                    i = next_start + next.len_utf8();
                }
                't' => {
                    current.push('\t');
                    i = next_start + next.len_utf8();
                }
                '$' => {
                    let after_dollar = next_start + next.len_utf8();
                    if after_dollar < n && source[after_dollar..].starts_with('{') {
                        // literal ${
                        current.push('$');
                        current.push('{');
                        i = after_dollar + 1;
                    } else {
                        return Err(Error::at(
                            line,
                            column_at(source, i),
                            "unsupported string escape",
                        ));
                    }
                }
                _ => {
                    return Err(Error::at(
                        line,
                        column_at(source, i),
                        "unsupported string escape",
                    ))
                }
            }
            continue;
        }
        if ch == '$' {
            let after = i + ch.len_utf8();
            if after < n && source[after..].starts_with('{') {
                // interpolation
                if !current.is_empty() {
                    segments.push(StringSegment::Text(std::mem::take(&mut current)));
                }
                interpolated = true;
                // consume $ and {
                i = after + 1; // now at first char after {
                               // find matching }
                let mut depth: usize = 0;
                let mut inner = String::new();
                while i < n {
                    let Some(c2) = char_at(source, i) else {
                        return Err(Error::at(
                            line,
                            column_at(source, i),
                            "unterminated string interpolation",
                        ));
                    };
                    if c2 == '"' {
                        // copy string literal verbatim
                        inner.push('"');
                        i += c2.len_utf8();
                        while i < n {
                            let Some(c3) = char_at(source, i) else {
                                return Err(Error::at(
                                    line,
                                    column_at(source, i),
                                    "unterminated string interpolation",
                                ));
                            };
                            inner.push(c3);
                            i += c3.len_utf8();
                            if c3 == '\\' {
                                if let Some(c4) = char_at(source, i) {
                                    inner.push(c4);
                                    i += c4.len_utf8();
                                }
                            } else if c3 == '"' {
                                break;
                            } else if c3 == '\n' || c3 == '\r' {
                                return Err(Error::at(
                                    line,
                                    column_at(source, i),
                                    "string cannot contain a raw newline",
                                ));
                            }
                        }
                    } else if c2 == '{' {
                        depth += 1;
                        inner.push(c2);
                        i += c2.len_utf8();
                    } else if c2 == '}' {
                        if depth == 0 {
                            i += c2.len_utf8();
                            break;
                        } else {
                            depth -= 1;
                            inner.push(c2);
                            i += c2.len_utf8();
                        }
                    } else if c2 == '\n' || c2 == '\r' {
                        return Err(Error::at(
                            line,
                            column_at(source, i),
                            "string cannot contain a raw newline",
                        ));
                    } else {
                        inner.push(c2);
                        i += c2.len_utf8();
                    }
                }
                // check we broke due to }
                // lex inner
                let inner_tokens = match lex(&inner) {
                    Ok(t) => t,
                    Err(e) => return Err(Error::new(line + e.line.saturating_sub(1), e.message)),
                };
                let toks = inner_tokens;
                // ensure there is at least an expression before Eof
                if toks.iter().all(|t| t.kind == TokenKind::Eof) {
                    return Err(Error::at(
                        line,
                        column_at(source, start + 2),
                        "expected an expression",
                    ));
                }
                segments.push(StringSegment::Expr(toks));
                continue;
            } else {
                current.push('$');
                i += ch.len_utf8();
                continue;
            }
        }
        current.push(ch);
        i += ch.len_utf8();
    }
    Err(Error::at(
        line,
        column_at(source, start),
        "unterminated string",
    ))
}

#[cfg(test)]
mod tests {
    use super::{lex, TokenKind};
    use crate::Error;

    fn kinds(source: &str) -> Vec<TokenKind> {
        lex(source)
            .unwrap()
            .into_iter()
            .map(|token| token.kind)
            .collect()
    }

    #[test]
    fn lexes_operators_punctuation_and_comments() {
        assert_eq!(
            kinds("+ - * / % = == ! != < <= > >= ( ) [ ] { } , : . .. ;"),
            vec![
                TokenKind::Plus,
                TokenKind::Minus,
                TokenKind::Star,
                TokenKind::Slash,
                TokenKind::Percent,
                TokenKind::Equal,
                TokenKind::EqualEqual,
                TokenKind::Bang,
                TokenKind::BangEqual,
                TokenKind::Less,
                TokenKind::LessEqual,
                TokenKind::Greater,
                TokenKind::GreaterEqual,
                TokenKind::LeftParen,
                TokenKind::RightParen,
                TokenKind::LeftBracket,
                TokenKind::RightBracket,
                TokenKind::LeftBrace,
                TokenKind::RightBrace,
                TokenKind::Comma,
                TokenKind::Colon,
                TokenKind::Dot,
                TokenKind::DotDot,
                TokenKind::Semicolon,
                TokenKind::Eof,
            ]
        );
        assert_eq!(kinds("# only a comment"), vec![TokenKind::Eof]);
    }

    #[test]
    fn counts_lines_across_crlf_and_comments() {
        let tokens = lex("print 1\r\n# note\rprint 2").unwrap();
        let lines: Vec<usize> = tokens.iter().map(|token| token.line).collect();
        assert_eq!(lines, vec![1, 1, 1, 2, 3, 3, 3]);
    }

    #[test]
    fn reads_numbers_and_ids() {
        assert_eq!(
            kinds("12 3.5 name _x x1"),
            vec![
                TokenKind::Number(12.0),
                TokenKind::Number(3.5),
                TokenKind::Identifier("name".to_owned()),
                TokenKind::Identifier("_x".to_owned()),
                TokenKind::Identifier("x1".to_owned()),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn reads_every_escape_inside_a_string() {
        assert_eq!(
            kinds(r#""a\"b\\c\n\r\te""#),
            vec![
                TokenKind::String("a\"b\\c\n\r\te".to_owned()),
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn keeps_unicode_inside_a_string() {
        assert_eq!(
            kinds("\"é 🙂 \\\"\""),
            vec![TokenKind::String("é 🙂 \"".to_owned()), TokenKind::Eof]
        );
    }

    #[test]
    fn reports_a_bad_character_with_its_line() {
        let error = lex("print 1\n  @").unwrap_err();
        assert_eq!(error, Error::at(2, 3, "unexpected character `@`"));
    }

    #[test]
    fn reports_a_second_dot_in_a_number() {
        assert_eq!(
            kinds("a.b"),
            vec![
                TokenKind::Identifier("a".to_owned()),
                TokenKind::Dot,
                TokenKind::Identifier("b".to_owned()),
                TokenKind::Eof,
            ]
        );
        let error = lex("1.2.3").unwrap_err();
        assert_eq!(error.line, 1);
        assert_eq!(error.message, "unexpected character `.`");
    }

    #[test]
    fn reports_non_ascii_outside_a_string() {
        assert_eq!(
            lex("é").unwrap_err().message,
            "unexpected character `é`".to_owned()
        );
    }

    #[test]
    fn rejects_unterminated_strings_at_end_and_before_a_newline() {
        assert_eq!(
            lex("print \"text").unwrap_err().message,
            "unterminated string".to_owned()
        );
        assert_eq!(
            lex("print \"text\n").unwrap_err().message,
            "string cannot contain a raw newline".to_owned()
        );
        assert_eq!(
            lex("print \"text\r").unwrap_err().message,
            "string cannot contain a raw newline".to_owned()
        );
    }

    #[test]
    fn rejects_bad_string_escapes() {
        assert_eq!(
            lex(r#""a\q""#).unwrap_err().message,
            "unsupported string escape".to_owned()
        );
        assert_eq!(
            lex("\"a\\").unwrap_err().message,
            "unterminated string escape".to_owned()
        );
    }

    #[test]
    fn rejects_a_number_that_is_not_finite() {
        let error = lex(&"9".repeat(400)).unwrap_err();
        assert_eq!(
            error.message,
            "number is outside the supported range".to_owned()
        );
    }
}
