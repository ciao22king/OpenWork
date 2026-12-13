//! The OpenWork certificate.
//!
//! `ow compile` writes a `certificate.json` next to the `.ow` file. Like the
//! `Info.plist` of a macOS application, it describes the file: its name, size,
//! SHA-256 digest, and creation time. A signature covers those fields, so a
//! changed `.ow` file or a changed certificate is easy to see.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Name of the certificate file created by `ow compile`.
pub(super) const FILE_NAME: &str = "certificate.json";

/// Version of the certificate layout produced by this `ow`.
const FORMAT_VERSION: u64 = 3;
/// Oldest certificate layout this `ow` still accepts.
const MIN_FORMAT_VERSION: u64 = 2;

/// Value of the `certificate` field that marks our file.
const NAME: &str = "OpenWork";

/// Fixed key for the certificate signature. It is not a secret: it only makes
/// an accidental edit of `certificate.json` visible.
const KEY: &[u8] = b"OpenWork certificate key v1";

#[derive(Debug)]
pub(super) struct Certificate {
    pub format_version: u64,
    pub app: String,
    pub project: String,
    pub size: u64,
    pub sha256: String,
    pub created: String,
    pub built_by: String,
    pub signature: String,
}

impl Certificate {
    /// Build the certificate for the bytes of a `.ow` file named `app`.
    pub(super) fn new(app: &str, project: &str, bytes: &[u8]) -> Self {
        let size = bytes.len() as u64;
        let sha256 = hex(&digest(bytes));
        let created = utc_now();
        let built_by = env!("CARGO_PKG_VERSION").to_owned();
        let format_version = FORMAT_VERSION;
        let signature = hex(&hmac_sha256(
            KEY,
            canonical(
                format_version,
                app,
                project,
                size,
                &sha256,
                &created,
                &built_by,
            )
            .as_bytes(),
        ));
        Self {
            format_version,
            app: app.to_owned(),
            project: project.to_owned(),
            size,
            sha256,
            created,
            built_by,
            signature,
        }
    }

    /// The JSON text of the certificate.
    pub(super) fn to_json(&self) -> String {
        format!(
            "{{\n\
             \x20 \"certificate\": \"{NAME}\",\n\
             \x20 \"format_version\": {},\n\
             \x20 \"app\": {},\n\
             \x20 \"project\": {},\n\
             \x20 \"size\": {},\n\
             \x20 \"sha256\": {},\n\
             \x20 \"created\": {},\n\
             \x20 \"built_by\": {},\n\
             \x20 \"signature\": {}\n\
             }}\n",
            self.format_version,
            quote(&self.app),
            quote(&self.project),
            self.size,
            quote(&self.sha256),
            quote(&self.created),
            quote(&self.built_by),
            quote(&self.signature),
        )
    }

    /// Read a certificate file and check its header and fields.
    pub(super) fn read(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Err(format!(
                "no {FILE_NAME} at {}: run `ow compile` again",
                path.display()
            ));
        }
        let json = fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let fields = parse_object(&json)
            .map_err(|message| format!("{}: {message}; run `ow compile` again", path.display()))?;
        let name =
            text_field(&fields, "certificate").ok_or_else(|| missing(path, "certificate"))?;
        if name != NAME {
            return Err(format!(
                "{} is not an OpenWork certificate: expected the file written by `ow compile`",
                path.display()
            ));
        }
        let version = number_field(&fields, "format_version")
            .ok_or_else(|| missing(path, "format_version"))?;
        if !(MIN_FORMAT_VERSION..=FORMAT_VERSION).contains(&version) {
            return Err(format!(
                "{} has format {version}, but this ow supports {MIN_FORMAT_VERSION} to {FORMAT_VERSION}: run `ow compile` again",
                path.display()
            ));
        }
        let certificate = Self {
            format_version: version,
            app: text_field(&fields, "app").ok_or_else(|| missing(path, "app"))?,
            project: text_field(&fields, "project").ok_or_else(|| missing(path, "project"))?,
            size: number_field(&fields, "size").ok_or_else(|| missing(path, "size"))?,
            sha256: text_field(&fields, "sha256").ok_or_else(|| missing(path, "sha256"))?,
            created: text_field(&fields, "created").ok_or_else(|| missing(path, "created"))?,
            built_by: text_field(&fields, "built_by").ok_or_else(|| missing(path, "built_by"))?,
            signature: text_field(&fields, "signature")
                .ok_or_else(|| missing(path, "signature"))?,
        };
        if certificate.sha256.len() != 64
            || !certificate
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(format!(
                "{}: `sha256` is not a SHA-256 digest",
                path.display()
            ));
        }
        if certificate.signature.len() != 64
            || !certificate
                .signature
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(format!(
                "{}: `signature` is not a signature",
                path.display()
            ));
        }
        Ok(certificate)
    }
}

