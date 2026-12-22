//! A small CSV reader and writer, written by hand so the framework
//! needs no new dependency. It follows RFC 4180: fields may be quoted
//! with `"`, a quote inside a quoted field is doubled, and quoted
//! fields may hold the delimiter and newlines. Rows end with `\n` or
//! `\r\n`. The delimiter is one character (`,` by default; `;` for
//! European spreadsheets, a tab for TSV).

use crate::runtime::Value;
use crate::Error;

/// Largest CSV text `csv_parse` accepts, matching the JSON limit.
const MAX_CSV_LENGTH: usize = 10_000_000;

/// Options shared by `csv_parse` and `csv_stringify`, read from the
/// optional map argument: `delimiter` (one character) and, for
/// parsing only, `headers` (true to return a list of maps).
pub(crate) struct Options {
    pub delimiter: char,
    pub headers: bool,
}

pub(crate) fn options(value: Option<&Value>, line: usize, name: &str) -> Result<Options, Error> {
    let mut options = Options {
        delimiter: ',',
        headers: false,
    };
    let Some(value) = value else {
        return Ok(options);
    };
    let Value::Map(entries) = value else {
        return Err(Error::new(
            line,
            format!("`{name}` expects an options map as its second argument"),
        ));
    };
    for (key, entry) in entries {
        match (key.as_str(), entry) {
            ("delimiter", Value::String(text)) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(delimiter), None)
                        if delimiter != '"' && delimiter != '\n' && delimiter != '\r' =>
                    {
                        options.delimiter = delimiter;
                    }
                    _ => {
                        return Err(Error::new(
                            line,
                            format!(
                                "`{name}` delimiter must be one character other than a quote or newline"
                            ),
                        ));
                    }
                }
            }
            ("headers", Value::Boolean(headers)) if name == "csv_parse" => {
                options.headers = *headers;
            }
            ("delimiter" | "headers", _) => {
                return Err(Error::new(
                    line,
                    format!("`{name}` option `{key}` has the wrong type"),
                ));
            }
            (other, _) => {
                return Err(Error::new(
                    line,
                    format!("`{name}` has no option `{other}`"),
                ));
            }
        }
    }
    Ok(options)
}

/// Parse CSV text. Without `headers` the result is a list of rows,
/// each a list of texts. With `headers` the first row names the
/// columns and each later row becomes a map; a short row is padded
/// with empty texts, a long row is an error. An empty text parses to
/// an empty list, and one trailing newline does not add a row.
pub(crate) fn parse(text: &str, options: &Options, line: usize) -> Result<Value, Error> {
    if text.len() > MAX_CSV_LENGTH {
        return Err(Error::new(line, "`csv_parse` input is too large"));
    }
    let rows = read_rows(text, options.delimiter, line)?;
    if !options.headers {
        return Ok(Value::List(
            rows.into_iter()
                .map(|row| Value::List(row.into_iter().map(Value::String).collect()))
                .collect(),
        ));
    }
    let Some((headers, body)) = rows.split_first() else {
        return Ok(Value::List(Vec::new()));
    };
    for (index, header) in headers.iter().enumerate() {
        if header.is_empty() {
            return Err(Error::new(
                line,
                format!("`csv_parse` header {} is empty", index + 1),
            ));
        }
        if headers[..index].contains(header) {
            return Err(Error::new(
                line,
                format!("`csv_parse` header `{header}` appears twice"),
            ));
        }
    }
    let mut maps = Vec::with_capacity(body.len());
    for (index, row) in body.iter().enumerate() {
        if row.len() > headers.len() {
            return Err(Error::new(
                line,
                format!(
                    "`csv_parse` row {} has {} fields but the header has {}",
                    index + 2,
                    row.len(),
                    headers.len()
                ),
            ));
        }
        let entries = headers
            .iter()
            .enumerate()
            .map(|(column, header)| {
                (
                    header.clone(),
                    Value::String(row.get(column).cloned().unwrap_or_default()),
                )
            })
            .collect();
        maps.push(Value::Map(entries));
    }
    Ok(Value::List(maps))
}

