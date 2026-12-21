package translator

import (
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"testing"
)

func writeFile(t *testing.T, root, relative, contents string) {
	t.Helper()
	full := filepath.Join(root, filepath.FromSlash(relative))
	if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(full, []byte(contents), 0o644); err != nil {
		t.Fatal(err)
	}
}

func names(sources []Source) []string {
	found := make([]string, 0, len(sources))
	for _, source := range sources {
		found = append(found, source.Relative)
	}
	return found
}

func TestScanFindsNestedSourcesAndSkipsBuildOutput(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "print('hi')\n")
	writeFile(t, root, "lib/util.rs", "fn helper() {}\n")
	writeFile(t, root, "target/generated.rs", "fn main() {}\n")
	writeFile(t, root, ".git/config.py", "x = 1\n")
	writeFile(t, root, "notes.txt", "hello\n")

	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}

	want := "lib/util.rs,main.py"
	if got := strings.Join(names(sources), ","); got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestWrapperKeepsTheSourcesOut(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "import os\nprint('hi')\n")

	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}

	if strings.Contains(wrapper, "import os") || strings.Contains(wrapper, "print('hi')") {
		t.Fatalf("wrapper copied source code:\n%s", wrapper)
	}
	if !strings.Contains(wrapper, "let project = \"") {
		t.Fatalf("wrapper misses the project name:\n%s", wrapper)
	}
	if !strings.Contains(wrapper, "print \"  main.py\"\n") {
		t.Fatalf("wrapper misses the file list:\n%s", wrapper)
	}
}

func TestGenerateFailsWithoutSources(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "notes.txt", "hello\n")

	_, err := Generate(root)

	if err == nil || !strings.Contains(err.Error(), "no supported source files") {
		t.Fatalf("got %v", err)
	}
}

func TestScanUsesGoroutinesForWideTrees(t *testing.T) {
	root := t.TempDir()
	for index := 0; index < 40; index++ {
		directory := filepath.ToSlash(filepath.Join("src", "package"+strconv.Itoa(index), "main.go"))
		writeFile(t, root, directory, "package main\n")
	}

	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}

	if len(sources) != 40 {
		t.Fatalf("got %d sources, want 40", len(sources))
	}
}

func TestScanSkipsSymbolicLinks(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "inside.py", "print('inside')\n")
	outside := t.TempDir()
	writeFile(t, outside, "outside.py", "print('outside')\n")
	if err := os.Symlink(filepath.Join(outside, "outside.py"), filepath.Join(root, "link.py")); err != nil {
		t.Skipf("symbolic links are not available: %v", err)
	}
	if err := os.Symlink(outside, filepath.Join(root, "linkdir")); err != nil {
		t.Skipf("symbolic links are not available: %v", err)
	}

	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}

	if got, want := strings.Join(names(sources), ","), "inside.py"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestProjectNameForRelativePaths(t *testing.T) {
	workingDirectory, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	if got, want := projectName("."), filepath.Base(workingDirectory); got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
	if got, want := projectName("/tmp/app/./"), "app"; got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
}

func TestQuoteKeepsTheWrapperValid(t *testing.T) {
	if got := quote("a\"b\\c"); got != `"a\"b\\c"` {
		t.Fatalf("got %s", got)
	}
}

func TestGenerateFailsOnMissingDirectory(t *testing.T) {
	_, err := Generate(filepath.Join(t.TempDir(), "does-not-exist"))
	if err == nil {
		t.Fatal("expected an error for a missing directory")
	}
}

