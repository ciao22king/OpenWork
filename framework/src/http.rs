//! HTTP client for the `http_get` / `http_post` / `http_request`
//! built-ins, with no new dependency.
//!
//! Plain `http://` is spoken directly over a `TcpStream` (HTTP/1.1,
//! chunked and content-length bodies, redirects). `https://` needs
//! TLS, which is not something to hand-write: it goes through the
//! system `curl` when installed, the same choice the SQLite
//! built-ins made with `sqlite3`. Bundling a TLS stack (rustls and
//! friends) would grow every vendored Flatpak/F-Droid/Android build
//! and its source audit; `curl` ships with macOS, Windows 10+ and
//! most Linux distributions. Everything curl needs — URL, headers
//! (including `Authorization`), body — is handed over in a config
//! file on stdin, never on the command line where other processes
//! could read it, and never through a shell.
//!
//! When `curl` is missing, `http://` still works natively and
//! `https://` fails with an error that says how to install curl.
//! `OW_CURL` can point at a specific curl binary (the test suite
//! uses it to simulate a missing one).
//!
//! Redirects are followed by this module, not by curl, so every hop
//! is re-checked against the app's `net` permission before it is
//! made. Error messages carry a redacted URL (no credentials, no
//! query string) and never header values.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::runtime::{Permissions, Value};
use crate::Error;

/// Largest response body accepted, matching the other 10 MB limits.
const MAX_BODY_BYTES: usize = 10_000_000;
/// Largest request body accepted.
const MAX_REQUEST_BYTES: usize = 10_000_000;
/// Redirect hops followed before giving up.
const MAX_REDIRECTS: usize = 5;
/// Default whole-request timeout.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 30_000;
/// Longest timeout an app may ask for.
const MAX_TIMEOUT_MS: u64 = 600_000;
/// Header block cap for the native client.
const MAX_HEADER_BYTES: usize = 64 * 1024;

/// One HTTP request, already validated by the runtime.
pub(crate) struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u64,
}

/// One HTTP response. Header names are lowercased; a repeated header
/// is joined with `, `, as HTTP allows.
pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub final_url: String,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value handed back to the program:
    /// `{status, headers, body, url}`.
    pub(crate) fn into_value(self, line: usize) -> Result<Value, Error> {
        let body = String::from_utf8(self.body).map_err(|_| {
            Error::new(
                line,
                "the HTTP response body is not UTF-8 text; the http built-ins return text bodies only",
            )
        })?;
        Ok(Value::Map(vec![
            ("status".to_owned(), Value::Number(f64::from(self.status))),
            (
                "headers".to_owned(),
                Value::Map(
                    self.headers
                        .into_iter()
                        .map(|(key, value)| (key, Value::String(value)))
                        .collect(),
                ),
            ),
            ("body".to_owned(), Value::String(body)),
            ("url".to_owned(), Value::String(self.final_url)),
        ]))
    }
}

/// A parsed, validated URL. Only `http` and `https`, no credentials
/// (put tokens in an `Authorization` header instead, where they can
/// be kept out of logs), no fragment sent to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Url {
    https: bool,
    host: String,
    port: u16,
    explicit_port: bool,
    path_and_query: String,
}