fn read_rows(text: &str, delimiter: char, line: usize) -> Result<Vec<Vec<String>>, Error> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    // True while the current field has seen no character yet, which is
    // the only place a quote opens a quoted field.
    let mut at_field_start = true;
    let mut row_number = 1usize;
    while let Some(ch) = chars.next() {
        if ch == '"' && at_field_start {
            loop {
                match chars.next() {
                    None => {
                        return Err(Error::new(
                            line,
                            format!("`csv_parse` row {row_number} has an unclosed quoted field"),
                        ));
                    }
                    Some('"') => {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            field.push('"');
                        } else {
                            break;
                        }
                    }
                    Some(other) => field.push(other),
                }
            }
            at_field_start = false;
            // After a closing quote only the delimiter or the end of
            // the row may follow; anything else is a corrupt field.
            match chars.peek() {
                None => {}
                Some(&next) if next == delimiter || next == '\n' || next == '\r' => {}
                Some(_) => {
                    return Err(Error::new(
                        line,
                        format!("`csv_parse` row {row_number} has text after a closing quote"),
                    ));
                }
            }
        } else if ch == delimiter {
            row.push(std::mem::take(&mut field));
            at_field_start = true;
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            at_field_start = true;
            row_number += 1;
        } else {
            field.push(ch);
            at_field_start = false;
        }
    }
    // A final row without a newline still counts; a trailing newline
    // (or an empty text) does not add an empty row.
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

/// Write rows as CSV text. Rows are lists of scalar values (text as
/// itself, numbers and booleans as `str()` writes them, `null` as an
/// empty field) or maps: for maps the first row's keys become the
/// header line, a missing key is an empty field and an unknown key
/// is an error. Every row ends with `\n`.
pub(crate) fn stringify(rows: &Value, options: &Options, line: usize) -> Result<String, Error> {
    let Value::List(rows) = rows else {
        return Err(Error::new(
            line,
            "`csv_stringify` expects a list of rows as its first argument",
        ));
    };
    let mut out = String::new();
    let mut headers: Option<Vec<String>> = None;
    let mut saw_list = false;
    for (index, row) in rows.iter().enumerate() {
        let fields: Vec<String> = match row {
            Value::List(values) => {
                if headers.is_some() {
                    return Err(Error::new(
                        line,
                        "`csv_stringify` rows must be all lists or all maps",
                    ));
                }
                saw_list = true;
                values
                    .iter()
                    .map(|value| scalar(value, line))
                    .collect::<Result<_, _>>()?
            }
            Value::Map(entries) => {
                if saw_list {
                    return Err(Error::new(
                        line,
                        "`csv_stringify` rows must be all lists or all maps",
                    ));
                }
                let keys = match &headers {
                    Some(keys) => keys.clone(),
                    None => {
                        let keys: Vec<String> =
                            entries.iter().map(|(key, _)| key.clone()).collect();
                        write_row(&mut out, &keys, options.delimiter);
                        headers = Some(keys.clone());
                        keys
                    }
                };
                for (key, _) in entries {
                    if !keys.contains(key) {
                        return Err(Error::new(
                            line,
                            format!(
                                "`csv_stringify` row {} has key `{key}`, which the first row does not",
                                index + 1
                            ),
                        ));
                    }
                }
                keys.iter()
                    .map(|key| {
                        entries
                            .iter()
                            .find(|(name, _)| name == key)
                            .map(|(_, value)| scalar(value, line))
                            .unwrap_or_else(|| Ok(String::new()))
                    })
                    .collect::<Result<_, _>>()?
            }
            _ => {
                return Err(Error::new(
                    line,
                    format!("`csv_stringify` row {} is not a list or a map", index + 1),
                ));
            }
        };
        write_row(&mut out, &fields, options.delimiter);
    }
    Ok(out)
}

fn scalar(value: &Value, line: usize) -> Result<String, Error> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Null => Ok(String::new()),
        Value::Number(_) | Value::Boolean(_) => Ok(value.to_string()),
        Value::List(_) | Value::Map(_) => Err(Error::new(
            line,
            "`csv_stringify` fields must be text, numbers, booleans or null",
        )),
    }
}