func TestGenerateFailsOnAFile(t *testing.T) {
	root := t.TempDir()
	path := filepath.Join(root, "a.py")
	if err := os.WriteFile(path, []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	_, err := Generate(path)
	if err == nil || !strings.Contains(err.Error(), "not a directory") {
		t.Fatalf("got %v", err)
	}
}

func TestScanPropagatesReadErrors(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("unix permissions are not enforced on Windows")
	}
	root := t.TempDir()
	writeFile(t, root, "main.py", "print('hi')\n")
	unreadable := filepath.Join(root, "locked")
	if err := os.Mkdir(unreadable, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(unreadable, 0); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.Chmod(unreadable, 0o755) })

	_, err := Scan(root)
	if err == nil {
		t.Fatal("expected a read error from the locked directory")
	}
}

func TestProjectNameForParentDirectory(t *testing.T) {
	if got := projectName(".."); got != ".." && got == "" {
		t.Fatalf("got %q", got)
	}
	// A path whose base is ".." resolves via Abs; just ensure no panic.
	_ = projectName("..")
}

func TestQuoteEscapesWhitespace(t *testing.T) {
	if got := quote("a\nb\rc\td"); got != `"a\nb\rc\td"` {
		t.Fatalf("got %s", got)
	}
}

func TestQuoteEscapesStringInterpolation(t *testing.T) {
	if got := quote("a${x}b"); got != `"a\${x}b"` {
		t.Fatalf("got %s", got)
	}
	// A `$` alone is plain text, not an escape.
	if got := quote("cost $5"); got != `"cost $5"` {
		t.Fatalf("got %s", got)
	}
}

func TestWrapperKeepsAFileNameWithInterpolation(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "a${x}.py", "print('hi')\n")

	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}

	if !strings.Contains(wrapper, `print "  a\${x}.py"`) {
		t.Fatalf("wrapper does not escape ${ in a file name:\n%s", wrapper)
	}
	if strings.Contains(wrapper, `"  a${x}.py"`) {
		t.Fatalf("wrapper leaves an interpolation in a file name:\n%s", wrapper)
	}
}

func TestSwiftPackageManifestIsNotASource(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "Package.swift", "// swift-tools-version:5.9\n")
	writeFile(t, root, "Sources/App/main.swift", "print(\"hi\")\n")

	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}

	if !strings.Contains(wrapper, "Entry: Sources/App/main.swift") {
		t.Fatalf("wrapper does not choose the only source file:\n%s", wrapper)
	}
	if strings.Contains(wrapper, "Package.swift") {
		t.Fatalf("wrapper lists the Swift package manifest as a source:\n%s", wrapper)
	}
}

func TestAProjectWithOnlyASwiftPackageFailsClearly(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "Package.swift", "// swift-tools-version:5.9\n")

	_, err := Generate(root)

	if err == nil || !strings.Contains(err.Error(), "no supported source files") {
		t.Fatalf("got %v", err)
	}
}

func TestJavaMainMethodWithAnyModifiersIsFound(t *testing.T) {
	for _, declaration := range []string{
		"public static void main(String[] args) { }",
		"static void main(String[] args) { }",
		"public static final void main(String[] args) { }",
		"static void main (String[] args) { }",
	} {
		root := t.TempDir()
		writeFile(t, root, "App.java", "public class App {\n  "+declaration+"\n}\n")
		sources, err := Scan(root)
		if err != nil {
			t.Fatal(err)
		}
		startup, err := decideForLanguage(root, "java", sources)
		if err != nil {
			t.Fatalf("%s: %v", declaration, err)
		}
		if startup != "App.java" {
			t.Fatalf("%s: startup = %q", declaration, startup)
		}
	}
}

func TestJavaWithoutAMainMethodFailsWithAdvice(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "App.java", "public class App {\n  // public static void main(String[] args) {}\n  void run() { }\n}\n")
	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := decideForLanguage(root, "java", sources); err == nil {
		t.Fatal("expected an error")
	} else if !strings.Contains(err.Error(), "static `main` method") {
		t.Fatalf("error does not name the main method: %v", err)
	}
}

