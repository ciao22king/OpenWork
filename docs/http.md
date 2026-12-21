# HTTP client (`.ow`)

An `.ow` app can call HTTP and HTTPS APIs with three built-ins. They
return the whole response as a map, follow redirects, and check the
app's declared `net` permission before every request, redirects
included. There is no streaming and no cookie jar: this is a small
client for API calls, in keeping with the rest of the language.

| Built-in | Meaning |
| --- | --- |
| `http_get(url[, options])` | `GET` request |
| `http_post(url, body[, options])` | `POST` request with a text body |
| `http_request(method, url[, options])` | any method (`PUT`, `DELETE`, `PATCH`, `HEAD`, ...); the method is upper-cased and must be a valid HTTP token |

The examples on this page are written as functions, so the document
checks can compile and run them without a network. Call the function
from your app to make the request.

```ow
fn fetch_status(url) {
  let response = http_get(url, {"headers": {"Accept": "application/json"}})
  if response.status != 200 {
    return "the server answered " + str(response.status)
  }
  let data = json_parse(response.body)
  return data["state"]
}
```

A non-200 status is **not** an error: the response map comes back and
the app decides. Network failures, timeouts, permission denials and
invalid input are runtime errors, so they can be caught:

```ow
fn fetch_or_report(url) {
  try {
    let response = http_get(url, {"timeout_ms": 5000})
    return response.body
  } catch error {
    return "request failed: " + error
  }
}
```

## The response map

Every call returns a map with four keys:

| Key | Value |
| --- | --- |
| `status` | the HTTP status code, as a number |
| `headers` | a map of response headers; names are lower-case, and a repeated header is joined with a comma and a space |
| `body` | the response body as text |
| `url` | the final URL, after any redirects |

Read them as `response.status`, `response.headers["content-type"]`,
`response.body` and `response.url`. The body must be UTF-8 text: a
binary response is a clear error, not mojibake. Bodies are limited
to 10 MB (10,000,000 bytes) in both directions.

## Options

The optional last argument is a map. Unknown options are an error,
so a typo does not silently do nothing.

| Option | Value | Meaning |
| --- | --- | --- |
| `headers` | map of text | request headers to send |
| `body` | text | request body (for `http_get`/`http_request`; `http_post` takes it as its second argument) |
| `json` | any value | serialized with `json_stringify` as the body, with `Content-Type: application/json` unless you set that header yourself |
| `timeout_ms` | whole number | time budget for the whole call, redirects included; default 30000, maximum 600000 |

Passing a body twice (`http_post` plus `body`, or `body` plus
`json`) is an error. Sending JSON and reading it back:

```ow
fn create_note(base, text) {
  let options = {"json": {"text": text, "pinned": false}, "headers": {"Authorization": "Bearer " + secret("API_TOKEN")}}
  let response = http_request("POST", base + "/notes", options)
  if response.status >= 400 {
    return "rejected with " + str(response.status) + ": " + response.body
  }
  return json_parse(response.body)["id"]
}
```

The token comes from the secret vault (see [trust.md](trust.md)),
never from a string in the source. Header names must be valid HTTP
tokens and values must not contain control characters. Four headers
are set by OpenWork and cannot be overridden: `Host`,
`Content-Length`, `Transfer-Encoding` and `Connection`. The client
sends `User-Agent: OpenWork`, `Accept: */*` and
`Accept-Encoding: identity` — it does not decompress, so it asks
servers not to compress.

## Redirects

Redirects (301, 302, 303, 307, 308 with a `Location` header) are
followed up to 5 hops; more is an error. As HTTP requires, 301, 302
and 303 turn the request into a `GET` without a body (except
`HEAD`, which stays `HEAD`), while 307 and 308 keep the method and
the body. Relative `Location` values are resolved against the
current URL.

Two safety rules apply at every hop:

- the `net` permission is checked again for the redirect target, so
  an allowed host cannot bounce the app to a host it did not declare;
- an `Authorization` header is dropped when the redirect crosses to
  a different host or port, so a token is not forwarded to a third
  party.

