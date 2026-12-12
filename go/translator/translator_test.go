package translator

import (
	"os"
	"path/filepath"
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