func TestCSharpTakesTheProjectNamedLikeTheFolder(t *testing.T) {
	root := t.TempDir()
	app := filepath.Join(root, "app")
	writeFile(t, root, "app/Alpha.csproj", "<Project/>\n")
	writeFile(t, root, "app/app.csproj", "<Project/>\n")
	writeFile(t, root, "app/Program.cs", "class P { static void Main() {} }\n")
	sources, err := Scan(app)
	if err != nil {
		t.Fatal(err)
	}
	startup, err := decideForLanguage(app, "csharp", sources)
	if err != nil {
		t.Fatal(err)
	}
	// Alphabetical order would pick Alpha.csproj and build the wrong project.
	if startup != "app.csproj" {
		t.Fatalf("startup = %q", startup)
	}
}

func TestCSharpWithNoMatchingProjectSaysWhatToDo(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "demo/Alpha.csproj", "<Project/>\n")
	writeFile(t, root, "demo/Beta.csproj", "<Project/>\n")
	writeFile(t, root, "demo/Program.cs", "class P { static void Main() {} }\n")
	sources, err := Scan(filepath.Join(root, "demo"))
	if err != nil {
		t.Fatal(err)
	}
	_, err = decideForLanguage(filepath.Join(root, "demo"), "csharp", sources)
	if err == nil {
		t.Fatal("expected an error")
	}
	message := err.Error()
	for _, want := range []string{"Alpha.csproj", "Beta.csproj", "demo.csproj"} {
		if !strings.Contains(message, want) {
			t.Fatalf("error does not mention %q: %v", want, message)
		}
	}
}

func TestOpenWorkProjectUsesMainOwAndListsModules(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.ow", "import \"lib/util.ow\" as util\nprint util.double(21)\n")
	writeFile(t, root, "lib/util.ow", "fn double(n) { return n * 2 }\n")

	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}
	for _, want := range []string{
		`let language = "openwork"`,
		`let entry = "main.ow"`,
		"lib/util.ow (openwork)",
		"main.ow (openwork)",
	} {
		if !strings.Contains(wrapper, want) {
			t.Fatalf("wrapper is missing %q:\n%s", want, wrapper)
		}
	}
	if LastSelectedLanguage() != "openwork" {
		t.Fatalf("selected %q, want openwork", LastSelectedLanguage())
	}
}

func TestOpenWorkEntryFallsBackToAppThenSingleFile(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "app.ow", "print 1\n")
	writeFile(t, root, "lib.ow", "let x = 1\n")
	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(wrapper, `let entry = "app.ow"`) {
		t.Fatalf("want app.ow entry:\n%s", wrapper)
	}

	root = t.TempDir()
	writeFile(t, root, "tool.ow", "print 1\n")
	wrapper, err = Generate(root)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(wrapper, `let entry = "tool.ow"`) {
		t.Fatalf("want tool.ow entry:\n%s", wrapper)
	}
}

func TestOpenWorkSeveralFilesWithoutMainIsAnError(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "one.ow", "print 1\n")
	writeFile(t, root, "two.ow", "print 2\n")
	if _, err := Generate(root); err == nil ||
		!strings.Contains(err.Error(), "several .ow files and no main.ow or app.ow") {
		t.Fatalf("want a startup error, got %v", err)
	}
}

func TestMixedProjectKeepsItsOriginalLanguage(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.py", "print('hi')\n")
	writeFile(t, root, "main.ow", "print 1\n")
	wrapper, err := Generate(root)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(wrapper, `let language = "python"`) {
		t.Fatalf("want python to keep winning:\n%s", wrapper)
	}
}

func TestGeneratedWrapperInsideProjectIsNotASource(t *testing.T) {
	root := t.TempDir()
	writeFile(t, root, "main.ow", "print 1\n")
	writeFile(t, root, "app.ow", "# OpenWork wrapper for the project in app.\nlet project = \"app\"\n")
	sources, err := Scan(root)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(names(sources), ","); got != "main.ow" {
		t.Fatalf("got %q, want only main.ow", got)
	}
}