## Permissions: `net` is enforced

When the app declares `[permissions]` in `openwork.toml`, the
`net` list is the set of hosts the HTTP built-ins may contact.
Anything else is denied before connecting, with an error that names
the host and the declaration that would allow it:

```toml
[permissions]
net = ["api.example.com", "*.example.org", "localhost:8080"]
```

| Entry | Allows |
| --- | --- |
| `api.example.com` | that exact host, on any port |
| `*` | any host |
| `*.example.org` | subdomains of `example.org` (`www.example.org`, `a.b.example.org`), but **not** the apex `example.org` itself — declare it separately |
| `localhost:8080` | that host only on port 8080 (the pattern and the port combine: `*.example.org:8443` works too) |

Host matching is case-insensitive. The check runs for the first URL
and again for every redirect target.

An app with **no** `[permissions]` section is a legacy app and keeps
the old unrestricted behaviour, network included; `ow info` labels
it as such. Declaring the section — even empty, which denies every
host — is how an app opts into the gate. The consent prompt shows
the declared hosts before a compiled app runs the first time. See
[trust.md](trust.md) for the whole model, including its honest
limit: `net` gates the `.ow` HTTP built-ins, but a non-`.ow` app
runs with your user's rights and there is no OS sandbox.

## `http://` is native, `https://` uses the system `curl`

Plain `http://` is spoken directly by the framework over a TCP
socket: HTTP/1.1, `Content-Length` and chunked bodies, redirects.
No external tool is involved.

`https://` needs TLS, and TLS is not something to hand-write. Like
the SQLite built-ins use the system `sqlite3` tool (see
[data.md](data.md)), HTTPS goes through the `curl` installed on the
machine. Bundling a TLS stack would add a large dependency to every
build — including the vendored Flatpak, F-Droid and Android builds,
where every dependency must be declared and reproduced from source —
while `curl` ships with macOS, Windows 10 and later, and most Linux
distributions. Certificate verification is curl's, with the system
trust store.

Everything curl needs — the URL, the headers (including
`Authorization`), the body — is handed over in a config file on
curl's standard input. Nothing goes on the command line, where other
processes could read it with `ps`, and no shell is involved.
Redirects are followed by OpenWork, not by curl, so the permission
re-check and the `Authorization` rule above apply to HTTPS too.

Set `OW_CURL` to point at a specific curl binary. When curl is
missing, `http://` still works and `https://` fails with an error
that says how to install curl on the platform.

## Limits and errors, honestly

- **Text only.** Request and response bodies are text; the response
  must be UTF-8. There is no binary upload or download, no
  multipart helper, and no streaming: the whole body (up to 10 MB)
  is read before the call returns.
- **No decompression.** The client sends `Accept-Encoding:
  identity`; a server that compresses anyway will produce a body
  that is not UTF-8 text and a clear error.
- **No cookie jar, no client certificates, no HTTP/2** on the
  native client (curl may negotiate newer HTTP versions for
  `https://` on its own).
- **URLs** must be `http://` or `https://`, with no credentials in
  the URL (`https://user:pass@host/` is refused — use an
  `Authorization` header, where the token stays out of logs) and no
  spaces or control characters (percent-encode them). A fragment
  (`#...`) is never sent to the server.
- **Errors are redacted.** Error messages carry the scheme, host
  and path of the URL, never the query string, never credentials
  and never header values, so a signed URL or a token cannot leak
  into a log through an error. The `url` key of a successful
  response is the full final URL, query included — that one is
  yours to handle.
- **Timeouts** cover the whole call: connecting, sending, reading
  and every redirect hop share the one `timeout_ms` budget.
- **Plain `http://` is cleartext.** Anyone on the path can read and
  change it. Use `https://` for anything with a token or personal
  data; keep `http://` for local development servers.
- A legacy app (no `[permissions]`) can reach `localhost` and your
  local network like any program you run. Declaring `net` is what
  limits that; the consent prompt shows the declared hosts.

The web playground has no network at all: the `http_*` built-ins
are a clear error there. See [playground.md](playground.md).