impl Url {
    fn parse(text: &str, line: usize) -> Result<Self, Error> {
        let invalid =
            |why: &str| Error::new(line, format!("invalid URL `{}`: {why}", redact_url(text)));
        let (https, rest) = if let Some(rest) = text.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = text.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(invalid("only http:// and https:// URLs are supported"));
        };
        let rest = rest.split('#').next().unwrap_or("");
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        if authority.contains('@') {
            return Err(invalid(
                "credentials in the URL are not accepted; use an Authorization header",
            ));
        }
        if authority.is_empty() {
            return Err(invalid("the host is missing"));
        }
        let (host, port, explicit_port) = parse_authority(authority, https)
            .ok_or_else(|| invalid("the host or port is not valid"))?;
        if host.is_empty()
            || host.chars().any(|c| {
                c.is_whitespace() || c.is_control() || "/?#[]@!$&'()*+,;=<>\"\\^`{|}".contains(c)
            })
        {
            return Err(invalid("the host is not valid"));
        }
        if path.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(invalid(
                "spaces and control characters must be percent-encoded",
            ));
        }
        Ok(Self {
            https,
            host: host.to_ascii_lowercase(),
            port,
            explicit_port,
            path_and_query: if path.is_empty() {
                "/".to_owned()
            } else {
                path.to_owned()
            },
        })
    }

    fn scheme(&self) -> &'static str {
        if self.https {
            "https"
        } else {
            "http"
        }
    }

    fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.explicit_port {
            format!("{host}:{}", self.port)
        } else {
            host
        }
    }

    fn display(&self) -> String {
        format!(
            "{}://{}{}",
            self.scheme(),
            self.authority(),
            self.path_and_query
        )
    }

    /// Scheme, host and path only: safe for error messages and logs.
    fn redacted(&self) -> String {
        let path = self
            .path_and_query
            .split('?')
            .next()
            .unwrap_or(&self.path_and_query);
        format!("{}://{}{}", self.scheme(), self.authority(), path)
    }

    /// Resolve a redirect `Location` against this URL (absolute,
    /// scheme-relative, root-relative and path-relative forms).
    fn resolve(&self, location: &str, line: usize) -> Result<Self, Error> {
        let location = location.trim();
        if location.starts_with("http://") || location.starts_with("https://") {
            return Self::parse(location, line);
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse(&format!("{}://{rest}", self.scheme()), line);
        }
        if location.starts_with('/') {
            return Self::parse(
                &format!("{}://{}{location}", self.scheme(), self.authority()),
                line,
            );
        }
        // Path-relative: replace the last segment of the current path.
        let base_path = self
            .path_and_query
            .split('?')
            .next()
            .unwrap_or("/")
            .to_owned();
        let directory = match base_path.rfind('/') {
            Some(index) => &base_path[..=index],
            None => "/",
        };
        Self::parse(
            &format!(
                "{}://{}{directory}{location}",
                self.scheme(),
                self.authority()
            ),
            line,
        )
    }
}

fn parse_authority(authority: &str, https: bool) -> Option<(String, u16, bool)> {
    let default_port = if https { 443 } else { 80 };
    if let Some(rest) = authority.strip_prefix('[') {
        // IPv6 literal: [::1] or [::1]:8080.
        let close = rest.find(']')?;
        let host = &rest[..close];
        let tail = &rest[close + 1..];
        if tail.is_empty() {
            return Some((host.to_owned(), default_port, false));
        }
        let port = tail.strip_prefix(':')?.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        return Some((host.to_owned(), port, true));
    }
    match authority.rsplit_once(':') {
        Some((host, port_text))
            if !port_text.is_empty() && port_text.bytes().all(|b| b.is_ascii_digit()) =>
        {
            let port = port_text.parse::<u16>().ok()?;
            if port == 0 || host.contains(':') {
                return None;
            }
            Some((host.to_owned(), port, true))
        }
        _ => Some((authority.to_owned(), default_port, false)),
    }
}

/// Strip credentials and the query string from a URL-shaped string
/// for error messages. Best effort: the input may not parse at all.
fn redact_url(text: &str) -> String {
    let without_query = text.split(['?', '#']).next().unwrap_or(text);
    match without_query.find("://") {
        Some(index) => {
            let (scheme, rest) = without_query.split_at(index + 3);
            match rest.rfind('@') {
                Some(at) if !rest[..at].contains('/') => {
                    format!("{scheme}{}", &rest[at + 1..])
                }
                _ => without_query.to_owned(),
            }
        }
        None => without_query.to_owned(),
    }
}

/// Does a `net` permission entry allow this host (and port)?
/// Entries are host names, `*` for any host, or `*.example.com` for
/// subdomains of a domain (the apex itself needs its own entry).
/// An entry may pin a port: `api.example.com:8443`.
pub(crate) fn host_allowed(entries: &[String], host: &str, port: u16) -> bool {
    entries.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        if entry == "*" {
            return true;
        }
        let (pattern, pattern_port) = match entry.rsplit_once(':') {
            Some((host_part, port_text))
                if !port_text.is_empty()
                    && port_text.bytes().all(|b| b.is_ascii_digit())
                    && !host_part.is_empty() =>
            {
                match port_text.parse::<u16>() {
                    Ok(parsed) => (host_part.to_owned(), Some(parsed)),
                    Err(_) => (entry.clone(), None),
                }
            }
            _ => (entry.clone(), None),
        };
        if let Some(required) = pattern_port {
            if required != port {
                return false;
            }
        }
        if let Some(suffix) = pattern.strip_prefix("*.") {
            host.len() > suffix.len() + 1
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
        } else {
            pattern == host
        }
    })
}

