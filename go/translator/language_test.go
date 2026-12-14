package translator

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// These tests call the internal functions directly, so every branch of the
// translator is measured without starting the ow-translate binary.

func TestLanguageForEverySupportedExtension(t *testing.T) {
	cases := map[string]string{
		".py": "python", ".js": "javascript", ".ts": "typescript", ".rb": "ruby",
		".pl": "perl", ".php": "php", ".java": "java", ".kt": "kotlin",
		".sh": "shell", ".cs": "csharp", ".dart": "dart", ".swift": "swift",
		".lua": "lua", ".r": "r", ".exs": "elixir", ".go": "go", ".c": "c",
		".cc": "cpp", ".cpp": "cpp", ".cxx": "cpp", ".rs": "rust",
		".txt": "unknown", ".": "unknown",
	}
	for extension, want := range cases {
		if got := languageForExtension(extension); got != want {
			t.Errorf("languageForExtension(%q) = %q, want %q", extension, got, want)
		}
	}
	// The scan lowercases the extension first, but the function is safe alone.
	if got := languageForExtension(".PY"); got != "python" {
		t.Errorf("languageForExtension(\".PY\") = %q", got)
	}
}

func TestStartupForEveryLanguage(t *testing.T) {
	cases := []struct {
		name  string
		files map[string]string
		want  string
	}{
		{"python", map[string]string{"main.py": "", "other.py": ""}, "main.py"},
		{"javascript", map[string]string{"main.js": "", "other.js": ""}, "main.js"},
		{"typescript", map[string]string{"main.ts": "", "other.ts": ""}, "main.ts"},
		{"ruby", map[string]string{"main.rb": "", "other.rb": ""}, "main.rb"},
		{"perl", map[string]string{"app.pl": "", "other.pl": ""}, "app.pl"},
		{"php", map[string]string{"index.php": "", "other.php": ""}, "index.php"},
		{"java", map[string]string{
			"Helper.java": "class Helper {}\n",
			"App.java":    "class App { static void main(String[] a) {} }\n",
		}, "App.java"},
		{"kotlin", map[string]string{"Main.kt": "", "other.kt": ""}, "Main.kt"},
		{"csharp", map[string]string{"project.csproj": "<Project/>\n", "Program.cs": ""}, "project.csproj"},
		{"swift", map[string]string{"main.swift": "", "other.swift": ""}, "main.swift"},
		{"dart", map[string]string{"main.dart": "", "other.dart": ""}, "main.dart"},
		{"go", map[string]string{"main.go": "package main\n"}, "main.go"},
		{"c", map[string]string{"main.c": "", "other.c": ""}, "main.c"},
		{"cpp", map[string]string{"main.cpp": "", "other.cpp": ""}, "main.cpp"},
		{"rust", map[string]string{"Cargo.toml": "[package]\n", "src/main.rs": ""}, "Cargo.toml"},
		{"lua", map[string]string{"init.lua": "", "other.lua": ""}, "init.lua"},
		{"r", map[string]string{"main.R": "", "other.R": ""}, "main.R"},
		{"elixir", map[string]string{"app.exs": "", "other.exs": ""}, "app.exs"},
		{"shell", map[string]string{"run.sh": "", "other.sh": ""}, "run.sh"},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			root := t.TempDir()
			for relative, content := range test.files {
				writeFile(t, root, relative, content)
			}
			sources, err := Scan(root)
			if err != nil {
				t.Fatal(err)
			}
			startup, err := decideStartup(root, sources)
			if err != nil {
				t.Fatalf("decideStartup: %v", err)
			}
			if startup != test.want {
				t.Fatalf("startup = %q, want %q", startup, test.want)
			}
			if language := projectLanguage(sources, startup); language != test.name {
				t.Fatalf("projectLanguage = %q, want %q", language, test.name)
			}
		})
	}
}

