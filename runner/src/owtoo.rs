//! OWToO: translate a declared subset of 19 languages to `.ow` (roadmap
//! phase 5.5, staged releases: Python/JavaScript/Go first, then
//! Ruby/Lua/PHP, then Java/C#/TypeScript/Rust, then Perl, Kotlin, Swift,
//! Dart, C, C++, R, Elixir and Shell).
//!
//! Honesty rules: coverage is measured and reported overall and per
//! construct, every emitted line carries a source-map comment naming its
//! origin line (the JSON report carries the same mappings), unsupported
//! constructs are listed with line numbers and block the translation
//! unless `--allow-partial` is given, and nothing claims total
//! equivalence. The fallback for code outside the subset is rewriting the
//! listed lines or keeping the original program on its own toolchain; a
//! reviewed partial `.ow` can then run inside OWSAP quarantine
//! (`ow run --quarantine`), which accepts `.ow` files, not the original
//! source. The subset is line-oriented on purpose: one statement per line,
//! no objects, no exceptions, no async, no closures, no generics.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceLang {
    Python,
    JavaScript,
    Go,
    Ruby,
    Lua,
    Php,
    Java,
    CSharp,
    TypeScript,
    Rust,
    Perl,
    Kotlin,
    Swift,
    Dart,
    C,
    Cpp,
    R,
    Elixir,
    Shell,
}

impl SourceLang {
    pub(crate) fn from_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".py") {
            Some(Self::Python)
        } else if lower.ends_with(".js") || lower.ends_with(".mjs") {
            Some(Self::JavaScript)
        } else if lower.ends_with(".go") {
            Some(Self::Go)
        } else if lower.ends_with(".rb") {
            Some(Self::Ruby)
        } else if lower.ends_with(".lua") {
            Some(Self::Lua)
        } else if lower.ends_with(".php") {
            Some(Self::Php)
        } else if lower.ends_with(".java") {
            Some(Self::Java)
        } else if lower.ends_with(".cs") {
            Some(Self::CSharp)
        } else if lower.ends_with(".ts") || lower.ends_with(".mts") {
            Some(Self::TypeScript)
        } else if lower.ends_with(".rs") {
            Some(Self::Rust)
        } else if lower.ends_with(".pl") {
            Some(Self::Perl)
        } else if lower.ends_with(".kt") {
            Some(Self::Kotlin)
        } else if lower.ends_with(".swift") {
            Some(Self::Swift)
        } else if lower.ends_with(".dart") {
            Some(Self::Dart)
        } else if lower.ends_with(".cpp")
            || lower.ends_with(".cc")
            || lower.ends_with(".cxx")
            || lower.ends_with(".hpp")
        {
            Some(Self::Cpp)
        } else if lower.ends_with(".c") || lower.ends_with(".h") {
            Some(Self::C)
        } else if lower.ends_with(".ex") || lower.ends_with(".exs") {
            Some(Self::Elixir)
        } else if lower.ends_with(".sh") {
            Some(Self::Shell)
        } else if lower.ends_with(".r") {
            Some(Self::R)
        } else {
            None
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::JavaScript => "javascript",
            Self::Go => "go",
            Self::Ruby => "ruby",
            Self::Lua => "lua",
            Self::Php => "php",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::TypeScript => "typescript",
            Self::Rust => "rust",
            Self::Perl => "perl",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::Dart => "dart",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::R => "r",
            Self::Elixir => "elixir",
            Self::Shell => "shell",
        }
    }
    /// Brace-delimited languages (blocks end with `}`, not dedent/`end`).
    fn brace_blocks(self) -> bool {
        matches!(
            self,
            Self::JavaScript
                | Self::Go
                | Self::Php
                | Self::Java
                | Self::CSharp
                | Self::TypeScript
                | Self::Rust
                | Self::Perl
                | Self::Kotlin
                | Self::Swift
                | Self::Dart
                | Self::C
                | Self::Cpp
                | Self::R
        )
    }
}

/// One source-map entry: an emitted `.ow` line and where it came from.
/// `output_line` is 1-based and counts the two header comment lines, so it
/// matches the file `ow translate -o` writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mapping {
    pub source_line: usize,
    pub output_line: usize,
    pub construct: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ConstructStat {
    pub total: usize,
    pub translated: usize,
}

impl ConstructStat {
    pub(crate) fn coverage_percent(&self) -> f64 {
        if self.total == 0 {
            return 100.0;
        }
        (self.translated as f64) * 100.0 / (self.total as f64)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    /// Non-blank, non-comment source lines, excluding scaffolding
    /// (package/using lines, class wrappers, entry-point signatures),
    /// which is counted separately in `scaffolding_lines` and in the
    /// per-construct stats so it cannot inflate the headline coverage.
    pub total_lines: usize,
    pub translated_lines: usize,
    pub scaffolding_lines: usize,
    /// (source line, construct label) for every blocking line.
    pub unsupported: Vec<(usize, String)>,
    pub mappings: Vec<Mapping>,
    pub constructs: BTreeMap<String, ConstructStat>,
}

impl Report {
    pub(crate) fn coverage_percent(&self) -> f64 {
        if self.total_lines == 0 {
            return 100.0;
        }
        (self.translated_lines as f64) * 100.0 / (self.total_lines as f64)
    }

    /// `counted` is false for scaffolding and for synthetic block closes
    /// (Python dedent, end of file): they appear in the per-construct
    /// stats and the source map, but they are not source lines and must
    /// not move the headline coverage.
    fn record(&mut self, construct: &str, translated: bool, counted: bool) {
        let stat = self.constructs.entry(construct.to_owned()).or_default();
        stat.total += 1;
        if translated {
            stat.translated += 1;
        }
        if construct == "scaffolding" {
            self.scaffolding_lines += 1;
        } else if counted {
            self.total_lines += 1;
            if translated {
                self.translated_lines += 1;
            }
        }
    }

