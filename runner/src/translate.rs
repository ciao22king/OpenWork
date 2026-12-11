use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Python,
    Rust,
    Go,
    C,
    Cpp,
}

impl Language {
    fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "py" => Some(Self::Python),
            "rs" => Some(Self::Rust),
            "go" => Some(Self::Go),
            "c" => Some(Self::C),
            "cc" | "cpp" | "cxx" => Some(Self::Cpp),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Python => "Python",
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::C => "C",
            Self::Cpp => "C++",
        }
    }

    fn is_braced(self) -> bool {
        self != Self::Python
    }
}

pub(super) fn translate_directory(root: &Path) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("not a directory: {}", root.display()));
    }

    let mut files = Vec::new();
    collect_sources(root, root, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "no supported source files found in {} (supported: .py, .rs, .go, .c, .cc, .cpp, .cxx)",
            root.display()
        ));
    }

    let mut output = String::new();
    for path in files {
        let language = Language::from_path(&path).expect("only supported files are collected");
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let translated = translate_source(language, &source)
            .map_err(|error| format!("{}: {error}", relative.display()))?;
        if !translated.trim().is_empty() {
            output.push_str(&format!("# Translated from {}\n", relative.display()));
            output.push_str(&translated);
            output.push('\n');
        }
    }

    if output.trim().is_empty() {
        return Err("no supported statements found in source files".to_owned());
    }
    Ok(output)
}

fn collect_sources(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("could not read {}: {error}", directory.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("could not read directory entry: {error}"))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
        if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || matches!(
                    name.as_ref(),
                    "target" | "build" | "dist" | "vendor" | "node_modules"
                )
            {
                continue;
            }
            collect_sources(root, &path, files)?;
        } else if file_type.is_file() && Language::from_path(&path).is_some() {
            files.push(path);
        }
    }
    Ok(())
}

fn translate_source(language: Language, source: &str) -> Result<String, String> {
    if language == Language::Python {
        translate_python(source)
    } else {
        translate_braced(language, source)
    }
}

fn translate_python(source: &str) -> Result<String, String> {
    let mut output = String::new();
    let mut blocks: Vec<(usize, bool)> = Vec::new();
    let mut declared = Vec::new();

    for (line_index, raw_line) in source.lines().enumerate() {
        let line_number = line_index + 1;
        let without_comment = strip_comment(raw_line, '#');
        if without_comment.trim().is_empty() {
            continue;
        }
        let indentation = without_comment
            .bytes()
            .take_while(|byte| *byte == b' ' || *byte == b'\t')
            .count();
        let line = without_comment.trim();

        if line.starts_with("import ") || line.starts_with("from ") {
            continue;
        }
        if line.starts_with("def main(") && line.ends_with(':') {
            continue;
        }
        if line.starts_with("if __name__ == \"__main__\":")
            || line.starts_with("if __name__ == '__main__':")
        {
            continue;
        }

        if line == "else:" {
            if blocks
                .last()
                .is_some_and(|(level, _)| *level == indentation)
            {
                output.push_str("} else {\n");
                continue;
            }
            return Err(line_error(line_number, "else without a matching if"));
        }

        while blocks
            .last()
            .is_some_and(|(level, _)| indentation <= *level)
        {
            blocks.pop();
            output.push_str("}\n");
        }

        if let Some(condition) = line
            .strip_prefix("if ")
            .and_then(|value| value.strip_suffix(':'))
        {
            output.push_str(&format!(
                "if {} {{\n",
                translate_expression(condition, Language::Python)
            ));
            blocks.push((indentation, false));
        } else if let Some(condition) = line
            .strip_prefix("while ")
            .and_then(|value| value.strip_suffix(':'))
        {
            output.push_str(&format!(
                "while {} {{\n",
                translate_expression(condition, Language::Python)
            ));
            blocks.push((indentation, false));
        } else if let Some(statement) =
            translate_simple_statement(Language::Python, line, line_number, &mut declared)?
        {
            output.push_str(&statement);
            output.push('\n');
        } else {
            return Err(line_error(
                line_number,
                "unsupported Python syntax (only simple statements, if, and while are supported)",
            ));
        }
    }

    while blocks.pop().is_some() {
        output.push_str("}\n");
    }
    Ok(output)
}