func TestStartupErrorsForAmbiguousProjects(t *testing.T) {
	cases := []struct {
		name  string
		files map[string]string
		want  string
	}{
		{"python", map[string]string{"a.py": "", "b.py": ""}, "several .py files"},
		{"javascript", map[string]string{"a.js": "", "b.js": ""}, "several .js files"},
		{"typescript", map[string]string{"a.ts": "", "b.ts": ""}, "several .ts files"},
		{"ruby", map[string]string{"a.rb": "", "b.rb": ""}, "several .rb files"},
		{"perl", map[string]string{"a.pl": "", "b.pl": ""}, "several .pl files"},
		{"php", map[string]string{"a.php": "", "b.php": ""}, "several .php files"},
		{"java", map[string]string{"a.java": "", "b.java": ""}, "no .java file declares"},
		{"kotlin", map[string]string{"a.kt": "", "b.kt": ""}, "several .kt files"},
		{"swift", map[string]string{"a.swift": "", "b.swift": ""}, "several .swift files"},
		{"dart", map[string]string{"a.dart": "", "b.dart": ""}, "several .dart files"},
		{"c", map[string]string{"a.c": "", "b.c": ""}, "several .c files"},
		{"cpp", map[string]string{"a.cpp": "", "b.cc": ""}, "several C++ files"},
		{"rust", map[string]string{"a.rs": "", "b.rs": ""}, "several .rs files"},
		{"lua", map[string]string{"a.lua": "", "b.lua": ""}, "several .lua files"},
		{"r", map[string]string{"a.R": "", "b.R": ""}, "several .R/.r files"},
		{"elixir", map[string]string{"a.exs": "", "b.exs": ""}, "several .exs files"},
		{"shell", map[string]string{"a.sh": "", "b.sh": ""}, "several .sh files"},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			root := t.TempDir()
			for relative := range test.files {
				writeFile(t, root, relative, "")
			}
			sources, err := Scan(root)
			if err != nil {
				t.Fatal(err)
			}
			_, err = decideForLanguage(root, test.name, sources)
			if err == nil {
				t.Fatal("expected an error")
			}
			if !strings.Contains(err.Error(), test.want) {
				t.Fatalf("error = %q, want it to contain %q", err, test.want)
			}
		})
	}
}

func TestGoNeedsAGoModWithSeveralFiles(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.go", "package main\n\nfunc main() {}\n")
	writeFile(t, root, "helper.go", "package main\n")
	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := decideForLanguage(root, "go", sources); err == nil {
		t.Fatal("expected an error without a go.mod")
	} else if !strings.Contains(err.Error(), "go.mod") {
		t.Fatalf("error = %q", err)
	}
	writeFile(t, root, "go.mod", "module demo\n")
	startup, err := decideForLanguage(root, "go", sources)
	if err != nil {
		t.Fatal(err)
	}
	if startup != "main.go" {
		t.Fatalf("startup = %q", startup)
	}
}

func TestGoWithoutPackageMainIsAnError(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.go", "package demo\n")
	writeFile(t, root, "helper.go", "package demo\n")
	writeFile(t, root, "go.mod", "module demo\n")
	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}
	_, err = decideForLanguage(root, "go", sources)
	if err == nil || !strings.Contains(err.Error(), "package main") {
		t.Fatalf("error = %v", err)
	}
}

func TestStartupFollowsTheFixedLanguageOrder(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "print(1)\n")
	writeFile(t, root, "main.js", "console.log(1)\n")
	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}
	startup, err := decideStartup(root, sources)
	if err != nil {
		t.Fatal(err)
	}
	if startup != "main.py" {
		t.Fatalf("startup = %q, want the Python file", startup)
	}
}

func TestStartupIsEmptyWithoutCandidates(t *testing.T) {
	startup, err := decideStartup(t.TempDir(), nil)
	if err != nil || startup != "" {
		t.Fatalf("startup = %q, err = %v", startup, err)
	}
	if language := projectLanguage(nil, ""); language != "mixed" {
		t.Fatalf("projectLanguage(nil) = %q", language)
	}
}

func TestProjectLanguageForManifests(t *testing.T) {
	if got := projectLanguage(nil, "Cargo.toml"); got != "rust" {
		t.Fatalf("Cargo.toml = %q", got)
	}
	if got := projectLanguage(nil, "app.csproj"); got != "csharp" {
		t.Fatalf("app.csproj = %q", got)
	}
	if got := projectLanguage(nil, "main.R"); got != "r" {
		t.Fatalf("main.R = %q", got)
	}
	sources := []Source{{Relative: "main.py", Language: "python"}}
	if got := projectLanguage(sources, "main.py"); got != "python" {
		t.Fatalf("single = %q", got)
	}
	mixed := []Source{{Relative: "main.py", Language: "python"}, {Relative: "a.js", Language: "javascript"}}
	if got := projectLanguage(mixed, ""); got != "mixed" {
		t.Fatalf("mixed = %q", got)
	}
}