fn write_row(out: &mut String, fields: &[String], delimiter: char) {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(delimiter);
        }
        if field.contains(delimiter)
            || field.contains('"')
            || field.contains('\n')
            || field.contains('\r')
        {
            out.push('"');
            for ch in field.chars() {
                if ch == '"' {
                    out.push('"');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(field);
        }
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Options {
        Options {
            delimiter: ',',
            headers: false,
        }
    }

    fn texts(rows: &[&[&str]]) -> Value {
        Value::List(
            rows.iter()
                .map(|row| {
                    Value::List(
                        row.iter()
                            .map(|field| Value::String(field.to_string()))
                            .collect(),
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn parses_plain_quoted_and_crlf_rows() {
        let parsed = parse("a,b\r\n\"x,y\",\"say \"\"hi\"\"\"\nlast,", &plain(), 1).unwrap();
        assert_eq!(
            parsed,
            texts(&[&["a", "b"], &["x,y", "say \"hi\""], &["last", ""]])
        );
        assert_eq!(parse("", &plain(), 1).unwrap(), Value::List(Vec::new()));
        assert_eq!(parse("a\n", &plain(), 1).unwrap(), texts(&[&["a"]]));
        let parsed = parse("\"one\ntwo\",b", &plain(), 1).unwrap();
        assert_eq!(parsed, texts(&[&["one\ntwo", "b"]]));
    }

    #[test]
    fn parses_headers_and_delimiters() {
        let options = Options {
            delimiter: ';',
            headers: true,
        };
        let parsed = parse("name;age\nAda;41\nBo", &options, 1).unwrap();
        let Value::List(rows) = parsed else {
            panic!("expected a list");
        };
        assert_eq!(rows.len(), 2);
        let Value::Map(second) = &rows[1] else {
            panic!("expected a map");
        };
        assert_eq!(second[1].1, Value::String(String::new()));
        assert!(parse("a;a\n1;2", &options, 1).is_err());
        assert!(parse("a;b\n1;2;3", &options, 1).is_err());
    }

    #[test]
    fn rejects_corrupt_quoting() {
        assert!(parse("\"open", &plain(), 1).is_err());
        assert!(parse("\"closed\"junk,b", &plain(), 1).is_err());
    }

    #[test]
    fn stringifies_lists_and_maps_with_round_trip() {
        let rows = Value::List(vec![
            Value::List(vec![
                Value::String("a,b".to_owned()),
                Value::Number(41.0),
                Value::Null,
            ]),
            Value::List(vec![
                Value::String("say \"hi\"".to_owned()),
                Value::Boolean(true),
                Value::String("x\ny".to_owned()),
            ]),
        ]);
        let text = stringify(&rows, &plain(), 1).unwrap();
        assert_eq!(text, "\"a,b\",41,\n\"say \"\"hi\"\"\",true,\"x\ny\"\n");
        assert_eq!(
            parse(&text, &plain(), 1).unwrap(),
            texts(&[&["a,b", "41", ""], &["say \"hi\"", "true", "x\ny"]])
        );

        let maps = Value::List(vec![
            Value::Map(vec![
                ("name".to_owned(), Value::String("Ada".to_owned())),
                ("age".to_owned(), Value::Number(41.0)),
            ]),
            Value::Map(vec![("name".to_owned(), Value::String("Bo".to_owned()))]),
        ]);
        assert_eq!(
            stringify(&maps, &plain(), 1).unwrap(),
            "name,age\nAda,41\nBo,\n"
        );
        let extra = Value::List(vec![
            Value::Map(vec![("name".to_owned(), Value::String("Ada".to_owned()))]),
            Value::Map(vec![("city".to_owned(), Value::String("Rome".to_owned()))]),
        ]);
        assert!(stringify(&extra, &plain(), 1).is_err());
    }

    #[test]
    fn options_are_validated() {
        let bad = Value::Map(vec![(
            "delimiter".to_owned(),
            Value::String(";;".to_owned()),
        )]);
        assert!(options(Some(&bad), 1, "csv_parse").is_err());
        let unknown = Value::Map(vec![("sep".to_owned(), Value::String(";".to_owned()))]);
        assert!(options(Some(&unknown), 1, "csv_parse").is_err());
        let tab = Value::Map(vec![(
            "delimiter".to_owned(),
            Value::String("\t".to_owned()),
        )]);
        assert_eq!(options(Some(&tab), 1, "csv_parse").unwrap().delimiter, '\t');
    }
}