    pub(crate) fn to_json(&self, lang: SourceLang) -> String {
        let unsupported: Vec<String> = self
            .unsupported
            .iter()
            .map(|(line, what)| {
                format!(
                    "{{\"line\":{line},\"construct\":\"{}\"}}",
                    json_escape(what)
                )
            })
            .collect();
        let mappings: Vec<String> = self
            .mappings
            .iter()
            .map(|m| {
                format!(
                    "{{\"source_line\":{},\"output_line\":{},\"construct\":\"{}\"}}",
                    m.source_line,
                    m.output_line,
                    json_escape(&m.construct)
                )
            })
            .collect();
        let constructs: Vec<String> = self
            .constructs
            .iter()
            .map(|(name, stat)| {
                format!(
                    "\"{}\":{{\"total\":{},\"translated\":{},\"coverage_percent\":{:.1}}}",
                    json_escape(name),
                    stat.total,
                    stat.translated,
                    stat.coverage_percent()
                )
            })
            .collect();
        format!(
            "{{\"language\":\"{}\",\"total_lines\":{},\"translated_lines\":{},\"scaffolding_lines\":{},\"coverage_percent\":{:.1},\"constructs\":{{{}}},\"unsupported\":[{}],\"mappings\":[{}],\"fallback\":\"rewrite the listed lines, pass --allow-partial and review the result, or keep the original on its own toolchain; a reviewed .ow can run inside OWSAP quarantine (ow run --quarantine), which accepts .ow files only\"}}",
            lang.name(),
            self.total_lines,
            self.translated_lines,
            self.scaffolding_lines,
            self.coverage_percent(),
            constructs.join(","),
            unsupported.join(","),
            mappings.join(",")
        )
    }
}

fn json_escape(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Unsupported constructs per language: (needle, construct label). Needles
/// are matched on the line with string literals blanked out, on word
/// boundaries where the needle starts with a letter, so `print "class act"`
/// or a variable named `renew` does not block. Scaffolding, wrapper and
/// signature lines are classified before this scan and validate themselves.
fn unsupported_needles(lang: SourceLang) -> &'static [(&'static str, &'static str)] {
    use SourceLang::*;
    match lang {
        Python => &[
            ("import ", "import"),
            ("from ", "import"),
            ("class ", "class"),
            ("async ", "async"),
            ("await ", "async"),
            ("yield", "generator"),
            ("lambda", "closure"),
            ("try:", "exception"),
            ("except", "exception"),
            ("finally", "exception"),
            ("raise ", "exception"),
            ("with ", "context manager"),
            ("match ", "match"),
            ("global ", "global statement"),
            ("nonlocal ", "nonlocal statement"),
            ("self.", "object member"),
            ("del ", "del statement"),
            ("assert ", "assert statement"),
            ("@", "decorator"),
            ("\"\"\"", "docstring"),
        ],
        JavaScript | TypeScript => &[
            ("import ", "import"),
            ("export ", "module export"),
            ("require(", "import"),
            ("class ", "class"),
            ("async ", "async"),
            ("await ", "async"),
            ("yield", "generator"),
            ("=>", "closure"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("finally", "exception"),
            ("throw ", "exception"),
            ("switch", "switch"),
            ("new ", "object creation (new)"),
            ("this.", "object member"),
            ("?.", "optional chaining"),
            ("??", "nullish coalescing"),
            ("...", "spread/rest"),
            ("interface ", "interface"),
            ("enum ", "enum"),
            ("implements ", "interface"),
            ("extends ", "inheritance"),
            ("namespace ", "namespace"),
            ("declare ", "ambient declaration"),
            ("abstract ", "abstract class"),
            ("instanceof ", "instanceof"),
            ("typeof ", "typeof"),
            ("delete ", "delete operator"),
            ("void ", "void operator"),
        ],
        Go => &[
            ("import ", "import"),
            ("goroutine", "goroutine"),
            ("go func", "goroutine"),
            ("chan ", "channel"),
            ("defer ", "defer"),
            ("select ", "select"),
            ("switch", "switch"),
            ("struct ", "struct"),
            ("interface ", "interface"),
            ("type ", "type declaration"),
            ("map[", "map type"),
            ("make(", "make builtin"),
            ("panic(", "panic"),
            ("recover(", "recover"),
            ("fallthrough", "fallthrough"),
            ("goto ", "goto"),
        ],
        Ruby => &[
            ("require", "import"),
            ("class ", "class"),
            ("module ", "module"),
            ("begin", "exception"),
            ("rescue", "exception"),
            ("ensure", "exception"),
            ("raise ", "exception"),
            ("lambda", "closure"),
            ("proc ", "closure"),
            ("yield", "block yield"),
            ("@", "instance variable"),
            ("@@", "class variable"),
            ("attr_", "attribute macro"),
            ("case ", "case"),
            ("unless ", "unless"),
            ("until ", "until loop"),
            ("loop do", "loop do"),
            ("::", "constant path"),
        ],
        Lua => &[
            ("require", "import"),
            ("function(", "closure"),
            ("pcall", "exception"),
            ("error(", "exception"),
            ("goto ", "goto"),
            ("::", "label"),
            ("...", "varargs"),
            ("metatable", "metatable"),
            ("pairs(", "pairs iteration"),
            ("ipairs(", "ipairs iteration"),
            ("repeat", "repeat loop"),
            ("until ", "repeat loop"),
            ("~=", "not-equal operator (use !=)"),
            ("..", "string concatenation operator (use +)"),
        ],
        Php => &[
            ("require", "import"),
            ("include", "import"),
            ("class ", "class"),
            ("namespace ", "namespace"),
            ("use ", "import"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("throw ", "exception"),
            ("switch", "switch"),
            ("new ", "object creation (new)"),
            ("$this", "object member"),
            ("=>", "array/closure arrow"),
            ("function(", "closure"),
            ("global ", "global statement"),
            ("::", "static member"),
            ("->", "object member"),
        ],
        Java => &[
            ("import ", "import"),
            ("interface ", "interface"),
            ("enum ", "enum"),
            ("extends ", "inheritance"),
            ("implements ", "interface"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("finally", "exception"),
            ("throw ", "exception"),
            ("throws ", "exception"),
            ("switch", "switch"),
            ("new ", "object creation (new)"),
            ("this.", "object member"),
            ("super.", "object member"),
            ("instanceof ", "instanceof"),
            ("synchronized", "synchronized"),
            ("volatile ", "volatile field"),
            ("abstract ", "abstract class"),
            ("->", "lambda"),
            ("::", "method reference"),
            ("List<", "generics"),
            ("Map<", "generics"),
            ("Set<", "generics"),
            ("ArrayList", "collection class"),
            ("HashMap", "collection class"),
            ("StringBuilder", "StringBuilder"),
            ("printf", "formatted print"),
            ("@Override", "annotation"),
            ("@Deprecated", "annotation"),
        ],
        CSharp => &[
            ("using ", "import"),
            ("interface ", "interface"),
            ("enum ", "enum"),
            ("struct ", "struct"),
            ("record ", "record"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("finally", "exception"),
            ("throw ", "exception"),
            ("switch", "switch"),
            ("new ", "object creation (new)"),
            ("this.", "object member"),
            ("base.", "object member"),
            ("async ", "async"),
            ("await ", "async"),
            ("=>", "lambda"),
            ("?.", "null-conditional"),
            ("??", "null coalescing"),
            ("delegate ", "delegate"),
            ("event ", "event"),
            ("lock ", "lock"),
            ("lock(", "lock"),
            ("unsafe", "unsafe code"),
            ("List<", "generics"),
            ("Dictionary<", "generics"),
            ("HashSet<", "generics"),
            ("IEnumerable", "generics"),
            ("var (", "tuple deconstruction"),
            ("is ", "pattern matching"),
            ("nameof", "nameof"),
            ("sizeof", "sizeof"),
        ],
        Rust => &[
            ("use ", "import"),
            ("struct ", "struct"),
            ("enum ", "enum"),
            ("impl ", "impl block"),
            ("trait ", "trait"),
            ("match ", "match"),
            ("async ", "async"),
            ("await", "async"),
            ("move |", "closure"),
            ("Box<", "generics"),
            ("Vec<", "generics"),
            ("Option<", "generics"),
            ("Result<", "generics"),
            ("HashMap", "collection type"),
            ("Some(", "Option value"),
            ("Ok(", "Result value"),
            ("Err(", "Result value"),
            ("panic!", "panic macro"),
            ("todo!", "todo macro"),
            ("unimplemented!", "unimplemented macro"),
            ("format!", "format macro"),
            ("vec!", "vec macro"),
            ("unsafe", "unsafe code"),
            ("dyn ", "trait object"),
            ("where ", "where clause"),
            ("loop {", "loop block"),
            ("loop{", "loop block"),
            ("'static", "lifetime"),
            ("&mut", "mutable reference"),
            ("::", "path"),
            ("?", "error propagation (?)"),
        ],
        Perl => &[
            ("use ", "import"),
            ("require", "import"),
            ("package ", "package"),
            ("bless", "object (bless)"),
            ("->", "method call"),
            ("=~", "regex match"),
            ("!~", "regex match"),
            ("eval", "eval"),
            ("die ", "exception (die)"),
            ("map {", "map block"),
            ("grep {", "grep block"),
            ("qw(", "qw list"),
            ("@_", "argument unpacking (use a signature)"),
            ("$_", "default variable $_"),
            ("<<", "heredoc/shift"),
            ("given ", "given/when"),
            ("state ", "state variable"),
            ("our ", "package variable"),
            ("goto ", "goto"),
            ("wantarray", "context sensitivity"),
            ("open(", "file open"),
            ("split(", "split"),
            ("join(", "join"),
            ("push(", "push"),
            ("pop(", "pop"),
            ("shift(", "shift"),
            ("unshift(", "unshift"),
            ("keys(", "keys"),
            ("values(", "values"),
            ("sort(", "sort"),
            ("reverse(", "reverse"),
            ("chomp", "chomp"),
            ("uc(", "uc"),
            ("lc(", "lc"),
            ("qr/", "regex"),
        ],
        Kotlin => &[
            ("import ", "import"),
            ("class ", "class"),
            ("object ", "object"),
            ("interface ", "interface"),
            ("when ", "when"),
            ("when(", "when"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("throw ", "exception"),
            ("suspend ", "async (suspend)"),
            ("companion", "companion object"),
            ("data ", "data class"),
            ("sealed ", "sealed class"),
            ("enum ", "enum"),
            ("?.", "safe call"),
            ("?:", "elvis operator"),
            ("::", "callable reference"),
            ("->", "lambda"),
            ("is ", "type check (is)"),
            ("vararg", "vararg"),
            ("lateinit", "lateinit"),
            ("mutableListOf", "mutable list"),
            ("setOf(", "set"),
            ("mapOf(", "map"),
            ("@", "annotation"),
            ("\"\"\"", "raw string"),
            ("readLine", "input (readLine)"),
            ("TODO(", "TODO"),
            ("listOf<", "generic list"),
            ("arrayOf<", "generic array"),
            (" by ", "delegate"),
        ],
        Swift => &[
            ("import ", "import"),
            ("class ", "class"),
            ("struct ", "struct"),
            ("enum ", "enum"),
            ("protocol ", "protocol"),
            ("extension ", "extension"),
            ("guard ", "guard"),
            ("switch", "switch"),
            ("try ", "exception"),
            ("try?", "exception"),
            ("try!", "exception"),
            ("throws", "exception"),
            ("defer ", "defer"),
            ("@main", "@main entry point"),
            ("@", "attribute"),
            ("?.", "optional chaining"),
            ("??", "nil coalescing"),
            ("inout ", "inout parameter"),
            ("async ", "async"),
            ("await ", "async"),
            ("typealias ", "typealias"),
            ("associatedtype", "associated type"),
            ("where ", "where clause"),
            ("as?", "conditional cast"),
            ("as!", "forced cast"),
            ("\"\"\"", "multi-line string"),
            ("readLine", "input (readLine)"),
            ("fatalError", "fatalError"),
            ("assert(", "assert"),
            ("Array<", "generics"),
            ("Dictionary<", "generics"),
            ("Set<", "generics"),
        ],
        Dart => &[
            ("import ", "import"),
            ("class ", "class"),
            ("mixin ", "mixin"),
            ("extension ", "extension"),
            ("enum ", "enum"),
            ("async", "async"),
            ("await ", "async"),
            ("Future<", "async (Future)"),
            ("=>", "arrow function"),
            ("?.", "null-aware access"),
            ("??", "null coalescing"),
            ("late ", "late variable"),
            ("required ", "required named parameter"),
            ("typedef ", "typedef"),
            ("abstract ", "abstract class"),
            ("implements ", "interface"),
            ("extends ", "inheritance"),
            ("...", "spread"),
            ("yield", "generator"),
            ("@override", "annotation"),
            ("~", "integer division/bitwise not (~)"),
            ("stdin", "input (stdin)"),
            ("exit(", "exit"),
        ],
        C => &[
            ("struct ", "struct"),
            ("union ", "union"),
            ("enum ", "enum"),
            ("typedef ", "typedef"),
            ("goto ", "goto"),
            ("switch", "switch"),
            ("sizeof", "sizeof"),
            ("malloc(", "heap allocation (malloc)"),
            ("calloc(", "heap allocation (calloc)"),
            ("free(", "free"),
            ("->", "pointer member"),
            ("extern ", "extern declaration"),
            ("volatile ", "volatile"),
            ("restrict ", "restrict pointer"),
            ("_Generic", "_Generic"),
            ("exit(", "exit"),
            ("system(", "system"),
            ("scanf", "input (scanf)"),
            ("fopen", "file open (fopen)"),
            ("strcpy", "strcpy"),
            ("strcat", "strcat"),
            ("sprintf", "sprintf"),
            ("getchar", "input (getchar)"),
        ],
        Cpp => &[
            ("class ", "class"),
            ("namespace ", "namespace"),
            ("template", "template"),
            ("virtual ", "virtual method"),
            ("public:", "access specifier"),
            ("private:", "access specifier"),
            ("protected:", "access specifier"),
            ("new ", "object creation (new)"),
            ("delete ", "delete"),
            ("try ", "exception"),
            ("try{", "exception"),
            ("catch", "exception"),
            ("throw ", "exception"),
            ("constexpr", "constexpr"),
            ("std::vector", "std::vector"),
            ("std::map", "std::map"),
            ("std::unique_ptr", "smart pointer"),
            ("std::shared_ptr", "smart pointer"),
            ("->", "pointer member"),
            ("struct ", "struct"),
            ("enum ", "enum"),
            ("typedef ", "typedef"),
            ("goto ", "goto"),
            ("switch", "switch"),
            ("sizeof", "sizeof"),
            ("auto&", "reference"),
            ("const&", "reference"),
            ("exit(", "exit"),
            ("system(", "system"),
            ("scanf", "input (scanf)"),
            ("fopen", "file open (fopen)"),
            ("sprintf", "sprintf"),
            ("std::getline", "input (std::getline)"),
        ],
        R => &[
            ("library(", "import (library)"),
            ("require(", "import (require)"),
            ("%>%", "pipe"),
            ("%|>", "pipe"),
            ("data.frame", "data frame"),
            ("list(", "list"),
            ("matrix(", "matrix"),
            ("lapply", "apply family (closure)"),
            ("sapply", "apply family (closure)"),
            ("apply(", "apply family (closure)"),
            ("~", "formula"),
            ("$", "member access ($)"),
            ("[[", "double-bracket indexing"),
            ("::", "package path"),
            ("NA", "NA value"),
            ("message(", "message (stderr)"),
            ("stop(", "exception (stop)"),
            ("tryCatch", "exception"),
            ("environment", "environment"),
            ("readLines", "input (readLines)"),
            ("scan(", "input (scan)"),
            ("setwd", "setwd"),
            ("source(", "source"),
            ("install.packages", "install.packages"),
        ],
        Elixir => &[
            ("alias ", "alias"),
            ("import ", "import"),
            ("require ", "require"),
            ("use ", "use (macro)"),
            ("case ", "case"),
            ("cond ", "cond"),
            ("cond do", "cond"),
            ("with ", "with"),
            ("try ", "exception"),
            ("try do", "exception"),
            ("rescue", "exception"),
            ("raise ", "exception"),
            ("spawn", "process (spawn)"),
            ("receive", "process (receive)"),
            ("|>", "pipe"),
            ("%{", "map"),
            ("defprotocol", "protocol"),
            ("defimpl", "protocol implementation"),
            ("defmacro", "macro"),
            ("@", "module attribute"),
            ("Enum.", "Enum module"),
            ("String.", "String module"),
            ("List.", "List module"),
            ("Map.", "Map module"),
            ("Kernel.", "Kernel module"),
            ("fn ", "anonymous function (closure)"),
            ("when ", "guard"),
            ("while", "while (Elixir has no while; use recursion)"),
            ("System.", "System module"),
            ("Process.", "Process module"),
            ("GenServer", "GenServer"),
            ("Mix.", "Mix module"),
        ],
        Shell => &[
            ("case ", "case"),
            ("select ", "select"),
            ("until ", "until loop"),
            ("eval ", "eval"),
            ("exec ", "exec"),
            ("trap ", "trap"),
            ("source ", "source"),
            ("export ", "export"),
            ("readonly ", "readonly"),
            ("declare ", "declare"),
            ("typeset ", "typeset"),
            ("shift", "shift"),
            ("getopts", "getopts"),
            ("read ", "read (input)"),
            ("$(", "command substitution"),
            ("`", "command substitution (backticks)"),
            (" | ", "pipe"),
            (">>", "redirection"),
            ("2>", "redirection"),
            ("<<", "heredoc/shift"),
            ("$@", "argument list $@"),
            ("$*", "argument list $*"),
            ("$#", "argument count $#"),
            ("$?", "exit status $?"),
            ("$$", "process id $$"),
        ],
    }
}

fn contains_needle(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let at = start + pos;
        let before_ok = if needle.chars().next().is_some_and(|c| c.is_alphanumeric()) {
            at == 0
                || !haystack[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
        } else {
            true
        };
        let after = at + needle.len();
        // A needle ending in a space or punctuation already carries its
        // boundary; only a needle ending in a letter needs one after it.
        let after_ok = if needle
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric())
        {
            after >= haystack.len()
                || !haystack[after..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
        } else {
            true
        };
        if before_ok && after_ok {
            return true;
        }
        start = at + 1;
        if start >= haystack.len() {
            break;
        }
    }
    false
}

/// Blank out string/char literal contents so keyword scans, balance checks
/// and statement splitting never see inside a literal. Quotes are kept.
fn strip_strings(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' || ch == '\'' || ch == '`' {
            out.push(ch);
            let mut escaped = false;
            for inner in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == ch {
                    out.push(ch);
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Remove a trailing line comment (`#`, `//` or Lua `--`, per language)
/// that sits outside string literals.
fn strip_line_comment(lang: SourceLang, line: &str) -> &str {
    let markers: &[&str] = match lang {
        SourceLang::Python
        | SourceLang::Ruby
        | SourceLang::Perl
        | SourceLang::R
        | SourceLang::Elixir
        | SourceLang::Shell => &["#"],
        SourceLang::Php => &["//", "#"],
        SourceLang::Lua => &["--"],
        _ => &["//"],
    };
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 1;
                } else if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' || b == b'`' {
                    quote = Some(b);
                } else if markers.iter().any(|m| line[i..].starts_with(m)) {
                    // Lua `--` also starts a long comment; a `-` operator
                    // never doubles outside a comment in the subset.
                    return line[..i].trim_end();
                }
            }
        }
        i += 1;
    }
    line
}

fn is_ident(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !text.chars().next().unwrap_or('0').is_ascii_digit()
}

/// Split on `sep` occurrences that sit outside strings and brackets.
fn split_top_level(text: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut current = String::new();
    for ch in text.chars() {
        match quote {
            Some(q) => {
                current.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' | '`' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                '(' | '[' | '{' => {
                    depth += 1;
                    current.push(ch);
                }
                ')' | ']' | '}' => {
                    depth -= 1;
                    current.push(ch);
                }
                c if c == sep && depth == 0 => {
                    parts.push(current.trim().to_owned());
                    current = String::new();
                }
                c => current.push(c),
            },
        }
    }
    parts.push(current.trim().to_owned());
    parts
}

fn replace_word(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(pos) = rest.find(from) {
        let before_ok = pos == 0
            || !rest[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let after = pos + from.len();
        let after_ok = after >= rest.len()
            || !rest[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        out.push_str(&rest[..pos]);
        if before_ok && after_ok {
            out.push_str(to);
        } else {
            out.push_str(from);
        }
        rest = &rest[after..];
    }
    out.push_str(rest);
    out
}

/// Convert a single-quoted literal to `.ow` double quotes (`.ow` has no
/// single-quoted strings). Returns None on an unmatched quote (e.g. a Rust
/// lifetime in expression position) or a literal containing `"`.
fn convert_single_quotes(expr: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = expr.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' || ch == '`' {
            out.push(ch);
            let mut escaped = false;
            for inner in chars.by_ref() {
                out.push(inner);
                if escaped {
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == ch {
                    break;
                }
            }
        } else if ch == '\'' {
            let mut literal = String::new();
            let mut closed = false;
            let mut escaped = false;
            for inner in chars.by_ref() {
                if escaped {
                    literal.push('\\');
                    literal.push(inner);
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == '\'' {
                    closed = true;
                    break;
                } else if inner == '"' {
                    return None;
                } else {
                    literal.push(inner);
                }
            }
            if !closed {
                return None;
            }
            out.push('"');
            out.push_str(&literal.replace("${", "\\${"));
            out.push('"');
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// C# interpolated string `$"hi {name}"` and JS/TS template literal
/// `` `hi ${name}` `` become `.ow` `"hi ${name}"`. Format specifiers
/// (`{x:0.00}`, `{x,5}`) are outside the subset.
fn convert_interpolated(lang: SourceLang, expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    if lang == SourceLang::CSharp {
        if let Some(rest) = trimmed.strip_prefix("$\"") {
            let inner = rest.strip_suffix('"')?;
            let mut out = String::from("\"");
            let mut chars = inner.chars().peekable();
            while let Some(ch) = chars.next() {
                match ch {
                    '{' if chars.peek() == Some(&'{') => {
                        chars.next();
                        out.push('{');
                    }
                    '{' => {
                        let mut name = String::new();
                        let mut closed = false;
                        for inner_ch in chars.by_ref() {
                            if inner_ch == '}' {
                                closed = true;
                                break;
                            }
                            name.push(inner_ch);
                        }
                        let name = name.trim();
                        if !closed || name.contains(':') || name.contains(',') || name.is_empty() {
                            return None;
                        }
                        out.push_str("${");
                        out.push_str(name);
                        out.push('}');
                    }
                    '}' if chars.peek() == Some(&'}') => {
                        chars.next();
                        out.push('}');
                    }
                    '"' => return None,
                    c => out.push(c),
                }
            }
            out.push('"');
            return Some(out);
        }
    }
    if matches!(lang, SourceLang::JavaScript | SourceLang::TypeScript)
        && trimmed.starts_with('`')
        && trimmed.ends_with('`')
        && trimmed.len() >= 2
    {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner.contains('"') || inner.contains('`') {
            return None;
        }
        return Some(format!("\"{inner}\""));
    }
    Some(expr.to_owned())
}

/// Rewrite `xs.length` / `xs.Length` / `xs.len()` to `len(xs)` and
/// `x.toString()` / `x.to_string()` to `str(x)` for plain identifiers.
fn convert_member_builtins(expr: &str) -> String {
    let mut out = expr.to_owned();
    for (suffix, func) in [
        (".length", "len"),
        (".Length", "len"),
        (".len()", "len"),
        (".toString()", "str"),
        (".to_string()", "str"),
        (".count()", "len"),
        (".size()", "len"),
        (".size", "len"),
        (".count", "len"),
    ] {
        while let Some(pos) = out.find(suffix) {
            let mut start = pos;
            while start > 0 {
                let prev = out[..start].chars().next_back().unwrap_or(' ');
                if prev.is_alphanumeric() || prev == '_' {
                    start -= prev.len_utf8();
                } else {
                    break;
                }
            }
            if start == pos {
                break;
            }
            let receiver = out[start..pos].to_owned();
            out = format!(
                "{}{func}({receiver}){}",
                &out[..start],
                &out[pos + suffix.len()..]
            );
        }
    }
    out
}

/// Strip numeric literal suffixes (`5L`, `5i32`, `5usize`, `1.5f`).
fn strip_numeric_suffixes(expr: &str) -> String {
    const SUFFIXES: &[&str] = &[
        "usize", "isize", "i128", "u128", "i64", "u64", "i32", "u32", "i16", "u16", "i8", "u8",
        "f64", "f32", "L", "l", "f", "m", "u",
    ];
    let mut out = String::new();
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        match quote {
            Some(q) => {
                out.push(ch);
                if ch == q {
                    quote = None;
                }
                i += 1;
            }
            None if ch == '"' => {
                quote = Some(ch);
                out.push(ch);
                i += 1;
            }
            None if ch.is_ascii_digit() => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_digit()
                        || chars[i] == '.'
                        || ((chars[i] == '_' || chars[i] == '\'')
                            && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())))
                {
                    // Stop a range `0..5` from eating both dots as a float.
                    if chars[i] == '.' && chars.get(i + 1) == Some(&'.') {
                        break;
                    }
                    i += 1;
                }
                out.extend(chars[start..i].iter().filter(|c| **c != '_' && **c != '\''));
                let rest: String = chars[i..].iter().collect();
                if let Some(suffix) = SUFFIXES.iter().find(|s| {
                    rest.starts_with(**s)
                        && !rest[s.len()..]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphanumeric() || c == '_')
                }) {
                    i += suffix.len();
                }
            }
            None => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// Apply `f` to the parts of `expr` that sit outside string literals;
/// literals pass through untouched (so `"a && b"` is never rewritten).
fn map_outside_strings(expr: &str, mut f: impl FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut segment = String::new();
    let mut chars = expr.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' || ch == '\'' || ch == '`' {
            out.push_str(&f(&segment));
            segment.clear();
            out.push(ch);
            let mut escaped = false;
            for inner in chars.by_ref() {
                out.push(inner);
                if escaped {
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == ch {
                    break;
                }
            }
        } else {
            segment.push(ch);
        }
    }
    out.push_str(&f(&segment));
    out
}

fn replace_outside(expr: &str, from: &str, to: &str) -> String {
    map_outside_strings(expr, |segment| segment.replace(from, to))
}

/// Rewrite every `name(args)` call outside strings via `render`, which
/// receives the top-level argument texts. None blocks the expression.
fn replace_calls(
    expr: &str,
    name: &str,
    render: impl Fn(&[String]) -> Option<String>,
) -> Option<String> {
    let mut out = expr.to_owned();
    loop {
        let needle = format!("{name}(");
        let mut found = None;
        let mut start = 0;
        while let Some(pos) = out[start..].find(&needle) {
            let at = start + pos;
            let before_ok = at == 0
                || !out[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
            // Not inside a string literal: quotes before it balance out.
            let in_string = {
                let mut quote: Option<char> = None;
                for ch in out[..at].chars() {
                    match quote {
                        Some(q) => {
                            if ch == q {
                                quote = None;
                            }
                        }
                        None if ch == '"' || ch == '\'' => quote = Some(ch),
                        None => {}
                    }
                }
                quote.is_some()
            };
            if before_ok && !in_string {
                found = Some(at);
                break;
            }
            start = at + 1;
        }
        let Some(at) = found else { return Some(out) };
        let open = at + name.len();
        // Matching close paren, string-aware.
        let bytes: Vec<char> = out.chars().collect();
        let mut depth = 0i32;
        let mut quote: Option<char> = None;
        let mut close = None;
        for (i, ch) in bytes.iter().enumerate().skip(open) {
            match quote {
                Some(q) => {
                    if *ch == q && bytes.get(i.wrapping_sub(1)) != Some(&'\\') {
                        quote = None;
                    }
                }
                None => match ch {
                    '"' | '\'' | '`' => quote = Some(*ch),
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                },
            }
        }
        let close = close?;
        let inner: String = bytes[open + 1..close].iter().collect();
        let args = if inner.trim().is_empty() {
            Vec::new()
        } else {
            split_top_level(&inner, ',')
        };
        let rendered = render(&args)?;
        let head: String = bytes[..at].iter().collect();
        let tail: String = bytes[close + 1..].iter().collect();
        out = format!("{head}{rendered}{tail}");
    }
}

/// String interpolation in the new languages becomes `.ow` `${...}`:
/// Kotlin/Dart `$name` and `${expr}`, Swift `\(expr)`, Elixir
/// `#{expr}`, Perl/Shell/PHP `$name` and `${name}` inside double quotes
/// (Dart also inside single quotes). Interpolated expressions are
/// converted recursively, so a method call inside one still blocks.
fn convert_string_interpolation(
    lang: SourceLang,
    expr: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    use SourceLang::*;
    if !matches!(lang, Kotlin | Dart | Swift | Elixir | Perl | Shell | Php) {
        return Some(expr.to_owned());
    }
    let chars: Vec<char> = expr.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let interpolating = ch == '"' || (lang == Dart && ch == '\'');
        if lang == Elixir && ch == '\'' {
            return None; // Elixir '...' is a charlist, not a string
        }
        if !interpolating {
            // Copy a non-interpolating literal verbatim.
            if ch == '\'' || ch == '`' {
                out.push(ch);
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == ch && chars.get(i.wrapping_sub(1)) != Some(&'\\') {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        let quote = ch;
        out.push('"');
        i += 1;
        let mut closed = false;
        while i < chars.len() {
            let c = chars[i];
            if c == quote {
                out.push('"');
                i += 1;
                closed = true;
                break;
            }
            if c == '\\' {
                let next = chars.get(i + 1).copied();
                // Swift \(expr) interpolation.
                if lang == Swift && next == Some('(') {
                    let (inner, used) = take_balanced(&chars, i + 1)?;
                    let converted = convert_expr_with(lang, &inner, string_vars, module_name)?;
                    out.push_str(&format!("${{{converted}}}"));
                    i += used + 1;
                    continue;
                }
                match next {
                    // \$ and \# are literal dollars/hashes in the source.
                    Some('$') if matches!(lang, Kotlin | Dart | Perl | Shell | Php) => {
                        out.push('$');
                        i += 2;
                    }
                    Some('#') if lang == Elixir => {
                        out.push('#');
                        i += 2;
                    }
                    Some('"') if quote == '\'' => {
                        out.push('"');
                        i += 2;
                    }
                    _ => {
                        out.push(c);
                        if let Some(n) = next {
                            out.push(n);
                        }
                        i += 2;
                    }
                }
                continue;
            }
            if c == '"' && quote == '\'' {
                return None;
            }
            // Elixir #{expr}
            if lang == Elixir && c == '#' && chars.get(i + 1) == Some(&'{') {
                let (inner, used) = take_balanced(&chars, i + 1)?;
                let converted = convert_expr_with(lang, &inner, string_vars, module_name)?;
                out.push_str(&format!("${{{converted}}}"));
                i += used + 1;
                continue;
            }
            // $name / ${expr} (Kotlin, Dart, Perl, Shell, PHP)
            if c == '$' && matches!(lang, Kotlin | Dart | Perl | Shell | Php) {
                match chars.get(i + 1) {
                    Some('{') => {
                        let (inner, used) = take_balanced(&chars, i + 1)?;
                        let converted =
                            convert_expr_with(lang, inner.trim(), string_vars, module_name)?;
                        out.push_str(&format!("${{{converted}}}"));
                        i += used + 1;
                        continue;
                    }
                    Some('(') if lang == Shell => {
                        // Arithmetic expansion "$((expr))" inside a string.
                        if chars.get(i + 2) == Some(&'(') {
                            let (inner, used) = take_balanced(&chars, i + 1)?;
                            let inner = inner
                                .trim()
                                .strip_prefix('(')
                                .and_then(|r| r.strip_suffix(')'))
                                .map(str::trim)
                                .unwrap_or(inner.trim());
                            let converted =
                                convert_expr_with(lang, inner, string_vars, module_name)?;
                            out.push_str(&format!("${{{converted}}}"));
                            i += used + 1;
                            continue;
                        }
                        return None; // command substitution
                    }
                    Some(n) if n.is_ascii_alphabetic() || *n == '_' => {
                        let mut j = i + 1;
                        while j < chars.len()
                            && (chars[j].is_ascii_alphanumeric() || chars[j] == '_')
                        {
                            j += 1;
                        }
                        if matches!(lang, Perl | Php) && chars.get(j) == Some(&'[') {
                            return None;
                        }
                        let name: String = chars[i + 1..j].iter().collect();
                        out.push_str(&format!("${{{name}}}"));
                        i = j;
                        continue;
                    }
                    _ => {
                        if matches!(lang, Perl | Shell) {
                            return None; // $$, $@, $1, ... are not subset values
                        }
                        out.push(c);
                        i += 1;
                        continue;
                    }
                }
            }
            out.push(c);
            i += 1;
        }
        if !closed {
            return None;
        }
    }
    Some(out)
}

/// chars[start] is '(' or '{'; returns (inner text, chars consumed from
/// start including both delimiters).
fn take_balanced(chars: &[char], start: usize) -> Option<(String, usize)> {
    let open = *chars.get(start)?;
    let close = match open {
        '(' => ')',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (offset, ch) in chars[start..].iter().enumerate() {
        match quote {
            Some(q) => {
                if *ch == q && chars.get(start + offset - 1) != Some(&'\\') {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(*ch),
                c if *c == open => depth += 1,
                c if *c == close => {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = chars[start + 1..start + offset].iter().collect();
                        return Some((inner, offset + 1));
                    }
                }
                _ => {}
            },
        }
    }
    None
}

/// Split on a top-level concatenation operator (Perl `.`, Elixir `<>`).
/// Returns None when the operator does not occur at the top level.
fn split_concat(expr: &str, op: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = expr.chars().collect();
    let op_chars: Vec<char> = op.chars().collect();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut current = String::new();
    let mut i = 0;
    let mut found = false;
    while i < chars.len() {
        let ch = chars[i];
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q && chars.get(i.wrapping_sub(1)) != Some(&'\\') {
                    quote = None;
                }
                i += 1;
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    current.push(ch);
                    i += 1;
                } else if matches!(ch, '(' | '[' | '{') {
                    depth += 1;
                    current.push(ch);
                    i += 1;
                } else if matches!(ch, ')' | ']' | '}') {
                    depth -= 1;
                    current.push(ch);
                    i += 1;
                } else if depth == 0
                    && chars[i..].starts_with(&op_chars)
                    // Perl: a dot between digits is a float, `..` a range.
                    && !(op == "."
                        && (chars.get(i.wrapping_sub(1)).is_some_and(|c| c.is_ascii_digit())
                            && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())
                            || chars.get(i + 1) == Some(&'.')
                            || chars.get(i.wrapping_sub(1)) == Some(&'.')))
                {
                    parts.push(current.trim().to_owned());
                    current = String::new();
                    found = true;
                    i += op_chars.len();
                } else {
                    current.push(ch);
                    i += 1;
                }
            }
        }
    }
    if !found {
        return None;
    }
    parts.push(current.trim().to_owned());
    Some(parts)
}

/// Per-language expression preprocessing for the nine new languages (and
/// PHP sigils): sigils, list constructors, 1-based R indexing, module
/// prefixes, concatenation operators that stringify. Runs after string
/// interpolation and single-quote conversion, before the generic pass.
fn convert_lang_expr(
    lang: SourceLang,
    expr: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    use SourceLang::*;
    let mut out = expr.to_owned();
    match lang {
        Perl | Php => {
            // Concatenation stringifies both sides in Perl.
            if lang == Perl {
                if let Some(parts) = split_concat(&out, ".") {
                    let mut rendered = Vec::new();
                    for part in &parts {
                        if split_top_level(part, '+').len() > 1
                            || split_top_level(part, '-').len() > 1
                        {
                            return None; // precedence would change meaning
                        }
                        let converted = convert_expr_with(lang, part, string_vars, module_name)?;
                        if converted.starts_with('"') || converted.starts_with("str(") {
                            rendered.push(converted);
                        } else {
                            rendered.push(format!("str({converted})"));
                        }
                    }
                    return Some(rendered.join(" + "));
                }
                out = replace_calls(&out, "length", |args| {
                    if args.len() == 1 {
                        let converted =
                            convert_expr_with(lang, &args[0], string_vars, module_name)?;
                        Some(format!("len({converted})"))
                    } else {
                        None
                    }
                })?;
                out = replace_calls(&out, "scalar", |args| {
                    let arg = args.first()?.trim();
                    let name = arg.strip_prefix('@')?;
                    if args.len() == 1 && is_ident(name) {
                        Some(format!("len({name})"))
                    } else {
                        None
                    }
                })?;
                // &name(args) is an old-style subroutine call.
                out = map_outside_strings(&out, |segment| {
                    let chars: Vec<char> = segment.chars().collect();
                    let mut fixed = String::new();
                    for (i, ch) in chars.iter().enumerate() {
                        if *ch == '&'
                            && chars
                                .get(i + 1)
                                .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
                            && chars.get(i.wrapping_sub(1)) != Some(&'&')
                        {
                            continue;
                        }
                        fixed.push(*ch);
                    }
                    fixed
                });
            }
            // Sigils: $name/@name -> name; %hash and $$/@_ block.
            let mut blocked = false;
            out = map_outside_strings(&out, |segment| {
                let chars: Vec<char> = segment.chars().collect();
                let mut fixed = String::new();
                let mut i = 0;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch == '%' || ch == '$' || ch == '@' {
                        match chars.get(i + 1) {
                            Some(n) if n.is_ascii_alphabetic() || *n == '_' => {
                                if ch == '%' {
                                    blocked = true;
                                }
                                i += 1; // drop the sigil, keep the name
                                continue;
                            }
                            // Modulo: `a % b` / `a %b` after a value.
                            _ if ch == '%'
                                && fixed.chars().next_back().is_some_and(|c| {
                                    c.is_alphanumeric() || c == ')' || c == ']' || c == ' '
                                })
                                && lang == Perl =>
                            {
                                fixed.push(ch);
                                i += 1;
                                continue;
                            }
                            _ => {
                                blocked = true;
                                fixed.push(ch);
                                i += 1;
                                continue;
                            }
                        }
                    }
                    fixed.push(ch);
                    i += 1;
                }
                fixed
            });
            if blocked {
                return None;
            }
            // Parenthesized list literal (1, 2, 3) -> [1, 2, 3].
            let trimmed = out.trim();
            if lang == Perl && trimmed.starts_with('(') && trimmed.ends_with(')') {
                let inner = &trimmed[1..trimmed.len() - 1];
                let items = split_top_level(inner, ',');
                if items.len() > 1 && items.iter().all(|item| !item.is_empty()) {
                    out = format!("[{}]", items.join(", "));
                }
            }
            if lang == Perl && strip_strings(&out).contains("..") {
                return None; // range/flip-flop outside a foreach header
            }
            // String comparison words.
            for (from, to) in [
                ("eq", "=="),
                ("ne", "!="),
                ("lt", "<"),
                ("gt", ">"),
                ("le", "<="),
                ("ge", ">="),
            ] {
                out = map_outside_strings(&out, |segment| replace_word(segment, from, to));
            }
            Some(out)
        }
        Kotlin => {
            for name in ["listOf", "arrayOf"] {
                out = replace_calls(&out, name, |args| Some(format!("[{}]", args.join(", "))))?;
            }
            out = replace_outside(&out, "maxOf(", "max(");
            out = replace_outside(&out, "minOf(", "min(");
            let bare = strip_strings(&out);
            if bare.contains(" and ") || bare.contains(" or ") || bare.contains(" xor ") {
                return None; // bitwise infix operators are outside the subset
            }
            Some(out)
        }
        Swift | Dart => Some(out),
        C => Some(out),
        Cpp => {
            out = replace_calls(&out, "std::to_string", |args| {
                if args.len() == 1 {
                    Some(format!("str({})", args[0]))
                } else {
                    None
                }
            })?;
            out = replace_calls(&out, "std::string", |args| {
                if args.len() == 1 {
                    Some(format!("str({})", args[0]))
                } else {
                    None
                }
            })?;
            for (from, to) in [
                ("std::max(", "max("),
                ("std::min(", "min("),
                ("std::abs(", "abs("),
                ("std::cout", "cout"),
            ] {
                out = replace_outside(&out, from, to);
            }
            Some(out)
        }
        R => {
            if strip_strings(&out).contains("%/%") {
                return None; // integer division is outside the subset
            }
            out = replace_outside(&out, "%%", "%");
            for name in ["paste0", "paste"] {
                let joiner = if name == "paste0" {
                    " + "
                } else {
                    " + \" \" + "
                };
                out = replace_calls(&out, name, |args| {
                    if args.is_empty() {
                        return None;
                    }
                    let mut args: Vec<String> = args.to_vec();
                    let mut joiner = joiner;
                    if let Some(position) = args
                        .iter()
                        .position(|a| a.trim().starts_with("sep") && a.contains('='))
                    {
                        let sep = args.remove(position);
                        let value = sep
                            .split_once('=')
                            .map(|(_, value)| value.trim())
                            .unwrap_or("");
                        joiner = match value {
                            "\"\"" => " + ",
                            "\" \"" => " + \" \" + ",
                            _ => return None,
                        };
                    }
                    let args = &args[..];
                    let mut pieces = Vec::new();
                    for arg in args {
                        let converted = convert_expr_with(lang, arg, string_vars, module_name)?;
                        if converted.starts_with('"') || converted.starts_with("str(") {
                            pieces.push(converted);
                        } else {
                            pieces.push(format!("str({converted})"));
                        }
                    }
                    Some(pieces.join(joiner))
                })?;
            }
            for name in ["length", "nchar"] {
                out = replace_calls(&out, name, |args| {
                    if args.len() == 1 {
                        let converted =
                            convert_expr_with(lang, &args[0], string_vars, module_name)?;
                        Some(format!("len({converted})"))
                    } else {
                        None
                    }
                })?;
            }
            out = replace_calls(&out, "c", |args| Some(format!("[{}]", args.join(", "))))?;
            // R indexing is 1-based: xs[i] -> xs[(i) - 1]. Negative
            // indices (exclusion) and slices block.
            let chars: Vec<char> = out.chars().collect();
            let mut fixed = String::new();
            let mut i = 0;
            let mut quote: Option<char> = None;
            while i < chars.len() {
                let ch = chars[i];
                match quote {
                    Some(q) => {
                        fixed.push(ch);
                        if ch == q && chars.get(i.wrapping_sub(1)) != Some(&'\\') {
                            quote = None;
                        }
                        i += 1;
                    }
                    None if ch == '"' => {
                        quote = Some(ch);
                        fixed.push(ch);
                        i += 1;
                    }
                    None if ch == '[' => {
                        let prev = fixed.chars().next_back();
                        let is_index = prev.is_some_and(|c| {
                            c.is_alphanumeric() || c == '_' || c == ')' || c == ']'
                        });
                        if !is_index {
                            fixed.push(ch);
                            i += 1;
                            continue;
                        }
                        if chars.get(i + 1) == Some(&'[') {
                            return None;
                        }
                        let (inner, used) = take_balanced_bracket(&chars, i)?;
                        let inner = inner.trim();
                        if inner.starts_with('-') || inner.contains(':') {
                            return None;
                        }
                        let converted = convert_expr_with(lang, inner, string_vars, module_name)?;
                        fixed.push_str(&format!("[({converted}) - 1]"));
                        i += used;
                    }
                    None => {
                        fixed.push(ch);
                        i += 1;
                    }
                }
            }
            out = fixed;
            if strip_strings(&out).contains(':') {
                return None; // range/slice outside a for header
            }
            // Vectorized logical operators on scalars.
            out = replace_outside(&out, " & ", " and ");
            out = replace_outside(&out, " | ", " or ");
            Some(out)
        }
        Elixir => {
            if strip_strings(&out).contains("===") || strip_strings(&out).contains("!==") {
                return None; // strict equality distinguishes 1 and 1.0
            }
            if let Some(parts) = split_concat(&out, "<>") {
                let mut rendered = Vec::new();
                for part in &parts {
                    let converted = convert_expr_with(lang, part, string_vars, module_name)?;
                    if converted.starts_with('"') || converted.starts_with("str(") {
                        rendered.push(converted);
                    } else {
                        rendered.push(format!("str({converted})"));
                    }
                }
                return Some(rendered.join(" + "));
            }
            out = replace_calls(&out, "rem", |args| {
                if args.len() == 2 {
                    let a = convert_expr_with(lang, &args[0], string_vars, module_name)?;
                    let b = convert_expr_with(lang, &args[1], string_vars, module_name)?;
                    Some(format!("({a} % {b})"))
                } else {
                    None
                }
            })?;
            out = replace_calls(&out, "length", |args| {
                if args.len() == 1 {
                    let converted = convert_expr_with(lang, &args[0], string_vars, module_name)?;
                    Some(format!("len({converted})"))
                } else {
                    None
                }
            })?;
            if strip_strings(&out).contains("div(") {
                return None; // integer division is outside the subset
            }
            // Calls into the file's single module lose the prefix; any
            // other module call keeps its dot and blocks below.
            if let Some(module) = module_name {
                out = replace_outside(&out, &format!("{module}."), "");
            }
            if strip_strings(&out).contains(':') {
                return None; // atoms / keyword lists are outside the subset
            }
            Some(out)
        }
        Shell => {
            // ${#xs[@]} / ${#label} -> len(...)
            while let Some(pos) = out.find("${#") {
                let rest = &out[pos + 3..];
                let end = rest.find('}')?;
                let inner = &rest[..end];
                let name = inner
                    .strip_suffix("[@]")
                    .or_else(|| inner.strip_suffix("[*]"))
                    .unwrap_or(inner);
                if !is_ident(name) {
                    return None;
                }
                out = format!("{}len({name}){}", &out[..pos], &rest[end + 1..]);
            }
            if out.contains("[@]") || out.contains("[*]") {
                return None; // array expansion outside a for header
            }
            // Arithmetic expansion and variable references outside
            // strings; command substitution and positional/special
            // parameters block.
            let chars: Vec<char> = out.chars().collect();
            let mut fixed = String::new();
            let mut i = 0;
            let mut quote: Option<char> = None;
            while i < chars.len() {
                let ch = chars[i];
                match quote {
                    Some(q) => {
                        fixed.push(ch);
                        if ch == q && chars.get(i.wrapping_sub(1)) != Some(&'\\') {
                            quote = None;
                        }
                        i += 1;
                    }
                    None if ch == '"' || ch == '\'' => {
                        quote = Some(ch);
                        fixed.push(ch);
                        i += 1;
                    }
                    None if ch == '`' => return None,
                    None if ch == '$' => match chars.get(i + 1) {
                        Some('(') if chars.get(i + 2) == Some(&'(') => {
                            let (inner, used) = take_balanced(&chars, i + 1)?;
                            let inner = inner
                                .trim()
                                .strip_prefix('(')
                                .and_then(|r| r.strip_suffix(')'))
                                .map(str::trim)
                                .unwrap_or(inner.trim());
                            let converted =
                                convert_expr_with(lang, inner, string_vars, module_name)?;
                            fixed.push_str(&format!("({converted})"));
                            i += used + 1;
                        }
                        Some('{') => {
                            let (inner, used) = take_balanced(&chars, i + 1)?;
                            let inner = inner.trim();
                            if let Some(rest) = inner.strip_prefix('#') {
                                let name = rest
                                    .strip_suffix("[@]")
                                    .or_else(|| rest.strip_suffix("[*]"))
                                    .unwrap_or(rest);
                                if !is_ident(name) {
                                    return None;
                                }
                                fixed.push_str(&format!("len({name})"));
                                i += used + 1;
                                continue;
                            }
                            // ${xs[0]} indexing keeps the bracket part.
                            let (name, tail) = match inner.find('[') {
                                Some(at) => (&inner[..at], &inner[at..]),
                                None => (inner, ""),
                            };
                            if !is_ident(name) {
                                return None;
                            }
                            fixed.push_str(name);
                            fixed.push_str(tail);
                            i += used + 1;
                        }
                        Some(n) if n.is_ascii_alphabetic() || *n == '_' => {
                            let mut j = i + 1;
                            while j < chars.len()
                                && (chars[j].is_ascii_alphanumeric() || chars[j] == '_')
                            {
                                j += 1;
                            }
                            let name: String = chars[i + 1..j].iter().collect();
                            fixed.push_str(&name);
                            i = j;
                        }
                        _ => return None,
                    },
                    None => {
                        fixed.push(ch);
                        i += 1;
                    }
                }
            }
            Some(fixed)
        }
        _ => Some(out),
    }
}

fn take_balanced_bracket(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (offset, ch) in chars[start..].iter().enumerate() {
        match quote {
            Some(q) => {
                if *ch == q && chars.get(start + offset - 1) != Some(&'\\') {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(*ch),
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = chars[start + 1..start + offset].iter().collect();
                        return Some((inner, offset + 1));
                    }
                }
                _ => {}
            },
        }
    }
    None
}

/// Convert one expression to `.ow`, or None when it uses something outside
/// the declared subset (method calls, member access, ternary, casts,
/// references, paths...). String-literal-anchored concatenation wraps the
/// other operands in `str(...)`, because `.ow` `+` refuses mixed types
/// where Java/C#/JS would coerce.
///
/// Python f-strings `f"hi {name}"` and Ruby interpolation
/// `"hi #{name}"` become `.ow` `"hi ${name}"`, anywhere in an
/// expression. Format specs/conversions (`{x:.2f}`, `{x!r}`), Ruby
/// `#@var`/`#$var`, and nested quotes block instead of mistranslating.
fn convert_python_ruby_interpolation(
    lang: SourceLang,
    expr: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    if !matches!(lang, SourceLang::Python | SourceLang::Ruby) {
        return Some(expr.to_owned());
    }
    let chars: Vec<char> = expr.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        // Python f-string prefix (also F, rf/fr block: raw escapes differ).
        if lang == SourceLang::Python
            && (ch == 'f' || ch == 'F')
            && matches!(chars.get(i + 1), Some('"') | Some('\''))
            && !chars
                .get(i.wrapping_sub(1))
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            let quote = chars[i + 1];
            out.push('"');
            i += 2;
            let mut closed = false;
            while i < chars.len() {
                let c = chars[i];
                if c == quote {
                    out.push('"');
                    i += 1;
                    closed = true;
                    break;
                }
                if c == '"' && quote == '\'' {
                    return None;
                }
                if c == '{' && chars.get(i + 1) == Some(&'{') {
                    out.push('{');
                    i += 2;
                    continue;
                }
                if c == '}' && chars.get(i + 1) == Some(&'}') {
                    out.push('}');
                    i += 2;
                    continue;
                }
                if c == '{' {
                    let (inner, used) = take_balanced(&chars, i)?;
                    let inner = inner.trim();
                    // Format spec, conversion, debug `=` are outside subset.
                    if inner.is_empty()
                        || inner.contains(':')
                        || inner.contains('!')
                        || inner.ends_with('=')
                    {
                        return None;
                    }
                    let converted = convert_expr_with(lang, inner, string_vars, module_name)?;
                    out.push_str(&format!("${{{converted}}}"));
                    i += used;
                    continue;
                }
                if c == '}' {
                    return None;
                }
                out.push(c);
                i += 1;
            }
            if !closed {
                return None;
            }
            continue;
        }
        // Raw/bytes prefixes are outside the subset.
        if lang == SourceLang::Python
            && matches!(ch, 'r' | 'R' | 'b' | 'B')
            && matches!(chars.get(i + 1), Some('"') | Some('\''))
            && !chars
                .get(i.wrapping_sub(1))
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            return None;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            out.push(ch);
            i += 1;
            let mut closed = false;
            while i < chars.len() {
                let c = chars[i];
                if c == quote {
                    out.push(c);
                    i += 1;
                    closed = true;
                    break;
                }
                if c == '\\' {
                    out.push(c);
                    if let Some(n) = chars.get(i + 1) {
                        out.push(*n);
                    }
                    i += 2;
                    continue;
                }
                if lang == SourceLang::Ruby && quote == '"' && c == '#' {
                    match chars.get(i + 1) {
                        Some('{') => {
                            let (inner, used) = take_balanced(&chars, i + 1)?;
                            let converted =
                                convert_expr_with(lang, inner.trim(), string_vars, module_name)?;
                            out.push_str(&format!("${{{converted}}}"));
                            i += used + 1;
                            continue;
                        }
                        Some('@') | Some('$') => return None,
                        _ => {}
                    }
                }
                out.push(c);
                i += 1;
            }
            if !closed {
                return None;
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }
    Some(out)
}

fn convert_expr(lang: SourceLang, expr: &str) -> Option<String> {
    convert_expr_with(lang, expr, &BTreeSet::new(), None)
}

fn convert_expr_with(
    lang: SourceLang,
    expr: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    let mut out = expr.trim().trim_end_matches(';').trim().to_owned();
    if out.is_empty() {
        return None;
    }
    out = convert_python_ruby_interpolation(lang, &out, string_vars, module_name)?;
    out = convert_interpolated(lang, &out)?;
    out = convert_string_interpolation(lang, &out, string_vars, module_name)?;
    out = convert_single_quotes(&out)?;
    out = convert_lang_expr(lang, &out, string_vars, module_name)?;
    for (from, to) in [
        ("&&", " and "),
        ("||", " or "),
        ("!==", "!="),
        ("===", "=="),
    ] {
        out = replace_outside(&out, from, to);
    }
    for (from, to) in [
        ("True", "true"),
        ("False", "false"),
        ("TRUE", "true"),
        ("FALSE", "false"),
        ("None", "null"),
        ("undefined", "null"),
        ("nil", "null"),
        ("NULL", "null"),
        ("nullptr", "null"),
        ("undef", "null"),
    ] {
        out = map_outside_strings(&out, |segment| replace_word(segment, from, to));
    }
    // Math.max/min/abs are the only dotted calls in the subset.
    for (from, to) in [
        ("Math.max(", "max("),
        ("Math.min(", "min("),
        ("Math.abs(", "abs("),
    ] {
        out = replace_outside(&out, from, to);
    }
    out = map_outside_strings(&out, convert_member_builtins);
    out = strip_numeric_suffixes(&out);

    // Reject what is left outside the subset, looking past string literals.
    let bare = strip_strings(&out);
    if lang == SourceLang::Python && bare.contains("//") {
        return None; // floor division: .ow has no floor builtin, do not fake it
    }
    if bare.contains(';') {
        return None;
    }
    // A stray single `=` is a chained assignment, not an expression.
    {
        let chars: Vec<char> = bare.chars().collect();
        for (i, ch) in chars.iter().enumerate() {
            if *ch == '='
                && chars.get(i + 1) != Some(&'=')
                && !matches!(
                    chars.get(i.wrapping_sub(1)),
                    Some('=') | Some('<') | Some('>') | Some('!')
                )
            {
                return None;
            }
        }
    }
    // Brace literals only as .ow maps with quoted keys; object/set
    // literals are outside the subset.
    if out.starts_with('{') && !out.starts_with("{\"") && out != "{}" {
        return None;
    }
    if bare.contains('?')
        || bare.contains("::")
        || bare.contains("->")
        || bare.contains(" as ")
        || bare.contains("..=")
        || bare.contains("...")
        || bare.contains("=>")
        || bare.contains('`')
        || bare.contains('$')
        || bare.contains('#')
        || bare.contains('@')
    {
        return None;
    }
    if lang == SourceLang::Rust
        && (bare.contains(" &") || bare.starts_with('&') || bare.contains("(&"))
    {
        return None; // references are outside the subset
    }
    // Increment/decrement inside an expression, postfix conditionals,
    // identity checks and non-decimal literals have no .ow equivalent
    // in the subset; as statements x++/x-- are handled separately.
    if bare.contains("++")
        || bare.contains("--")
        || bare.contains(" if ")
        || bare.contains(" unless ")
        || bare.contains(" is ")
        || bare.contains("0x")
        || bare.contains("0X")
        || bare.contains("0b")
        || bare.contains("0o")
    {
        return None;
    }
    // Brace literals only as a whole-expression .ow map with quoted
    // keys; sets, tuples, closures and brace initialization block.
    if (bare.contains('{') || bare.contains('}'))
        && !(out.trim().starts_with("{\"") && out.trim().ends_with('}'))
        && out.trim() != "{}"
    {
        return None;
    }
    // Labeled/named arguments (Swift add(a: 1), Elixir label: 1) are
    // outside the subset: .ow parameters are positional.
    if matches!(
        lang,
        SourceLang::Swift | SourceLang::Kotlin | SourceLang::Dart | SourceLang::Elixir
    ) {
        let chars: Vec<char> = bare.chars().collect();
        let mut depth = 0i32;
        for (i, ch) in chars.iter().enumerate() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                ':' if depth > 0
                    && chars.get(i + 1) != Some(&':')
                    && chars
                        .get(i.wrapping_sub(1))
                        .is_some_and(|c| c.is_alphanumeric() || *c == '_') =>
                {
                    return None;
                }
                _ => {}
            }
        }
    }
    // C/C++: casts, address-of, dereference and bitwise operators are
    // outside the subset (&&/|| were converted above).
    if matches!(lang, SourceLang::C | SourceLang::Cpp) {
        if bare.contains('&') || bare.contains('|') || bare.contains('^') || bare.contains('~') {
            return None;
        }
        for ty in [
            "int", "long", "short", "char", "double", "float", "bool", "unsigned", "size_t", "void",
        ] {
            if bare.contains(&format!("({ty})")) || bare.contains(&format!("({ty}*)")) {
                return None;
            }
        }
        let chars: Vec<char> = bare.chars().collect();
        for (i, ch) in chars.iter().enumerate() {
            if *ch == '*' {
                let prev = chars[..i]
                    .iter()
                    .rev()
                    .find(|c| !c.is_whitespace())
                    .copied();
                let deref = match prev {
                    None => true,
                    Some(c) => !(c.is_alphanumeric() || c == '_' || c == ')' || c == ']'),
                };
                if deref {
                    return None;
                }
            }
        }
    }
    // Postfix ! is force-unwrap/null-assertion in Swift/Kotlin/Dart,
    // not logical not.
    if matches!(
        lang,
        SourceLang::Swift | SourceLang::Kotlin | SourceLang::Dart
    ) {
        let chars: Vec<char> = bare.chars().collect();
        for (i, ch) in chars.iter().enumerate() {
            if *ch == '!'
                && chars.get(i + 1) != Some(&'=')
                && chars
                    .get(i.wrapping_sub(1))
                    .is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == ')' || *c == ']')
            {
                return None;
            }
        }
    }
    // Single & / | in Kotlin/Swift/Dart/Shell arithmetic is bitwise.
    if matches!(
        lang,
        SourceLang::Kotlin | SourceLang::Swift | SourceLang::Dart | SourceLang::Shell
    ) && (bare.contains('&') || bare.contains('|'))
    {
        return None;
    }
    // Remaining member access / method calls (`.foo`, `.foo(`) are objects,
    // which the subset does not translate. Floats and ranges use digits.
    let bare_chars: Vec<char> = bare.chars().collect();
    for (i, ch) in bare_chars.iter().enumerate() {
        if *ch == '.'
            && bare_chars
                .get(i + 1)
                .is_some_and(|c| c.is_alphabetic() || *c == '_')
        {
            return None;
        }
        if *ch == '!' && bare_chars.get(i + 1) == Some(&'(') {
            return None; // a macro call other than println!/print!
        }
    }
    // Unary ! not part of !=
    let mut fixed = String::new();
    let chars: Vec<char> = out.chars().collect();
    let mut quote: Option<char> = None;
    for (i, ch) in chars.iter().enumerate() {
        match quote {
            Some(q) => {
                fixed.push(*ch);
                if *ch == q && chars.get(i.wrapping_sub(1)) != Some(&'\\') {
                    quote = None;
                }
            }
            None if *ch == '"' => {
                quote = Some(*ch);
                fixed.push(*ch);
            }
            None if *ch == '!' && chars.get(i + 1) != Some(&'=') => {
                fixed.push_str("not ");
            }
            None => fixed.push(*ch),
        }
    }
    // String concatenation with coercion, literal-anchored only.
    let segments = split_top_level(&fixed, '+');
    let string_anchored = segments.iter().any(|s| s.starts_with('"'))
        || segments.iter().any(|s| string_vars.contains(s.trim()));
    if segments.len() > 1
        && string_anchored
        && matches!(
            lang,
            SourceLang::Perl | SourceLang::R | SourceLang::Elixir | SourceLang::C
        )
        && segments.iter().any(|segment| {
            let segment = segment.trim();
            !segment.starts_with('"') && !segment.starts_with("str(")
        })
    {
        return None;
    }
    if segments.len() > 1 && string_anchored && segments.iter().all(|s| !s.is_empty()) {
        let wrapped: Vec<String> = segments
            .iter()
            .map(|s| {
                if s.starts_with('"') || s.starts_with("str(") {
                    s.clone()
                } else {
                    format!("str({s})")
                }
            })
            .collect();
        return Some(wrapped.join(" + "));
    }
    Some(fixed.trim().to_owned())
}

/// Join print arguments the `.ow` way: one argument as-is, several as
/// space-separated text (Python/JS/Go print semantics).
fn convert_print_args(
    lang: SourceLang,
    inner: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    let args = split_top_level(inner, ',');
    if args.len() == 1 {
        if args[0].is_empty() {
            return Some("\"\"".to_owned());
        }
        return convert_expr_with(lang, &args[0], string_vars, module_name);
    }
    let mut parts = Vec::new();
    for arg in &args {
        parts.push(format!(
            "str({})",
            convert_expr_with(lang, arg, string_vars, module_name)?
        ));
    }
    Some(parts.join(" + \" \" + "))
}

/// Rust `println!("total {}", total)` / C# `Console.WriteLine("{0}", x)`:
/// literal text plus positional placeholders become concatenation.
fn convert_format_print(
    lang: SourceLang,
    inner: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<String> {
    let args = split_top_level(inner, ',');
    let first = args.first()?.trim();
    if args.len() == 1 {
        // println!("text") or println!(expr) is not valid Rust; a lone
        // literal is fine, anything else is outside the subset.
        if first.starts_with('"') {
            return convert_expr_with(lang, first, string_vars, module_name);
        }
        return None;
    }
    let literal = first.strip_prefix('"')?.strip_suffix('"')?;
    let mut pieces: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut next_arg = 1usize;
    let mut chars = literal.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                text.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                text.push('}');
            }
            '{' => {
                let mut spec = String::new();
                let mut closed = false;
                for inner_ch in chars.by_ref() {
                    if inner_ch == '}' {
                        closed = true;
                        break;
                    }
                    spec.push(inner_ch);
                }
                if !closed {
                    return None;
                }
                let spec = spec.trim();
                let index = if spec.is_empty() {
                    let index = next_arg;
                    next_arg += 1;
                    index
                } else if let Ok(n) = spec.parse::<usize>() {
                    n + 1 // C# {0} is the first argument after the format
                } else {
                    return None; // {:...} format specifiers: outside subset
                };
                if !text.is_empty() {
                    pieces.push(format!("\"{text}\""));
                    text = String::new();
                }
                pieces.push(format!(
                    "str({})",
                    convert_expr_with(lang, args.get(index)?, string_vars, module_name)?
                ));
            }
            '"' => return None,
            c => text.push(c),
        }
    }
    if !text.is_empty() {
        pieces.push(format!("\"{text}\""));
    }
    if pieces.is_empty() {
        return Some("\"\"".to_owned());
    }
    Some(pieces.join(" + "))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    /// if/while/for/function body: closing emits `}`.
    Normal,
    /// Entry point body (Go/Java/C# main, Rust fn main): the body becomes
    /// top-level `.ow`, closing emits only a scaffolding comment.
    Entry,
    /// Class/namespace wrapper (Java/C#): closing emits only a comment.
    Wrapper,
    /// Phantom block for an unsupported opener (`class Foo {`): its
    /// closing brace is consumed quietly instead of cascading into a
    /// second, misleading "unmatched closing brace" block.
    Blocked,
}