func TestWrapperWritesEveryLine(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "print(1)\n")
	sources := []Source{{Relative: "main.py", Language: "python"}}
	text := Wrapper(root, sources, "python", "main.py")
	for _, want := range []string{
		"# OpenWork wrapper for the project in ",
		"# Language: python",
		"# Entry: main.py",
		"# Sources: 1",
		"let project = ",
		"let language = \"python\"",
		"let entry = \"main.py\"",
		"print \"Entry: \" + entry",
		"print \"  main.py\"",
	} {
		if !strings.Contains(text, want) {
			t.Fatalf("wrapper does not contain %q:\n%s", want, text)
		}
	}
	// Without an entry there is no entry line and no entry print.
	text = Wrapper(root, sources, "python", "")
	if strings.Contains(text, "# Entry:") || strings.Contains(text, "print \"Entry: \"") {
		t.Fatalf("wrapper writes an entry line without an entry:\n%s", text)
	}
}

func TestWrapperEscapesAStrangeProjectName(t *testing.T) {
	parent := t.TempDir()
	root := filepath.Join(parent, "café ${name} \"quoted\"")
	if err := os.Mkdir(root, 0o755); err != nil {
		t.Fatal(err)
	}
	writeFile(t, root, "main.py", "")
	text := Wrapper(root, []Source{{Relative: "main.py", Language: "python"}}, "python", "main.py")
	if !strings.Contains(text, `let project = "café \${name} \"quoted\""`) {
		t.Fatalf("project line = %q", text)
	}
	// A newline in the entry would end the comment: it becomes a space.
	text = Wrapper(root, nil, "python", "a\nb")
	if !strings.Contains(text, "# Entry: a b") {
		t.Fatalf("entry comment = %q", text)
	}
}

func TestProjectNameResolvesRelativePaths(t *testing.T) {
	for _, path := range []string{".", ".."} {
		name := projectName(path)
		if name == "." || name == ".." || name == "" {
			t.Fatalf("projectName(%q) = %q", path, name)
		}
	}
	if got := projectName("/tmp/plain-folder"); got != "plain-folder" {
		t.Fatalf("projectName = %q", got)
	}
}

func TestQuoteEscapesEverySpecialCharacter(t *testing.T) {
	cases := map[string]string{
		"plain":      `"plain"`,
		`a"b`:        `"a\"b"`,
		`a\b`:        `"a\\b"`,
		"a\nb":       `"a\nb"`,
		"a\rb":       `"a\rb"`,
		"a\tb":       `"a\tb"`,
		"${x}":       `"\${x}"`,
		"a$b":        `"a$b"`,
		"café naïve": `"café naïve"`,
	}
	for value, want := range cases {
		if got := quote(value); got != want {
			t.Errorf("quote(%q) = %s, want %s", value, got, want)
		}
	}
}

func TestSanitizeCommentReplacesLineBreaks(t *testing.T) {
	got := sanitizeComment("a\nb\rc\td")
	if got != "a b c d" {
		t.Fatalf("sanitizeComment = %q", got)
	}
}

func TestGenerateReportsCompiledElixir(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.ex", "IO.puts(1)\n")
	_, err := Generate(root)
	if err == nil || !strings.Contains(err.Error(), "compiled .ex files are not supported") {
		t.Fatalf("error = %v", err)
	}
}

func TestGenerateRecordsSelectedAndIgnoredLanguages(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "print(1)\n")
	writeFile(t, root, "main.js", "console.log(1)\n")
	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(wrapper, `let language = "python"`) {
		t.Fatalf("wrapper = %q", wrapper)
	}
	if got := LastSelectedLanguage(); got != "python" {
		t.Fatalf("LastSelectedLanguage = %q", got)
	}
	if got := LastIgnoredLanguages(); got != "javascript" {
		t.Fatalf("LastIgnoredLanguages = %q", got)
	}
}

func TestGenerateReportsAnEmptyFolder(t *testing.T) {
	_, err := Generate(t.TempDir())
	if err == nil || !strings.Contains(err.Error(), "no supported source files") {
		t.Fatalf("error = %v", err)
	}
}
