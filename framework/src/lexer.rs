use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    Identifier(String),
    Number(f64),
    String(String),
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
    DotDot,
    Semicolon,
    Newline,
    Eof,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) line: usize,
}

pub(crate) fn lex(source: &str) -> Result<Vec<Token>, Error> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    let mut line = 1;

    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' => index += 1,
            b'\r' | b'\n' => {
                if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Newline,
                    line,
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
                let (value, next_index) = lex_string(source, index, line)?;
                tokens.push(Token {
                    kind: TokenKind::String(value),
                    line,
                });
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
                let number = source[start..index]
                    .parse::<f64>()
                    .map_err(|_| Error::new(line, "invalid number"))?;
                if !number.is_finite() {
                    return Err(Error::new(line, "number is outside the supported range"));
                }
                tokens.push(Token {
                    kind: TokenKind::Number(number),
                    line,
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
                });
            }
            b'+' => push(&mut tokens, TokenKind::Plus, line, &mut index),
            b'-' => push(&mut tokens, TokenKind::Minus, line, &mut index),
            b'*' => push(&mut tokens, TokenKind::Star, line, &mut index),
            b'/' => push(&mut tokens, TokenKind::Slash, line, &mut index),
            b'%' => push(&mut tokens, TokenKind::Percent, line, &mut index),
            b'(' => push(&mut tokens, TokenKind::LeftParen, line, &mut index),
            b')' => push(&mut tokens, TokenKind::RightParen, line, &mut index),
            b'[' => push(&mut tokens, TokenKind::LeftBracket, line, &mut index),
            b']' => push(&mut tokens, TokenKind::RightBracket, line, &mut index),
            b'{' => push(&mut tokens, TokenKind::LeftBrace, line, &mut index),
            b'}' => push(&mut tokens, TokenKind::RightBrace, line, &mut index),
            b',' => push(&mut tokens, TokenKind::Comma, line, &mut index),
            b';' => push(&mut tokens, TokenKind::Semicolon, line, &mut index),
            b'=' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::EqualEqual
                } else {
                    TokenKind::Equal
                };
                push(&mut tokens, kind, line, &mut index);
            }
            b'!' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::BangEqual
                } else {
                    TokenKind::Bang
                };
                push(&mut tokens, kind, line, &mut index);
            }
            b'<' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::LessEqual
                } else {
                    TokenKind::Less
                };
                push(&mut tokens, kind, line, &mut index);
            }
            b'>' => {
                let kind = if bytes.get(index + 1) == Some(&b'=') {
                    index += 1;
                    TokenKind::GreaterEqual
                } else {
                    TokenKind::Greater
                };
                push(&mut tokens, kind, line, &mut index);
            }
            b'.' if bytes.get(index + 1) == Some(&b'.') => {
                tokens.push(Token {
                    kind: TokenKind::DotDot,
                    line,
                });
                index += 2;
            }
            b'.' => {
                let character = source[index..]
                    .chars()
                    .next()
                    .expect("valid UTF-8 boundary");
                return Err(Error::new(
                    line,
                    format!("unexpected character `{character}`"),
                ));
            }
            _ => {
                let character = source[index..]
                    .chars()
                    .next()
                    .expect("valid UTF-8 boundary");
                return Err(Error::new(
                    line,
                    format!("unexpected character `{character}`"),
                ));
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
    });
    Ok(tokens)
}

fn push(tokens: &mut Vec<Token>, kind: TokenKind, line: usize, index: &mut usize) {
    tokens.push(Token { kind, line });
    *index += 1;
}

fn lex_string(source: &str, start: usize, line: usize) -> Result<(String, usize), Error> {
    let mut result = String::new();
    let mut characters = source[start + 1..].char_indices().peekable();

    while let Some((offset, character)) = characters.next() {
        let index = start + 1 + offset;
        match character {
            '"' => return Ok((result, index + 1)),
            '\n' | '\r' => return Err(Error::new(line, "string cannot contain a raw newline")),
            '\\' => {
                let Some((_, escaped)) = characters.next() else {
                    return Err(Error::new(line, "unterminated string escape"));
                };
                match escaped {
                    '"' => result.push('"'),
                    '\\' => result.push('\\'),
                    'n' => result.push('\n'),
                    'r' => result.push('\r'),
                    't' => result.push('\t'),
                    _ => return Err(Error::new(line, "unsupported string escape")),
                }
            }
            other => {
                result.push(other);
            }
        }
    }

    Err(Error::new(line, "unterminated string"))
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
            kinds("+ - * / % = == ! != < <= > >= ( ) [ ] { } , .. ;"),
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
        assert_eq!(
            error,
            Error {
                line: 2,
                message: "unexpected character `@`".to_owned(),
            }
        );
    }

    #[test]
    fn reports_a_lone_dot_and_a_second_dot() {
        assert_eq!(
            lex(".").unwrap_err().message,
            "unexpected character `.`".to_owned()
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
