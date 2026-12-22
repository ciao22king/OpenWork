// Built-in functions of the .ow language, kept in step with
// docs/language.md and the arity table in framework/src/parser.rs.
// Pure data: no vscode import, so tests can load it directly.

export interface Builtin {
  name: string;
  signature: string;
  detail: string;
  category: string;
}

function b(name: string, signature: string, detail: string, category: string): Builtin {
  return { name, signature, detail, category };
}

export const BUILTINS: Builtin[] = [
  // Text
  b("str", "str(value)", "The value as text.", "Text"),
  b("num", "num(text)", "The text as a number; an error if it is not a number.", "Text"),
  b("upper", "upper(text)", "Text in upper case.", "Text"),
  b("lower", "lower(text)", "Text in lower case.", "Text"),
  b("trim", "trim(text)", "Text without leading and trailing spaces.", "Text"),
  b("len", "len(value)", "Characters of a text, elements of a list, or entries of a map.", "Text"),
  b("contains", "contains(container, part)", "True if the text, list, or map contains the part, value, or key.", "Text"),
  b("starts", "starts(text, prefix)", "True if the text starts with the prefix.", "Text"),
  b("ends", "ends(text, suffix)", "True if the text ends with the suffix.", "Text"),
  b("replace", "replace(text, from, to)", "Text with every occurrence of `from` changed to `to`.", "Text"),
  b("split", "split(text, separator?)", "List of parts; without a separator it splits on whitespace.", "Text"),
  b("join", "join(list, separator)", "Text built by joining the elements with the separator.", "Text"),
  b("index", "index(container, part)", "Position of the part or value, or -1 when absent.", "Text"),
  b("repeat", "repeat(text, count)", "The text repeated count times.", "Text"),
  b("sub", "sub(text, start, length)", "Length characters of the text from start.", "Text"),
  // Lists
  b("append", "append(list, value)", "A new list with the value at the end.", "Lists"),
  b("sort", "sort(list)", "A new list in ascending order (all numbers or all texts, stable).", "Lists"),
  b("reverse", "reverse(list)", "A new list in reverse order.", "Lists"),
  // Maps
  b("put", "put(map, key, value)", "A new map with key set to value; the original is unchanged.", "Maps"),
  b("remove", "remove(map, key)", "A new map without key (unchanged if the key is absent).", "Maps"),
  b("keys", "keys(map)", "List of keys, in insertion order.", "Maps"),
  b("values", "values(map)", "List of values, in insertion order.", "Maps"),
  b("has", "has(map, key)", "True if the map has the key.", "Maps"),
  b("merge", "merge(a, b)", "A new map with both; on a shared key, b wins.", "Maps"),
  // JSON
  b("json_parse", "json_parse(text)", "The value the JSON describes: objects become maps, arrays become lists.", "JSON"),
  b("json_stringify", "json_stringify(value, pretty?)", "JSON text; pretty indents with two spaces.", "JSON"),
  // CSV
  b("csv_parse", "csv_parse(text, options?)", "Rows of a CSV text as lists of texts; options: delimiter (one character), headers (true returns maps).", "CSV"),
  b("csv_stringify", "csv_stringify(rows, options?)", "CSV text from a list of lists or a list of maps (first map keys become the header). Option: delimiter.", "CSV"),
  // Numbers
  b("abs", "abs(number)", "Absolute value.", "Numbers"),
  b("sqrt", "sqrt(number)", "Square root; an error for a negative number.", "Numbers"),
  b("pow", "pow(base, exponent)", "Base raised to the exponent.", "Numbers"),
  b("clamp", "clamp(value, min, max)", "Value limited to the range.", "Numbers"),
  b("min", "min(a, b)", "The smaller of the two numbers.", "Numbers"),
  b("max", "max(a, b)", "The larger of the two numbers.", "Numbers"),
  b("gcd", "gcd(a, b)", "Greatest common divisor.", "Numbers"),
  b("lcm", "lcm(a, b)", "Least common multiple.", "Numbers"),
  b("random", "random()", "A number from 0 (included) to 1 (excluded). Not cryptographic.", "Numbers"),
  b("random_int", "random_int(min, max)", "A whole number from min to max, both included. Not cryptographic.", "Numbers"),
  // Dates and times (UTC)
  b("now", "now()", "Current Unix epoch seconds.", "Dates"),
  b("format_date", "format_date(epoch)", "UTC date as YYYY-MM-DD.", "Dates"),
  b("format_time", "format_time(epoch)", "UTC time as HH:MM:SS.", "Dates"),
  // Testing
  b("assert", "assert(condition, message?)", "True, or an error when the condition is false. For `ow test`.", "Testing"),
  b("assert_eq", "assert_eq(expected, actual, message?)", "True, or an error showing expected and actual. For `ow test`.", "Testing"),
  b("assert_ne", "assert_ne(a, b, message?)", "True, or an error when the values are equal. For `ow test`.", "Testing"),
  b("assert_approx", "assert_approx(expected, actual, epsilon, message?)", "True when the difference is within epsilon. For `ow test`.", "Testing"),
  b("assert_snapshot", "assert_snapshot(name, text, message?)", "Compares text with the snapshot file next to the test. Only under `ow test`.", "Testing"),
  // Running
  b("arg", "arg(index) / arg(name)", "Positional argument by index, or declared [[args]] argument by name, typed.", "Running"),
  b("args", "args()", "Positional command-line arguments as a list of texts.", "Running"),
  b("data_dir", "data_dir()", "The app's own data folder (~/.openwork/data/<app>), created on first use.", "Running"),
  b("kv_get", "kv_get(key, default?)", "Value from the per-app key/value store, or the default.", "Running"),
  b("kv_set", "kv_set(key, value)", "Store a JSON value in the per-app key/value store.", "Running"),
  b("kv_delete", "kv_delete(key)", "Delete a key from the per-app store; true if it existed.", "Running"),
  b("kv_keys", "kv_keys(prefix?)", "Keys of the per-app store, optionally by prefix.", "Running"),
  b("db_query", "db_query(sql, params?)", "SQLite query on the app database; rows as a list of maps. Params bind ? or @name.", "Running"),
  b("db_exec", "db_exec(sql, params?)", "SQLite statements in one transaction; returns changes and last_insert_rowid.", "Running"),
  b("input", "input(prompt?)", "One line from standard input; the prompt goes to standard error.", "Running"),
  b("os", "os()", "The current operating system.", "Running"),
  b("home", "home()", "The user's home folder.", "Running"),
  b("sep", "sep()", "The system path separator.", "Running"),
  b("cwd", "cwd()", "The current working directory.", "Running"),
  b("env", "env(name)", "Value of the environment variable, or empty text.", "Running"),
  b("secret", "secret(name)", "Value of the app secret declared in [permissions] secrets, set with ow secret set.", "Running"),
  b("notify", "notify(title, body)", "Desktop notification; true if shown. Needs notify = true in [permissions] when the app declares them. Failure is false, never an error.", "Running"),
  b("open", "open(path)", "True if the system opened the file or folder.", "Running"),
  b("read", "read(path)", "File contents as text.", "Running"),
  b("asset_text", "asset_text(name)", "The named assets/ file as text, embedded in a compiled single-file app.", "Running"),
  b("asset_bytes", "asset_bytes(name)", "The named assets/ file as a list of byte numbers.", "Running"),
  b("assets", "assets()", "Sorted list of asset names available to this app.", "Running"),
  b("write", "write(path, text)", "Creates or replaces the file; returns bytes written.", "Running"),
  b("append_text", "append_text(path, text)", "Adds text to the end of the file; returns bytes written.", "Running"),
  // Network
  b("http_get", "http_get(url, options?)", "HTTP GET; returns {status, headers, body, url}. Options: headers, body, json, timeout_ms. Host must be declared in [permissions] net when the app declares permissions. Not available in the web playground.", "Network"),
  b("http_post", "http_post(url, body, options?)", "HTTP POST with a text body; returns {status, headers, body, url}. Options: headers, json, timeout_ms. Host must be declared in [permissions] net when the app declares permissions.", "Network"),
  b("http_request", "http_request(method, url, options?)", "HTTP request with any method; returns {status, headers, body, url}. Options: headers, body, json, timeout_ms. Redirects are followed and re-checked against [permissions] net.", "Network"),
];