fn check_permission(
    permissions: Option<&Permissions>,
    url: &Url,
    line: usize,
    redirected: bool,
) -> Result<(), Error> {
    if let Some(permissions) = permissions {
        if !host_allowed(&permissions.net, &url.host, url.port) {
            let what = if redirected {
                format!("a redirect to `{}`", url.redacted())
            } else {
                format!("`{}`", url.redacted())
            };
            return Err(Error::new(
                line,
                format!(
                    "permission denied: `net` access to {what} is not declared in the app permissions (openwork.toml [permissions] net = [\"{}\"])",
                    url.host
                ),
            ));
        }
    }
    Ok(())
}

/// Run one request, following redirects (301/302/303 turn into GET
/// without a body, 307/308 keep method and body), re-checking the
/// `net` permission at every hop. An `Authorization` header is
/// dropped when a redirect crosses to another host.
pub(crate) fn request(
    request: Request,
    permissions: Option<&Permissions>,
    line: usize,
) -> Result<Response, Error> {
    if request.timeout_ms == 0 || request.timeout_ms > MAX_TIMEOUT_MS {
        return Err(Error::new(
            line,
            format!("`timeout_ms` must be between 1 and {MAX_TIMEOUT_MS}"),
        ));
    }
    if let Some(body) = &request.body {
        if body.len() > MAX_REQUEST_BYTES {
            return Err(Error::new(line, "the HTTP request body is too large"));
        }
    }
    let deadline = Instant::now() + Duration::from_millis(request.timeout_ms);
    let mut method = request.method;
    let mut headers = request.headers;
    let mut body = request.body;
    let mut url = Url::parse(&request.url, line)?;
    check_permission(permissions, &url, line, false)?;
    for hop in 0..=MAX_REDIRECTS {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Error::new(
                line,
                format!("the HTTP request to `{}` timed out", url.redacted()),
            ));
        }
        let response = if url.https {
            curl_request(&method, &url, &headers, body.as_deref(), remaining, line)?
        } else {
            native_request(&method, &url, &headers, body.as_deref(), remaining, line)?
        };
        let redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308)
            .then(|| response.header("location").map(str::to_owned))
            .flatten();
        let Some(location) = redirect else {
            return Ok(Response {
                final_url: url.display(),
                ..response
            });
        };
        if hop == MAX_REDIRECTS {
            return Err(Error::new(
                line,
                format!(
                    "too many redirects (more than {MAX_REDIRECTS}) starting at `{}`",
                    redact_url(&request.url)
                ),
            ));
        }
        let next = url.resolve(&location, line)?;
        check_permission(permissions, &next, line, true)?;
        if next.host != url.host || next.port != url.port {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        }
        if matches!(response.status, 301..=303) && method != "HEAD" {
            method = "GET".to_owned();
            body = None;
            headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("content-type")
                    && !name.eq_ignore_ascii_case("content-length")
            });
        }
        url = next;
    }
    unreachable!("the redirect loop returns or errors")
}

/// Headers the client sets itself; an app setting them would only
/// confuse servers (or smuggle a second request), so they are
/// refused by name.
pub(crate) fn validate_headers(headers: &[(String, String)], line: usize) -> Result<(), Error> {
    for (name, value) in headers {
        let valid_name = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        if !valid_name {
            return Err(Error::new(
                line,
                format!("invalid HTTP header name `{name}`"),
            ));
        }
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(Error::new(
                line,
                format!("the value of HTTP header `{name}` contains control characters"),
            ));
        }
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host" | "content-length" | "transfer-encoding" | "connection"
        ) {
            return Err(Error::new(
                line,
                format!("the `{name}` header is set by OpenWork and cannot be overridden"),
            ));
        }
    }
    Ok(())
}

fn merge_headers(raw: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = Vec::new();
    for (name, value) in raw {
        let name = name.to_ascii_lowercase();
        if let Some(existing) = merged.iter_mut().find(|(key, _)| *key == name) {
            existing.1.push_str(", ");
            existing.1.push_str(&value);
        } else {
            merged.push((name, value));
        }
    }
    merged
}