/// Path of the certificate for an output `.ow` file.
pub(super) fn path_for(output: &Path) -> PathBuf {
    output.with_file_name(FILE_NAME)
}

/// True when the certificate next to `app_path` names this app. A folder can
/// hold the certificate of only one app, so another app in the same folder
/// must not treat it as its own.
pub(super) fn belongs_to(app_path: &Path) -> bool {
    let Ok(certificate) = Certificate::read(&path_for(app_path)) else {
        return false;
    };
    let app_name = app_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    certificate.app == app_name
}

/// Check that the `.ow` file still matches its certificate, and return the
/// certificate when it does.
pub(super) fn check(app_path: &Path) -> Result<Certificate, String> {
    let bytes = fs::read(app_path)
        .map_err(|error| format!("could not read {}: {error}", app_path.display()))?;
    let certificate_path = path_for(app_path);
    let certificate = Certificate::read(&certificate_path)?;

    let app_name = app_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    if certificate.app != app_name {
        return Err(format!(
            "{} was renamed: the certificate is for `{}`; run `ow compile` again",
            app_path.display(),
            certificate.app
        ));
    }

    let expected = hex(&hmac_sha256(
        KEY,
        canonical(
            certificate.format_version,
            &certificate.app,
            &certificate.project,
            certificate.size,
            &certificate.sha256,
            &certificate.created,
            &certificate.built_by,
        )
        .as_bytes(),
    ));
    if !certificate.signature.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "{} was changed: its signature does not match; run `ow compile` again",
            certificate_path.display()
        ));
    }

    if certificate.size != bytes.len() as u64 {
        return Err(format!(
            "{} was changed: it has {} bytes, the certificate says {}; run `ow compile` again",
            app_path.display(),
            bytes.len(),
            certificate.size
        ));
    }

    let actual = hex(&digest(&bytes));
    if !certificate.sha256.eq_ignore_ascii_case(&actual) {
        return Err(format!(
            "{} was changed: its SHA-256 is {actual}, the certificate says {}; run `ow compile` again",
            app_path.display(),
            certificate.sha256
        ));
    }

    Ok(certificate)
}

/// Check that the `.ow` file still matches its certificate.
pub(super) fn verify(app_path: &Path) -> Result<String, String> {
    let certificate = check(app_path)?;
    Ok(format!(
        "{} matches its certificate (sha256 {}, built by ow {}, created {})",
        app_path.display(),
        certificate.sha256,
        certificate.built_by,
        certificate.created
    ))
}

/// The text the signature covers.
fn canonical(
    format_version: u64,
    app: &str,
    project: &str,
    size: u64,
    sha256: &str,
    created: &str,
    built_by: &str,
) -> String {
    format!(
        "OpenWork-Certificate/{format_version}\n{app}\n{project}\n{size}\n{sha256}\n{created}\n{built_by}"
    )
}

/// Error text for a certificate field that is missing or cannot be read.
fn missing(path: &Path, key: &str) -> String {
    format!(
        "{}: missing or invalid `{key}`; run `ow compile` again",
        path.display()
    )
}

/// Escape a string for JSON.
fn quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other if (other as u32) < 0x20 => quoted.push_str(&format!("\\u{:04x}", other as u32)),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// One value of the certificate object: text or a non-negative whole number.
enum Field {
    Text(String),
    Number(u64),
}