#[derive(Debug, Clone)]
struct Block {
    kind: BlockKind,
    /// Source indent for Python blocks; unused for brace languages.
    indent: usize,
    function: bool,
    loop_var: Option<String>,
    loop_var_was_declared: bool,
    params: Vec<String>,
    /// Elixir if/for block: rebinding an outer variable inside does not
    /// leak out in Elixir, so it blocks instead of becoming `set`.
    elixir_scoped: bool,
    loop_block: bool,
}

impl Block {
    fn normal(indent: usize) -> Self {
        Self {
            kind: BlockKind::Normal,
            indent,
            function: false,
            loop_var: None,
            loop_var_was_declared: false,
            params: Vec::new(),
            elixir_scoped: false,
            loop_block: false,
        }
    }
}

/// What one source line became. The caller owns the block stack and scopes
/// so pending (Allman-style) opening braces resolve in one place.
#[derive(Debug, Clone)]
struct Outcome {
    text: String,
    construct: &'static str,
    push: Option<Block>,
    /// Pop one block before pushing (else branches, closing braces).
    pop_first: bool,
    /// Name declared by this line, inserted in the current scope.
    declare: Option<String>,
    /// Parameter names for a pushed function scope.
    params: Vec<String>,
    /// The declared name holds text (see Translator::string_vars).
    declare_string: bool,
    /// Opening brace is on the next line (Allman style).
    pending_brace: bool,
}

impl Outcome {
    fn line(text: String, construct: &'static str) -> Self {
        Self {
            text,
            construct,
            push: None,
            pop_first: false,
            declare: None,
            params: Vec::new(),
            declare_string: false,
            pending_brace: false,
        }
    }
    fn block(text: String, construct: &'static str, indent: usize) -> Self {
        let mut outcome = Self::line(text, construct);
        outcome.push = Some(Block::normal(indent));
        outcome
    }
}

struct Translator {
    lang: SourceLang,
    stack: Vec<Block>,
    scopes: Vec<BTreeSet<String>>,
    wrapper_seen: bool,
    entry_seen: bool,
    in_go_import_block: bool,
    /// Elixir: the file's single `defmodule` name, stripped from calls.
    module_name: Option<String>,
    /// C++: `using namespace std;` was seen, so bare cout/string work.
    using_namespace_std: bool,
    /// Perl/Shell function parameters found by pre-scan (the signature
    /// line itself does not name them: Perl `my (...) = @_;`, Shell
    /// `local a=$1`).
    fn_params: BTreeMap<String, Vec<String>>,
    /// Function names declared so far (Shell calls must name one;
    /// anything else is an external command and blocks).
    functions: BTreeSet<String>,
    /// A `return` from the entry point was emitted as a comment; any
    /// further entry statement would be unreachable and blocks.
    entry_returned: bool,
    /// Elixir/R/Perl: stack depth at which a bare expression already
    /// became the function's implicit return value.
    implicit_returned_at: Option<usize>,
    /// Variables known to hold text (typed String/string or a string
    /// literal initializer), so `label + total` coerces like the source.
    string_vars: BTreeSet<String>,
}

impl Translator {
    fn new(lang: SourceLang, source: &str) -> Self {
        Self {
            lang,
            stack: Vec::new(),
            scopes: vec![BTreeSet::new()],
            wrapper_seen: false,
            entry_seen: false,
            in_go_import_block: false,
            module_name: None,
            using_namespace_std: false,
            fn_params: prescan_fn_params(lang, source),
            functions: BTreeSet::new(),
            entry_returned: false,
            implicit_returned_at: None,
            string_vars: BTreeSet::new(),
        }
    }

    fn current_function_params(&self) -> &[String] {
        self.stack
            .iter()
            .rev()
            .find(|block| block.function)
            .map(|block| block.params.as_slice())
            .unwrap_or(&[])
    }

    fn is_declared(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }

    fn in_function(&self) -> bool {
        self.stack.iter().any(|block| block.function)
    }

    /// Inside a method/entry body (as opposed to directly in a wrapper).
    fn in_body(&self) -> bool {
        self.stack
            .iter()
            .any(|block| block.kind != BlockKind::Wrapper)
    }

    fn apply(&mut self, outcome: &Outcome) {
        if outcome.pop_first {
            self.pop_block();
        }
        if outcome.construct == "function" && outcome.push.is_none() {
            if let Some(name) = &outcome.declare {
                self.functions.insert(name.clone());
            }
        }
        if let Some(name) = &outcome.declare {
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert(name.clone());
            }
            if outcome.declare_string {
                self.string_vars.insert(name.clone());
            }
        }
        if let Some(block) = &outcome.push {
            let mut block = block.clone();
            if let Some(var) = &block.loop_var {
                block.loop_var_was_declared = self.is_declared(var);
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(var.clone());
                }
            }
            let function = block.function;
            if function {
                block.params = outcome.params.clone();
                if let Some(name) = &outcome.declare {
                    self.functions.insert(name.clone());
                }
            }
            self.stack.push(block);
            if function {
                self.scopes.push(outcome.params.iter().cloned().collect());
            }
        }
    }

    fn pop_block(&mut self) -> Option<Block> {
        let block = self.stack.pop()?;
        if self.implicit_returned_at == Some(self.stack.len() + 1) {
            self.implicit_returned_at = None;
        }
        if block.function && self.scopes.len() > 1 {
            self.scopes.pop();
        }
        if let Some(var) = &block.loop_var {
            if !block.loop_var_was_declared {
                if let Some(scope) = self.scopes.last_mut() {
                    scope.remove(var);
                }
            }
        }
        Some(block)
    }
}

/// Perl and Shell signatures do not name their parameters on the
/// definition line (`sub add { my ($a, $b) = @_; ... }`,
/// `add() { local a=$1; ... }`), so scan function bodies once up front.
/// The parameter lines themselves later validate against this table and
/// become comments; a body that uses `$_[0]`/`$1` directly blocks.
fn prescan_fn_params(lang: SourceLang, source: &str) -> BTreeMap<String, Vec<String>> {
    let mut table = BTreeMap::new();
    if !matches!(lang, SourceLang::Perl | SourceLang::Shell) {
        return table;
    }
    let lines: Vec<&str> = source.lines().collect();
    for (index, raw) in lines.iter().enumerate() {
        let line = strip_line_comment(lang, raw.trim()).trim();
        let name = match lang {
            SourceLang::Perl => line.strip_prefix("sub ").and_then(|rest| {
                let name = rest
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("");
                if is_ident(name) && line.contains('{') && !line.contains('(') {
                    Some(name.to_owned())
                } else {
                    None
                }
            }),
            _ => {
                let head = line
                    .strip_prefix("function ")
                    .map(str::trim)
                    .unwrap_or(line);
                let name = head
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("");
                let is_def = is_ident(name)
                    && line.ends_with('{')
                    && (head.starts_with(&format!("{name}()"))
                        || head.starts_with(&format!("{name} ("))
                        || line.starts_with("function "));
                if is_def {
                    Some(name.to_owned())
                } else {
                    None
                }
            }
        };
        let Some(name) = name else { continue };
        // Scan the body until its braces balance.
        let mut depth = 0i32;
        let mut positional: BTreeMap<usize, String> = BTreeMap::new();
        let mut perl_params: Vec<String> = Vec::new();
        for body_raw in &lines[index..] {
            let body = strip_line_comment(lang, body_raw.trim()).trim().to_owned();
            let bare = strip_strings(&body);
            depth += bare.matches('{').count() as i32;
            depth -= bare.matches('}').count() as i32;
            if lang == SourceLang::Perl && perl_params.is_empty() {
                if let Some(rest) = body.strip_prefix("my (") {
                    if let Some((names, tail)) = rest.split_once(')') {
                        if tail.trim().trim_end_matches(';').trim() == "= @_" {
                            perl_params = names
                                .split(',')
                                .map(|n| n.trim().trim_start_matches('$').to_owned())
                                .filter(|n| is_ident(n))
                                .collect();
                        }
                    }
                }
            }
            if lang == SourceLang::Shell {
                if let Some(rest) = body.strip_prefix("local ") {
                    let rest = rest.trim().trim_end_matches(';').trim();
                    if let Some((var, value)) = rest.split_once('=') {
                        let value = value.trim().trim_matches('"');
                        if let Some(position) = value
                            .strip_prefix('$')
                            .and_then(|n| n.parse::<usize>().ok())
                        {
                            if is_ident(var.trim()) && position >= 1 {
                                positional.insert(position, var.trim().to_owned());
                            }
                        }
                    }
                }
            }
            if depth <= 0 {
                break;
            }
        }
        let params = if lang == SourceLang::Perl {
            perl_params
        } else {
            let max = positional.keys().max().copied().unwrap_or(0);
            (1..=max)
                .map(|i| {
                    positional
                        .get(&i)
                        .cloned()
                        .unwrap_or_else(|| format!("arg{i}"))
                })
                .collect()
        };
        table.insert(name, params);
    }
    table
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Guess the attempted construct of an unrecognized line so per-construct
/// coverage still shows where translation stopped.
fn guess_construct(line: &str) -> &'static str {
    let word = line
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    match word {
        "if" | "elif" | "elsif" | "else" => "if",
        "while" | "until" => "while",
        "for" | "foreach" => "for",
        "def" | "defp" | "defmodule" | "fn" | "func" | "function" | "fun" | "sub" => "function",
        "return" => "return",
        "print" | "println" | "printf" | "puts" | "echo" | "cat" | "console" | "fmt" | "System"
        | "Console" | "IO" | "std" | "say" => "print",
        "let" | "var" | "const" | "local" | "val" | "my" | "final" | "auto" | "int" | "string"
        | "String" | "bool" | "double" | "long" | "float" | "char" | "boolean" => "variable",
        "repeat" => "for",
        "unless" => "if",
        _ if line.contains('=') => "assignment",
        _ if line.contains('(') => "call",
        _ => "statement",
    }
}

/// Lines that cannot be one subset statement: unbalanced brackets,
/// continuations, several statements, single-line blocks. These block
/// with a label instead of being mangled.
fn shape_problem(lang: SourceLang, line: &str) -> Option<&'static str> {
    let bare = strip_strings(line);
    let mut parens = 0i32;
    let mut brackets = 0i32;
    for ch in bare.chars() {
        match ch {
            '(' => parens += 1,
            ')' => parens -= 1,
            '[' => brackets += 1,
            ']' => brackets -= 1,
            _ => {}
        }
        if parens < 0 || brackets < 0 {
            return Some("unbalanced brackets");
        }
    }
    if parens != 0 || brackets != 0 {
        return Some("multi-line construct (one statement per line in the subset)");
    }
    let trimmed = bare.trim_end();
    if trimmed.ends_with('\\')
        || trimmed.ends_with(',')
        || trimmed.ends_with('+')
        || trimmed.ends_with("&&")
        || trimmed.ends_with("||")
        || trimmed.ends_with('=')
    {
        return Some("multi-line construct (one statement per line in the subset)");
    }
    // Several statements on one line; a counted-for header is the one
    // place semicolons belong inside a line. Shell headers end with
    // `; then` / `; do` and counted shell loops are `for ((...)); do`.
    let shell_header = lang == SourceLang::Shell
        && (trimmed.ends_with("; then")
            || trimmed.ends_with("; do")
            || trimmed == "else"
            || trimmed == "fi"
            || trimmed == "done");
    let is_for_header = trimmed.starts_with("for ")
        || trimmed.starts_with("for(")
        || (lang == SourceLang::Shell && trimmed.starts_with("for (("));
    if shell_header && is_for_header {
        // Semicolons belong to the header; nothing else to check here.
    } else if shell_header {
        let semis = bare.matches(';').count();
        if semis > 1 {
            return Some("multiple statements on one line");
        }
    }
    if !shell_header && !is_for_header {
        let semis: Vec<usize> = bare.match_indices(';').map(|(i, _)| i).collect();
        if semis.len() > 1 || (semis.len() == 1 && !trimmed.ends_with(';')) {
            return Some("multiple statements on one line");
        }
    }
    // Single-line block `if (x) { ... }`, except else lines and
    // array/map initializers (`int[] xs = {1, 2};`, `{"a": 1}`).
    if lang.brace_blocks()
        && bare.contains('{')
        && bare.contains('}')
        && !bare.trim_start().starts_with('}')
        && !bare.contains("= {")
        && !bare.contains("={")
    {
        return Some("single-line block (one statement per line in the subset)");
    }
    None
}

/// Translate the supported subset. Returns (.ow source with a two-line
/// header and a source-map comment on every emitted line, report).
pub(crate) fn translate(lang: SourceLang, source: &str) -> (String, Report) {
    let mut report = Report::default();
    let mut body: Vec<(String, usize, String)> = Vec::new(); // text, source line, construct
    let mut translator = Translator::new(lang, source);
    let lines: Vec<&str> = source.lines().collect();
    let mut pending: Option<(Outcome, usize, String)> = None; // outcome, line, original
    let mut in_block_comment = false;

    let emit = |body: &mut Vec<(String, usize, String)>,
                report: &mut Report,
                text: String,
                source_line: usize,
                construct: &str,
                translated: bool| {
        let counted = construct != "scaffolding" && construct != "block-close (synthetic)";
        report.record(construct, translated, counted);
        body.push((text, source_line, construct.to_owned()));
    };

    for (index, raw) in lines.iter().enumerate() {
        let lineno = index + 1;
        let mut line = raw.trim().to_owned();

        // Block comments /* ... */ (brace languages).
        if lang.brace_blocks() {
            if in_block_comment {
                if let Some(end) = line.find("*/") {
                    line = line[end + 2..].trim().to_owned();
                    in_block_comment = false;
                    if line.is_empty() {
                        continue;
                    }
                } else {
                    continue;
                }
            } else if line.starts_with("/*") {
                if let Some(end) = line[2..].find("*/") {
                    line = line[end + 4..].trim().to_owned();
                    if line.is_empty() {
                        continue;
                    }
                } else {
                    in_block_comment = true;
                    continue;
                }
            }
        }
        line = strip_line_comment(lang, &line).trim().to_owned();
        if line.is_empty() {
            continue;
        }
        // Pure comment lines are not counted and not mapped.
        // `#` comments only in #-comment languages; in C/C++ a leading
        // `#` is a preprocessor line and must be classified, not skipped.
        if (line.starts_with('#')
            && matches!(
                lang,
                SourceLang::Python
                    | SourceLang::Ruby
                    | SourceLang::Perl
                    | SourceLang::R
                    | SourceLang::Elixir
                    | SourceLang::Shell
            ))
            || line.starts_with("//")
        {
            continue;
        }
        if lang == SourceLang::Lua && line.starts_with("--") {
            continue;
        }

        // Allman style: the previous signature waits for its `{`.
        if let Some((outcome, pending_line, original)) = pending.take() {
            if line == "{" {
                translator.apply(&outcome);
                emit(
                    &mut body,
                    &mut report,
                    outcome.text.clone(),
                    pending_line,
                    outcome.construct,
                    true,
                );
                emit(
                    &mut body,
                    &mut report,
                    "# owtoo: opening brace".to_owned(),
                    lineno,
                    "scaffolding",
                    true,
                );
                continue;
            }
            report
                .unsupported
                .push((pending_line, "signature without a body brace".to_owned()));
            emit(
                &mut body,
                &mut report,
                format!("# owtoo: unsupported at line {pending_line}: {original}"),
                pending_line,
                outcome.construct,
                false,
            );
            // Fall through and process the current line normally.
        }

        // Python dedent closes blocks before the line is translated;
        // else/elif pops its matching if without emitting a brace, since
        // the emitted `} else {` carries it.
        if lang == SourceLang::Python {
            let indent = indent_of(raw);
            let is_else = line.starts_with("else") || line.starts_with("elif");
            while let Some(top) = translator.stack.last() {
                if top.indent > indent || (top.indent == indent && !is_else) {
                    let popped = translator.pop_block();
                    let (text, construct) = if popped
                        .as_ref()
                        .is_some_and(|b| b.kind == BlockKind::Blocked)
                    {
                        ("# owtoo: end of unsupported block", "scaffolding")
                    } else {
                        ("}", "block-close (synthetic)")
                    };
                    emit(
                        &mut body,
                        &mut report,
                        text.to_owned(),
                        lineno,
                        construct,
                        true,
                    );
                } else {
                    break;
                }
            }
            if is_else
                && translator
                    .stack
                    .last()
                    .is_some_and(|top| top.indent == indent)
            {
                translator.pop_block();
            }
        }

        if let Some(problem) = shape_problem(lang, &line) {
            report.unsupported.push((lineno, problem.to_owned()));
            emit(
                &mut body,
                &mut report,
                format!("# owtoo: unsupported at line {lineno}: {line}"),
                lineno,
                guess_construct(&line),
                false,
            );
            continue;
        }

        match translate_line(&mut translator, &line, indent_of(raw)) {
            Ok(outcome) if outcome.pending_brace => {
                pending = Some((outcome, lineno, line.clone()));
            }
            Ok(outcome) => {
                translator.apply(&outcome);
                emit(
                    &mut body,
                    &mut report,
                    outcome.text.clone(),
                    lineno,
                    outcome.construct,
                    true,
                );
            }
            Err(label) => {
                // An unsupported block opener still owns its closing
                // brace/`end`; consume it via a phantom block so the
                // report names the real construct once.
                let opens_block = if lang.brace_blocks() {
                    line.trim_end().ends_with('{') && !line.starts_with('}')
                } else if lang == SourceLang::Python {
                    line.trim_end().ends_with(':')
                } else if lang == SourceLang::Elixir {
                    line.trim_end().ends_with(" do")
                } else if lang == SourceLang::Shell {
                    line.trim_end().ends_with('{')
                        || line.trim_end().ends_with("; then")
                        || line.trim_end().ends_with("; do")
                } else {
                    matches!(
                        line.split_whitespace().next().unwrap_or(""),
                        "class"
                            | "module"
                            | "def"
                            | "if"
                            | "while"
                            | "for"
                            | "begin"
                            | "case"
                            | "unless"
                            | "until"
                    )
                };
                if opens_block {
                    translator.stack.push(Block {
                        kind: BlockKind::Blocked,
                        indent: indent_of(raw),
                        function: false,
                        loop_var: None,
                        loop_var_was_declared: false,
                        params: Vec::new(),
                        elixir_scoped: false,
                        loop_block: false,
                    });
                }
                report.unsupported.push((lineno, label.clone()));
                emit(
                    &mut body,
                    &mut report,
                    format!("# owtoo: unsupported at line {lineno}: {line}"),
                    lineno,
                    &label,
                    false,
                );
            }
        }
    }

    if let Some((outcome, pending_line, original)) = pending.take() {
        report
            .unsupported
            .push((pending_line, "signature without a body brace".to_owned()));
        emit(
            &mut body,
            &mut report,
            format!("# owtoo: unsupported at line {pending_line}: {original}"),
            pending_line,
            outcome.construct,
            false,
        );
    }
    if in_block_comment {
        let last = lines.len().max(1);
        report
            .unsupported
            .push((last, "unterminated block comment".to_owned()));
    }
    // Close what is still open. Python dedent-to-EOF is normal; a brace
    // language (or Ruby/Lua `end`) left open is malformed source and
    // blocks, while the partial output still gets its closing braces.
    let last_line = lines.len().max(1);
    let mut unclosed = false;
    while let Some(block) = translator.pop_block() {
        match block.kind {
            BlockKind::Normal => {
                if lang != SourceLang::Python {
                    unclosed = true;
                }
                emit(
                    &mut body,
                    &mut report,
                    "}".to_owned(),
                    last_line,
                    "block-close (synthetic)",
                    true,
                );
            }
            BlockKind::Blocked => {
                emit(
                    &mut body,
                    &mut report,
                    "# owtoo: end of unsupported block".to_owned(),
                    last_line,
                    "scaffolding",
                    true,
                );
            }
            BlockKind::Entry | BlockKind::Wrapper => {
                unclosed = true;
                emit(
                    &mut body,
                    &mut report,
                    "# owtoo: end of entry point / wrapper (unclosed in source)".to_owned(),
                    last_line,
                    "scaffolding",
                    true,
                );
            }
        }
    }
    if unclosed {
        report
            .unsupported
            .push((last_line, "unclosed block".to_owned()));
    }

    let header = format!(
        "# Translated by OWToO from {} ({:.1}% of lines, {} unsupported)\n# Source map: the trailing \"# owtoo: line N\" comment on each line names its origin line in the {} source.\n",
        lang.name(),
        report.coverage_percent(),
        report.unsupported.len(),
        lang.name()
    );
    let mut out = header;
    for (index, (text, source_line, construct)) in body.iter().enumerate() {
        out.push_str(&format!("{text}  # owtoo: line {source_line}\n"));
        report.mappings.push(Mapping {
            source_line: *source_line,
            output_line: index + 3, // two header lines precede the body
            construct: construct.clone(),
        });
    }
    (out, report)
}