fn parse_header_block(
    block: &str,
    line: usize,
    url: &Url,
) -> Result<(u16, Vec<(String, String)>), Error> {
    let mut lines = block.lines();
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    let status = parts
        .next()
        .and_then(|code| code.parse::<u16>().ok())
        .filter(|code| (100..=599).contains(code));
    if !version.starts_with("HTTP/") || status.is_none() {
        return Err(Error::new(
            line,
            format!(
                "`{}` did not answer with a valid HTTP response",
                url.redacted()
            ),
        ));
    }
    let mut headers = Vec::new();
    for header_line in lines {
        if header_line.is_empty() {
            continue;
        }
        // Obsolete line folding is refused rather than guessed at.
        if header_line.starts_with([' ', '\t']) {
            return Err(Error::new(
                line,
                format!("`{}` sent a malformed HTTP header", url.redacted()),
            ));
        }
        let Some((name, value)) = header_line.split_once(':') else {
            return Err(Error::new(
                line,
                format!("`{}` sent a malformed HTTP header", url.redacted()),
            ));
        };
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok((status.unwrap_or(0), merge_headers(headers)))
}

/* ------------------------------------------------------------------ */
/* Native HTTP/1.1 over TcpStream                                     */
/* ------------------------------------------------------------------ */

fn native_request(
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout: Duration,
    line: usize,
) -> Result<Response, Error> {
    let deadline = Instant::now() + timeout;
    let fail = |message: String| Error::new(line, message);
    let addresses: Vec<_> = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|error| fail(format!("could not resolve `{}`: {error}", url.redacted())))?
        .collect();
    if addresses.is_empty() {
        return Err(fail(format!("could not resolve `{}`", url.redacted())));
    }
    let mut stream = None;
    let mut last_error = None;
    for address in &addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(address, remaining) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let mut stream = stream.ok_or_else(|| {
        fail(format!(
            "could not connect to `{}`{}",
            url.redacted(),
            last_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default()
        ))
    })?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let _ = stream.set_read_timeout(Some(remaining.max(Duration::from_millis(1))));
    let _ = stream.set_write_timeout(Some(remaining.max(Duration::from_millis(1))));

    let mut request_text = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: OpenWork\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        url.path_and_query,
        url.authority()
    );
    for (name, value) in headers {
        request_text.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        request_text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request_text.push_str("\r\n");
    stream
        .write_all(request_text.as_bytes())
        .and_then(|()| match body {
            Some(body) => stream.write_all(body.as_bytes()),
            None => Ok(()),
        })
        .map_err(|error| {
            fail(format!(
                "could not send the request to `{}`: {error}",
                url.redacted()
            ))
        })?;

    // Read until the header block ends, keeping any body bytes that
    // arrived with it.
    let mut received: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(position) = find_subslice(&received, b"\r\n\r\n") {
            break position + 4;
        }
        if received.len() > MAX_HEADER_BYTES {
            return Err(fail(format!(
                "`{}` sent response headers that are too large",
                url.redacted()
            )));
        }
        check_deadline(deadline, url, line)?;
        match stream.read(&mut chunk) {
            Ok(0) => {
                return Err(fail(format!(
                    "`{}` closed the connection without answering",
                    url.redacted()
                )))
            }
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error) => return Err(read_error(error, deadline, url, line)),
        }
    };
    let header_block = String::from_utf8_lossy(&received[..header_end]).into_owned();
    let (status, response_headers) = parse_header_block(&header_block, line, url)?;
    let mut body_bytes = received.split_off(header_end);

    let no_body =
        method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status);
    if no_body {
        body_bytes.clear();
    } else if header_value(&response_headers, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
    {
        body_bytes = read_chunked(&mut stream, body_bytes, deadline, url, line)?;
    } else if let Some(length) = header_value(&response_headers, "content-length")
        .and_then(|value| value.trim().parse::<usize>().ok())
    {
        if length > MAX_BODY_BYTES {
            return Err(fail(format!(
                "the response from `{}` is larger than the 10 MB limit",
                url.redacted()
            )));
        }
        while body_bytes.len() < length {
            check_deadline(deadline, url, line)?;
            match stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(fail(format!(
                        "`{}` closed the connection before the whole response arrived",
                        url.redacted()
                    )))
                }
                Ok(count) => body_bytes.extend_from_slice(&chunk[..count]),
                Err(error) => return Err(read_error(error, deadline, url, line)),
            }
        }
        body_bytes.truncate(length);
    } else {
        // No length: the body runs until the server closes, which we
        // asked for with `Connection: close`.
        loop {
            if body_bytes.len() > MAX_BODY_BYTES {
                return Err(fail(format!(
                    "the response from `{}` is larger than the 10 MB limit",
                    url.redacted()
                )));
            }
            check_deadline(deadline, url, line)?;
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => body_bytes.extend_from_slice(&chunk[..count]),
                Err(error) => return Err(read_error(error, deadline, url, line)),
            }
        }
    }
    if body_bytes.len() > MAX_BODY_BYTES {
        return Err(fail(format!(
            "the response from `{}` is larger than the 10 MB limit",
            url.redacted()
        )));
    }
    Ok(Response {
        status,
        headers: response_headers,
        body: body_bytes,
        final_url: url.display(),
    })
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn check_deadline(deadline: Instant, url: &Url, line: usize) -> Result<(), Error> {
    if Instant::now() >= deadline {
        return Err(Error::new(
            line,
            format!("the HTTP request to `{}` timed out", url.redacted()),
        ));
    }
    Ok(())
}