/// Read a text field. A field of another type counts as missing.
fn text_field(fields: &[(String, Field)], key: &str) -> Option<String> {
    fields.iter().find_map(|(name, value)| {
        if name != key {
            return None;
        }
        match value {
            Field::Text(text) => Some(text.clone()),
            Field::Number(_) => None,
        }
    })
}

/// Read a whole number field. A field of another type counts as missing.
fn number_field(fields: &[(String, Field)], key: &str) -> Option<u64> {
    fields.iter().find_map(|(name, value)| {
        if name != key {
            return None;
        }
        match value {
            Field::Number(number) => Some(*number),
            Field::Text(_) => None,
        }
    })
}

type Characters<'a> = std::iter::Peekable<std::str::CharIndices<'a>>;

/// Parse the flat JSON object written by `to_json`.
///
/// The reader is strict on purpose: a duplicate key, a bad escape, a wrong
/// value type or text after the object is refused, because a certificate that
/// two programs read in two ways cannot protect anything.
fn parse_object(json: &str) -> Result<Vec<(String, Field)>, String> {
    let mut characters = json.char_indices().peekable();
    skip_space(&mut characters);
    expect(&mut characters, '{')?;
    skip_space(&mut characters);
    let mut fields: Vec<(String, Field)> = Vec::new();
    if peek(&characters) == Some('}') {
        characters.next();
    } else {
        loop {
            skip_space(&mut characters);
            let key = parse_string(&mut characters)?;
            skip_space(&mut characters);
            expect(&mut characters, ':')?;
            skip_space(&mut characters);
            let value = match peek(&characters) {
                Some('"') => Field::Text(parse_string(&mut characters)?),
                Some(character) if character.is_ascii_digit() => {
                    Field::Number(parse_number(&mut characters)?)
                }
                _ => {
                    return Err(format!(
                        "`{key}` is not a string or a non-negative whole number"
                    ))
                }
            };
            if fields.iter().any(|(name, _)| name == &key) {
                return Err(format!("`{key}` appears more than once"));
            }
            fields.push((key, value));
            skip_space(&mut characters);
            match characters.next().map(|(_, character)| character) {
                Some(',') => continue,
                Some('}') => break,
                _ => return Err("expected `,` or `}` in the certificate".to_owned()),
            }
        }
    }
    skip_space(&mut characters);
    if characters.next().is_some() {
        return Err("unexpected text after the certificate object".to_owned());
    }
    Ok(fields)
}

fn peek(characters: &Characters<'_>) -> Option<char> {
    characters.clone().next().map(|(_, character)| character)
}

fn skip_space(characters: &mut Characters<'_>) {
    while matches!(peek(characters), Some(' ' | '\t' | '\n' | '\r')) {
        characters.next();
    }
}

fn expect(characters: &mut Characters<'_>, wanted: char) -> Result<(), String> {
    match characters.next().map(|(_, character)| character) {
        Some(found) if found == wanted => Ok(()),
        Some(found) => Err(format!("expected `{wanted}`, found `{found}`")),
        None => Err(format!("expected `{wanted}`, found the end of the file")),
    }
}

fn parse_string(characters: &mut Characters<'_>) -> Result<String, String> {
    expect(characters, '"')?;
    let mut value = String::new();
    while let Some((_, character)) = characters.next() {
        match character {
            '"' => return Ok(value),
            '\\' => {
                let Some((_, escape)) = characters.next() else {
                    return Err("unterminated escape in a string".to_owned());
                };
                match escape {
                    '"' => value.push('"'),
                    '\\' => value.push('\\'),
                    '/' => value.push('/'),
                    'b' => value.push('\u{8}'),
                    'f' => value.push('\u{c}'),
                    'n' => value.push('\n'),
                    'r' => value.push('\r'),
                    't' => value.push('\t'),
                    'u' => value.push(parse_unicode_escape(characters)?),
                    other => return Err(format!("unsupported escape `\\{other}`")),
                }
            }
            control if (control as u32) < 0x20 => {
                return Err("control character inside a string".to_owned())
            }
            other => value.push(other),
        }
    }
    Err("unterminated string".to_owned())
}