fn translate_braced(language: Language, source: &str) -> Result<String, String> {
    let mut output = String::new();
    let mut declared = Vec::new();
    let mut brace_depth = 0usize;
    let mut saw_main = false;

    for (line_index, raw_line) in source.lines().enumerate() {
        let line_number = line_index + 1;
        let line = strip_line_comment(raw_line, language).trim().to_owned();
        if line.is_empty() {
            continue;
        }
        if is_ignored_directive(language, &line) {
            continue;
        }

        if is_main_declaration(language, &line) {
            if saw_main {
                return Err(line_error(
                    line_number,
                    "multiple main functions in one source file",
                ));
            }
            saw_main = true;
            brace_depth = 1;
            continue;
        }

        if line == "}" {
            if brace_depth == 0 {
                return Err(line_error(line_number, "unexpected closing brace"));
            }
            brace_depth -= 1;
            if brace_depth > 0 {
                output.push_str("}\n");
            }
            continue;
        }

        if line.starts_with("} else") {
            if brace_depth == 0 {
                return Err(line_error(line_number, "else without a matching if"));
            }
            let rest = line.trim_start_matches('}').trim();
            if rest == "else {" || rest == "else" {
                output.push_str("} else {\n");
                continue;
            }
            if let Some(condition) = rest
                .strip_prefix("else if ")
                .or_else(|| rest.strip_prefix("else if("))
            {
                let condition = condition.trim_end_matches('{').trim();
                output.push_str(&format!(
                    "}} else if {} {{\n",
                    translate_expression(condition, language)
                ));
                continue;
            }
        }

        if let Some(condition) = block_condition(&line, "if") {
            output.push_str(&format!(
                "if {} {{\n",
                translate_expression(condition, language)
            ));
            brace_depth += 1;
            continue;
        }
        if let Some(condition) = block_condition(&line, "while") {
            output.push_str(&format!(
                "while {} {{\n",
                translate_expression(condition, language)
            ));
            brace_depth += 1;
            continue;
        }
        if language == Language::Go {
            if let Some(condition) = line
                .strip_prefix("for ")
                .and_then(|value| value.strip_suffix('{'))
            {
                output.push_str(&format!(
                    "while {} {{\n",
                    translate_expression(condition, language)
                ));
                brace_depth += 1;
                continue;
            }
        }

        if brace_depth == 0 && saw_main {
            return Err(line_error(
                line_number,
                "statements outside main are not supported",
            ));
        }
        if let Some(statement) =
            translate_simple_statement(language, &line, line_number, &mut declared)?
        {
            output.push_str(&statement);
            output.push('\n');
        } else {
            return Err(line_error(
                line_number,
                "unsupported syntax (only simple statements, if, and while are supported)",
            ));
        }
    }

    if brace_depth != 0 {
        return Err("unclosed block".to_owned());
    }
    Ok(output)
}

fn translate_simple_statement(
    language: Language,
    source: &str,
    line: usize,
    declared: &mut Vec<String>,
) -> Result<Option<String>, String> {
    let source = source.trim().trim_end_matches(';').trim();

    if let Some(value) = print_argument(language, source) {
        return Ok(Some(format!(
            "print {}",
            translate_expression(value, language)
        )));
    }

    let source = match language {
        Language::Rust => source
            .strip_prefix("let mut ")
            .or_else(|| source.strip_prefix("let "))
            .unwrap_or(source),
        Language::Go => source.strip_prefix("var ").unwrap_or(source),
        Language::C | Language::Cpp => strip_c_type(source).unwrap_or(source),
        Language::Python => source,
    };

    let (name, value, is_declaration) = if let Some((name, value)) = source.split_once(":=") {
        (name.trim(), value.trim(), true)
    } else if let Some((name, value)) = source.split_once('=') {
        let name = name.trim();
        if name.contains('!') || name.contains('=') || name.contains('<') || name.contains('>') {
            return Ok(None);
        }
        let declaration = matches!(
            language,
            Language::Rust | Language::Go | Language::C | Language::Cpp
        ) && (source != source.trim_start_matches("let ")
            || source != source.trim_start_matches("var ")
            || strip_c_type(source).is_some());
        (name, value.trim(), declaration)
    } else {
        return Ok(None);
    };

    if !valid_identifier(name) || value.is_empty() {
        return Ok(None);
    }
    let value = translate_expression(value, language);
    let declared_before = declared.iter().any(|existing| existing == name);
    let declaration = is_declaration || !declared_before;
    if declaration {
        if declared_before {
            return Err(line_error(
                line,
                &format!("`{name}` is declared more than once"),
            ));
        }
        declared.push(name.to_owned());
        Ok(Some(format!("let {name} = {value}")))
    } else {
        Ok(Some(format!("set {name} = {value}")))
    }
}

fn print_argument<'a>(language: Language, source: &'a str) -> Option<&'a str> {
    let source = match language {
        Language::Python => source.strip_prefix("print(")?.strip_suffix(')')?,
        Language::Rust => source
            .strip_prefix("println!(")
            .or_else(|| source.strip_prefix("print!("))?
            .strip_suffix(')')?,
        Language::Go => source
            .strip_prefix("fmt.Println(")
            .or_else(|| source.strip_prefix("fmt.Print("))?
            .strip_suffix(')')?,
        Language::C => {
            if let Some(value) = source
                .strip_prefix("puts(")
                .and_then(|s| s.strip_suffix(')'))
            {
                return Some(value);
            }
            source.strip_prefix("printf(")?.strip_suffix(')')?
        }
        Language::Cpp => {
            let value = source
                .strip_prefix("std::cout << ")
                .or_else(|| source.strip_prefix("cout << "))?;
            value.strip_suffix(" << std::endl").unwrap_or(value)
        }
    };
    if language == Language::C && source.contains(',') {
        return None;
    }
    Some(source.trim())
}