fn read_error(error: std::io::Error, deadline: Instant, url: &Url, line: usize) -> Error {
    if Instant::now() >= deadline
        || matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )
    {
        Error::new(
            line,
            format!("the HTTP request to `{}` timed out", url.redacted()),
        )
    } else {
        Error::new(
            line,
            format!(
                "could not read the response from `{}`: {error}",
                url.redacted()
            ),
        )
    }
}

fn read_chunked(
    stream: &mut TcpStream,
    mut buffered: Vec<u8>,
    deadline: Instant,
    url: &Url,
    line: usize,
) -> Result<Vec<u8>, Error> {
    let mut body: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        // One chunk-size line.
        let line_end = loop {
            if let Some(position) = find_subslice(&buffered, b"\r\n") {
                break position;
            }
            if buffered.len() > MAX_HEADER_BYTES {
                return Err(Error::new(
                    line,
                    format!("`{}` sent a malformed chunked response", url.redacted()),
                ));
            }
            check_deadline(deadline, url, line)?;
            match stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(Error::new(
                        line,
                        format!("`{}` closed the connection mid-response", url.redacted()),
                    ))
                }
                Ok(count) => buffered.extend_from_slice(&chunk[..count]),
                Err(error) => return Err(read_error(error, deadline, url, line)),
            }
        };
        let size_text = String::from_utf8_lossy(&buffered[..line_end]).into_owned();
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| {
                Error::new(
                    line,
                    format!("`{}` sent a malformed chunked response", url.redacted()),
                )
            })?;
        buffered.drain(..line_end + 2);
        if size == 0 {
            // Trailers run to an empty line; we do not wait for them
            // beyond what already arrived, the connection closes.
            return Ok(body);
        }
        if body.len() + size > MAX_BODY_BYTES {
            return Err(Error::new(
                line,
                format!(
                    "the response from `{}` is larger than the 10 MB limit",
                    url.redacted()
                ),
            ));
        }
        while buffered.len() < size + 2 {
            check_deadline(deadline, url, line)?;
            match stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(Error::new(
                        line,
                        format!("`{}` closed the connection mid-response", url.redacted()),
                    ))
                }
                Ok(count) => buffered.extend_from_slice(&chunk[..count]),
                Err(error) => return Err(read_error(error, deadline, url, line)),
            }
        }
        body.extend_from_slice(&buffered[..size]);
        buffered.drain(..size + 2);
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/* ------------------------------------------------------------------ */
/* HTTPS through the system curl                                      */
/* ------------------------------------------------------------------ */