/// Read the four hex digits of a `\u` escape, and a following low surrogate
/// when the first code is a high surrogate.
fn parse_unicode_escape(characters: &mut Characters<'_>) -> Result<char, String> {
    let code = parse_hex4(characters)?;
    let code = if (0xd800..=0xdbff).contains(&code) {
        expect(characters, '\\')?;
        expect(characters, 'u')?;
        let low = parse_hex4(characters)?;
        if !(0xdc00..=0xdfff).contains(&low) {
            return Err(format!("`\\u{low:04x}` is not a low surrogate"));
        }
        0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00)
    } else {
        code
    };
    char::from_u32(code).ok_or_else(|| format!("`\\u{code:04x}` is not a character"))
}

fn parse_hex4(characters: &mut Characters<'_>) -> Result<u32, String> {
    let mut code = 0u32;
    for _ in 0..4 {
        let Some((_, digit)) = characters.next() else {
            return Err("short `\\u` escape".to_owned());
        };
        let Some(value) = digit.to_digit(16) else {
            return Err(format!("`{digit}` is not a hex digit in a `\\u` escape"));
        };
        code = code * 16 + value;
    }
    Ok(code)
}

fn parse_number(characters: &mut Characters<'_>) -> Result<u64, String> {
    let mut digits = String::new();
    while let Some((_, character)) = characters.clone().next() {
        if !character.is_ascii_digit() {
            break;
        }
        digits.push(character);
        characters.next();
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return Err(format!("`{digits}` has a leading zero"));
    }
    digits
        .parse()
        .map_err(|_| format!("`{digits}` is not a whole number this ow can hold"))
}

/// The current time as `YYYY-MM-DDTHH:MM:SSZ`.
fn utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Convert days since 1970-01-01 to a calendar date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_position + 2) / 5 + 1) as u32;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

pub(super) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    text
}