export const KEYWORDS: { name: string; detail: string }[] = [
  { name: "let", detail: "Declare a variable in the current block." },
  { name: "set", detail: "Update an existing variable." },
  { name: "fn", detail: "Define a function; parameters may have default values." },
  { name: "return", detail: "Return a value from the function." },
  { name: "if", detail: "Run a block when the condition is true; `else` is optional." },
  { name: "else", detail: "The block that runs when the `if` condition is false." },
  { name: "while", detail: "Repeat a block while the condition is true." },
  { name: "for", detail: "Walk a range (`0..5`), a list, the characters of a text, or the keys of a map." },
  { name: "in", detail: "Part of `for name in values`." },
  { name: "break", detail: "Leave the innermost loop." },
  { name: "continue", detail: "Skip to the next loop iteration." },
  { name: "try", detail: "Run a block; a runtime error jumps to `catch`." },
  { name: "catch", detail: "`catch name` binds the error message as text." },
  { name: "import", detail: "`import \"lib/util.ow\" as util` brings in another .ow file under a name." },
  { name: "as", detail: "Name an import: `import \"lib/util.ow\" as util`." },
  { name: "print", detail: "Write a value to standard output." },
  { name: "and", detail: "Boolean and." },
  { name: "or", detail: "Boolean or." },
  { name: "not", detail: "Boolean not." },
  { name: "true", detail: "Boolean true." },
  { name: "false", detail: "Boolean false." },
  { name: "null", detail: "The absence of a value; it only equals itself." },
];

export function builtinByName(name: string): Builtin | undefined {
  return BUILTINS.find((entry) => entry.name === name);
}

/** Parameter names inside a signature, for completion snippets. */
export function signatureParams(signature: string): string[] {
  const open = signature.indexOf("(");
  const close = signature.lastIndexOf(")");
  if (open < 0 || close <= open + 1) {
    return [];
  }
  return signature
    .slice(open + 1, close)
    .split(",")
    .map((part) => part.trim().replace(/\?$/, ""))
    .filter((part) => part.length > 0);
}