fn curl_program() -> String {
    std::env::var("OW_CURL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "curl".to_owned())
}

fn curl_missing_error(url: &Url, line: usize) -> Error {
    let hint = if cfg!(target_os = "windows") {
        "install it with `winget install cURL.cURL`, or use the curl.exe that ships with Windows 10 and later"
    } else if cfg!(target_os = "macos") {
        "curl ships with macOS; check that /usr/bin/curl exists and is on PATH"
    } else {
        "install it with your package manager, for example `sudo apt install curl`, `sudo dnf install curl` or `sudo pacman -S curl`"
    };
    Error::new(
        line,
        format!(
            "https needs the system `curl` command, which was not found, so `{}` cannot be fetched: {hint}. Plain http:// works without it",
            url.redacted()
        ),
    )
}

/// Escape a value for a quoted curl config string. curl reads
/// backslash escapes inside double quotes (`\"`, `\\`, `\n`, `\r`,
/// `\t`), which is also what keeps header values and bodies with
/// newlines from breaking out into extra config lines.
fn curl_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn curl_request(
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout: Duration,
    line: usize,
) -> Result<Response, Error> {
    // The whole request description goes to curl as a config file on
    // stdin: the command line only says "read the config", so URLs,
    // Authorization headers and bodies never appear in a process
    // listing. `-i` keeps the response headers in the output so this
    // module parses status and headers itself (and follows redirects
    // itself, with permission checks).
    let mut config = String::new();
    config.push_str("silent\nshow-error\ninclude\n");
    config.push_str("proto = \"=https\"\n");
    config.push_str(&format!("url = {}\n", curl_quote(&url.display())));
    config.push_str(&format!("request = {}\n", curl_quote(method)));
    config.push_str(&format!(
        "max-time = {}\n",
        (timeout.as_secs_f64()).max(0.001)
    ));
    config.push_str(&format!("max-filesize = {MAX_BODY_BYTES}\n"));
    config.push_str("header = \"Accept-Encoding: identity\"\n");
    config.push_str("header = \"User-Agent: OpenWork\"\n");
    for (name, value) in headers {
        config.push_str(&format!(
            "header = {}\n",
            curl_quote(&format!("{name}: {value}"))
        ));
    }
    if let Some(body) = body {
        config.push_str(&format!("data-binary = {}\n", curl_quote(body)));
    }
    if method == "HEAD" {
        config.push_str("head\n");
    }

    let mut child = match Command::new(curl_program())
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(curl_missing_error(url, line));
        }
        Err(error) => {
            return Err(Error::new(
                line,
                format!("could not start `curl` for `{}`: {error}", url.redacted()),
            ));
        }
    };
    // Feed the config and drain both outputs on threads so a large
    // response cannot deadlock against a full pipe; the deadline is
    // enforced here as well as by curl's own max-time.
    let deadline = Instant::now() + timeout + Duration::from_secs(2);
    let mut stdin = child.stdin.take();
    let config_bytes = config.into_bytes();
    let writer = std::thread::spawn(move || {
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(&config_bytes);
        }
    });
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(stdout) = stdout.as_mut() {
            let _ = stdout
                .take((MAX_BODY_BYTES + MAX_HEADER_BYTES + 1) as u64)
                .read_to_end(&mut bytes);
        }
        bytes
    });
    let mut stderr = child.stderr.take();
    let error_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(stderr) = stderr.as_mut() {
            let _ = stderr.take(8192).read_to_end(&mut bytes);
        }
        bytes
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = writer.join();
                    let _ = reader.join();
                    let _ = error_reader.join();
                    return Err(Error::new(
                        line,
                        format!("the HTTP request to `{}` timed out", url.redacted()),
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => {
                return Err(Error::new(
                    line,
                    format!("could not wait for `curl`: {error}"),
                ));
            }
        }
    };
    let _ = writer.join();
    let output = reader.join().unwrap_or_default();
    let error_output = error_reader.join().unwrap_or_default();
    if !status.success() {
        // curl's message can echo the URL; keep only its first line
        // and redact anything URL-shaped in it.
        let detail = String::from_utf8_lossy(&error_output);
        let detail = detail.lines().next().unwrap_or("").trim();
        let detail = redact_url(detail);
        return Err(Error::new(
            line,
            if detail.is_empty() {
                format!("the HTTPS request to `{}` failed", url.redacted())
            } else {
                format!("the HTTPS request to `{}` failed: {detail}", url.redacted())
            },
        ));
    }
    if output.len() > MAX_BODY_BYTES + MAX_HEADER_BYTES {
        return Err(Error::new(
            line,
            format!(
                "the response from `{}` is larger than the 10 MB limit",
                url.redacted()
            ),
        ));
    }
    // `curl -i` may print several header blocks (100-continue, proxy
    // CONNECT); the last one is the response.
    let mut rest: &[u8] = &output;
    let (status_code, response_headers, body_bytes) = loop {
        let Some(position) = find_subslice(rest, b"\r\n\r\n")
            .map(|index| (index, index + 4))
            .or_else(|| find_subslice(rest, b"\n\n").map(|index| (index, index + 2)))
        else {
            return Err(Error::new(
                line,
                format!(
                    "`{}` did not answer with a valid HTTP response",
                    url.redacted()
                ),
            ));
        };
        let block = String::from_utf8_lossy(&rest[..position.0]).into_owned();
        let (code, headers) = parse_header_block(&block, line, url)?;
        let after = &rest[position.1..];
        if (100..200).contains(&code) && after.starts_with(b"HTTP/") {
            rest = after;
            continue;
        }
        break (code, headers, after.to_vec());
    };
    if body_bytes.len() > MAX_BODY_BYTES {
        return Err(Error::new(
            line,
            format!(
                "the response from `{}` is larger than the 10 MB limit",
                url.redacted()
            ),
        ));
    }
    Ok(Response {
        status: status_code,
        headers: response_headers,
        body: if method == "HEAD" {
            Vec::new()
        } else {
            body_bytes
        },
        final_url: url.display(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Serve canned responses on 127.0.0.1, one per connection,
    /// capturing each request head + body for assertions.
    fn serve(responses: Vec<String>) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                let mut content_length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_length = value.trim().parse().unwrap_or(0);
                    }
                    request.push_str(&line);
                    if line == "\r\n" {
                        break;
                    }
                }
                if content_length > 0 {
                    let mut body = vec![0u8; content_length];
                    reader.read_exact(&mut body).unwrap();
                    request.push_str(&String::from_utf8_lossy(&body));
                }
                let _ = sender.send(request);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, receiver)
    }

    fn get(url: String) -> Result<Response, Error> {
        request(
            Request {
                method: "GET".to_owned(),
                url,
                headers: Vec::new(),
                body: None,
                timeout_ms: 5_000,
            },
            None,
            1,
        )
    }

    #[test]
    fn get_with_content_length_and_headers() {
        let (port, requests) = serve(vec![
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-Test: yes\r\nContent-Length: 5\r\n\r\nhello"
                .to_owned(),
        ]);
        let response = get(format!("http://127.0.0.1:{port}/path?q=1")).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"hello");
        assert_eq!(response.header("x-test"), Some("yes"));
        let request = requests.recv().unwrap();
        assert!(
            request.starts_with("GET /path?q=1 HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.contains("Accept-Encoding: identity"));
    }

    #[test]
    fn chunked_body_is_decoded() {
        let (port, _) = serve(vec![
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"
                .to_owned(),
        ]);
        let response = get(format!("http://127.0.0.1:{port}/")).unwrap();
        assert_eq!(response.body, b"hello world");
    }

    #[test]
    fn post_sends_body_and_custom_headers() {
        let (port, requests) = serve(vec![
            "HTTP/1.1 201 Created\r\nContent-Length: 2\r\n\r\nok".to_owned()
        ]);
        let response = request(
            Request {
                method: "POST".to_owned(),
                url: format!("http://127.0.0.1:{port}/submit"),
                headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
                body: Some("{\"a\":1}".to_owned()),
                timeout_ms: 5_000,
            },
            None,
            1,
        )
        .unwrap();
        assert_eq!(response.status, 201);
        let request = requests.recv().unwrap();
        assert!(request.contains("Content-Type: application/json"));
        assert!(request.ends_with("{\"a\":1}"), "{request}");
    }

    #[test]
    fn redirect_is_followed_and_rechecked() {
        let (port, requests) = serve(vec![
            "HTTP/1.1 302 Found\r\nLocation: /there\r\nContent-Length: 0\r\n\r\n".to_owned(),
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndone".to_owned(),
        ]);
        let response = get(format!("http://127.0.0.1:{port}/here")).unwrap();
        assert_eq!(response.body, b"done");
        assert!(response.final_url.ends_with("/there"));
        let _ = requests.recv().unwrap();
        assert!(requests.recv().unwrap().starts_with("GET /there "));
    }

    #[test]
    fn redirect_to_undeclared_host_is_blocked() {
        let (port, _) = serve(vec![
            "HTTP/1.1 302 Found\r\nLocation: http://example.com/evil\r\nContent-Length: 0\r\n\r\n"
                .to_owned(),
        ]);
        let permissions = Permissions {
            net: vec!["127.0.0.1".to_owned()],
            ..Permissions::default()
        };
        let error = request(
            Request {
                method: "GET".to_owned(),
                url: format!("http://127.0.0.1:{port}/"),
                headers: Vec::new(),
                body: None,
                timeout_ms: 5_000,
            },
            Some(&permissions),
            7,
        )
        .err()
        .unwrap();
        assert_eq!(error.line, 7);
        assert!(error.message.contains("redirect"), "{}", error.message);
        assert!(error.message.contains("example.com"), "{}", error.message);
    }

    #[test]
    fn undeclared_host_is_denied_before_connecting() {
        let permissions = Permissions {
            net: vec!["api.example.com".to_owned()],
            ..Permissions::default()
        };
        let error = request(
            Request {
                method: "GET".to_owned(),
                url: "http://127.0.0.1:9/".to_owned(),
                headers: Vec::new(),
                body: None,
                timeout_ms: 5_000,
            },
            Some(&permissions),
            1,
        )
        .err()
        .unwrap();
        assert!(
            error.message.contains("permission denied"),
            "{}",
            error.message
        );
    }

    #[test]
    fn host_patterns() {
        let entries = vec![
            "api.example.com".to_owned(),
            "*.example.org".to_owned(),
            "pinned.example.net:8443".to_owned(),
        ];
        assert!(host_allowed(&entries, "api.example.com", 443));
        assert!(host_allowed(&entries, "deep.sub.example.org", 443));
        assert!(!host_allowed(&entries, "example.org", 443));
        assert!(!host_allowed(&entries, "notexample.org", 443));
        assert!(host_allowed(&entries, "pinned.example.net", 8443));
        assert!(!host_allowed(&entries, "pinned.example.net", 443));
        assert!(host_allowed(&["*".to_owned()], "anything.test", 80));
        assert!(!host_allowed(&[], "api.example.com", 443));
    }

    #[test]
    fn url_validation_and_redaction() {
        assert!(Url::parse("ftp://example.com/", 1).is_err());
        assert!(Url::parse("http://user:secret@example.com/", 1).is_err());
        assert!(Url::parse("http://example.com/a b", 1).is_err());
        assert!(Url::parse("http://example.com:0/", 1).is_err());
        let url = Url::parse("https://API.Example.com/path?token=secret", 1).unwrap();
        assert_eq!(url.host, "api.example.com");
        assert_eq!(url.port, 443);
        assert_eq!(url.redacted(), "https://api.example.com/path");
        assert_eq!(
            redact_url("http://user:secret@example.com/p?token=x"),
            "http://example.com/p"
        );
    }

    #[test]
    fn timeout_is_enforced() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                std::thread::sleep(Duration::from_secs(2));
                drop(stream);
            }
        });
        let error = request(
            Request {
                method: "GET".to_owned(),
                url: format!("http://127.0.0.1:{port}/slow"),
                headers: Vec::new(),
                body: None,
                timeout_ms: 200,
            },
            None,
            1,
        )
        .err()
        .unwrap();
        assert!(error.message.contains("timed out"), "{}", error.message);
    }

    #[test]
    fn https_without_curl_is_a_clear_error() {
        // OW_CURL is process-global; this test only reads the error
        // shape when the variable points nowhere. Serialize by using
        // a name that cannot exist either way.
        std::env::set_var("OW_CURL", "openwork-no-such-curl-binary");
        let error = get("https://example.com/".to_owned()).err().unwrap();
        std::env::remove_var("OW_CURL");
        assert!(error.message.contains("curl"), "{}", error.message);
        assert!(
            error.message.contains("https://example.com/"),
            "{}",
            error.message
        );
    }

    #[test]
    fn curl_config_quoting_keeps_values_inert() {
        assert_eq!(curl_quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }
}