/// Parameter list to `.ow` parameters plus their names. Types are dropped
/// (the subset is untyped); defaults are kept where the language has them.
fn parse_params(lang: SourceLang, params: &str) -> Option<(String, Vec<String>)> {
    if params.trim().is_empty() {
        return Some((String::new(), Vec::new()));
    }
    let mut rendered = Vec::new();
    let mut names = Vec::new();
    for param in split_top_level(params, ',') {
        let param = param.trim();
        if param.is_empty()
            || param.contains("...")
            || param.starts_with('{')
            || param.starts_with('[')
        {
            return None;
        }
        let (name, default) = match lang {
            SourceLang::Rust => {
                // name: Type  |  mut name: Type   (references/generics: no)
                let (name, _ty) = param.split_once(':')?;
                let name = name.trim().trim_start_matches("mut ").trim();
                if !is_ident(name) || param.contains('&') || param.contains('<') {
                    return None;
                }
                (name.to_owned(), None)
            }
            SourceLang::Java | SourceLang::CSharp => {
                // [final] Type name [= default]  |  Type[] name
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) => (head.trim(), Some(value.trim())),
                    None => (param, None),
                };
                let tokens: Vec<&str> = head.split_whitespace().collect();
                let name = tokens.last()?.trim_end_matches("[]");
                if tokens.len() < 2 || !is_ident(name) || head.contains('<') {
                    return None;
                }
                (name.to_owned(), default)
            }
            SourceLang::Go => {
                // name Type  |  name (grouped: a, b int)  |  name []Type
                let name = param.split_whitespace().next()?;
                if !is_ident(name) || param.contains('<') {
                    return None;
                }
                (name.to_owned(), None)
            }
            SourceLang::Php => {
                // $name  |  Type $name  |  $name = default
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) => (head.trim(), Some(value.trim())),
                    None => (param, None),
                };
                let name = head.split_whitespace().last()?.trim_start_matches('$');
                if !is_ident(name) {
                    return None;
                }
                (name.to_owned(), default)
            }
            SourceLang::Perl => {
                // $name  |  @name  |  $name = default  (signatures)
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) if !head.contains("==") => {
                        (head.trim(), Some(value.trim()))
                    }
                    _ => (param, None),
                };
                let name = head.trim_start_matches(['$', '@']);
                if head.starts_with('%') || !is_ident(name) {
                    return None;
                }
                (name.to_owned(), default)
            }
            SourceLang::Kotlin => {
                // name: Type [= default]; nullable/function types block.
                if param.starts_with("vararg") {
                    return None;
                }
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) if !head.contains("==") => {
                        (head.trim(), Some(value.trim()))
                    }
                    _ => (param, None),
                };
                let (name, ty) = head.split_once(':')?;
                let name = name.trim();
                if !is_ident(name) || ty.contains('?') || ty.contains("->") {
                    return None;
                }
                (name.to_owned(), default)
            }
            SourceLang::Swift => {
                // _ name: Type [= default]; labeled parameters block
                // because .ow calls are positional.
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) if !head.contains("==") => {
                        (head.trim(), Some(value.trim()))
                    }
                    _ => (param, None),
                };
                let (labels, ty) = head.split_once(':')?;
                let tokens: Vec<&str> = labels.split_whitespace().collect();
                if tokens.len() != 2 || tokens[0] != "_" || !is_ident(tokens[1]) {
                    return None;
                }
                if ty.contains('?') || ty.contains("->") || head.contains("inout") {
                    return None;
                }
                (tokens[1].to_owned(), default)
            }
            SourceLang::Dart | SourceLang::C | SourceLang::Cpp => {
                // [const|final] Type name [= default]  |  Type[] name
                // int xs[]  |  const char* name  |  std::string name
                // Dart optional positional: [int b = 1] (brackets are
                // stripped by the caller-visible param text below).
                let param = param
                    .trim()
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .trim();
                if param.contains('{') || param.contains("...") {
                    return None;
                }
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) if !head.contains("==") => {
                        (head.trim(), Some(value.trim()))
                    }
                    _ => (param, None),
                };
                let tokens: Vec<&str> = head.split_whitespace().collect();
                if tokens.len() < 2 {
                    return None; // unnamed parameter (prototype)
                }
                let name = tokens[tokens.len() - 1]
                    .trim_end_matches("[]")
                    .trim_start_matches('*');
                let ty = tokens[..tokens.len() - 1].join(" ");
                let ty_base = ty
                    .trim_start_matches("const ")
                    .trim_start_matches("final ")
                    .trim()
                    .trim_end_matches("[]")
                    .trim();
                let ty_ok = JAVA_CSHARP_TYPES.contains(&ty_base)
                    || matches!(
                        ty_base,
                        "unsigned int"
                            | "unsigned long"
                            | "unsigned short"
                            | "long long"
                            | "size_t"
                            | "ssize_t"
                            | "std::string"
                            | "char*"
                            | "void"
                    )
                    || (ty_base.starts_with("List<") && ty_base.ends_with('>'));
                if !is_ident(name) || !ty_ok || ty.contains('&') {
                    return None;
                }
                if ty_base.contains('*') && ty_base != "char*" {
                    return None; // pointer parameter
                }
                (name.to_owned(), default)
            }
            SourceLang::Elixir => {
                // name  |  name \\ default; patterns block.
                let (head, default) = match param.split_once("\\\\") {
                    Some((head, value)) => (head.trim(), Some(value.trim())),
                    None => (param, None),
                };
                if !is_ident(head) {
                    return None;
                }
                (head.to_owned(), default)
            }
            _ => {
                // name  |  name: Type  |  name?: Type  |  name = default
                // name: Type = default   (Python/JS/TS/Ruby/Lua/R)
                let (head, default) = match param.split_once('=') {
                    Some((head, value)) if !head.contains("==") => {
                        (head.trim(), Some(value.trim()))
                    }
                    _ => (param, None),
                };
                let name = head.split(':').next()?.trim().trim_end_matches('?').trim();
                if !is_ident(name) || head.contains('<') {
                    return None;
                }
                (name.to_owned(), default)
            }
        };
        names.push(name.clone());
        match default {
            Some(value) => rendered.push(format!("{name} = {}", convert_expr(lang, value)?)),
            None => rendered.push(name),
        }
    }
    Some((rendered.join(", "), names))
}

const JAVA_CSHARP_TYPES: &[&str] = &[
    "int", "long", "short", "byte", "double", "float", "boolean", "bool", "char", "String",
    "string", "var", "decimal", "uint", "ulong", "ushort", "sbyte", "object", "size_t", "ssize_t",
    "int32_t", "int64_t", "uint32_t", "uint64_t", "num",
];

fn default_for_type(ty: &str) -> &'static str {
    match ty {
        "boolean" | "bool" => "false",
        "String" | "string" | "object" | "var" | "std::string" => "null",
        "char" => "\"\"",
        _ => "0",
    }
}

/// Typed declaration `int total = 0;`, `final String name = "Ada";`,
/// `int[] xs = {1, 2, 3};`, `int count;` (Java/C#), or a static field
/// when `allow_static` (directly inside the wrapper).
fn parse_typed_decl(
    lang: SourceLang,
    line: &str,
    allow_static: bool,
    using_namespace_std: bool,
) -> Option<Result<Outcome, String>> {
    let mut rest = line.trim().trim_end_matches(';').trim();
    let mut is_static = false;
    for _ in 0..3 {
        let mut stripped_any = false;
        for modifier in [
            "public ",
            "private ",
            "protected ",
            "static ",
            "final ",
            "const ",
        ] {
            if let Some(stripped) = rest.strip_prefix(modifier) {
                if modifier == "static " {
                    is_static = true;
                }
                rest = stripped.trim();
                stripped_any = true;
            }
        }
        if !stripped_any {
            break;
        }
    }
    // Multi-word and pointer types first (C/C++/Dart), then one token.
    let (base_ty, after) = {
        let mut found: Option<(&str, &str)> = None;
        for ty in [
            "unsigned int",
            "unsigned long",
            "unsigned short",
            "long long",
            "std::string",
            "char*",
            "char *",
        ] {
            if let Some(after) = rest.strip_prefix(ty) {
                if after.starts_with(char::is_whitespace) || ty.ends_with('*') {
                    found = Some((ty, after.trim()));
                    break;
                }
            }
        }
        match found {
            Some(pair) => pair,
            None => {
                let (ty, after) = rest.split_once(char::is_whitespace)?;
                let ty = ty.trim();
                let base = ty.trim_end_matches("[]");
                let list_ty = base.starts_with("List<") && base.ends_with('>');
                if !JAVA_CSHARP_TYPES.contains(&base) && !list_ty {
                    return None;
                }
                if lang == SourceLang::C && base == "string" {
                    return None; // C has no string type
                }
                if lang == SourceLang::Cpp && base == "string" && !using_namespace_std {
                    return Some(Err(
                        "string without std:: (no using namespace std;)".to_owned()
                    ));
                }
                (base, after.trim())
            }
        }
    };
    let (name_part, value) = match after.split_once('=') {
        Some((name, value)) if !value.starts_with('=') => (name.trim(), Some(value.trim())),
        _ => (after, None),
    };
    // `char *label`, `int xs[3]`, `int xs[]`, `int& ref` (blocks).
    let mut name = name_part.trim();
    let mut array_size: Option<Option<usize>> = None; // Some(None) = []
    if let Some(stripped) = name.strip_prefix('*') {
        if base_ty != "char" && base_ty != "char*" && base_ty != "char *" {
            return Some(Err("pointer declaration".to_owned()));
        }
        name = stripped.trim();
    }
    if name.starts_with('&') {
        return Some(Err("reference declaration".to_owned()));
    }
    if let Some(open) = name.find('[') {
        if !name.ends_with(']') {
            return None;
        }
        let size = name[open + 1..name.len() - 1].trim();
        array_size = Some(if size.is_empty() {
            None
        } else {
            match size.parse::<usize>() {
                Ok(n) if n <= 1000 => Some(n),
                _ => return Some(Err("array size".to_owned())),
            }
        });
        name = name[..open].trim();
    }
    let name = name.trim_end_matches("[]").trim();
    if !is_ident(name) {
        return None;
    }
    if is_static && !allow_static {
        // A C/C++ static local persists between calls; .ow has no
        // equivalent in the subset. A file-scope static is a plain
        // global and is allowed by the caller.
        return Some(Err("static local".to_owned()));
    }
    if let Some(value) = value {
        // int a = 1, b = 2; — commas inside calls/initializers are
        // nested and do not count.
        if split_top_level(value, ',').len() > 1 {
            return Some(Err("multiple declarators".to_owned()));
        }
    }
    let rendered_value = match value {
        Some(value) if value.starts_with('{') && value.ends_with('}') => {
            // Array initializer {1, 2, 3} -> [1, 2, 3]
            let inner = &value[1..value.len() - 1];
            let mut items = Vec::new();
            if !inner.trim().is_empty() {
                for item in split_top_level(inner, ',') {
                    match convert_expr(lang, &item) {
                        Some(item) => items.push(item),
                        None => return Some(Err("array initializer".to_owned())),
                    }
                }
            }
            if let Some(Some(size)) = array_size {
                if items.len() > size {
                    return Some(Err("array initializer longer than the array".to_owned()));
                }
                while items.len() < size {
                    items.push("0".to_owned()); // C zero-fills the rest
                }
            }
            format!("[{}]", items.join(", "))
        }
        Some(value) => match convert_expr(lang, value) {
            Some(value) => value,
            None => return Some(Err("variable initializer".to_owned())),
        },
        None => match array_size {
            Some(Some(size)) => format!("[{}]", vec!["0"; size].join(", ")),
            Some(None) => return Some(Err("array without a size or initializer".to_owned())),
            None => default_for_type(base_ty).to_owned(),
        },
    };
    let mut outcome = Outcome::line(format!("let {name} = {rendered_value}"), "variable");
    outcome.declare = Some(name.to_owned());
    outcome.declare_string = matches!(base_ty, "String" | "string" | "std::string" | "char*")
        || rendered_value.starts_with('"');
    Some(Ok(outcome))
}

/// Elixir `name(params)` or bare `name` from a def head.
fn parse_elixir_def_head(sig: &str) -> Result<(String, String), String> {
    let sig = sig.trim();
    match sig.find('(') {
        Some(open) => {
            let name = sig[..open].trim();
            if !is_ident(name) || !sig.ends_with(')') {
                return Err("function signature".to_owned());
            }
            Ok((name.to_owned(), sig[open + 1..sig.len() - 1].to_owned()))
        }
        None => {
            if is_ident(sig) {
                Ok((sig.to_owned(), String::new()))
            } else {
                Err("function signature".to_owned())
            }
        }
    }
}

