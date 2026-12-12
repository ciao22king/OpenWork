package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

var binaryPath string

func TestMain(m *testing.M) {
	dir, err := os.MkdirTemp("", "ow-translate-bin-*")
	if err != nil {
		panic(err)
	}
	defer os.RemoveAll(dir)
	name := "ow-translate"
	if runtime.GOOS == "windows" {
		name += ".exe"
	}
	binaryPath = filepath.Join(dir, name)
	cmd := exec.Command("go", "build", "-o", binaryPath, ".")
	cmd.Dir = "."
	if out, err := cmd.CombinedOutput(); err != nil {
		panic(string(out) + ": " + err.Error())
	}
	os.Exit(m.Run())
}

func runBinary(t *testing.T, args ...string) (string, string, int) {
	t.Helper()
	cmd := exec.Command(binaryPath, args...)
	var stdout, stderr strings.Builder
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	code := 0
	if err != nil {
		if exitErr, ok := err.(*exec.ExitError); ok {
			code = exitErr.ExitCode()
		} else {
			t.Fatal(err)
		}
	}
	return stdout.String(), stderr.String(), code
}

func TestNoArgumentsPrintsUsageAndExitsTwo(t *testing.T) {
	stdout, stderr, code := runBinary(t)
	if code != 2 {
		t.Fatalf("exit code = %d, want 2", code)
	}
	if !strings.Contains(stderr, "usage: ow-translate <directory>") {
		t.Fatalf("stderr = %q", stderr)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
}

func TestHelpIsTreatedAsAMissingDirectory(t *testing.T) {
	stdout, stderr, code := runBinary(t, "--help")
	if code != 1 {
		t.Fatalf("exit code = %d, want 1", code)
	}
	if !strings.Contains(stderr, "ow-translate:") {
		t.Fatalf("stderr = %q", stderr)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
}

func TestMissingDirectoryFails(t *testing.T) {
	stdout, stderr, code := runBinary(t, "/definitely-missing-openwork-project")
	if code != 1 {
		t.Fatalf("exit code = %d, want 1", code)
	}
	if !strings.Contains(stderr, "ow-translate:") {
		t.Fatalf("stderr = %q", stderr)
	}
	if !strings.Contains(stderr, "no such file") && !strings.Contains(stderr, "cannot find") {
		t.Fatalf("stderr = %q, want a not-found message", stderr)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
}

func TestEmptyProjectFails(t *testing.T) {
	dir := t.TempDir()
	stdout, stderr, code := runBinary(t, dir)
	if code != 1 {
		t.Fatalf("exit code = %d, want 1", code)
	}
	if !strings.Contains(stderr, "no supported source files") {
		t.Fatalf("stderr = %q", stderr)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
}

func TestValidProjectPrintsWrapper(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "a.py"), []byte("print(1)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code := runBinary(t, dir)
	if code != 0 {
		t.Fatalf("exit code = %d, want 0; stderr = %s", code, stderr)
	}
	if !strings.HasPrefix(stdout, "# OpenWork wrapper for the project in `") {
		t.Fatalf("stdout = %q", stdout)
	}
	if !strings.Contains(stdout, "let project = ") {
		t.Fatalf("stdout misses the project line: %q", stdout)
	}
	if !strings.Contains(stdout, "print \"  a.py\"") {
		t.Fatalf("stdout misses the source list: %q", stdout)
	}
}