/// SHA-256 of the given bytes.
pub(super) fn digest(data: &[u8]) -> [u8; 32] {
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in message.chunks(64) {
        let mut words = [0u32; 64];
        for (index, word) in words.iter_mut().enumerate().take(16) {
            let start = index * 4;
            *word = u32::from_be_bytes([
                chunk[start],
                chunk[start + 1],
                chunk[start + 2],
                chunk[start + 3],
            ]);
        }
        for index in 16..64 {
            let first = words[index - 15];
            let second = words[index - 2];
            let small_first = first.rotate_right(7) ^ first.rotate_right(18) ^ (first >> 3);
            let small_second = second.rotate_right(17) ^ second.rotate_right(19) ^ (second >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small_first)
                .wrapping_add(words[index - 7])
                .wrapping_add(small_second);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let big_first = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let one = h
                .wrapping_add(big_first)
                .wrapping_add(choose)
                .wrapping_add(ROUND[index])
                .wrapping_add(words[index]);
            let big_second = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let two = big_second.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(one);
            d = c;
            c = b;
            b = a;
            a = one.wrapping_add(two);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut result = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        result[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    result
}

/// HMAC-SHA256 of the message with the given key.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend(block.iter().map(|byte| byte ^ 0x36));
    inner.extend_from_slice(message);

    let mut outer = Vec::with_capacity(96);
    outer.extend(block.iter().map(|byte| byte ^ 0x5c));
    outer.extend_from_slice(&digest(&inner));
    digest(&outer)
}

#[cfg(test)]
mod tests {
    use super::{canonical, digest, hex, hmac_sha256, path_for, utc_now, Certificate};

    #[test]
    fn hashes_match_the_standard_vectors() {
        assert_eq!(
            hex(&digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hmac_matches_the_standard_vector() {
        assert_eq!(
            hex(&hmac_sha256(
                b"key",
                b"The quick brown fox jumps over the lazy dog"
            )),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }

    #[test]
    fn certificate_holds_the_file_digest() {
        let certificate = Certificate::new("app.ow", "demo", b"let project = \"demo\"\n");
        assert_eq!(certificate.size, 21);
        assert_eq!(certificate.sha256.len(), 64);
        assert_eq!(certificate.signature.len(), 64);
        assert_eq!(certificate.built_by, env!("CARGO_PKG_VERSION"));
        let json = certificate.to_json();
        assert!(json.contains("\"app\": \"app.ow\""));
        assert!(json.contains("\"project\": \"demo\""));
        assert!(json.contains("\"format_version\": 3"));
        assert!(certificate.created.ends_with('Z'));
    }

    #[test]
    fn verifies_a_written_certificate() {
        let directory = std::env::temp_dir().join("openwork-certificate-format-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        // `signature` as a project name used to confuse the JSON reader.
        let certificate = Certificate::new("app.ow", "signature", b"print 1\n");
        std::fs::write(path_for(&app), certificate.to_json()).unwrap();

        assert!(super::verify(&app).is_ok());

        let changed = certificate
            .to_json()
            .replace("\"format_version\": 3", "\"format_version\": 99");
        std::fs::write(path_for(&app), changed).unwrap();
        assert!(super::verify(&app).is_err());

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn knows_which_app_it_describes() {
        let directory = std::env::temp_dir().join("openwork-certificate-owner-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("app.ow");
        let other = directory.join("other.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        std::fs::write(&other, b"print 2\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        std::fs::write(path_for(&app), certificate.to_json()).unwrap();

        assert!(super::belongs_to(&app));
        assert!(!super::belongs_to(&other));
        assert!(!super::belongs_to(&directory.join("missing.ow")));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn names_a_field_that_is_missing_or_invalid() {
        let directory = std::env::temp_dir().join("openwork-certificate-invalid-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        let broken = certificate
            .to_json()
            .replace("\"size\": 8", "\"size\": \"big\"");
        assert!(broken.contains("\"size\": \"big\""));
        std::fs::write(path_for(&app), broken).unwrap();

        let error = super::verify(&app).unwrap_err();

        assert!(error.contains("`size`"));
        assert!(error.contains("run `ow compile` again"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn timestamp_has_the_iso_shape() {
        let now = utc_now();
        assert_eq!(now.len(), 20);
        assert_eq!(now.as_bytes()[4], b'-');
        assert_eq!(now.as_bytes()[10], b'T');
    }

    fn new_directory(name: &str) -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn rejects_broken_json_and_missing_fields() {
        let directory = new_directory("openwork-certificate-json-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate_path = path_for(&app);

        std::fs::write(&certificate_path, "{ this is not json").unwrap();
        let error = super::Certificate::read(&certificate_path).unwrap_err();
        assert!(
            error.contains("expected `\"`, found `t`") && error.contains("run `ow compile` again"),
            "{error}"
        );

        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        for (field, expected) in [
            ("\"app\":", "missing or invalid `app`"),
            ("\"format_version\":", "missing or invalid `format_version`"),
        ] {
            let json = certificate
                .to_json()
                .lines()
                .filter(|line| !line.contains(field))
                .collect::<Vec<_>>()
                .join("\n");
            std::fs::write(&certificate_path, json).unwrap();
            let error = super::Certificate::read(&certificate_path).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn rejects_wrong_types_versions_and_names() {
        let directory = new_directory("openwork-certificate-type-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate_path = path_for(&app);
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        let json = certificate.to_json();

        for (broken, expected) in [
            (
                json.replace("\"app\": \"app.ow\"", "\"app\": 7"),
                "missing or invalid `app`",
            ),
            (
                json.replace(&certificate.sha256, "not-a-digest"),
                "`sha256` is not a SHA-256 digest",
            ),
            (
                json.replace(&certificate.signature, "abc"),
                "`signature` is not a signature",
            ),
            (
                json.replace(
                    "\"certificate\": \"OpenWork\"",
                    "\"certificate\": \"Other\"",
                ),
                "is not an OpenWork certificate",
            ),
            (
                json.replace("\"format_version\": 3", "\"format_version\": 99"),
                "has format 99, but this ow supports 2 to 3: run `ow compile` again",
            ),
        ] {
            std::fs::write(&certificate_path, broken).unwrap();
            let error = super::Certificate::read(&certificate_path).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn rejects_a_signature_from_another_key() {
        let directory = new_directory("openwork-certificate-key-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        let other = hex(&hmac_sha256(
            b"another key",
            canonical(
                certificate.format_version,
                &certificate.app,
                &certificate.project,
                certificate.size,
                &certificate.sha256,
                &certificate.created,
                &certificate.built_by,
            )
            .as_bytes(),
        ));
        let json = certificate
            .to_json()
            .replace(&certificate.signature, &other);
        std::fs::write(path_for(&app), json).unwrap();

        let error = super::verify(&app).unwrap_err();

        assert!(
            error.contains("was changed: its signature does not match"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_renamed_app() {
        let directory = new_directory("openwork-certificate-renamed-test");
        let app = directory.join("app.ow");
        let renamed = directory.join("renamed.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        std::fs::write(path_for(&app), certificate.to_json()).unwrap();
        // rename the app file
        std::fs::rename(&app, &renamed).unwrap();
        let error = super::verify(&renamed).unwrap_err();
        assert!(error.contains("was renamed"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_changed_app() {
        let directory = new_directory("openwork-certificate-changed-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        std::fs::write(path_for(&app), certificate.to_json()).unwrap();
        std::fs::write(&app, b"print 2\n").unwrap();
        let error = super::verify(&app).unwrap_err();
        assert!(error.contains("was changed"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn round_trips_escaped_strings() {
        let directory = new_directory("openwork-certificate-escape-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("a\"b.ow", "p\\q\n\r\t", b"print 1\n");
        let json = certificate.to_json();
        std::fs::write(path_for(&app), &json).unwrap();
        let read = super::Certificate::read(&path_for(&app)).unwrap();
        assert_eq!(read.app, "a\"b.ow");
        assert_eq!(read.project, "p\\q\n\r\t");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reports_a_missing_signature_field() {
        let directory = new_directory("openwork-certificate-missig-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        let mut lines: Vec<String> = certificate.to_json().lines().map(str::to_owned).collect();
        lines.retain(|line| !line.contains("\"signature\":"));
        if lines.len() >= 2 {
            let previous = lines.len() - 2;
            lines[previous] = lines[previous].trim_end_matches(',').to_owned();
        }
        std::fs::write(path_for(&app), lines.join("\n")).unwrap();
        let error = super::Certificate::read(&path_for(&app)).unwrap_err();
        assert!(error.contains("missing or invalid `signature`"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn reads_unicode_escapes_in_a_certificate() {
        let directory = new_directory("openwork-certificate-unicode-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "caf\u{e9}", b"print 1\n");
        // Write the project name as a JSON escape, as another writer may.
        let escaped = certificate
            .to_json()
            .replace("\"project\": \"caf\u{e9}\"", "\"project\": \"caf\\u00e9\"");
        std::fs::write(path_for(&app), escaped).unwrap();

        let read = super::Certificate::read(&path_for(&app)).unwrap();

        assert_eq!(read.project, "caf\u{e9}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn rejects_duplicate_keys_and_trailing_text() {
        let directory = new_directory("openwork-certificate-strict-json-test");
        let app = directory.join("app.ow");
        std::fs::write(&app, b"print 1\n").unwrap();
        let certificate = Certificate::new("app.ow", "demo", b"print 1\n");
        let json = certificate.to_json();

        let duplicate = json.replace(
            "\"project\": \"demo\",",
            "\"project\": \"demo\", \"project\": \"other\",",
        );
        std::fs::write(path_for(&app), duplicate).unwrap();
        let error = super::Certificate::read(&path_for(&app)).unwrap_err();
        assert!(
            error.contains("`project` appears more than once"),
            "{error}"
        );

        let trailing = format!("{json}{{}}");
        std::fs::write(path_for(&app), trailing).unwrap();
        let error = super::Certificate::read(&path_for(&app)).unwrap_err();
        assert!(
            error.contains("unexpected text after the certificate object"),
            "{error}"
        );

        let bad_escape = json.replace("\"demo\"", "\"de\\qmo\"");
        std::fs::write(path_for(&app), bad_escape).unwrap();
        let error = super::Certificate::read(&path_for(&app)).unwrap_err();
        assert!(error.contains("unsupported escape"), "{error}");

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn certificate_lives_next_to_the_app() {
        assert_eq!(
            path_for(std::path::Path::new("out/app.ow")),
            std::path::Path::new("out/certificate.json")
        );
    }
}