/// Function/method signature lines for every language. Returns None when
/// the line is not a signature at all; Err(label) when it is one but
/// outside the subset (instance method, generics, async, throws...).
fn parse_signature(
    translator: &mut Translator,
    line: &str,
    indent: usize,
) -> Option<Result<Outcome, String>> {
    let lang = translator.lang;
    let trimmed = line.trim();
    let (head, pending_brace) = match trimmed.strip_suffix('{') {
        Some(head) => (head.trim(), false),
        None => (trimmed, true),
    };

    // Java/C# class or namespace wrapper: plain only, one per file.
    if matches!(lang, SourceLang::Java | SourceLang::CSharp) {
        let tokens: Vec<&str> = head.split_whitespace().collect();
        if let Some(pos) = tokens
            .iter()
            .position(|t| *t == "class" || *t == "namespace")
        {
            if head.contains("extends") || head.contains("implements") || head.contains('<') {
                return Some(Err("class with inheritance/generics".to_owned()));
            }
            if tokens.iter().any(|t| *t == "abstract" || *t == "sealed") {
                return Some(Err("abstract/sealed class".to_owned()));
            }
            if translator.wrapper_seen && translator.stack.is_empty() {
                return Some(Err("second top-level class".to_owned()));
            }
            if !translator.stack.is_empty()
                && translator
                    .stack
                    .iter()
                    .any(|b| b.kind != BlockKind::Wrapper)
            {
                return Some(Err("nested class".to_owned()));
            }
            let _ = pos;
            translator.wrapper_seen = true;
            let mut outcome = Outcome::line(
                "# owtoo: class/namespace wrapper (no objects in the subset)".to_owned(),
                "scaffolding",
            );
            outcome.push = Some(Block {
                kind: BlockKind::Wrapper,
                indent,
                function: false,
                loop_var: None,
                loop_var_was_declared: false,
                params: Vec::new(),
                elixir_scoped: false,
                loop_block: false,
            });
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
    }

    // --- Signatures of the nine later languages -----------------------
    // Elixir: one plain defmodule wrapper; def/defp inside it.
    if lang == SourceLang::Elixir {
        if let Some(rest) = head.strip_prefix("defmodule ") {
            let module = rest.trim().trim_end_matches(" do").trim();
            if !head.trim_end().ends_with(" do") || module.is_empty() {
                return Some(Err("defmodule header".to_owned()));
            }
            if !module.split('.').all(|part| {
                is_ident(part) && part.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            }) {
                return Some(Err("defmodule name".to_owned()));
            }
            if translator.wrapper_seen {
                return Some(Err("second/nested defmodule".to_owned()));
            }
            translator.wrapper_seen = true;
            translator.module_name = Some(module.to_owned());
            let mut outcome = Outcome::line(
                "# owtoo: defmodule wrapper (no objects in the subset)".to_owned(),
                "scaffolding",
            );
            outcome.push = Some(Block {
                kind: BlockKind::Wrapper,
                indent,
                function: false,
                loop_var: None,
                loop_var_was_declared: false,
                params: Vec::new(),
                elixir_scoped: false,
                loop_block: false,
            });
            return Some(Ok(outcome));
        }
        let def_rest = head
            .strip_prefix("defp ")
            .or_else(|| head.strip_prefix("def "));
        if let Some(rest) = def_rest {
            if !translator.wrapper_seen
                || !translator
                    .stack
                    .last()
                    .is_some_and(|b| b.kind == BlockKind::Wrapper)
            {
                return Some(Err("def outside a defmodule".to_owned()));
            }
            if rest.contains(" when ") {
                return Some(Err("guard".to_owned()));
            }
            // def name(params), do: expr  |  def name, do: expr
            if let Some((sig, body)) = rest.split_once(", do:") {
                let (name, params) = match parse_elixir_def_head(sig.trim()) {
                    Ok(pair) => pair,
                    Err(label) => return Some(Err(label)),
                };
                if translator.is_declared(&name) {
                    return Some(Err("multiple function clauses".to_owned()));
                }
                let Some((rendered, names)) = parse_params(lang, &params) else {
                    return Some(Err(
                        "function parameters (patterns are outside the subset)".to_owned()
                    ));
                };
                let expr = convert_expr_with(
                    lang,
                    body.trim(),
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "one-line function body".to_owned());
                let expr = match expr {
                    Ok(expr) => expr,
                    Err(label) => return Some(Err(label)),
                };
                let mut outcome = Outcome::line(
                    format!("fn {name}({rendered}) {{ return {expr} }}"),
                    "function",
                );
                outcome.declare = Some(name);
                outcome.params = names;
                return Some(Ok(outcome));
            }
            let sig = rest.trim().trim_end_matches(" do").trim();
            if !rest.trim_end().ends_with(" do") {
                return Some(Err("function head without a body".to_owned()));
            }
            let (name, params) = match parse_elixir_def_head(sig) {
                Ok(pair) => pair,
                Err(label) => return Some(Err(label)),
            };
            if translator.is_declared(&name) {
                return Some(Err("multiple function clauses".to_owned()));
            }
            let Some((rendered, names)) = parse_params(lang, &params) else {
                return Some(Err(
                    "function parameters (patterns are outside the subset)".to_owned()
                ));
            };
            let mut outcome =
                Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
            if let Some(block) = outcome.push.as_mut() {
                block.function = true;
            }
            outcome.declare = Some(name);
            outcome.params = names;
            return Some(Ok(outcome));
        }
    }

    // Shell: name() {  |  function name {  |  function name() {
    if lang == SourceLang::Shell {
        let shell_head = head
            .strip_prefix("function ")
            .map(str::trim)
            .unwrap_or(head);
        let name = shell_head
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("");
        let is_def = is_ident(name)
            && (shell_head == format!("{name}()")
                || shell_head == format!("{name} ()")
                || (head.starts_with("function ") && shell_head == name));
        if is_def {
            if !translator.stack.is_empty() {
                return Some(Err("nested function".to_owned()));
            }
            let params = translator.fn_params.get(name).cloned().unwrap_or_default();
            let mut outcome = Outcome::block(
                format!("fn {name}({}) {{", params.join(", ")),
                "function",
                indent,
            );
            if let Some(block) = outcome.push.as_mut() {
                block.function = true;
            }
            outcome.declare = Some(name.to_owned());
            outcome.params = params;
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
    }

    // Perl: sub name { my (...) = @_; ... }  |  sub name ($a, $b) {
    if lang == SourceLang::Perl {
        if let Some(rest) = head.strip_prefix("sub ") {
            let rest = rest.trim();
            if rest.ends_with(';') {
                return Some(Err("subroutine declaration/prototype".to_owned()));
            }
            if !translator.stack.is_empty() {
                return Some(Err("nested subroutine".to_owned()));
            }
            let name = rest
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("");
            if !is_ident(name) {
                return Some(Err("subroutine signature".to_owned()));
            }
            let tail = rest[name.len()..].trim();
            let (rendered, names) = if tail.is_empty() {
                let params = translator.fn_params.get(name).cloned().unwrap_or_default();
                (params.join(", "), params)
            } else if tail.starts_with('(') && tail.ends_with(')') {
                match parse_params(lang, &tail[1..tail.len() - 1]) {
                    Some(pair) => pair,
                    None => return Some(Err("subroutine signature parameters".to_owned())),
                }
            } else {
                return Some(Err("subroutine prototype/attributes".to_owned()));
            };
            let mut outcome =
                Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
            if let Some(block) = outcome.push.as_mut() {
                block.function = true;
            }
            outcome.declare = Some(name.to_owned());
            outcome.params = names;
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
    }

    // Kotlin: fun name(params) [: Type] {   (fun main is the entry)
    if lang == SourceLang::Kotlin {
        let head = ["private ", "internal ", "public ", "protected "]
            .iter()
            .find_map(|modifier| head.strip_prefix(modifier))
            .map(str::trim)
            .unwrap_or(head);
        if let Some(rest) = head.strip_prefix("fun ") {
            let rest = rest.trim();
            if rest.starts_with('<') {
                return Some(Err("generic function".to_owned()));
            }
            let Some(open) = rest.find('(') else {
                return Some(Err("function signature".to_owned()));
            };
            let name = rest[..open].trim();
            if !is_ident(name) {
                return Some(Err(
                    "extension function (objects are outside the subset)".to_owned()
                ));
            }
            let Some(close) = rest.rfind(')') else {
                return Some(Err("function signature".to_owned()));
            };
            let tail = rest[close + 1..].trim();
            if tail.starts_with('=') {
                return Some(Err("single-expression function".to_owned()));
            }
            if !tail.is_empty() && !tail.starts_with(':') {
                return Some(Err("function signature".to_owned()));
            }
            if name == "main" && translator.stack.is_empty() {
                if translator.entry_seen {
                    return Some(Err("second entry point".to_owned()));
                }
                translator.entry_seen = true;
                let mut outcome = Outcome::line(
                    "# owtoo: fun main() body follows as top-level code".to_owned(),
                    "scaffolding",
                );
                outcome.push = Some(Block {
                    kind: BlockKind::Entry,
                    indent,
                    function: false,
                    loop_var: None,
                    loop_var_was_declared: false,
                    params: Vec::new(),
                    elixir_scoped: false,
                    loop_block: false,
                });
                outcome.pending_brace = pending_brace;
                return Some(Ok(outcome));
            }
            if !translator.stack.is_empty() {
                return Some(Err("nested function".to_owned()));
            }
            let Some((rendered, names)) = parse_params(lang, &rest[open + 1..close]) else {
                return Some(Err("function parameters".to_owned()));
            };
            let mut outcome =
                Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
            if let Some(block) = outcome.push.as_mut() {
                block.function = true;
            }
            outcome.declare = Some(name.to_owned());
            outcome.params = names;
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
    }

    // Swift: func name(_ a: Type) [-> Type] {
    if lang == SourceLang::Swift {
        let head = [
            "private ",
            "fileprivate ",
            "internal ",
            "public ",
            "protected ",
        ]
        .iter()
        .find_map(|modifier| head.strip_prefix(modifier))
        .map(str::trim)
        .unwrap_or(head);
        if let Some(rest) = head.strip_prefix("func ") {
            let rest = rest.trim();
            let Some(open) = rest.find('(') else {
                return Some(Err("function signature".to_owned()));
            };
            let name = rest[..open].trim();
            if !is_ident(name) {
                return Some(Err("generic function".to_owned()));
            }
            let Some(close) = rest.rfind(')') else {
                return Some(Err("function signature".to_owned()));
            };
            let tail = rest[close + 1..].trim();
            if !tail.is_empty() && !tail.starts_with("->") {
                return Some(Err("function signature".to_owned()));
            }
            if tail.contains("throws") {
                return Some(Err("throws function".to_owned()));
            }
            if !translator.stack.is_empty() {
                return Some(Err("nested function".to_owned()));
            }
            let Some((rendered, names)) = parse_params(lang, &rest[open + 1..close]) else {
                return Some(Err(
                    "function parameters (labeled parameters are outside the subset; use _)"
                        .to_owned(),
                ));
            };
            let mut outcome =
                Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
            if let Some(block) = outcome.push.as_mut() {
                block.function = true;
            }
            outcome.declare = Some(name.to_owned());
            outcome.params = names;
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
    }

    // R: name <- function(params) {
    if lang == SourceLang::R {
        let assignment = head.split_once("<-").or_else(|| head.split_once('='));
        if let Some((name, rest)) = assignment {
            let name = name.trim();
            let rest = rest.trim();
            if is_ident(name) && rest.starts_with("function") {
                let rest = rest.trim_start_matches("function").trim();
                if !rest.starts_with('(') || !rest.ends_with(')') {
                    return Some(Err("function signature".to_owned()));
                }
                if !translator.stack.is_empty() {
                    return Some(Err("nested function".to_owned()));
                }
                let Some((rendered, names)) = parse_params(lang, &rest[1..rest.len() - 1]) else {
                    return Some(Err("function parameters".to_owned()));
                };
                let mut outcome =
                    Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
                if let Some(block) = outcome.push.as_mut() {
                    block.function = true;
                }
                outcome.declare = Some(name.to_owned());
                outcome.params = names;
                outcome.pending_brace = pending_brace;
                return Some(Ok(outcome));
            }
        }
    }

    // Dart/C/C++: [static] ReturnType name(params) {  (main is entry)
    if matches!(lang, SourceLang::Dart | SourceLang::C | SourceLang::Cpp) {
        let prototype = trimmed.ends_with(';') && trimmed.contains('(');
        let sig_head = if prototype {
            trimmed.trim_end_matches(';').trim()
        } else {
            head
        };
        if let Some(open) = sig_head.find('(') {
            if sig_head.ends_with(')') {
                let before = sig_head[..open].trim();
                let tokens: Vec<&str> = before.split_whitespace().collect();
                if tokens.len() >= 2 {
                    let name = tokens[tokens.len() - 1].trim_start_matches('*');
                    let return_ty = tokens[tokens.len() - 2].trim_end_matches("[]");
                    let modifiers = &tokens[..tokens.len() - 2];
                    const MODIFIERS: &[&str] = &["static", "const", "inline", "final"];
                    if is_ident(name)
                        && modifiers.iter().all(|m| MODIFIERS.contains(m))
                        && !before.contains('=')
                    {
                        if lang == SourceLang::Cpp
                            && return_ty == "string"
                            && !translator.using_namespace_std
                        {
                            return Some(Err(
                                "string without std:: (no using namespace std;)".to_owned()
                            ));
                        }
                        let return_ok = JAVA_CSHARP_TYPES.contains(&return_ty)
                            || matches!(return_ty, "void" | "std::string" | "char*")
                            || (return_ty.starts_with("List<") && return_ty.ends_with('>'));
                        if !return_ok {
                            return Some(Err(
                                "function with a custom return type (objects are outside the subset)"
                                    .to_owned(),
                            ));
                        }
                        if prototype {
                            return Some(Err("function prototype".to_owned()));
                        }
                        if lang == SourceLang::Dart && modifiers.contains(&"static") {
                            return Some(Err(
                                "static method (only top-level functions are in the subset)"
                                    .to_owned(),
                            ));
                        }
                        if name == "main" && translator.stack.is_empty() {
                            if translator.entry_seen {
                                return Some(Err("second entry point".to_owned()));
                            }
                            translator.entry_seen = true;
                            let mut outcome = Outcome::line(
                                "# owtoo: main() body follows as top-level code".to_owned(),
                                "scaffolding",
                            );
                            outcome.push = Some(Block {
                                kind: BlockKind::Entry,
                                indent,
                                function: false,
                                loop_var: None,
                                loop_var_was_declared: false,
                                params: Vec::new(),
                                elixir_scoped: false,
                                loop_block: false,
                            });
                            outcome.pending_brace = pending_brace;
                            return Some(Ok(outcome));
                        }
                        if !translator.stack.is_empty() {
                            return Some(Err("nested function/method".to_owned()));
                        }
                        let params = &sig_head[open + 1..sig_head.len() - 1];
                        let (rendered, names) =
                            if params.trim().is_empty() || params.trim() == "void" {
                                (String::new(), Vec::new())
                            } else {
                                match parse_params(lang, params) {
                                    Some(pair) => pair,
                                    None => {
                                        return Some(Err("function parameters".to_owned()));
                                    }
                                }
                            };
                        let mut outcome =
                            Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
                        if let Some(block) = outcome.push.as_mut() {
                            block.function = true;
                        }
                        outcome.declare = Some(name.to_owned());
                        outcome.params = names;
                        outcome.pending_brace = pending_brace;
                        return Some(Ok(outcome));
                    }
                }
            }
        }
    }

    // Keyword-led signatures: def/fn/func/function.
    let keyword_head: Option<&str> = match lang {
        SourceLang::Python | SourceLang::Ruby => head.strip_prefix("def "),
        SourceLang::JavaScript | SourceLang::TypeScript | SourceLang::Php => {
            head.strip_prefix("function ")
        }
        SourceLang::Lua => head
            .strip_prefix("local function ")
            .or_else(|| head.strip_prefix("function ")),
        SourceLang::Go => head.strip_prefix("func "),
        SourceLang::Rust => head
            .strip_prefix("pub fn ")
            .or_else(|| head.strip_prefix("fn ")),
        SourceLang::Java
        | SourceLang::CSharp
        | SourceLang::Perl
        | SourceLang::Kotlin
        | SourceLang::Swift
        | SourceLang::Dart
        | SourceLang::C
        | SourceLang::Cpp
        | SourceLang::R
        | SourceLang::Elixir
        | SourceLang::Shell => None,
    };
    if let Some(rest) = keyword_head {
        if rest.contains('<') {
            return Some(Err("generic function".to_owned()));
        }
        let rest = rest.trim_end_matches(':').trim();
        // Name and parameter list; Rust/TS/Python return types follow `)`.
        let Some(open) = rest.find('(') else {
            // Ruby `def greet` without parentheses.
            if lang == SourceLang::Ruby && is_ident(rest) {
                let mut outcome = Outcome::block(format!("fn {rest}() {{"), "function", indent);
                if let Some(block) = outcome.push.as_mut() {
                    block.function = true;
                }
                outcome.declare = Some(rest.to_owned());
                return Some(Ok(outcome));
            }
            return Some(Err("function signature".to_owned()));
        };
        let name = rest[..open].trim();
        if !is_ident(name) {
            return Some(Err("function signature".to_owned()));
        }
        let Some(close) = rest.rfind(')') else {
            return Some(Err("function signature".to_owned()));
        };
        let params = &rest[open + 1..close];
        let tail = rest[close + 1..].trim();
        if !tail.is_empty()
            && !tail.starts_with("->")
            && !tail.starts_with(':')
            && !(lang == SourceLang::Go && is_ident(tail.trim()))
        {
            return Some(Err("function signature".to_owned()));
        }
        if tail.contains("where") {
            return Some(Err("where clause".to_owned()));
        }
        let Some((rendered, names)) = parse_params(lang, params) else {
            return Some(Err("function parameters".to_owned()));
        };
        if lang == SourceLang::Rust && name == "main" {
            if translator.entry_seen {
                return Some(Err("second entry point".to_owned()));
            }
            translator.entry_seen = true;
            let mut outcome = Outcome::line(
                "# owtoo: fn main() body follows as top-level code".to_owned(),
                "scaffolding",
            );
            outcome.push = Some(Block {
                kind: BlockKind::Entry,
                indent,
                function: false,
                loop_var: None,
                loop_var_was_declared: false,
                params: Vec::new(),
                elixir_scoped: false,
                loop_block: false,
            });
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
        if lang == SourceLang::Go && name == "main" {
            if translator.entry_seen {
                return Some(Err("second entry point".to_owned()));
            }
            translator.entry_seen = true;
            let mut outcome = Outcome::line(
                "# owtoo: func main() body follows as top-level code".to_owned(),
                "scaffolding",
            );
            outcome.push = Some(Block {
                kind: BlockKind::Entry,
                indent,
                function: false,
                loop_var: None,
                loop_var_was_declared: false,
                params: Vec::new(),
                elixir_scoped: false,
                loop_block: false,
            });
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
        let mut outcome = Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
        if let Some(block) = outcome.push.as_mut() {
            block.function = true;
        }
        outcome.declare = Some(name.to_owned());
        outcome.params = names;
        // Python/Ruby/Lua bodies are indent/end-delimited, never pending.
        outcome.pending_brace = pending_brace && lang.brace_blocks();
        if lang == SourceLang::Python && !trimmed.ends_with(':') {
            return Some(Err("function signature".to_owned()));
        }
        return Some(Ok(outcome));
    }

    // Java/C# methods: [modifiers] ReturnType name(params) [{]
    if matches!(lang, SourceLang::Java | SourceLang::CSharp) {
        let open = head.find('(')?;
        if !head.ends_with(')') {
            return None;
        }
        let before = head[..open].trim();
        let tokens: Vec<&str> = before.split_whitespace().collect();
        if tokens.len() < 2 {
            // A lone `name(...)` at wrapper level is a constructor;
            // control-flow keywords are not.
            if tokens.len() == 1
                && is_ident(tokens[0])
                && !matches!(
                    tokens[0],
                    "if" | "while"
                        | "for"
                        | "foreach"
                        | "switch"
                        | "catch"
                        | "using"
                        | "lock"
                        | "return"
                        | "else"
                )
                && !translator.in_body()
            {
                return Some(Err("constructor".to_owned()));
            }
            return None;
        }
        let name = tokens[tokens.len() - 1];
        let return_ty = tokens[tokens.len() - 2].trim_end_matches("[]");
        let modifiers = &tokens[..tokens.len() - 2];
        const MODIFIERS: &[&str] = &[
            "public",
            "private",
            "protected",
            "static",
            "final",
            "async",
            "virtual",
            "override",
            "abstract",
            "sealed",
            "extern",
            "partial",
        ];
        if !is_ident(name) || !modifiers.iter().all(|m| MODIFIERS.contains(m)) {
            return None; // not a method shape; let statements/unsupported decide
        }
        if !(JAVA_CSHARP_TYPES.contains(&return_ty) || return_ty == "void") {
            return Some(Err(
                "method with a custom return type (objects are outside the subset)".to_owned(),
            ));
        }
        if modifiers.contains(&"async") {
            return Some(Err("async method".to_owned()));
        }
        if modifiers
            .iter()
            .any(|m| ["virtual", "override", "abstract", "sealed"].contains(m))
        {
            return Some(Err("virtual/abstract method".to_owned()));
        }
        if head.contains('<') {
            return Some(Err("generic method".to_owned()));
        }
        if translator.in_function() {
            return Some(Err("nested method".to_owned()));
        }
        let params = &head[open + 1..head.len() - 1];
        let is_entry = (lang == SourceLang::Java && name == "main")
            || (lang == SourceLang::CSharp && name == "Main");
        if !modifiers.contains(&"static") {
            return Some(Err(
                "instance method (only static methods are in the subset)".to_owned(),
            ));
        }
        if is_entry {
            if translator.entry_seen {
                return Some(Err("second entry point".to_owned()));
            }
            translator.entry_seen = true;
            let mut outcome = Outcome::line(
                "# owtoo: entry point body follows as top-level code".to_owned(),
                "scaffolding",
            );
            outcome.push = Some(Block {
                kind: BlockKind::Entry,
                indent,
                function: false,
                loop_var: None,
                loop_var_was_declared: false,
                params: Vec::new(),
                elixir_scoped: false,
                loop_block: false,
            });
            outcome.pending_brace = pending_brace;
            return Some(Ok(outcome));
        }
        let Some((rendered, names)) = parse_params(lang, params) else {
            return Some(Err("method parameters".to_owned()));
        };
        let mut outcome = Outcome::block(format!("fn {name}({rendered}) {{"), "function", indent);
        if let Some(block) = outcome.push.as_mut() {
            block.function = true;
        }
        outcome.declare = Some(name.to_owned());
        outcome.params = names;
        outcome.pending_brace = pending_brace;
        return Some(Ok(outcome));
    }
    None
}

/// Counted loop header to `.ow` range: `for (int i = 0; i < 6; i++)`,
/// `for i := 0; i <= n; i++`, `for (let i = 1; i < 6; i += 1)`.
/// Only step +1 and `<`/`<=` are in the subset; anything else blocks.
fn translate_counted_for(lang: SourceLang, line: &str) -> Option<Result<Outcome, String>> {
    let owned;
    let line = if matches!(lang, SourceLang::Php | SourceLang::Perl) {
        owned = line.replace('$', "");
        &owned
    } else {
        line
    };
    let inner = line
        .trim()
        .trim_start_matches("for")
        .trim()
        .trim_start_matches('(')
        .trim_end_matches('{')
        .trim()
        .trim_end_matches(')')
        .trim();
    let parts: Vec<&str> = inner.split(';').map(str::trim).collect();
    if parts.len() != 3 {
        return None;
    }
    let init = parts[0]
        .trim_start_matches("let ")
        .trim_start_matches("var ")
        .trim_start_matches("const ")
        .trim_start_matches("my ")
        .trim_start_matches("auto ")
        .trim_start_matches("unsigned int ")
        .trim_start_matches("unsigned long ")
        .trim_start_matches("long long ");
    // Strip a Java/C# type in the initializer: `int i = 0`.
    let init_owned;
    let init = match init.split_once(char::is_whitespace) {
        Some((ty, rest)) if JAVA_CSHARP_TYPES.contains(&ty.trim_end_matches("[]")) => {
            init_owned = rest.trim().to_owned();
            &init_owned
        }
        _ => init,
    };
    let (var, start) = init.split_once(":=").or_else(|| init.split_once('='))?;
    let var = var.split(':').next().unwrap_or("").trim();
    if !is_ident(var) {
        return None;
    }
    let cond = parts[1].trim();
    let rest = cond.strip_prefix(var)?.trim();
    let (inclusive, end) = if let Some(end) = rest.strip_prefix("<=") {
        (true, end.trim())
    } else if let Some(end) = rest.strip_prefix('<') {
        (false, end.trim())
    } else {
        return Some(Err(
            "counted for with a non-< condition (only i < n / i <= n)".to_owned(),
        ));
    };
    let step = parts[2].trim();
    let step_ok = step == format!("{var}++")
        || step == format!("++{var}")
        || step == format!("{var} += 1")
        || step == format!("{var} = {var} + 1");
    if !step_ok {
        return Some(Err("counted for with a step other than +1".to_owned()));
    }
    let start = convert_expr(lang, start)?;
    let end = convert_expr(lang, end)?;
    let end = if inclusive {
        format!("({end} + 1)")
    } else {
        end
    };
    Some(Ok(Outcome::line(
        format!("for {var} in {start}..{end} {{"),
        "for",
    )))
}

fn loop_outcome(text: String, var: &str, indent: usize, pending_brace: bool) -> Outcome {
    let mut outcome = Outcome::block(text, "for", indent);
    if let Some(block) = outcome.push.as_mut() {
        block.loop_var = Some(var.to_owned());
        block.loop_block = true;
    }
    outcome.pending_brace = pending_brace;
    outcome
}

/// One source line to an outcome, or Err(construct label) when the line is
/// outside the declared subset. Blocking is the point: nothing here
/// silently approximates.
fn translate_line(
    translator: &mut Translator,
    line: &str,
    indent: usize,
) -> Result<Outcome, String> {
    let lang = translator.lang;
    let line = line.trim();

    // --- Scaffolding -------------------------------------------------
    match lang {
        SourceLang::Java if line.starts_with("package ") && line.ends_with(';') => {
            return Ok(Outcome::line(
                "# owtoo: package declaration dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::CSharp if line == "using System;" => {
            return Ok(Outcome::line(
                "# owtoo: using System; dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Go if line == "package main" => {
            return Ok(Outcome::line(
                "# owtoo: package main dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Go if line == "import \"fmt\"" => {
            return Ok(Outcome::line(
                "# owtoo: import \"fmt\" dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Go if line == "import (" => {
            translator.in_go_import_block = true;
            return Ok(Outcome::line(
                "# owtoo: import block".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Php if line == "<?php" || line == "?>" => {
            return Ok(Outcome::line(
                "# owtoo: php open/close tag dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Perl
            if matches!(
                line,
                "use strict;"
                    | "use warnings;"
                    | "use feature 'say';"
                    | "use feature \"say\";"
                    | "use v5.36;"
                    | "use 5.036;"
            ) =>
        {
            return Ok(Outcome::line(
                "# owtoo: perl pragma dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Kotlin if line.starts_with("package ") => {
            return Ok(Outcome::line(
                "# owtoo: package declaration dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Dart if line.starts_with("library ") && line.ends_with(';') => {
            return Ok(Outcome::line(
                "# owtoo: library declaration dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::C | SourceLang::Cpp
            if line.starts_with("#include")
                && [
                    "<stdio.h>",
                    "<stdlib.h>",
                    "<string.h>",
                    "<stdbool.h>",
                    "<math.h>",
                    "<iostream>",
                    "<string>",
                    "<cstdio>",
                    "<cstdlib>",
                    "<cmath>",
                ]
                .iter()
                .any(|header| line.contains(header)) =>
        {
            return Ok(Outcome::line(
                "# owtoo: standard header dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::C | SourceLang::Cpp if line == "#pragma once" => {
            return Ok(Outcome::line(
                "# owtoo: #pragma once dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Cpp if line == "using namespace std;" => {
            translator.using_namespace_std = true;
            return Ok(Outcome::line(
                "# owtoo: using namespace std; dropped".to_owned(),
                "scaffolding",
            ));
        }
        SourceLang::Shell
            if line.starts_with("set -")
                && line
                    .trim_start_matches("set -")
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == ' ') =>
        {
            return Ok(Outcome::line(
                "# owtoo: shell options (set -...) dropped".to_owned(),
                "scaffolding",
            ));
        }
        _ => {}
    }
    if matches!(lang, SourceLang::C | SourceLang::Cpp) && line.starts_with('#') {
        return Err("preprocessor directive".to_owned());
    }
    if translator.in_go_import_block {
        if line == ")" {
            translator.in_go_import_block = false;
            return Ok(Outcome::line(
                "# owtoo: end of import block".to_owned(),
                "scaffolding",
            ));
        }
        if line == "\"fmt\"" {
            return Ok(Outcome::line(
                "# owtoo: import \"fmt\" dropped".to_owned(),
                "scaffolding",
            ));
        }
        return Err("import".to_owned());
    }

    // --- Closing braces / end ----------------------------------------
    if lang.brace_blocks() && line == "}" {
        let Some(top) = translator.stack.last() else {
            return Err("unmatched closing brace".to_owned());
        };
        let mut outcome = match top.kind {
            BlockKind::Normal => Outcome::line("}".to_owned(), "block-close"),
            BlockKind::Entry => {
                Outcome::line("# owtoo: end of entry point".to_owned(), "scaffolding")
            }
            BlockKind::Wrapper => Outcome::line(
                "# owtoo: end of class/namespace wrapper".to_owned(),
                "scaffolding",
            ),
            BlockKind::Blocked => Outcome::line(
                "# owtoo: end of unsupported block".to_owned(),
                "scaffolding",
            ),
        };
        outcome.pop_first = true;
        return Ok(outcome);
    }
    if matches!(
        lang,
        SourceLang::Ruby | SourceLang::Lua | SourceLang::Elixir
    ) && line == "end"
    {
        if translator.stack.is_empty() {
            return Err("unmatched end".to_owned());
        }
        let mut outcome = match translator.stack.last().map(|b| b.kind) {
            Some(BlockKind::Blocked) => Outcome::line(
                "# owtoo: end of unsupported block".to_owned(),
                "scaffolding",
            ),
            Some(BlockKind::Wrapper) => {
                Outcome::line("# owtoo: end of module wrapper".to_owned(), "scaffolding")
            }
            Some(BlockKind::Entry) => {
                Outcome::line("# owtoo: end of entry point".to_owned(), "scaffolding")
            }
            _ => Outcome::line("}".to_owned(), "block-close"),
        };
        outcome.pop_first = true;
        return Ok(outcome);
    }

    if lang == SourceLang::Shell && matches!(line, "fi" | "done" | "}") {
        let Some(top) = translator.stack.last() else {
            return Err(format!("unmatched {line}"));
        };
        if line == "}" && !top.function && top.kind != BlockKind::Blocked {
            return Err("unmatched }".to_owned());
        }
        if line != "}" && top.function {
            return Err(format!("unmatched {line}"));
        }
        let mut outcome = if top.kind == BlockKind::Blocked {
            Outcome::line(
                "# owtoo: end of unsupported block".to_owned(),
                "scaffolding",
            )
        } else {
            Outcome::line("}".to_owned(), "block-close")
        };
        outcome.pop_first = true;
        return Ok(outcome);
    }
    // A return from the entry point was already emitted as a comment;
    // anything else inside the entry body would be unreachable.
    if translator.entry_returned
        && translator
            .stack
            .iter()
            .any(|block| block.kind == BlockKind::Entry)
    {
        return Err("unreachable statement after entry-point return".to_owned());
    }
    // Same for an implicit return (Elixir/R/Perl bare expression): a
    // further statement in the same function body would never run in
    // the source either, so the bare expression was not the last one.
    if translator.implicit_returned_at == Some(translator.stack.len()) && translator.in_function() {
        return Err(
            "statement after implicit return (only the last expression returns)".to_owned(),
        );
    }

    // --- Signatures and wrappers (validate themselves) ----------------
    if let Some(result) = parse_signature(translator, line, indent) {
        return result;
    }

    // Perl `my ($a, $b) = @_;` / Shell `local a=$1` parameter lines:
    // the names are already the .ow function's parameters (pre-scan),
    // so the line becomes a comment. Anything else using @_/$1 blocks
    // in the scan below.
    if lang == SourceLang::Perl && line.starts_with("my (") && line.contains("= @_;") {
        let names: Vec<String> = line
            .trim_start_matches("my (")
            .split(')')
            .next()
            .unwrap_or("")
            .split(',')
            .map(|n| n.trim().trim_start_matches('$').to_owned())
            .collect();
        if names == translator.current_function_params() {
            return Ok(Outcome::line(
                format!("# owtoo: parameters {}", names.join(", ")),
                "variable",
            ));
        }
        return Err("argument unpacking that does not match the subroutine".to_owned());
    }
    if lang == SourceLang::Shell && line.starts_with("local ") {
        let rest = line
            .trim_start_matches("local ")
            .trim()
            .trim_end_matches(';');
        if let Some((name, value)) = rest.split_once('=') {
            let value = value.trim().trim_matches('"');
            if let Some(position) = value
                .strip_prefix('$')
                .and_then(|n| n.parse::<usize>().ok())
            {
                let params = translator.current_function_params();
                if position >= 1
                    && params.get(position - 1).map(String::as_str) == Some(name.trim())
                {
                    return Ok(Outcome::line(
                        format!("# owtoo: parameter {}", name.trim()),
                        "variable",
                    ));
                }
                return Err("positional parameter that does not match the function".to_owned());
            }
        }
    }

    // --- Unsupported scan ---------------------------------------------
    let bare_owned;
    let bare = if lang == SourceLang::Shell {
        bare_owned = strip_strings(line).replace("$((", "");
        &bare_owned
    } else {
        bare_owned = strip_strings(line);
        &bare_owned
    };
    for (needle, label) in unsupported_needles(lang) {
        // Import-like needles only count at the start of a line, so a
        // Python variable named `from` or a call argument cannot block.
        let start_only = matches!(
            *needle,
            "import " | "from " | "export " | "using " | "use " | "package "
        );
        let hit = if start_only {
            bare.starts_with(needle)
        } else {
            contains_needle(bare, needle)
        };
        if hit {
            return Err((*label).to_owned());
        }
    }
    // A macro call other than println!/print! (Rust).
    if lang == SourceLang::Rust {
        let bytes: Vec<char> = bare.chars().collect();
        for (i, ch) in bytes.iter().enumerate() {
            if *ch == '!'
                && bytes.get(i + 1) == Some(&'(')
                && !bare[..bare.char_indices().nth(i).map(|(b, _)| b).unwrap_or(0)]
                    .ends_with("println")
                && !bare[..bare.char_indices().nth(i).map(|(b, _)| b).unwrap_or(0)]
                    .ends_with("print")
            {
                return Err("macro call".to_owned());
            }
        }
    }

    if lang == SourceLang::Shell {
        // Redirection and background jobs, outside arithmetic.
        let mut scrubbed = bare.clone();
        while let Some(start) = scrubbed.find("((") {
            match scrubbed[start..].find("))") {
                Some(end) => {
                    scrubbed.replace_range(start..start + end + 2, "");
                }
                None => break,
            }
        }
        while let Some(start) = scrubbed.find("[[") {
            match scrubbed[start..].find("]]") {
                Some(end) => {
                    scrubbed.replace_range(start..start + end + 2, "");
                }
                None => break,
            }
        }
        if scrubbed.contains('>') || scrubbed.contains('<') {
            return Err("redirection".to_owned());
        }
        if scrubbed.replace("&&", "").contains('&') {
            return Err("background job".to_owned());
        }
    }

    // --- Context guards ------------------------------------------------
    if matches!(lang, SourceLang::Java | SourceLang::CSharp)
        && translator.wrapper_seen
        && !translator.in_body()
    {
        // Directly inside the wrapper only static fields may appear;
        // methods were handled above.
        if let Some(result) = parse_typed_decl(lang, line, true, translator.using_namespace_std) {
            return match result {
                Ok(outcome) => {
                    if line.contains("static ") {
                        Ok(outcome)
                    } else {
                        Err("instance field (only static fields are in the subset)".to_owned())
                    }
                }
                Err(label) => Err(label),
            };
        }
        return Err("class member (only static methods/fields are in the subset)".to_owned());
    }
    if lang == SourceLang::Rust && translator.stack.is_empty() {
        return Err("top-level item (only fn definitions are in the subset)".to_owned());
    }
    if lang == SourceLang::Elixir
        && translator
            .stack
            .last()
            .is_some_and(|block| block.kind == BlockKind::Wrapper)
    {
        return Err("module-level statement (only def/defp are in the subset)".to_owned());
    }
    if matches!(
        lang,
        SourceLang::Dart | SourceLang::C | SourceLang::Cpp | SourceLang::Kotlin
    ) && translator.stack.is_empty()
    {
        // Only declarations and function definitions live at the top
        // level of these languages; statements belong in main/a function.
        let typed = matches!(lang, SourceLang::Dart | SourceLang::C | SourceLang::Cpp)
            && parse_typed_decl(lang, line, true, translator.using_namespace_std).is_some();
        let declared = matches!(parse_declaration(translator, line), Ok(Some(_)));
        if !typed && !declared {
            return Err(
                "top-level statement (only declarations and functions are in the subset)"
                    .to_owned(),
            );
        }
    }

    // --- Print forms ----------------------------------------------------
    if let Some(outcome) = parse_print(translator, line)? {
        return Ok(outcome);
    }

    // --- Return / break / continue --------------------------------------
    if lang == SourceLang::Elixir && (line == "return" || line.starts_with("return ")) {
        return Err("return (Elixir returns the last expression)".to_owned());
    }
    let return_value: Option<Option<&str>> = if line == "return" || line == "return;" {
        Some(None)
    } else if let Some(rest) = line.strip_prefix("return ") {
        Some(Some(rest.trim().trim_end_matches(';').trim()))
    } else if lang == SourceLang::R && line.starts_with("return(") && line.ends_with(')') {
        let inner = line["return(".len()..line.len() - 1].trim();
        Some(if inner.is_empty() { None } else { Some(inner) })
    } else {
        None
    };
    if let Some(value) = return_value {
        if lang == SourceLang::Shell {
            // Shell functions return an exit status, not a value.
            if !translator.in_function() {
                return Err("return outside a function".to_owned());
            }
            return match value {
                None | Some("0") => Ok(Outcome::line("return".to_owned(), "return")),
                Some(_) => Err("return with an exit code".to_owned()),
            };
        }
        let in_entry = translator
            .stack
            .iter()
            .any(|block| block.kind == BlockKind::Entry);
        if in_entry && !translator.in_function() {
            // .ow return is function-only; an entry-point return ends
            // the program, so it becomes a comment and later entry
            // statements block as unreachable (guard above).
            if !translator
                .stack
                .last()
                .is_some_and(|block| block.kind == BlockKind::Entry)
            {
                return Err("return from the entry point inside a block".to_owned());
            }
            match value {
                None | Some("0") => {
                    translator.entry_returned = true;
                    return Ok(Outcome::line(
                        "# owtoo: return from entry point".to_owned(),
                        "return",
                    ));
                }
                Some(_) => return Err("entry-point exit code".to_owned()),
            }
        }
        if !translator.in_function()
            && !matches!(lang, SourceLang::Ruby | SourceLang::Lua | SourceLang::Php)
        {
            return Err("return outside a function".to_owned());
        }
        return Ok(match value {
            None => Outcome::line("return".to_owned(), "return"),
            Some(rest) => {
                let expr = convert_expr_with(
                    lang,
                    rest,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "return expression".to_owned())?;
                Outcome::line(format!("return {expr}"), "return")
            }
        });
    }
    let jump = match line {
        "break" | "break;" => Some("break"),
        "continue" | "continue;" => Some("continue"),
        // Perl last/next, R next.
        "last" | "last;" if lang == SourceLang::Perl => Some("break"),
        "next" | "next;" if matches!(lang, SourceLang::Perl | SourceLang::R) => Some("continue"),
        _ => None,
    };
    if let Some(jump) = jump {
        let in_loop = translator
            .stack
            .iter()
            .rev()
            .take_while(|block| !block.function)
            .any(|block| block.loop_block);
        if !in_loop {
            return Err(format!("{jump} outside a loop"));
        }
        return Ok(Outcome::line(jump.to_owned(), "jump"));
    }
    if line.starts_with("break ") || line.starts_with("continue ") {
        return Err("labeled break/continue".to_owned());
    }

    // --- if / else if / else / while ------------------------------------
    if let Some(outcome) = parse_conditional(translator, line, indent)? {
        return Ok(outcome);
    }

    // --- Loops ------------------------------------------------------------
    if let Some(outcome) = parse_loop(translator, line, indent)? {
        return Ok(outcome);
    }

    // --- Declarations -------------------------------------------------------
    if matches!(
        lang,
        SourceLang::Java | SourceLang::CSharp | SourceLang::Dart | SourceLang::C | SourceLang::Cpp
    ) {
        let allow_static =
            translator.stack.is_empty() && matches!(lang, SourceLang::C | SourceLang::Cpp);
        if let Some(result) =
            parse_typed_decl(lang, line, allow_static, translator.using_namespace_std)
        {
            return result;
        }
    }
    if let Some(outcome) = parse_declaration(translator, line)? {
        return Ok(outcome);
    }

    // --- Assignments ---------------------------------------------------------
    if let Some(outcome) = parse_assignment(translator, line)? {
        return Ok(outcome);
    }

    // --- Expression statement --------------------------------------------------
    let statement = line.trim_end_matches(';').trim();
    if lang == SourceLang::Shell {
        // A shell statement is a function call or an external command;
        // only calls to functions defined in the file translate.
        let words = split_shell_words(statement).ok_or_else(|| "shell command line".to_owned())?;
        let Some(name) = words.first() else {
            return Err("unrecognized statement".to_owned());
        };
        if !translator.functions.contains(name) {
            return Err(format!(
                "external command `{name}` (only functions defined in the file are in the subset)"
            ));
        }
        let mut args = Vec::new();
        for word in &words[1..] {
            args.push(
                convert_shell_word(translator, word).ok_or_else(|| "call argument".to_owned())?,
            );
        }
        return Ok(Outcome::line(
            format!("{name}({})", args.join(", ")),
            "call",
        ));
    }
    // Elixir/R/Perl: a bare expression directly in a function body is
    // the implicit return value. It becomes an explicit `return`, and
    // the guard above blocks any statement that follows it in the same
    // body (which would prove it was not the last expression).
    let implicit_return = matches!(lang, SourceLang::Elixir | SourceLang::R | SourceLang::Perl)
        && translator.stack.last().is_some_and(|block| block.function);
    if statement.contains('(') && statement.ends_with(')') {
        // A call statement. Dotted calls were rejected inside convert_expr
        // except Math.max/min/abs and the print forms handled above.
        let expr = convert_expr_with(
            lang,
            statement,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "call".to_owned())?;
        if lang == SourceLang::Rust && !line.ends_with(';') && translator.in_function() {
            return Err("implicit return (add `return ...;`)".to_owned());
        }
        if implicit_return {
            translator.implicit_returned_at = Some(translator.stack.len());
            return Ok(Outcome::line(format!("return {expr}"), "return"));
        }
        return Ok(Outcome::line(expr, "call"));
    }
    if implicit_return {
        let expr = convert_expr_with(
            lang,
            statement,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "implicit return expression".to_owned())?;
        translator.implicit_returned_at = Some(translator.stack.len());
        return Ok(Outcome::line(format!("return {expr}"), "return"));
    }
    if matches!(lang, SourceLang::Rust | SourceLang::Ruby) && translator.in_function() {
        // A bare expression as a function body's last line is an implicit
        // return in Rust/Ruby; emitting it would silently drop the value.
        return Err("implicit return (add `return ...;`)".to_owned());
    }
    if is_ident(statement) || statement.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        // Bare expression statement (Python/JS/TS): value discarded there
        // and in .ow alike.
        let expr = convert_expr_with(
            lang,
            statement,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "statement".to_owned())?;
        return Ok(Outcome::line(expr, "statement"));
    }
    Err(format!("unrecognized {}", guess_construct(line)))
}

/// Split a shell command line into words, keeping quotes and
/// `$((...))` arithmetic together.
fn split_shell_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0i32;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q && q == '"' && current.ends_with("\\\"") {
                    // escaped quote inside double quotes: keep going
                } else if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                '(' => {
                    depth += 1;
                    current.push(ch);
                }
                ')' => {
                    depth -= 1;
                    current.push(ch);
                }
                '\\' => {
                    current.push(ch);
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                c if c.is_whitespace() && depth == 0 => {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if quote.is_some() || depth != 0 {
        return None;
    }
    if !current.is_empty() {
        words.push(current);
    }
    Some(words)
}

/// One shell word as a `.ow` expression: quoted text, `$var`,
/// `$((arithmetic))`, a number, or a bare word (literal text).
fn convert_shell_word(translator: &Translator, word: &str) -> Option<String> {
    let word = word.trim();
    if word.is_empty() || word.starts_with('~') {
        return None;
    }
    if word.starts_with('"') || word.starts_with('\'') || word.starts_with('$') {
        let converted = convert_expr_with(
            SourceLang::Shell,
            word,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )?;
        // "$total" / "${xs[0]}" expand to the value itself.
        if let Some(inner) = converted
            .strip_prefix("\"${")
            .and_then(|rest| rest.strip_suffix("}\""))
        {
            return Some(inner.to_owned());
        }
        return Some(converted);
    }
    if word
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
        && word.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return Some(word.to_owned());
    }
    if word.contains('*') || word.contains('?') || word.contains('[') {
        return None; // glob expansion is outside the subset
    }
    // Bare word: literal text, with $var expansion still applying.
    let unescaped = word.replace("\\ ", " ").replace("\\$", "$");
    let quoted = format!(
        "\"{}\"",
        unescaped.replace('\\', "\\\\").replace('"', "\\\"")
    );
    convert_expr_with(
        SourceLang::Shell,
        &quoted,
        &translator.string_vars,
        translator.module_name.as_deref(),
    )
}

/// C/Shell `printf("total=%d\n", total)`: plain %d/%i/%u/%f/%g/%s and
/// %% only, and the format must end with `\n` (.ow print adds one).
/// Width/precision/flags and %c block instead of being approximated.
fn convert_printf(translator: &Translator, args: &[String]) -> Result<String, String> {
    let lang = translator.lang;
    let format = args
        .first()
        .ok_or_else(|| "printf format".to_owned())?
        .trim();
    let format = convert_single_quotes(format).ok_or_else(|| "printf format".to_owned())?;
    let inner = format
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| "printf format (a string literal is required)".to_owned())?;
    let inner = inner
        .strip_suffix("\\n")
        .ok_or_else(|| "printf without a trailing \\n".to_owned())?;
    let mut pieces: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut next_arg = 1usize;
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            text.push(ch);
            continue;
        }
        match chars.next() {
            Some('%') => text.push('%'),
            Some(spec) if "diufgs".contains(spec) => {
                if !text.is_empty() {
                    pieces.push(format!("\"{text}\""));
                    text = String::new();
                }
                let arg = args
                    .get(next_arg)
                    .ok_or_else(|| "printf argument count".to_owned())?;
                next_arg += 1;
                let converted = if lang == SourceLang::Shell {
                    convert_shell_word(translator, arg)
                } else {
                    convert_expr_with(
                        lang,
                        arg,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                }
                .ok_or_else(|| "printf argument".to_owned())?;
                pieces.push(format!("str({converted})"));
            }
            _ => return Err("formatted printf (width/precision/flags/%c)".to_owned()),
        }
    }
    if next_arg != args.len() {
        return Err("printf argument count".to_owned());
    }
    if !text.is_empty() {
        pieces.push(format!("\"{text}\""));
    }
    if pieces.is_empty() {
        return Ok("\"\"".to_owned());
    }
    Ok(pieces.join(" + "))
}

/// Strip a trailing `\n` escape from a converted string literal.
fn strip_trailing_newline(converted: &str) -> Option<String> {
    let inner = converted.strip_prefix('"')?.strip_suffix('"')?;
    let stripped = inner.strip_suffix("\\n")?;
    Some(format!("\"{stripped}\""))
}

fn parse_print(translator: &Translator, line: &str) -> Result<Option<Outcome>, String> {
    let lang = translator.lang;
    let string_vars = &translator.string_vars;
    let module_name = translator.module_name.as_deref();
    let print_outcome = |expr: String| Outcome::line(format!("print {expr}"), "print");
    // Prefix forms without parentheses: puts x / echo x / print x (Ruby/PHP/Lua)
    if matches!(lang, SourceLang::Ruby | SourceLang::Php | SourceLang::Lua) {
        for prefix in ["puts ", "echo ", "print "] {
            if let Some(rest) = line.strip_prefix(prefix) {
                let expr = convert_expr_with(lang, rest, string_vars, module_name)
                    .ok_or_else(|| "print expression".to_owned())?;
                return Ok(Some(print_outcome(expr)));
            }
        }
    }
    // Perl print/say: print needs its newline in the subset, say adds one.
    if lang == SourceLang::Perl {
        for (prefix, adds_newline) in [
            ("say ", true),
            ("say(", true),
            ("print ", false),
            ("print(", false),
        ] {
            if let Some(rest) = line.strip_prefix(prefix) {
                let rest = rest.trim().trim_end_matches(';').trim();
                let rest = if prefix.ends_with('(') {
                    rest.strip_suffix(')')
                        .ok_or_else(|| "print statement".to_owned())?
                } else {
                    rest
                };
                if rest.split_whitespace().next().is_some_and(|word| {
                    word.chars().all(|c| c.is_ascii_uppercase() || c == '_') && rest.contains(' ')
                }) {
                    return Err("print to a filehandle".to_owned());
                }
                let mut args = split_top_level(rest, ',');
                // print $total . "\n"; / print $total, "\n";
                if !adds_newline {
                    if let Some(last) = args.last() {
                        if last.trim() == "\"\\n\"" && args.len() > 1 {
                            args.pop();
                        } else if let Some(parts) = split_concat(last, ".") {
                            if parts.last().map(|p| p.trim()) == Some("\"\\n\"") {
                                let joined = parts[..parts.len() - 1].join(" . ");
                                let last_index = args.len() - 1;
                                args[last_index] = joined;
                            }
                        }
                    }
                }
                let mut pieces = Vec::new();
                for arg in &args {
                    let converted = convert_expr_with(lang, arg, string_vars, module_name)
                        .ok_or_else(|| "print expression".to_owned())?;
                    pieces.push(converted);
                }
                if !adds_newline {
                    // The newline must be visible: a trailing \n in the
                    // last literal, already stripped above as its own
                    // argument, or nothing (then it blocks).
                    let last = pieces.last().cloned().unwrap_or_default();
                    if let Some(stripped) = strip_trailing_newline(&last) {
                        let last_index = pieces.len() - 1;
                        pieces[last_index] = stripped;
                    } else if args.len() == split_top_level(rest, ',').len()
                        && !rest.contains("\"\\n\"")
                    {
                        return Err("print without a newline (use say or add \\n)".to_owned());
                    }
                }
                let expr = if pieces.len() == 1 {
                    pieces.remove(0)
                } else {
                    pieces
                        .iter()
                        .map(|piece| {
                            if piece.starts_with('"') || piece.starts_with("str(") {
                                piece.clone()
                            } else {
                                format!("str({piece})")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" + ")
                };
                return Ok(Some(print_outcome(expr)));
            }
        }
    }
    // Kotlin/Swift/Dart print forms.
    if lang == SourceLang::Kotlin && line.starts_with("print(") {
        return Err("print without a newline (use println)".to_owned());
    }
    if matches!(
        lang,
        SourceLang::Kotlin | SourceLang::Swift | SourceLang::Dart
    ) {
        let prefix = if lang == SourceLang::Kotlin {
            "println("
        } else {
            "print("
        };
        if let Some(rest) = line.strip_prefix(prefix) {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "print statement".to_owned())?;
            if lang != SourceLang::Swift && split_top_level(inner, ',').len() > 1 {
                return Err("print with several arguments".to_owned());
            }
            let expr = convert_print_args(lang, inner, string_vars, module_name)
                .ok_or_else(|| "print expression".to_owned())?;
            return Ok(Some(print_outcome(expr)));
        }
    }
    // C/C++ printf/puts and C++ cout chains.
    if matches!(lang, SourceLang::C | SourceLang::Cpp) {
        if let Some(rest) = line.strip_prefix("printf(") {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "printf statement".to_owned())?;
            let args = split_top_level(inner, ',');
            return Ok(Some(print_outcome(convert_printf(translator, &args)?)));
        }
        if let Some(rest) = line.strip_prefix("puts(") {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "puts statement".to_owned())?;
            if split_top_level(inner, ',').len() > 1 {
                return Err("puts with several arguments".to_owned());
            }
            let expr = convert_expr_with(lang, inner, string_vars, module_name)
                .ok_or_else(|| "puts expression".to_owned())?;
            return Ok(Some(print_outcome(expr)));
        }
        if lang == SourceLang::Cpp {
            let chain = line.strip_prefix("std::cout").or_else(|| {
                if translator.using_namespace_std {
                    line.strip_prefix("cout")
                } else {
                    None
                }
            });
            if let Some(rest) = chain {
                let rest = rest.trim().trim_end_matches(';').trim();
                let Some(rest) = rest.strip_prefix("<<") else {
                    return Err("cout statement".to_owned());
                };
                let segments =
                    split_concat(rest, "<<").unwrap_or_else(|| vec![rest.trim().to_owned()]);
                let (last, body) = segments
                    .split_last()
                    .ok_or_else(|| "cout statement".to_owned())?;
                if !matches!(last.trim(), "std::endl" | "endl" | "\"\\n\"") {
                    return Err("cout without std::endl".to_owned());
                }
                let mut pieces = Vec::new();
                for segment in body {
                    if matches!(segment.trim(), "std::endl" | "endl") {
                        return Err("cout with std::endl in the middle".to_owned());
                    }
                    let converted = convert_expr_with(lang, segment, string_vars, module_name)
                        .ok_or_else(|| "cout expression".to_owned())?;
                    if converted.starts_with('"') || converted.starts_with("str(") {
                        pieces.push(converted);
                    } else {
                        pieces.push(format!("str({converted})"));
                    }
                }
                let expr = if pieces.is_empty() {
                    "\"\"".to_owned()
                } else {
                    pieces.join(" + ")
                };
                return Ok(Some(print_outcome(expr)));
            }
            if line.starts_with("cout") && !translator.using_namespace_std {
                return Err("cout without std:: (no using namespace std;)".to_owned());
            }
            if line.starts_with("std::cin") || line.starts_with("cin") {
                return Err("cin (input)".to_owned());
            }
        }
    }
    // R print/cat. print() adds R's [1] prefix there; the subset maps
    // it to plain .ow print and declares the difference.
    if lang == SourceLang::R {
        if let Some(rest) = line.strip_prefix("print(") {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "print statement".to_owned())?;
            if split_top_level(inner, ',').len() > 1 {
                return Err("print with several arguments".to_owned());
            }
            let expr = convert_expr_with(lang, inner, string_vars, module_name)
                .ok_or_else(|| "print expression".to_owned())?;
            return Ok(Some(print_outcome(expr)));
        }
        if let Some(rest) = line.strip_prefix("cat(") {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "cat statement".to_owned())?;
            let mut args = if inner.trim().is_empty() {
                Vec::new()
            } else {
                split_top_level(inner, ',')
            };
            let mut joiner = " + \" \" + ";
            if let Some(position) = args.iter().position(|a| a.trim().starts_with("sep")) {
                let sep = args.remove(position);
                let value = sep
                    .split_once('=')
                    .map(|(_, value)| value.trim())
                    .unwrap_or("");
                joiner = match value {
                    "\"\"" => " + ",
                    "\" \"" => " + \" \" + ",
                    _ => return Err("cat with a sep argument".to_owned()),
                };
            }
            if args.last().map(|a| a.trim()) == Some("\"\\n\"") {
                args.pop();
            }
            if args.is_empty() {
                return Ok(Some(print_outcome("\"\"".to_owned())));
            }
            let mut pieces = Vec::new();
            for arg in &args {
                let converted = convert_expr_with(lang, arg, string_vars, module_name)
                    .ok_or_else(|| "cat expression".to_owned())?;
                pieces.push(format!("str({converted})"));
            }
            return Ok(Some(print_outcome(pieces.join(joiner))));
        }
    }
    // Elixir IO.puts; other IO members block.
    if lang == SourceLang::Elixir && line.starts_with("IO.") {
        if let Some(rest) = line.strip_prefix("IO.puts(") {
            let inner = rest
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "IO.puts statement".to_owned())?;
            if split_top_level(inner, ',').len() > 1 {
                return Err("IO.puts with several arguments".to_owned());
            }
            let expr = convert_expr_with(lang, inner, string_vars, module_name)
                .ok_or_else(|| "IO.puts expression".to_owned())?;
            return Ok(Some(print_outcome(expr)));
        }
        if line.starts_with("IO.write") {
            return Err("IO.write without a newline (use IO.puts)".to_owned());
        }
        return Err("IO member (only IO.puts is in the subset)".to_owned());
    }
    // Shell echo/printf.
    if lang == SourceLang::Shell {
        if line == "echo" || line.starts_with("echo ") {
            let words = split_shell_words(line).ok_or_else(|| "echo statement".to_owned())?;
            let args = &words[1..];
            if args
                .first()
                .is_some_and(|w| matches!(w.as_str(), "-n" | "-e" | "-E"))
            {
                return Err("echo flag".to_owned());
            }
            if args.is_empty() {
                return Ok(Some(print_outcome("\"\"".to_owned())));
            }
            let mut pieces = Vec::new();
            for word in args {
                let converted = convert_shell_word(translator, word)
                    .ok_or_else(|| "echo argument".to_owned())?;
                pieces.push(converted);
            }
            if pieces.len() == 1 {
                return Ok(Some(print_outcome(pieces.remove(0))));
            }
            let pieces: Vec<String> = pieces.iter().map(|piece| format!("str({piece})")).collect();
            return Ok(Some(print_outcome(pieces.join(" + \" \" + "))));
        }
        if line.starts_with("printf ") {
            let words = split_shell_words(line).ok_or_else(|| "printf statement".to_owned())?;
            return Ok(Some(print_outcome(convert_printf(
                translator,
                &words[1..],
            )?)));
        }
    }
    let call_forms: &[(&str, bool)] = match lang {
        // (prefix, is_format_print)
        SourceLang::Python | SourceLang::Lua => &[("print(", false)],
        SourceLang::JavaScript | SourceLang::TypeScript => &[("console.log(", false)],
        SourceLang::Go => &[("fmt.Println(", false), ("fmt.Print(", false)],
        SourceLang::Ruby => &[("puts(", false), ("print(", false)],
        SourceLang::Php => &[("echo(", false), ("print(", false)],
        SourceLang::Java => &[("System.out.println(", false), ("System.out.print(", false)],
        SourceLang::CSharp => &[("Console.WriteLine(", true), ("Console.Write(", true)],
        SourceLang::Rust => &[("println!(", true), ("print!(", true)],
        _ => &[],
    };
    for (prefix, is_format) in call_forms {
        if let Some(rest) = line.strip_prefix(prefix) {
            let inner = rest
                .trim_end_matches(';')
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| "print statement".to_owned())?;
            let expr = if *is_format
                && (lang == SourceLang::Rust || split_top_level(inner, ',').len() > 1)
            {
                convert_format_print(lang, inner, string_vars, module_name)
            } else {
                convert_print_args(lang, inner, string_vars, module_name)
            }
            .ok_or_else(|| "print expression".to_owned())?;
            return Ok(Some(print_outcome(expr)));
        }
    }
    if lang == SourceLang::CSharp && line.starts_with("Console.") {
        return Err("Console member (only WriteLine/Write are in the subset)".to_owned());
    }
    if lang == SourceLang::Java && line.starts_with("System.") {
        return Err("System member (only System.out.println/print are in the subset)".to_owned());
    }
    Ok(None)
}

/// Extract a condition from `if (cond) {`, `if cond:`, `if cond {`,
/// `while cond do` and friends, plus whether the brace is pending.
fn condition_of(
    lang: SourceLang,
    rest: &str,
    string_vars: &BTreeSet<String>,
    module_name: Option<&str>,
) -> Option<(String, bool)> {
    let mut rest = rest.trim();
    let mut pending_brace = false;
    if lang.brace_blocks() {
        match rest.strip_suffix('{') {
            Some(stripped) => rest = stripped.trim(),
            None => pending_brace = true,
        }
    } else {
        let base = rest.trim_end_matches(':').trim();
        rest = base
            .strip_suffix(" do")
            .or_else(|| base.strip_suffix(" then"))
            .map(str::trim)
            .unwrap_or(base);
        if rest == "do" {
            return None;
        }
    }
    // Parenthesized condition (Java/C#/JS/TS/Go/PHP): strip one pair only
    // when it wraps the whole condition.
    if rest.starts_with('(') && rest.ends_with(')') {
        let inner = &rest[1..rest.len() - 1];
        {
            let bare = strip_strings(inner);
            let mut depth = 0i32;
            let mut wraps = true;
            for ch in bare.chars() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth < 0 {
                            wraps = false;
                        }
                    }
                    _ => {}
                }
            }
            if wraps && depth == 0 {
                rest = inner.trim();
            }
        }
    }
    let expr = convert_expr_with(lang, rest, string_vars, module_name)?;
    Some((expr, pending_brace))
}

/// Shell test condition: `[ "$total" -gt 10 ]`, `[[ $label == big ]]`,
/// `(( total > 10 ))`, optionally negated and combined with &&/|| in
/// `[[ ]]`. File/string emptiness tests block.
fn convert_shell_test(translator: &Translator, cond: &str) -> Option<String> {
    let cond = cond.trim();
    if let Some(rest) = cond.strip_prefix("! ") {
        let inner = convert_shell_test(translator, rest)?;
        return Some(format!("not ({inner})"));
    }
    if let Some(inner) = cond
        .strip_prefix("((")
        .and_then(|rest| rest.strip_suffix("))"))
    {
        return convert_expr_with(
            SourceLang::Shell,
            inner.trim(),
            &translator.string_vars,
            translator.module_name.as_deref(),
        );
    }
    let (inner, double) = if let Some(inner) = cond
        .strip_prefix("[[")
        .and_then(|rest| rest.strip_suffix("]]"))
    {
        (inner.trim(), true)
    } else {
        let inner = cond
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))?;
        (inner.trim(), false)
    };
    // Split [[ a && b || c ]] at the top level, keeping operators.
    let mut parts: Vec<(Option<&str>, &str)> = Vec::new();
    let mut rest = inner;
    loop {
        let and_at = rest.find(" && ");
        let or_at = rest.find(" || ");
        let (at, op) = match (and_at, or_at) {
            (Some(a), Some(o)) if a < o => (a, "and"),
            (Some(_), Some(o)) => (o, "or"),
            (Some(a), None) => (a, "and"),
            (None, Some(o)) => (o, "or"),
            (None, None) => break,
        };
        if !double {
            return None;
        }
        parts.push((None, rest[..at].trim()));
        rest = rest[at + 4..].trim();
        // Remember the operator on the following part via a marker.
        parts.push((Some(op), ""));
    }
    parts.push((None, rest));
    let mut rendered = String::new();
    let mut pending_op: Option<&str> = None;
    for (op, part) in parts {
        if let Some(op) = op {
            pending_op = Some(op);
            continue;
        }
        let words = split_shell_words(part)?;
        if words.len() != 3 {
            return None;
        }
        let operator = match words[1].as_str() {
            "-eq" | "=" | "==" => "==",
            "-ne" | "!=" => "!=",
            "-lt" => "<",
            "-le" => "<=",
            "-gt" => ">",
            "-ge" => ">=",
            "<" if double => "<",
            ">" if double => ">",
            _ => return None,
        };
        let lhs = convert_shell_word(translator, &words[0])?;
        let rhs = convert_shell_word(translator, &words[2])?;
        if let Some(op) = pending_op.take() {
            rendered.push_str(&format!(" {op} "));
        }
        rendered.push_str(&format!("({lhs} {operator} {rhs})"));
    }
    Some(rendered)
}

fn parse_shell_conditional(
    translator: &Translator,
    line: &str,
    indent: usize,
) -> Result<Option<Outcome>, String> {
    if line == "else" {
        let mut outcome = Outcome::block("} else {".to_owned(), "if", indent);
        outcome.pop_first = true;
        return Ok(Some(outcome));
    }
    for (keyword, construct, pop_first) in [
        ("if ", "if", false),
        ("elif ", "if", true),
        ("while ", "while", false),
    ] {
        if let Some(rest) = line.strip_prefix(keyword) {
            let terminator = if construct == "while" {
                "; do"
            } else {
                "; then"
            };
            let Some(cond) = rest.strip_suffix(terminator) else {
                return Err(format!(
                    "{construct} header (expected `{keyword}...{terminator}` on one line)"
                ));
            };
            let expr = convert_shell_test(translator, cond.trim())
                .ok_or_else(|| format!("{construct} condition"))?;
            let text = if pop_first {
                format!("}} else if {expr} {{")
            } else {
                format!("{construct} {expr} {{")
            };
            let mut outcome = Outcome::block(text, construct, indent);
            outcome.pop_first = pop_first;
            if construct == "while" {
                if let Some(block) = outcome.push.as_mut() {
                    block.loop_block = true;
                }
            }
            return Ok(Some(outcome));
        }
    }
    Ok(None)
}

fn parse_conditional(
    translator: &Translator,
    line: &str,
    indent: usize,
) -> Result<Option<Outcome>, String> {
    let lang = translator.lang;
    if lang == SourceLang::Shell {
        return parse_shell_conditional(translator, line, indent);
    }
    // R repeat { ... } is a loop with break.
    if lang == SourceLang::R && (line == "repeat {" || line == "repeat") {
        let mut outcome = Outcome::block("while true {".to_owned(), "while", indent);
        outcome.pending_brace = line == "repeat";
        if let Some(block) = outcome.push.as_mut() {
            block.loop_block = true;
        }
        return Ok(Some(outcome));
    }
    // Elixir unless cond do ... end
    if lang == SourceLang::Elixir {
        if line.starts_with("else if") {
            return Err("else if (Elixir has no else if; nest an if)".to_owned());
        }
        if let Some(rest) = line.strip_prefix("unless ") {
            let (expr, _) = condition_of(
                lang,
                rest,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "unless condition".to_owned())?;
            let mut outcome = Outcome::block(format!("if not ({expr}) {{"), "if", indent);
            if let Some(block) = outcome.push.as_mut() {
                block.elixir_scoped = true;
            }
            return Ok(Some(outcome));
        }
    }
    // } else if (cond) {  |  } else {
    if let Some(rest) = line.strip_prefix('}') {
        let rest = rest.trim();
        if let Some(cond) = rest
            .strip_prefix("else if ")
            .or_else(|| rest.strip_prefix("else if("))
            .or_else(|| rest.strip_prefix("elsif "))
            .or_else(|| rest.strip_prefix("elif "))
            .or_else(|| rest.strip_prefix("elseif "))
        {
            let cond_text = if rest.starts_with("else if(") {
                format!("({cond}")
            } else {
                cond.to_owned()
            };
            let (expr, pending) = condition_of(
                lang,
                &cond_text,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "else if condition".to_owned())?;
            let mut outcome = Outcome::block(format!("}} else if {expr} {{"), "if", indent);
            outcome.pop_first = true;
            outcome.pending_brace = pending;
            return Ok(Some(outcome));
        }
        if rest == "else {" || rest == "else" {
            let mut outcome = Outcome::block("} else {".to_owned(), "if", indent);
            outcome.pop_first = true;
            outcome.pending_brace = rest == "else";
            return Ok(Some(outcome));
        }
        return Err("closing brace with trailing code".to_owned());
    }
    for (keyword, is_else_if) in [
        ("else if ", true),
        ("elif ", true),
        ("elsif ", true),
        ("elseif ", true),
        ("if ", false),
        ("if(", false),
        ("while ", false),
        ("while(", false),
    ] {
        if let Some(rest) = line.strip_prefix(keyword) {
            let is_while = keyword.starts_with("while");
            let cond_text = if keyword.ends_with('(') {
                format!("({rest}")
            } else {
                rest.to_owned()
            };
            let (expr, pending) = condition_of(
                lang,
                &cond_text,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| format!("{} condition", if is_while { "while" } else { "if" }))?;
            let construct = if is_while { "while" } else { "if" };
            let text = if is_else_if {
                format!("}} else if {expr} {{")
            } else if is_while {
                format!("while {expr} {{")
            } else {
                format!("if {expr} {{")
            };
            let mut outcome = Outcome::block(text, construct, indent);
            outcome.pending_brace = pending && lang.brace_blocks();
            if let Some(block) = outcome.push.as_mut() {
                block.loop_block = is_while;
                block.elixir_scoped = lang == SourceLang::Elixir;
            }
            // Python else/elif already popped its if during dedent; Ruby
            // elsif/else pops here. Brace languages arrive via `} else`.
            if is_else_if
                && matches!(
                    lang,
                    SourceLang::Ruby | SourceLang::Lua | SourceLang::Elixir
                )
            {
                outcome.pop_first = true;
            }
            return Ok(Some(outcome));
        }
    }
    if line == "else:" || line == "else {" || line == "else" {
        let mut outcome = Outcome::block("} else {".to_owned(), "if", indent);
        outcome.pending_brace = line == "else" && lang.brace_blocks();
        if let Some(block) = outcome.push.as_mut() {
            block.elixir_scoped = lang == SourceLang::Elixir;
        }
        if matches!(
            lang,
            SourceLang::Ruby | SourceLang::Lua | SourceLang::Elixir
        ) {
            outcome.pop_first = true;
        }
        return Ok(Some(outcome));
    }
    Ok(None)
}

fn elixir_range_loop(
    translator: &Translator,
    var: &str,
    range: &str,
    indent: usize,
) -> Result<Option<Outcome>, String> {
    let Some((start, end)) = range.split_once("..") else {
        return Err("for range".to_owned());
    };
    let start = convert_expr_with(
        SourceLang::Elixir,
        start,
        &translator.string_vars,
        translator.module_name.as_deref(),
    )
    .ok_or_else(|| "range bound".to_owned())?;
    let end = convert_expr_with(
        SourceLang::Elixir,
        end,
        &translator.string_vars,
        translator.module_name.as_deref(),
    )
    .ok_or_else(|| "range bound".to_owned())?;
    let mut outcome = loop_outcome(
        format!("for {var} in {start}..({end} + 1) {{"),
        var,
        indent,
        false,
    );
    if let Some(block) = outcome.push.as_mut() {
        block.elixir_scoped = true;
    }
    Ok(Some(outcome))
}

fn parse_loop(
    translator: &Translator,
    line: &str,
    indent: usize,
) -> Result<Option<Outcome>, String> {
    let lang = translator.lang;
    let pending_brace = lang.brace_blocks() && !line.trim_end().ends_with('{');
    let header = line.trim_end_matches('{').trim();

    // C# foreach (var x in xs)
    if lang == SourceLang::CSharp {
        if let Some(rest) = header.strip_prefix("foreach ") {
            let inner = rest
                .trim()
                .strip_prefix('(')
                .and_then(|r| r.strip_suffix(')'))
                .ok_or_else(|| "foreach header".to_owned())?;
            let (decl, iterable) = inner
                .split_once(" in ")
                .ok_or_else(|| "foreach header".to_owned())?;
            let var = decl.split_whitespace().last().unwrap_or("");
            if !is_ident(var) {
                return Err("foreach variable".to_owned());
            }
            let iterable = convert_expr_with(
                lang,
                iterable,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "foreach iterable".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {iterable} {{"),
                var,
                indent,
                pending_brace,
            )));
        }
    }
    // PHP foreach ($xs as $x)
    if lang == SourceLang::Php {
        if let Some(rest) = header.strip_prefix("foreach ") {
            let inner = rest
                .trim()
                .strip_prefix('(')
                .and_then(|r| r.strip_suffix(')'))
                .ok_or_else(|| "foreach header".to_owned())?;
            let (iterable, var) = inner
                .split_once(" as ")
                .ok_or_else(|| "foreach header".to_owned())?;
            let var = var.trim().trim_start_matches('$');
            if !is_ident(var) {
                return Err("foreach variable".to_owned());
            }
            let iterable = convert_expr_with(
                lang,
                iterable,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "foreach iterable".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {iterable} {{"),
                var,
                indent,
                pending_brace,
            )));
        }
    }

    // Perl foreach my $x (@xs) { / foreach my $i (1..5) {
    if lang == SourceLang::Perl
        && (header.starts_with("foreach ") || header.starts_with("for "))
        && !header.contains(';')
    {
        let rest = header
            .trim_start_matches("foreach")
            .trim_start_matches("for")
            .trim();
        let Some(open) = rest.find('(') else {
            return Err("foreach header".to_owned());
        };
        let decl = rest[..open].trim();
        let var = decl
            .split_whitespace()
            .last()
            .unwrap_or("")
            .trim_start_matches('$');
        if !is_ident(var) {
            return Err("foreach variable".to_owned());
        }
        let iterable = rest[open + 1..].trim().trim_end_matches(')').trim();
        if let Some((start, end)) = iterable.split_once("..") {
            let start = convert_expr_with(
                lang,
                start,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "range bound".to_owned())?;
            let end = convert_expr_with(
                lang,
                end,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "range bound".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {start}..({end} + 1) {{"),
                var,
                indent,
                pending_brace,
            )));
        }
        let iterable = convert_expr_with(
            lang,
            iterable,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "foreach iterable".to_owned())?;
        return Ok(Some(loop_outcome(
            format!("for {var} in {iterable} {{"),
            var,
            indent,
            pending_brace,
        )));
    }

    // Elixir for x <- xs do / for i <- 1..5 do
    if lang == SourceLang::Elixir && line.starts_with("for ") {
        let Some(header) = line.trim().strip_suffix(" do") else {
            return Err("for header (expected `for x <- xs do`)".to_owned());
        };
        let rest = header.trim_start_matches("for ").trim();
        let Some((var, iterable)) = rest.split_once(" <- ") else {
            return Err("for header (expected `for x <- xs do`)".to_owned());
        };
        let var = var.trim();
        let var = if var == "_" { "_unused" } else { var };
        if !is_ident(var) {
            return Err("for variable (patterns are outside the subset)".to_owned());
        }
        let iterable = iterable.trim();
        if let Some((range, step)) = iterable.split_once("//") {
            if step.trim() != "1" {
                return Err("for with a step other than 1".to_owned());
            }
            return elixir_range_loop(translator, var, range.trim(), indent);
        }
        if iterable.contains("..") {
            return elixir_range_loop(translator, var, iterable, indent);
        }
        let iterable = convert_expr_with(
            lang,
            iterable,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "for iterable".to_owned())?;
        let mut outcome = loop_outcome(format!("for {var} in {iterable} {{"), var, indent, false);
        if let Some(block) = outcome.push.as_mut() {
            block.elixir_scoped = true;
        }
        return Ok(Some(outcome));
    }

    // Shell for x in ...; do / for ((i = 1; i < 6; i++)); do
    if lang == SourceLang::Shell && line.starts_with("for ") {
        let Some(header) = line.trim().strip_suffix("; do") else {
            return Err("for header (expected `for x in ...; do` on one line)".to_owned());
        };
        let rest = header.trim_start_matches("for ").trim();
        if let Some(inner) = rest.strip_prefix("((").and_then(|r| r.strip_suffix("))")) {
            let synthetic = format!("for ({inner}) {{");
            return match translate_counted_for(lang, &synthetic) {
                Some(Ok(mut outcome)) => {
                    let var = outcome
                        .text
                        .trim_start_matches("for ")
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_owned();
                    outcome.push = Some(Block::normal(indent));
                    if let Some(block) = outcome.push.as_mut() {
                        block.loop_var = Some(var);
                        block.loop_block = true;
                    }
                    Ok(Some(outcome))
                }
                Some(Err(label)) => Err(label),
                None => Err("for header".to_owned()),
            };
        }
        let Some((var, iterable)) = rest.split_once(" in ") else {
            return Err("for header".to_owned());
        };
        let var = var.trim();
        if !is_ident(var) {
            return Err("for variable".to_owned());
        }
        let iterable = iterable.trim();
        // for x in "${xs[@]}"
        let unquoted = iterable.trim_matches('"');
        if let Some(name) = unquoted
            .strip_prefix("${")
            .and_then(|r| r.strip_suffix("[@]}").or_else(|| r.strip_suffix("[*]}")))
        {
            if !is_ident(name) {
                return Err("for iterable".to_owned());
            }
            return Ok(Some(loop_outcome(
                format!("for {var} in {name} {{"),
                var,
                indent,
                false,
            )));
        }
        // for i in {1..5}
        if iterable.starts_with('{') && iterable.ends_with('}') {
            let inner = &iterable[1..iterable.len() - 1];
            let parts: Vec<&str> = inner.split("..").collect();
            if parts.len() == 3 {
                return Err("for with a step other than 1".to_owned());
            }
            if parts.len() != 2 {
                return Err("for iterable (brace expansion)".to_owned());
            }
            let start = convert_expr_with(
                lang,
                parts[0],
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "range bound".to_owned())?;
            let end = convert_expr_with(
                lang,
                parts[1],
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "range bound".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {start}..({end} + 1) {{"),
                var,
                indent,
                false,
            )));
        }
        // for x in 1 2 3 / for x in apple banana
        let words = split_shell_words(iterable).ok_or_else(|| "for iterable".to_owned())?;
        let mut items = Vec::new();
        for word in &words {
            items.push(
                convert_shell_word(translator, word).ok_or_else(|| "for iterable".to_owned())?,
            );
        }
        return Ok(Some(loop_outcome(
            format!("for {var} in [{}] {{", items.join(", ")),
            var,
            indent,
            false,
        )));
    }

    if !(header.starts_with("for ") || header.starts_with("for(")) {
        return Ok(None);
    }
    let after_for = header.trim_start_matches("for").trim();
    let rest_owned;
    let rest = if after_for.starts_with('(') {
        let chars: Vec<char> = after_for.chars().collect();
        match take_balanced(&chars, 0) {
            Some((inner, used)) if used == chars.len() => {
                rest_owned = inner;
                rest_owned.trim()
            }
            _ => after_for,
        }
    } else {
        after_for
    };

    // Python: for x in range(a, b) / for x in xs:
    if lang == SourceLang::Python {
        let rest = rest.trim_end_matches(':').trim();
        let (var, iterable) = rest
            .split_once(" in ")
            .ok_or_else(|| "for header".to_owned())?;
        let var = var.trim();
        if !is_ident(var) {
            return Err("for variable (tuple unpacking is outside the subset)".to_owned());
        }
        if let Some(range) = iterable
            .trim()
            .strip_prefix("range(")
            .and_then(|r| r.strip_suffix(')'))
        {
            let parts = split_top_level(range, ',');
            let text = match parts.len() {
                1 => format!(
                    "for {var} in 0..{} {{",
                    convert_expr_with(
                        lang,
                        &parts[0],
                        &translator.string_vars,
                        translator.module_name.as_deref()
                    )
                    .ok_or_else(|| "range bound".to_owned())?
                ),
                2 => format!(
                    "for {var} in {}..{} {{",
                    convert_expr_with(
                        lang,
                        &parts[0],
                        &translator.string_vars,
                        translator.module_name.as_deref()
                    )
                    .ok_or_else(|| "range bound".to_owned())?,
                    convert_expr_with(
                        lang,
                        &parts[1],
                        &translator.string_vars,
                        translator.module_name.as_deref()
                    )
                    .ok_or_else(|| "range bound".to_owned())?
                ),
                _ => return Err("range with a step".to_owned()),
            };
            return Ok(Some(loop_outcome(text, var, indent, false)));
        }
        let iterable = convert_expr_with(
            lang,
            iterable,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "for iterable".to_owned())?;
        return Ok(Some(loop_outcome(
            format!("for {var} in {iterable} {{"),
            var,
            indent,
            false,
        )));
    }

    // Rust: for x in 0..6 / 1..=5 / xs
    // Ruby: for i in 1..5 (inclusive) / 1...5 (exclusive)
    // Go:   for _, x := range xs
    // Lua:  for i = 1, 5 do (inclusive)
    match lang {
        SourceLang::Rust | SourceLang::Ruby => {
            let rest = rest.trim_end_matches(" do").trim();
            let (var, iterable) = rest
                .split_once(" in ")
                .ok_or_else(|| "for header".to_owned())?;
            let var = var.trim();
            if !is_ident(var) {
                return Err("for variable".to_owned());
            }
            let iterable = iterable.trim();
            if let Some((start, end)) = iterable.split_once("..=") {
                let start = convert_expr_with(
                    lang,
                    start,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                let end = convert_expr_with(
                    lang,
                    end,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                return Ok(Some(loop_outcome(
                    format!("for {var} in {start}..({end} + 1) {{"),
                    var,
                    indent,
                    pending_brace,
                )));
            }
            if lang == SourceLang::Ruby {
                if let Some((start, end)) = iterable.split_once("...") {
                    let start = convert_expr_with(
                        lang,
                        start,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    let end = convert_expr_with(
                        lang,
                        end,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {start}..{end} {{"),
                        var,
                        indent,
                        false,
                    )));
                }
                if let Some((start, end)) = iterable.split_once("..") {
                    let start = convert_expr_with(
                        lang,
                        start,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    let end = convert_expr_with(
                        lang,
                        end,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {start}..({end} + 1) {{"),
                        var,
                        indent,
                        false,
                    )));
                }
            }
            let iterable = convert_expr_with(
                lang,
                iterable,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "for iterable".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {iterable} {{"),
                var,
                indent,
                pending_brace && lang.brace_blocks(),
            )));
        }
        SourceLang::Go => {
            if let Some((vars, iterable)) = rest.split_once(" := range ") {
                let var = vars.split(',').next_back().unwrap_or("").trim();
                if !is_ident(var) {
                    return Err("for variable".to_owned());
                }
                let iterable = convert_expr_with(
                    lang,
                    iterable,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "for iterable".to_owned())?;
                return Ok(Some(loop_outcome(
                    format!("for {var} in {iterable} {{"),
                    var,
                    indent,
                    pending_brace,
                )));
            }
        }
        SourceLang::Lua => {
            // for i = 1, 5 do  (inclusive, step 1 only)
            let rest = rest.trim_end_matches(" do").trim();
            if let Some((var, bounds)) = rest.split_once('=') {
                let var = var.trim();
                let parts = split_top_level(bounds, ',');
                if is_ident(var) && parts.len() == 2 {
                    let start = convert_expr_with(
                        lang,
                        &parts[0],
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    let end = convert_expr_with(
                        lang,
                        &parts[1],
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {start}..({end} + 1) {{"),
                        var,
                        indent,
                        false,
                    )));
                }
                if parts.len() > 2 {
                    return Err("numeric for with a step".to_owned());
                }
            }
            return Err("for header (generic for is outside the subset)".to_owned());
        }
        SourceLang::Kotlin | SourceLang::Swift => {
            if let Some((var, iterable)) = rest.split_once(" in ") {
                let var = var.trim();
                let var = if var == "_" { "_unused" } else { var };
                if !is_ident(var) {
                    return Err("for variable (destructuring is outside the subset)".to_owned());
                }
                let iterable = iterable.trim();
                if iterable.contains(" downTo ")
                    || iterable.contains(" step ")
                    || iterable.starts_with("stride(")
                {
                    return Err("for with a step other than +1".to_owned());
                }
                let range = if lang == SourceLang::Kotlin {
                    if let Some((start, end)) = iterable.split_once("..<") {
                        Some((start, end, false))
                    } else if let Some((start, end)) = iterable.split_once(" until ") {
                        Some((start, end, false))
                    } else if let Some((start, end)) = iterable.split_once("..") {
                        Some((start, end, true))
                    } else {
                        None
                    }
                } else if let Some((start, end)) = iterable.split_once("...") {
                    Some((start, end, true))
                } else if let Some((start, end)) = iterable.split_once("..<") {
                    Some((start, end, false))
                } else {
                    None
                };
                if let Some((start, end, inclusive)) = range {
                    let start = convert_expr_with(
                        lang,
                        start,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    let end = convert_expr_with(
                        lang,
                        end,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "range bound".to_owned())?;
                    let end = if inclusive {
                        format!("({end} + 1)")
                    } else {
                        end
                    };
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {start}..{end} {{"),
                        var,
                        indent,
                        pending_brace,
                    )));
                }
                let iterable = convert_expr_with(
                    lang,
                    iterable,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "for iterable".to_owned())?;
                return Ok(Some(loop_outcome(
                    format!("for {var} in {iterable} {{"),
                    var,
                    indent,
                    pending_brace,
                )));
            }
        }
        SourceLang::Dart => {
            if !rest.contains(';') {
                if let Some((decl, iterable)) = rest.split_once(" in ") {
                    let var = decl.split_whitespace().last().unwrap_or("");
                    if !is_ident(var) {
                        return Err("for variable".to_owned());
                    }
                    let iterable = convert_expr_with(
                        lang,
                        iterable,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "for iterable".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {iterable} {{"),
                        var,
                        indent,
                        pending_brace,
                    )));
                }
            }
        }
        SourceLang::Cpp => {
            if !rest.contains(';') {
                if let Some((decl, iterable)) = rest.split_once(" : ") {
                    if decl.contains('&') {
                        return Err("range-for with a reference".to_owned());
                    }
                    let var = decl.split_whitespace().last().unwrap_or("");
                    if !is_ident(var) {
                        return Err("for variable".to_owned());
                    }
                    let iterable = convert_expr_with(
                        lang,
                        iterable,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "for iterable".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {iterable} {{"),
                        var,
                        indent,
                        pending_brace,
                    )));
                }
            }
        }
        SourceLang::R => {
            let Some((var, iterable)) = rest.split_once(" in ") else {
                return Err("for header".to_owned());
            };
            let var = var.trim();
            if !is_ident(var) {
                return Err("for variable".to_owned());
            }
            let iterable = iterable.trim();
            let range_text = if let Some(inner) = iterable
                .strip_prefix("seq_len(")
                .and_then(|r| r.strip_suffix(')'))
            {
                let end = convert_expr_with(
                    lang,
                    inner,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                Some(format!("1..({end} + 1)"))
            } else if let Some(inner) = iterable
                .strip_prefix("seq_along(")
                .and_then(|r| r.strip_suffix(')'))
            {
                let list = convert_expr_with(
                    lang,
                    inner,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                Some(format!("1..(len({list}) + 1)"))
            } else if let Some(inner) = iterable
                .strip_prefix("seq(")
                .and_then(|r| r.strip_suffix(')'))
            {
                let parts = split_top_level(inner, ',');
                if parts.len() != 2 {
                    return Err("seq with a step/length".to_owned());
                }
                let start = convert_expr_with(
                    lang,
                    &parts[0],
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                let end = convert_expr_with(
                    lang,
                    &parts[1],
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                Some(format!("{start}..({end} + 1)"))
            } else if let Some((start, end)) = iterable.split_once(':') {
                if end.contains(':') {
                    return Err("for iterable".to_owned());
                }
                let start = convert_expr_with(
                    lang,
                    start,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                let end = convert_expr_with(
                    lang,
                    end,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "range bound".to_owned())?;
                Some(format!("{start}..({end} + 1)"))
            } else {
                None
            };
            if let Some(range) = range_text {
                return Ok(Some(loop_outcome(
                    format!("for {var} in {range} {{"),
                    var,
                    indent,
                    pending_brace,
                )));
            }
            let iterable = convert_expr_with(
                lang,
                iterable,
                &translator.string_vars,
                translator.module_name.as_deref(),
            )
            .ok_or_else(|| "for iterable".to_owned())?;
            return Ok(Some(loop_outcome(
                format!("for {var} in {iterable} {{"),
                var,
                indent,
                pending_brace,
            )));
        }
        _ => {}
    }

    // Java enhanced for: for (int x : xs)   JS/TS for-of: for (const x of xs)
    if matches!(
        lang,
        SourceLang::Java | SourceLang::JavaScript | SourceLang::TypeScript
    ) {
        if let Some((decl, iterable)) = rest.split_once(" : ") {
            if lang == SourceLang::Java {
                let var = decl.split_whitespace().last().unwrap_or("");
                if is_ident(var) {
                    let iterable = convert_expr_with(
                        lang,
                        iterable,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "for iterable".to_owned())?;
                    return Ok(Some(loop_outcome(
                        format!("for {var} in {iterable} {{"),
                        var,
                        indent,
                        pending_brace,
                    )));
                }
            }
        }
        if let Some((decl, iterable)) = rest.split_once(" of ") {
            let var = decl
                .trim()
                .trim_start_matches("const ")
                .trim_start_matches("let ")
                .trim_start_matches("var ")
                .trim();
            if is_ident(var) {
                let iterable = convert_expr_with(
                    lang,
                    iterable,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "for iterable".to_owned())?;
                return Ok(Some(loop_outcome(
                    format!("for {var} in {iterable} {{"),
                    var,
                    indent,
                    pending_brace,
                )));
            }
            return Err("for-of variable (destructuring is outside the subset)".to_owned());
        }
        if rest.contains(" in ") {
            return Err("for-in loop (keys, not values)".to_owned());
        }
    }

    // Counted for (JS/TS/Java/C#/Go/PHP).
    match translate_counted_for(lang, line) {
        Some(Ok(mut outcome)) => {
            let var = outcome
                .text
                .trim_start_matches("for ")
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_owned();
            outcome.push = Some(Block::normal(indent));
            if let Some(block) = outcome.push.as_mut() {
                block.loop_var = Some(var);
                block.loop_block = true;
            }
            outcome.pending_brace = pending_brace;
            Ok(Some(outcome))
        }
        Some(Err(label)) => Err(label),
        None => Err("for header".to_owned()),
    }
}

/// Shell assignment value: a word, or an array literal `(10 20 30)`.
fn shell_value(translator: &Translator, value: &str) -> Option<String> {
    let value = value.trim();
    if value.starts_with('(') && value.ends_with(')') && !value.starts_with("((") {
        let inner = &value[1..value.len() - 1];
        let words = split_shell_words(inner)?;
        let mut items = Vec::new();
        for word in &words {
            items.push(convert_shell_word(translator, word)?);
        }
        return Some(format!("[{}]", items.join(", ")));
    }
    convert_shell_word(translator, value)
}

/// let/var/const/local/val/final/my/auto declarations, Rust `let mut`,
/// TS/Kotlin/Swift annotations, Go `:=`.
fn parse_declaration(translator: &Translator, line: &str) -> Result<Option<Outcome>, String> {
    let lang = translator.lang;
    let mut rest = line.trim().trim_end_matches(';').trim();
    if matches!(lang, SourceLang::Kotlin | SourceLang::Swift) {
        for modifier in [
            "private ",
            "fileprivate ",
            "internal ",
            "public ",
            "protected ",
            "open ",
            "final ",
        ] {
            if let Some(stripped) = rest.strip_prefix(modifier) {
                rest = stripped.trim();
                break;
            }
        }
    }
    let mut declared_here = false;
    for prefix in [
        "let ", "var ", "const ", "local ", "val ", "final ", "my ", "auto ",
    ] {
        if let Some(stripped) = rest.strip_prefix(prefix) {
            // The later languages only accept their own declaration
            // keywords; `let` in C or `val` in Dart is not a declaration.
            let allowed = match (prefix, lang) {
                ("let ", SourceLang::Swift) => true,
                ("var ", SourceLang::Kotlin | SourceLang::Swift | SourceLang::Dart) => true,
                ("const ", SourceLang::Dart) => true,
                ("local ", SourceLang::Shell) => true,
                ("val ", SourceLang::Kotlin) => true,
                ("final ", SourceLang::Dart) => true,
                ("my ", SourceLang::Perl) => true,
                ("auto ", SourceLang::Cpp) => true,
                _ => !matches!(
                    lang,
                    SourceLang::Perl
                        | SourceLang::Kotlin
                        | SourceLang::Swift
                        | SourceLang::Dart
                        | SourceLang::C
                        | SourceLang::Cpp
                        | SourceLang::R
                        | SourceLang::Elixir
                        | SourceLang::Shell
                ),
            };
            if !allowed {
                return Err(format!(
                    "declaration keyword `{}` in {}",
                    prefix.trim(),
                    lang.name()
                ));
            }
            rest = stripped.trim();
            declared_here = true;
            break;
        }
    }
    if lang == SourceLang::Rust && declared_here {
        rest = rest.strip_prefix("mut ").map(str::trim).unwrap_or(rest);
    }
    if !declared_here {
        // Go short declaration x := v
        if let Some((name, value)) = rest.split_once(":=") {
            let name = name.trim();
            if is_ident(name) {
                let value = convert_expr_with(
                    lang,
                    value,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "variable initializer".to_owned())?;
                let mut outcome = Outcome::line(format!("let {name} = {value}"), "variable");
                outcome.declare = Some(name.to_owned());
                return Ok(Some(outcome));
            }
            return Err("multiple assignment".to_owned());
        }
        return Ok(None);
    }
    // name [: Type] [= value]
    let (head, value) = match rest.split_once('=') {
        Some((head, value)) if !value.starts_with('=') => (head.trim(), Some(value.trim())),
        _ => (rest, None),
    };
    let mut name = head
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('?')
        .trim_start_matches(['$', '@']);
    if lang == SourceLang::Go {
        // var total int [= 0]
        let tokens: Vec<&str> = head.split_whitespace().collect();
        if tokens.len() == 2 && is_ident(tokens[0]) {
            name = tokens[0];
        }
    }
    if head.trim_start().starts_with('%') {
        return Err("hash declaration".to_owned());
    }
    if !is_ident(name) {
        return Err("variable declaration (destructuring is outside the subset)".to_owned());
    }
    if head.contains('<') && !head.contains("List<") && !head.contains("Array<") {
        return Err("generic type annotation".to_owned());
    }
    if matches!(lang, SourceLang::Kotlin | SourceLang::Swift)
        && head.split(':').nth(1).is_some_and(|ty| ty.contains('?'))
    {
        return Err("nullable type annotation".to_owned());
    }
    let rendered = match value {
        Some(value) if lang == SourceLang::Shell => {
            shell_value(translator, value).ok_or_else(|| "variable initializer".to_owned())?
        }
        Some(value)
            if lang == SourceLang::Cpp && value.starts_with('{') && value.ends_with('}') =>
        {
            // auto xs = {1, 2, 3};
            let inner = &value[1..value.len() - 1];
            let mut items = Vec::new();
            if !inner.trim().is_empty() {
                for item in split_top_level(inner, ',') {
                    items.push(
                        convert_expr_with(
                            lang,
                            &item,
                            &translator.string_vars,
                            translator.module_name.as_deref(),
                        )
                        .ok_or_else(|| "variable initializer".to_owned())?,
                    );
                }
            }
            format!("[{}]", items.join(", "))
        }
        Some(value) => convert_expr_with(
            lang,
            value,
            &translator.string_vars,
            translator.module_name.as_deref(),
        )
        .ok_or_else(|| "variable initializer".to_owned())?,
        None => "null".to_owned(),
    };
    // Re-declaration in the same scope becomes `set` (.ow refuses a
    // second `let` in one block); a local declaration that shadows a
    // global stays a `let`.
    let redeclared = if translator.in_function() {
        translator
            .scopes
            .last()
            .is_some_and(|scope| scope.contains(name))
    } else {
        translator.is_declared(name)
    };
    if redeclared {
        return Ok(Some(Outcome::line(
            format!("set {name} = {rendered}"),
            "variable",
        )));
    }
    let mut outcome = Outcome::line(format!("let {name} = {rendered}"), "variable");
    outcome.declare = Some(name.to_owned());
    outcome.declare_string = rendered.starts_with('"');
    Ok(Some(outcome))
}

fn parse_assignment(translator: &Translator, line: &str) -> Result<Option<Outcome>, String> {
    let lang = translator.lang;
    let statement = line.trim().trim_end_matches(';').trim();
    // Shell arithmetic statement: ((total += i)) / ((i++)) / ((x = y))
    if lang == SourceLang::Shell && statement.starts_with("((") && statement.ends_with("))") {
        let inner = statement[2..statement.len() - 2].trim();
        for (suffix, op) in [("++", "+"), ("--", "-")] {
            if let Some(name) = inner.strip_suffix(suffix) {
                let name = name.trim();
                if is_ident(name) {
                    return Ok(Some(Outcome::line(
                        format!("set {name} = {name} {op} 1"),
                        "assignment",
                    )));
                }
            }
        }
        for op in ["+=", "-=", "*=", "/=", "%="] {
            if let Some((name, value)) = inner.split_once(op) {
                let name = name.trim();
                if is_ident(name) {
                    let value = convert_expr_with(
                        lang,
                        value,
                        &translator.string_vars,
                        translator.module_name.as_deref(),
                    )
                    .ok_or_else(|| "assignment expression".to_owned())?;
                    return Ok(Some(Outcome::line(
                        format!("set {name} = {name} {} {value}", &op[..1]),
                        "assignment",
                    )));
                }
            }
        }
        if let Some((name, value)) = inner.split_once('=') {
            let name = name.trim();
            if is_ident(name) && !value.starts_with('=') {
                let value = convert_expr_with(
                    lang,
                    value,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "assignment expression".to_owned())?;
                if translator.is_declared(name) {
                    return Ok(Some(Outcome::line(
                        format!("set {name} = {value}"),
                        "assignment",
                    )));
                }
                let mut outcome = Outcome::line(format!("let {name} = {value}"), "variable");
                outcome.declare = Some(name.to_owned());
                return Ok(Some(outcome));
            }
        }
        return Err("arithmetic statement".to_owned());
    }
    // Perl string-append assignment: $label .= $total;
    if lang == SourceLang::Perl {
        if let Some((name, value)) = statement.split_once(".=") {
            let name = name.trim().trim_start_matches('$');
            if is_ident(name) {
                let value = convert_expr_with(
                    lang,
                    value,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "assignment expression".to_owned())?;
                let value = if value.starts_with('"') || value.starts_with("str(") {
                    value
                } else {
                    format!("str({value})")
                };
                return Ok(Some(Outcome::line(
                    format!("set {name} = {name} + {value}"),
                    "assignment",
                )));
            }
            return Err("augmented assignment to a member/index".to_owned());
        }
    }
    // x++ / x-- / ++x / --x (Kotlin/Swift/R/Elixir/Shell have no such
    // operator outside shell arithmetic, handled above)
    if matches!(
        lang,
        SourceLang::Kotlin
            | SourceLang::Swift
            | SourceLang::R
            | SourceLang::Elixir
            | SourceLang::Shell
    ) && (statement.ends_with("++") || statement.ends_with("--"))
    {
        return Err("increment/decrement operator (use += 1 / -= 1)".to_owned());
    }
    for (suffix, op) in [("++", "+"), ("--", "-")] {
        if let Some(name) = statement.strip_suffix(suffix) {
            let name = name.trim().trim_start_matches('$');
            if is_ident(name) {
                return Ok(Some(Outcome::line(
                    format!("set {name} = {name} {op} 1"),
                    "assignment",
                )));
            }
        }
        if let Some(name) = statement.strip_prefix(suffix) {
            let name = name.trim().trim_start_matches('$');
            if is_ident(name) {
                return Ok(Some(Outcome::line(
                    format!("set {name} = {name} {op} 1"),
                    "assignment",
                )));
            }
        }
    }
    // Augmented assignment x += v (and -= *= /= %=). Elixir and R have
    // no such operator; shell += appends text instead of adding.
    for op in ["+=", "-=", "*=", "/=", "%="] {
        if let Some((name, value)) = statement.split_once(op) {
            let name = name.trim().trim_start_matches('$');
            if is_ident(name) {
                if matches!(lang, SourceLang::Elixir | SourceLang::R | SourceLang::Shell) {
                    return Err(format!("augmented assignment ({op}) in {}", lang.name()));
                }
                let symbol = &op[..1];
                let value = convert_expr_with(
                    lang,
                    value,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
                .ok_or_else(|| "assignment expression".to_owned())?;
                // String append coerces in Kotlin/Swift/Dart/C++.
                let value = if op == "+="
                    && translator.string_vars.contains(name)
                    && !value.starts_with('"')
                    && !value.starts_with("str(")
                {
                    format!("str({value})")
                } else {
                    value
                };
                return Ok(Some(Outcome::line(
                    format!("set {name} = {name} {symbol} {value}"),
                    "assignment",
                )));
            }
            return Err("augmented assignment to a member/index".to_owned());
        }
    }
    // R right assignment and Elixir pattern matching block by name.
    if lang == SourceLang::R && statement.contains(" -> ") {
        return Err("right assignment (->)".to_owned());
    }
    // Plain assignment / first declaration. R spells it `name <- value`.
    let split = if lang == SourceLang::R {
        statement
            .split_once("<-")
            .or_else(|| statement.split_once('='))
    } else {
        statement.split_once('=')
    };
    if let Some((name_part, value_part)) = split {
        if value_part.starts_with('=') {
            return Ok(None); // a comparison expression statement
        }
        // Shell assignments have no spaces around `=`; with spaces it
        // is a command invocation, which the caller reports as such.
        if lang == SourceLang::Shell
            && (name_part != name_part.trim() || value_part.starts_with(' '))
        {
            return Ok(None);
        }
        // Python annotated declaration: total: int = 0
        let name = name_part
            .trim()
            .trim_start_matches(['$', '@'])
            .split(':')
            .next()
            .unwrap_or("")
            .trim();
        if name_part.trim().starts_with('%') {
            return Err("hash assignment".to_owned());
        }
        if is_ident(name) {
            let value = if lang == SourceLang::Shell {
                shell_value(translator, value_part)
            } else {
                convert_expr_with(
                    lang,
                    value_part,
                    &translator.string_vars,
                    translator.module_name.as_deref(),
                )
            }
            .ok_or_else(|| "assignment expression".to_owned())?;
            // Elixir rebinding inside if/for does not leak out.
            if lang == SourceLang::Elixir
                && translator.is_declared(name)
                && translator.stack.iter().any(|block| block.elixir_scoped)
            {
                return Err("rebinding inside a block (it does not leak out in Elixir)".to_owned());
            }
            let local_assignment = matches!(lang, SourceLang::R | SourceLang::Elixir)
                && translator.in_function()
                && !translator
                    .scopes
                    .last()
                    .is_some_and(|scope| scope.contains(name));
            if translator.is_declared(name) && !local_assignment {
                return Ok(Some(Outcome::line(
                    format!("set {name} = {value}"),
                    "assignment",
                )));
            }
            // Typed/declared languages: a first assignment without a
            // declaration is not a declaration there.
            if matches!(
                lang,
                SourceLang::Perl
                    | SourceLang::Kotlin
                    | SourceLang::Swift
                    | SourceLang::Dart
                    | SourceLang::C
                    | SourceLang::Cpp
            ) {
                return Err(format!(
                    "assignment to undeclared variable `{name}` (declare it first)"
                ));
            }
            if name == "_" {
                // Discard assignment (Elixir/R): evaluate and drop.
                return Ok(Some(Outcome::line(value, "assignment")));
            }
            let mut outcome = Outcome::line(format!("let {name} = {value}"), "variable");
            outcome.declare = Some(name.to_owned());
            outcome.declare_string = value.starts_with('"');
            return Ok(Some(outcome));
        }
        if name.contains('[') && name.ends_with(']') {
            return Err("index assignment".to_owned());
        }
        if name.contains('{') || name.contains('(') {
            return Err("pattern matching assignment".to_owned());
        }
        if name.contains(',') {
            return Err("multiple assignment".to_owned());
        }
    }
    Ok(None)
}

const USAGE: &str = "usage: ow translate <file.py|file.js|file.go|file.rb|file.lua|file.php|file.java|file.cs|file.ts|file.rs|file.pl|file.kt|file.swift|file.dart|file.c|file.cpp|file.r|file.ex|file.sh> [-o out.ow] [--json] [--allow-partial]";

/// `ow translate <file> [-o out.ow] [--json] [--allow-partial]`
pub(crate) fn translate_command(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut output: Option<String> = None;
    let mut json = false;
    let mut allow_partial = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-o" => {
                index += 1;
                output = Some(
                    args.get(index)
                        .ok_or_else(|| format!("`-o` needs an output path\n{USAGE}"))?
                        .clone(),
                );
            }
            "--json" => json = true,
            "--allow-partial" => allow_partial = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(0);
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`\n{USAGE}"));
            }
            file => {
                if path.is_some() {
                    return Err(format!("one input file at a time\n{USAGE}"));
                }
                path = Some(file.to_owned());
            }
        }
        index += 1;
    }
    let path = path.ok_or_else(|| USAGE.to_owned())?;
    let lang = SourceLang::from_path(&path).ok_or_else(|| {
        format!(
            "OWToO translates declared subsets of Python, JavaScript, Go, Ruby, Lua, PHP, Java, C#, TypeScript, Rust, Perl, Kotlin, Swift, Dart, C, C++, R, Elixir and Shell; `{path}` is not one of those"
        )
    })?;
    let source = fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let (translated, report) = translate(lang, &source);
    if json {
        eprintln!("{}", report.to_json(lang));
    } else {
        eprintln!(
            "owtoo: {} coverage {:.1}% ({}/{} lines, {} scaffolding), {} unsupported",
            lang.name(),
            report.coverage_percent(),
            report.translated_lines,
            report.total_lines,
            report.scaffolding_lines,
            report.unsupported.len()
        );
        for (construct, stat) in &report.constructs {
            eprintln!(
                "  {construct}: {}/{} ({:.1}%)",
                stat.translated,
                stat.total,
                stat.coverage_percent()
            );
        }
        for (line, what) in &report.unsupported {
            eprintln!("  line {line}: unsupported {what}");
        }
    }
    if !report.unsupported.is_empty() && !allow_partial {
        eprintln!(
            "owtoo: translation blocked, no output written. Rewrite the listed lines, \
             keep the original on its own toolchain, or pass --allow-partial and review \
             the result (unsupported lines become comments); a reviewed .ow can run \
             inside OWSAP quarantine with `ow run --quarantine <file.ow>`."
        );
        return Ok(1);
    }
    match output {
        Some(out) => {
            fs::write(&out, &translated).map_err(|e| format!("cannot write {out}: {e}"))?;
            println!("wrote {out}");
        }
        None => print!("{translated}"),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(lang: SourceLang, src: &str) -> (String, Report) {
        let (out, report) = translate(lang, src);
        assert!(
            report.unsupported.is_empty(),
            "{lang:?} unsupported: {:?}\n{out}",
            report.unsupported
        );
        assert_eq!(report.coverage_percent(), 100.0, "{out}");
        for mapping in &report.mappings {
            let text = out.lines().nth(mapping.output_line - 1).unwrap_or("");
            assert!(
                text.ends_with(&format!("# owtoo: line {}", mapping.source_line)),
                "{lang:?} mapping {mapping:?} -> {text}"
            );
        }
        (out, report)
    }

    /// Smoke-run a translated program through the real .ow runtime.
    fn run_ow(out: &str) -> String {
        let mut output = Vec::new();
        openwork_framework::run(out, &mut output)
            .unwrap_or_else(|error| panic!("translated .ow failed: {error:?}\n{out}"));
        String::from_utf8(output).expect("utf8 output")
    }

    #[test]
    fn python_subset() {
        let src = "total = 0\nfor i in range(1, 6):\n    total += i\nprint(total)\n";
        let (out, _) = clean(SourceLang::Python, src);
        assert!(out.contains("let total = 0"));
        assert!(out.contains("for i in 1..6 {"));
        assert!(out.contains("set total = total + i"));
        assert!(out.contains("print total"));
    }

    #[test]
    fn python_else_and_elif_close_exactly_once() {
        let src = "n = 2\nif n == 1:\n    print(\"one\")\nelif n == 2:\n    print(\"two\")\nelse:\n    print(\"many\")\n";
        let (out, _) = clean(SourceLang::Python, src);
        assert!(out.contains("} else if n == 2 {"), "{out}");
        assert!(out.contains("} else {"), "{out}");
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
    }

    #[test]
    fn python_fstring_and_ruby_interpolation_translate() {
        let (out, _) = clean(
            SourceLang::Python,
            "name = \"Ada\"\nn = 3\nprint(f\"hi {name}, {n + 1}\")\nprint(f'{{literal}} {name}')\n",
        );
        assert!(out.contains("print \"hi ${name}, ${n + 1}\""), "{out}");
        assert_eq!(run_ow(&out), "hi Ada, 4\n{literal} Ada\n");
        let (out, _) = clean(
            SourceLang::Ruby,
            "name = \"Ada\"\nn = 3\nputs \"hi #{name}, #{n + 1}\"\nputs 'no #{name}'\n",
        );
        assert!(out.contains("print \"hi ${name}, ${n + 1}\""), "{out}");
        assert_eq!(run_ow(&out), "hi Ada, 4\nno #{name}\n");
    }

    #[test]
    fn python_floor_division_and_format_specs_block() {
        for src in [
            "x = 7 // 2\nprint(x)\n",
            "x = 1.5\nprint(f\"{x:.2f}\")\n",
            "x = 1\nprint(f\"{x!r}\")\n",
        ] {
            let (_, report) = translate(SourceLang::Python, src);
            assert!(!report.unsupported.is_empty(), "{src} must block");
            assert!(
                report.coverage_percent() < 100.0,
                "{src} coverage must be honest"
            );
        }
        let (_, report) = translate(SourceLang::Ruby, "puts \"#{@name}\"\n");
        assert!(!report.unsupported.is_empty());
    }

    #[test]
    fn javascript_subset() {
        let src = "let total = 0;\nfor (let i = 1; i < 6; i++) {\n  total += i;\n}\nconsole.log(total);\n";
        let (out, _) = clean(SourceLang::JavaScript, src);
        assert!(out.contains("for i in 1..6 {"));
        assert!(out.contains("print total"));
        // No synthetic extra closing brace at end of file.
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
    }

    #[test]
    fn go_subset() {
        let src = "package main\nimport \"fmt\"\nfunc main() {\n\ttotal := 0\n\tfor i := 1; i < 6; i++ {\n\t\ttotal += i\n\t}\n\tfmt.Println(total)\n}\n";
        let (out, report) = clean(SourceLang::Go, src);
        assert!(out.contains("let total = 0"));
        assert!(out.contains("print total"));
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
        assert!(report.scaffolding_lines >= 3, "{:?}", report.constructs);
    }

    #[test]
    fn ruby_lua_php_subsets() {
        let (out, _) = clean(
            SourceLang::Ruby,
            "total = 0\nfor i in 1..5\n  total += i\nend\nputs total\n",
        );
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        let (out, _) = clean(
            SourceLang::Lua,
            "local total = 0\nfor i = 1, 5 do\n  total = total + i\nend\nprint(total)\n",
        );
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        let (out, _) = clean(
            SourceLang::Php,
            "<?php\n$total = 0;\nfor ($i = 1; $i < 6; $i++) {\n  $total += $i;\n}\necho $total;\n",
        );
        assert!(out.contains("for i in 1..6 {"), "{out}");
        assert!(out.contains("print total"), "{out}");
    }

    #[test]
    fn java_subset() {
        let src = "public class Main {\n    static int add(int a, int b) {\n        return a + b;\n    }\n    public static void main(String[] args) {\n        int total = 0;\n        for (int i = 1; i <= 5; i++) {\n            total += i;\n        }\n        String label = \"total=\";\n        System.out.println(label + total);\n        System.out.println(add(total, 1));\n        if (total > 10) {\n            System.out.println(\"big\");\n        } else {\n            System.out.println(\"small\");\n        }\n    }\n}\n";
        let (out, report) = clean(SourceLang::Java, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        // String concatenation coerces through str(), as .ow requires.
        assert!(out.contains("print str(label) + str(total)"), "{out}");
        assert!(out.contains("} else {"), "{out}");
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
        assert!(report.scaffolding_lines >= 4);
    }

    #[test]
    fn java_enhanced_for_and_while() {
        let src = "class Main {\n    public static void main(String[] args) {\n        int[] xs = {10, 20, 30};\n        int total = 0;\n        for (int x : xs) {\n            total += x;\n        }\n        int i = 0;\n        while (i < 3) {\n            i++;\n        }\n        System.out.println(total + i);\n    }\n}\n";
        let (out, _) = clean(SourceLang::Java, src);
        assert!(out.contains("let xs = [10, 20, 30]"), "{out}");
        assert!(out.contains("for x in xs {"), "{out}");
        assert!(out.contains("while i < 3 {"), "{out}");
        assert!(out.contains("set i = i + 1"), "{out}");
    }

    #[test]
    fn csharp_subset_allman_braces() {
        let src = "using System;\nclass Program\n{\n    static int Add(int a, int b)\n    {\n        return a + b;\n    }\n    static void Main(string[] args)\n    {\n        var total = 0;\n        for (int i = 1; i < 6; i++)\n        {\n            total += i;\n        }\n        Console.WriteLine($\"total={total}\");\n        Console.WriteLine(\"{0}\", Add(total, 1));\n    }\n}\n";
        let (out, _) = clean(SourceLang::CSharp, src);
        assert!(out.contains("fn Add(a, b) {"), "{out}");
        assert!(out.contains("print \"total=${total}\""), "{out}");
        assert!(out.contains("print str(Add(total, 1))"), "{out}");
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
    }

    #[test]
    fn csharp_foreach_and_top_level_statements() {
        let src = "using System;\nint[] xs = {1, 2, 3};\nint total = 0;\nforeach (var x in xs) {\n    total += x;\n}\nConsole.WriteLine(total);\n";
        let (out, _) = clean(SourceLang::CSharp, src);
        assert!(out.contains("for x in xs {"), "{out}");
        assert!(out.contains("print total"), "{out}");
    }

    #[test]
    fn typescript_subset() {
        let src = "function add(a: number, b: number): number {\n  return a + b;\n}\nlet total: number = 0;\nconst xs: number[] = [10, 20, 30];\nfor (const x of xs) {\n  total += x;\n}\nfor (let i: number = 0; i < 3; i++) {\n  total += i;\n}\nconsole.log(`total=${total}`);\nconsole.log(add(total, 1));\n";
        let (out, _) = clean(SourceLang::TypeScript, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("let total = 0"), "{out}");
        assert!(out.contains("for x in xs {"), "{out}");
        assert!(out.contains("print \"total=${total}\""), "{out}");
    }

    #[test]
    fn rust_subset() {
        let src = "fn add(a: i32, b: i32) -> i32 {\n    return a + b;\n}\nfn main() {\n    let mut total = 0;\n    for i in 1..=5 {\n        total += i;\n    }\n    let xs = [10, 20, 30];\n    for x in xs {\n        total += x;\n    }\n    let mut i = 0;\n    while i < 3 {\n        i += 1;\n    }\n    if total > 10 {\n        println!(\"big {}\", total);\n    } else {\n        println!(\"small\");\n    }\n    println!(\"{}\", add(total, i));\n}\n";
        let (out, _) = clean(SourceLang::Rust, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        assert!(out.contains("print \"big \" + str(total)"), "{out}");
        assert_eq!(out.matches('{').count(), out.matches('}').count(), "{out}");
    }

    #[test]
    fn source_map_comments_and_json_mappings() {
        let src = "public class Main {\n    public static void main(String[] args) {\n        int total = 0;\n        System.out.println(total);\n    }\n}\n";
        let (out, report) = clean(SourceLang::Java, src);
        // Every body line names its origin; output lines count the header.
        for mapping in &report.mappings {
            let text = out.lines().nth(mapping.output_line - 1).unwrap_or("");
            assert!(
                text.ends_with(&format!("# owtoo: line {}", mapping.source_line)),
                "mapping {mapping:?} -> {text}"
            );
        }
        let total = report
            .mappings
            .iter()
            .find(|m| m.source_line == 3)
            .expect("mapping for line 3");
        assert_eq!(total.construct, "variable");
        let json = report.to_json(SourceLang::Java);
        assert!(json.contains("\"mappings\":[{"), "{json}");
        assert!(json.contains("\"source_line\":3"), "{json}");
        assert!(json.contains("\"constructs\":{"), "{json}");
        assert!(
            json.contains("\"variable\":{\"total\":1,\"translated\":1"),
            "{json}"
        );
        assert!(json.contains("OWSAP"), "{json}");
    }

    #[test]
    fn per_construct_coverage_counts_blocked_constructs() {
        let src = "let total = 0;\nclass Foo {\n}\nconsole.log(total);\n";
        let (_, report) = translate(SourceLang::TypeScript, src);
        assert_eq!(report.unsupported.len(), 1);
        assert_eq!(report.unsupported[0].0, 2);
        let class = report.constructs.get("class").expect("class stat");
        assert_eq!((class.total, class.translated), (1, 0));
        assert_eq!(class.coverage_percent(), 0.0);
        let variable = report.constructs.get("variable").expect("variable stat");
        assert_eq!(variable.coverage_percent(), 100.0);
        assert!(report.coverage_percent() < 100.0);
    }

    #[test]
    fn unsupported_is_reported_not_hidden() {
        let src = "import os\nprint(1)\n";
        let (_, report) = translate(SourceLang::Python, src);
        assert_eq!(report.unsupported.len(), 1);
        assert_eq!(report.unsupported[0].0, 1);
        assert!(report.coverage_percent() < 100.0);
        assert!(report.to_json(SourceLang::Python).contains("OWSAP"));
    }

    #[test]
    fn new_languages_block_outside_subset_with_lines() {
        let cases: &[(SourceLang, &str, usize)] = &[
            // Java: object creation, inheritance, instance method.
            (
                SourceLang::Java,
                "class Main {\n    public static void main(String[] args) {\n        Object o = new Object();\n    }\n}\n",
                3,
            ),
            (SourceLang::Java, "class Main extends Base {\n}\n", 1),
            (
                SourceLang::Java,
                "class Main {\n    int greet() {\n        return 1;\n    }\n}\n",
                2,
            ),
            // C#: generics, async, pattern matching.
            (
                SourceLang::CSharp,
                "using System;\nvar xs = new List<int>();\n",
                2,
            ),
            (
                SourceLang::CSharp,
                "class P {\n    static async void Run() {\n    }\n}\n",
                2,
            ),
            // TypeScript: interface, closure, class.
            (SourceLang::TypeScript, "interface User {\n}\n", 1),
            (
                SourceLang::TypeScript,
                "const double = (x: number) => x * 2;\n",
                1,
            ),
            // Rust: match, impl, implicit return, references.
            (
                SourceLang::Rust,
                "fn main() {\n    let x = 1;\n    match x {\n    }\n}\n",
                3,
            ),
            (SourceLang::Rust, "struct Point {\n}\n", 1),
            (
                SourceLang::Rust,
                "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
                2,
            ),
            (
                SourceLang::Rust,
                "fn main() {\n    let x = 1;\n    let y = &x;\n    println!(\"{}\", y);\n}\n",
                3,
            ),
        ];
        for (lang, src, line) in cases {
            let (out, report) = translate(*lang, src);
            assert!(
                report.unsupported.iter().any(|(l, _)| l == line),
                "{lang:?} expected a block at line {line}, got {:?}\n{out}",
                report.unsupported
            );
        }
    }

    #[test]
    fn shape_problems_block_instead_of_mangling() {
        // Single-line block, two statements, multi-line call, ternary,
        // method call, stepped loop: each blocks with its line number.
        let cases: &[(SourceLang, &str)] = &[
            (
                SourceLang::Java,
                "class Main {\n    public static void main(String[] args) {\n        if (true) { System.out.println(1); }\n    }\n}\n",
            ),
            (SourceLang::TypeScript, "let a = 1; let b = 2;\n"),
            (SourceLang::TypeScript, "console.log(\n  1);\n"),
            (SourceLang::TypeScript, "let x = true ? 1 : 2;\n"),
            (SourceLang::TypeScript, "let xs = [1, 2];\nxs.push(3);\n"),
            (
                SourceLang::Java,
                "class Main {\n    public static void main(String[] args) {\n        for (int i = 0; i < 10; i += 2) {\n            System.out.println(i);\n        }\n    }\n}\n",
            ),
        ];
        for (lang, src) in cases {
            let (_, report) = translate(*lang, src);
            assert!(
                !report.unsupported.is_empty(),
                "{lang:?} should block: {src}"
            );
        }
    }

    #[test]
    fn keywords_inside_strings_do_not_block() {
        let (out, _) = clean(
            SourceLang::Java,
            "class Main {\n    public static void main(String[] args) {\n        System.out.println(\"class act, new york\");\n    }\n}\n",
        );
        assert!(out.contains("class act"), "{out}");
    }

    #[test]
    fn perl_subset() {
        let src = "use strict;\nuse warnings;\nsub add {\n    my ($a, $b) = @_;\n    return $a + $b;\n}\nmy $total = 0;\nfor (my $i = 1; $i <= 5; $i++) {\n    $total += $i;\n}\nmy @xs = (10, 20, 30);\nforeach my $x (@xs) {\n    $total += $x;\n}\nmy $i = 0;\nwhile ($i < 3) {\n    $i++;\n}\nif ($total > 10) {\n    print \"big $total\\n\";\n} elsif ($total == 10) {\n    print \"ten\\n\";\n} else {\n    print \"small\\n\";\n}\nprint add($total, $i) . \"\\n\";\nsay \"done\";\n";
        let (out, report) = clean(SourceLang::Perl, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        assert!(out.contains("print \"big ${total}\""), "{out}");
        assert!(report.scaffolding_lines >= 2);
        assert_eq!(run_ow(&out), "big 75\n78\ndone\n");
    }

    #[test]
    fn kotlin_subset() {
        let src = "fun add(a: Int, b: Int): Int {\n    return a + b\n}\nfun main() {\n    var total = 0\n    for (i in 1..5) {\n        total += i\n    }\n    val xs = listOf(10, 20, 30)\n    for (x in xs) {\n        total += x\n    }\n    var i = 0\n    while (i < 3) {\n        i += 1\n    }\n    if (total > 10) {\n        println(\"big $total\")\n    } else {\n        println(\"small\")\n    }\n    println(add(total, i))\n}\n";
        let (out, _) = clean(SourceLang::Kotlin, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("let xs = [10, 20, 30]"), "{out}");
        assert!(out.contains("print \"big ${total}\""), "{out}");
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn swift_subset() {
        let src = "func add(_ a: Int, _ b: Int) -> Int {\n    return a + b\n}\nvar total = 0\nfor i in 1...5 {\n    total += i\n}\nlet xs = [10, 20, 30]\nfor x in xs {\n    total += x\n}\nvar i = 0\nwhile i < 3 {\n    i += 1\n}\nif total > 10 {\n    print(\"big \\(total)\")\n} else {\n    print(\"small\")\n}\nprint(add(total, i))\n";
        let (out, _) = clean(SourceLang::Swift, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        assert!(out.contains("print \"big ${total}\""), "{out}");
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn dart_subset() {
        let src = "int add(int a, int b) {\n    return a + b;\n}\nvoid main() {\n    var total = 0;\n    for (var i = 1; i <= 5; i++) {\n        total += i;\n    }\n    var xs = [10, 20, 30];\n    for (var x in xs) {\n        total += x;\n    }\n    var i = 0;\n    while (i < 3) {\n        i++;\n    }\n    if (total > 10) {\n        print('big $total');\n    } else {\n        print('small');\n    }\n    print(add(total, i));\n}\n";
        let (out, _) = clean(SourceLang::Dart, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("print \"big ${total}\""), "{out}");
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn c_subset() {
        let src = "#include <stdio.h>\nint add(int a, int b) {\n    return a + b;\n}\nint main(void) {\n    int total = 0;\n    for (int i = 1; i <= 5; i++) {\n        total += i;\n    }\n    int xs[] = {10, 20, 30};\n    for (int j = 0; j < 3; j++) {\n        total += xs[j];\n    }\n    int i = 0;\n    while (i < 3) {\n        i++;\n    }\n    if (total > 10) {\n        printf(\"big %d\\n\", total);\n    } else {\n        puts(\"small\");\n    }\n    printf(\"%d\\n\", add(total, i));\n    return 0;\n}\n";
        let (out, report) = clean(SourceLang::C, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("let xs = [10, 20, 30]"), "{out}");
        assert!(out.contains("print \"big \" + str(total)"), "{out}");
        assert!(report.scaffolding_lines >= 2);
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn cpp_subset() {
        let src = "#include <iostream>\n#include <string>\nint add(int a, int b) {\n    return a + b;\n}\nint main() {\n    int total = 0;\n    for (int i = 1; i <= 5; i++) {\n        total += i;\n    }\n    int xs[] = {10, 20, 30};\n    for (int x : xs) {\n        total += x;\n    }\n    int i = 0;\n    while (i < 3) {\n        i++;\n    }\n    std::string label = \"big \";\n    if (total > 10) {\n        std::cout << label << total << std::endl;\n    } else {\n        std::cout << \"small\" << std::endl;\n    }\n    std::cout << add(total, i) << std::endl;\n    return 0;\n}\n";
        let (out, _) = clean(SourceLang::Cpp, src);
        assert!(out.contains("for x in xs {"), "{out}");
        assert!(out.contains("print str(label) + str(total)"), "{out}");
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn r_subset() {
        let src = "add <- function(a, b) {\n    return(a + b)\n}\ntotal <- 0\nfor (i in 1:5) {\n    total <- total + i\n}\nxs <- c(10, 20, 30)\nfor (x in xs) {\n    total <- total + x\n}\ni <- 0\nwhile (i < 3) {\n    i <- i + 1\n}\nif (total > 10) {\n    print(paste(\"big\", total))\n} else {\n    print(\"small\")\n}\nprint(add(total, i))\n";
        let (out, _) = clean(SourceLang::R, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        assert!(out.contains("let xs = [10, 20, 30]"), "{out}");
        assert_eq!(run_ow(&out), "big 75\n78\n");
        // R indexing is 1-based and is rewritten, not copied.
        let (out, _) = clean(SourceLang::R, "xs <- c(10, 20, 30)\nprint(xs[1] + xs[3])\n");
        assert!(out.contains("xs[(1) - 1]"), "{out}");
        assert_eq!(run_ow(&out), "40\n");
    }

    #[test]
    fn elixir_subset() {
        // No while and no accumulator rebinding in Elixir: the subset
        // uses recursion and prints loop values instead of faking them.
        let src = "defmodule Calc do\n    def add(a, b) do\n        a + b\n    end\n    def count(n) do\n        if n > 0 do\n            IO.puts(n)\n        end\n        if n > 1 do\n            count(n - 1)\n        end\n    end\nend\ntotal = 0\nfor i <- 1..5 do\n    IO.puts(i)\nend\nxs = [10, 20, 30]\nfor x <- xs do\n    IO.puts(x)\nend\nif total == 0 do\n    IO.puts(\"zero #{total}\")\nelse\n    IO.puts(\"nonzero\")\nend\nCalc.count(2)\nIO.puts(Calc.add(75, 3))\n";
        let (out, report) = clean(SourceLang::Elixir, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("return a + b"), "{out}");
        assert!(out.contains("for i in 1..(5 + 1) {"), "{out}");
        assert!(out.contains("print \"zero ${total}\""), "{out}");
        assert!(report.scaffolding_lines >= 1);
        assert_eq!(
            run_ow(&out),
            "1\n2\n3\n4\n5\n10\n20\n30\nzero 0\n2\n1\n78\n"
        );
    }

    #[test]
    fn shell_subset() {
        let src = "#!/bin/sh\nset -eu\nadd() {\n    local a=$1\n    local b=$2\n    echo $((a + b))\n}\ntotal=0\nfor ((i = 1; i <= 5; i++)); do\n    total=$((total + i))\ndone\nxs=(10 20 30)\nfor x in \"${xs[@]}\"; do\n    total=$((total + x))\ndone\ni=0\nwhile [ \"$i\" -lt 3 ]; do\n    i=$((i + 1))\ndone\nif [ \"$total\" -gt 10 ]; then\n    echo \"big $total\"\nelse\n    echo small\nfi\nadd \"$total\" \"$i\"\n";
        let (out, report) = clean(SourceLang::Shell, src);
        assert!(out.contains("fn add(a, b) {"), "{out}");
        assert!(out.contains("let xs = [10, 20, 30]"), "{out}");
        assert!(out.contains("print \"big ${total}\""), "{out}");
        assert!(report.scaffolding_lines >= 1);
        assert_eq!(run_ow(&out), "big 75\n78\n");
    }

    #[test]
    fn later_languages_block_outside_subset_with_lines() {
        let cases: &[(SourceLang, &str, usize)] = &[
            // Perl: import, hash, print without newline.
            (SourceLang::Perl, "my $x = 1;\nuse JSON;\n", 2),
            (SourceLang::Perl, "my %h = (a => 1);\n", 1),
            (SourceLang::Perl, "my $x = 1;\nprint $x;\n", 2),
            // Kotlin: class, when, import.
            (SourceLang::Kotlin, "class Foo {\n}\n", 1),
            (
                SourceLang::Kotlin,
                "fun main() {\n    val x = 1\n    when (x) {\n    }\n}\n",
                3,
            ),
            (SourceLang::Kotlin, "import kotlin.math.abs\n", 1),
            // Swift: import, struct, labeled parameters.
            (SourceLang::Swift, "import Foundation\n", 1),
            (SourceLang::Swift, "struct Point {\n}\n", 1),
            (
                SourceLang::Swift,
                "func add(a: Int, b: Int) -> Int {\n    return a + b\n}\n",
                1,
            ),
            // Dart: import, class, arrow function.
            (SourceLang::Dart, "import 'dart:io';\n", 1),
            (SourceLang::Dart, "class Foo {\n}\n", 1),
            (SourceLang::Dart, "int add(int a, int b) => a + b;\n", 1),
            // C: heap allocation, struct, prototype, other headers.
            (
                SourceLang::C,
                "#include <stdlib.h>\nint main(void) {\n    int *p = malloc(4);\n    return 0;\n}\n",
                3,
            ),
            (SourceLang::C, "struct Point {\n};\n", 1),
            (SourceLang::C, "int add(int a, int b);\n", 1),
            (SourceLang::C, "#include <curl/curl.h>\n", 1),
            // C++: class, vector, cout without endl.
            (SourceLang::Cpp, "class Foo {\n};\n", 1),
            (
                SourceLang::Cpp,
                "#include <vector>\nint main() {\n    std::vector<int> xs;\n    return 0;\n}\n",
                1,
            ),
            (
                SourceLang::Cpp,
                "#include <iostream>\nint main() {\n    std::cout << 1;\n    return 0;\n}\n",
                3,
            ),
            // R: library, pipe, data frame.
            (SourceLang::R, "library(dplyr)\n", 1),
            (SourceLang::R, "total <- 0\ntotal %>% print()\n", 2),
            (SourceLang::R, "df <- data.frame(x = 1)\n", 1),
            // Elixir: Enum, case, accumulator rebinding in a for.
            (
                SourceLang::Elixir,
                "xs = [1, 2]\nEnum.map(xs, fn x -> x end)\n",
                2,
            ),
            (
                SourceLang::Elixir,
                "total = 0\nfor i <- 1..5 do\n    total = total + i\nend\n",
                3,
            ),
            // Shell: external command, pipe, command substitution.
            (SourceLang::Shell, "ls -la\n", 1),
            (SourceLang::Shell, "echo hi | grep h\n", 1),
            (SourceLang::Shell, "today=$(date)\n", 1),
            (SourceLang::Shell, "echo hi > out.txt\n", 1),
        ];
        for (lang, src, line) in cases {
            let (out, report) = translate(*lang, src);
            assert!(
                report.unsupported.iter().any(|(l, _)| l == line),
                "{lang:?} expected a block at line {line}, got {:?}\n{out}",
                report.unsupported
            );
            assert!(report.coverage_percent() < 100.0, "{lang:?} {src}");
        }
    }

    #[test]
    fn extensions_map_to_languages() {
        for (path, lang) in [
            ("a.py", SourceLang::Python),
            ("a.js", SourceLang::JavaScript),
            ("a.mjs", SourceLang::JavaScript),
            ("a.go", SourceLang::Go),
            ("a.rb", SourceLang::Ruby),
            ("a.lua", SourceLang::Lua),
            ("a.php", SourceLang::Php),
            ("Main.java", SourceLang::Java),
            ("Program.cs", SourceLang::CSharp),
            ("a.ts", SourceLang::TypeScript),
            ("a.mts", SourceLang::TypeScript),
            ("main.rs", SourceLang::Rust),
            ("a.pl", SourceLang::Perl),
            ("Main.kt", SourceLang::Kotlin),
            ("main.swift", SourceLang::Swift),
            ("main.dart", SourceLang::Dart),
            ("main.c", SourceLang::C),
            ("util.h", SourceLang::C),
            ("main.cpp", SourceLang::Cpp),
            ("main.cc", SourceLang::Cpp),
            ("main.cxx", SourceLang::Cpp),
            ("util.hpp", SourceLang::Cpp),
            ("main.r", SourceLang::R),
            ("main.R", SourceLang::R),
            ("calc.ex", SourceLang::Elixir),
            ("main.exs", SourceLang::Elixir),
            ("run.sh", SourceLang::Shell),
        ] {
            assert_eq!(SourceLang::from_path(path), Some(lang), "{path}");
        }
        assert_eq!(SourceLang::from_path("a.tsx"), None);
        assert_eq!(SourceLang::from_path("a.txt"), None);
    }

    #[test]
    fn unclosed_brace_block_blocks() {
        let (_, report) = translate(SourceLang::Rust, "fn main() {\n    println!(\"hi\");\n");
        assert!(
            report
                .unsupported
                .iter()
                .any(|(_, what)| what == "unclosed block"),
            "{:?}",
            report.unsupported
        );
    }
}
