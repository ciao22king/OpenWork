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

func TestHelpFlagPrintsUsageAndExitsZero(t *testing.T) {
	for _, flag := range []string{"--help", "-h"} {
		stdout, stderr, code := runBinary(t, flag)
		if code != 0 {
			t.Fatalf("%s: exit code = %d, want 0", flag, code)
		}
		if !strings.Contains(stdout, "usage: ow-translate <directory>") {
			t.Fatalf("%s: stdout = %q", flag, stdout)
		}
		if !strings.Contains(stdout, "-h, --help") {
			t.Fatalf("%s: stdout misses the help option: %q", flag, stdout)
		}
		if stderr != "" {
			t.Fatalf("%s: stderr = %q, want empty", flag, stderr)
		}
	}
}

func TestVersionFlagPrintsVersionAndExitsZero(t *testing.T) {
	versionBytes, err := os.ReadFile("VERSION")
	if err != nil {
		t.Fatal(err)
	}
	want := "ow-translate " + strings.TrimSpace(string(versionBytes)) + "\n"
	stdout, stderr, code := runBinary(t, "--version")
	if code != 0 {
		t.Fatalf("exit code = %d, want 0", code)
	}
	if stdout != want {
		t.Fatalf("stdout = %q, want %q", stdout, want)
	}
	if stderr != "" {
		t.Fatalf("stderr = %q, want empty", stderr)
	}
}

func TestUnknownOptionIsRejected(t *testing.T) {
	for _, flag := range []string{"--foo", "-x"} {
		stdout, stderr, code := runBinary(t, flag)
		if code != 1 {
			t.Fatalf("%s: exit code = %d, want 1", flag, code)
		}
		if !strings.Contains(stderr, "invalid option") {
			t.Fatalf("%s: stderr = %q", flag, stderr)
		}
		if !strings.Contains(stderr, "usage: ow-translate <directory>") {
			t.Fatalf("%s: stderr misses usage: %q", flag, stderr)
		}
		if !strings.Contains(stderr, flag) {
			t.Fatalf("%s: stderr misses the option name: %q", flag, stderr)
		}
		if stdout != "" {
			t.Fatalf("%s: stdout = %q, want empty", flag, stdout)
		}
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