fn translate_expression(expression: &str, language: Language) -> String {
    let mut expression = expression.trim().to_owned();
    if language == Language::Rust {
        expression = expression.replace("&&", " and ").replace("||", " or ");
        expression = replace_unary_not(&expression);
    } else if matches!(language, Language::Go | Language::C | Language::Cpp) {
        expression = expression.replace("&&", " and ").replace("||", " or ");
        expression = replace_unary_not(&expression);
    }
    expression
}

fn replace_unary_not(expression: &str) -> String {
    let mut output = String::with_capacity(expression.len());
    let mut chars = expression.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '!' && chars.peek() != Some(&'=') {
            output.push_str("not ");
        } else {
            output.push(character);
        }
    }
    output
}

fn block_condition<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let after_keyword = line.strip_prefix(keyword)?;
    let condition = after_keyword.trim().strip_suffix('{')?.trim();
    Some(
        condition
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(condition),
    )
}

fn is_main_declaration(language: Language, line: &str) -> bool {
    match language {
        Language::Rust => line.starts_with("fn main()") && line.ends_with('{'),
        Language::Go => line.starts_with("func main()") && line.ends_with('{'),
        Language::C | Language::Cpp => {
            (line.contains(" main(") || line.starts_with("main(")) && line.ends_with('{')
        }
        Language::Python => false,
    }
}

fn is_ignored_directive(language: Language, line: &str) -> bool {
    match language {
        Language::Rust => line.starts_with("use ") || line.starts_with("mod "),
        Language::Go => {
            line.starts_with("package ")
                || line.starts_with("import ")
                || line == ")"
                || line.starts_with('"')
        }
        Language::C | Language::Cpp => line.starts_with("#include") || line.starts_with("#define"),
        Language::Python => line.starts_with("import ") || line.starts_with("from "),
    }
}

fn strip_c_type(source: &str) -> Option<&str> {
    for prefix in [
        "unsigned int ",
        "long long ",
        "long ",
        "int ",
        "float ",
        "double ",
        "bool ",
        "char ",
        "auto ",
        "string ",
        "std::string ",
    ] {
        if let Some(rest) = source.strip_prefix(prefix) {
            return Some(rest);
        }
    }
    None
}

fn valid_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn strip_comment(source: &str, marker: char) -> &str {
    source.find(marker).map_or(source, |index| &source[..index])
}

fn strip_line_comment(source: &str, language: Language) -> &str {
    let marker = match language {
        Language::Python => '#',
        _ => '/',
    };
    if marker == '/' {
        source.find("//").map_or(source, |index| &source[..index])
    } else {
        strip_comment(source, marker)
    }
}

fn line_error(line: usize, message: &str) -> String {
    format!("line {line}: {message}")
}

#[cfg(test)]
mod tests {
    use super::{translate_source, Language};
    use std::path::Path;

    #[test]
    fn translates_simple_console_programs_for_each_language() {
        let samples = [
            (Language::Python, "print(\"hello\")", "print \"hello\""),
            (
                Language::Rust,
                "fn main() {\n println!(\"hello\");\n}",
                "print \"hello\"",
            ),
            (
                Language::Go,
                "package main\nfunc main() {\n fmt.Println(\"hello\")\n}",
                "print \"hello\"",
            ),
            (
                Language::C,
                "#include <stdio.h>\nint main() {\n printf(\"hello\\n\");\n}",
                "print \"hello\\n\"",
            ),
            (
                Language::Cpp,
                "#include <iostream>\nint main() {\n std::cout << \"hello\" << std::endl;\n}",
                "print \"hello\"",
            ),
        ];

        for (language, source, expected) in samples {
            let output = translate_source(language, source).unwrap();
            assert!(output.contains(expected), "{language:?}: {output}");
        }
    }

    #[test]
    fn translates_variables_and_control_flow() {
        let source = "fn main() {\n let mut count = 0;\n while count < 2 {\n println!(\"tick\");\n count = count + 1;\n }\n}";
        let output = translate_source(Language::Rust, source).unwrap();
        assert!(output.contains("let count = 0"));
        assert!(output.contains("while count < 2 {"));
        assert!(output.contains("set count = count + 1"));
    }

    #[test]
    fn rejects_unsupported_statements_instead_of_emitting_partial_output() {
        let error = translate_source(Language::Python, "import os\nos.remove('file')").unwrap_err();
        assert!(error.contains("unsupported Python syntax"));
    }

    #[test]
    fn recognizes_supported_source_extensions() {
        for extension in ["py", "rs", "go", "c", "cc", "cpp", "cxx"] {
            let path = Path::new("source").with_extension(extension);
            assert!(Language::from_path(&path).is_some(), "{extension}");
        }
    }
}
