package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// These tests call run directly, in the same process: they cover the argument
// parser and the output of every branch without starting a second program.

func runInProcess(t *testing.T, args ...string) (string, string, int) {
	t.Helper()
	var stdout, stderr strings.Builder
	code := run(args, &stdout, &stderr)
	return stdout.String(), stderr.String(), code
}

func TestRunWithoutArgumentsPrintsUsage(t *testing.T) {
	stdout, stderr, code := runInProcess(t)
	if code != 2 {
		t.Fatalf("exit = %d, want 2", code)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
	if !strings.Contains(stderr, "usage: ow-translate <directory>") {
		t.Fatalf("stderr = %q", stderr)
	}
}

func TestRunHelpGoesToStandardOutput(t *testing.T) {
	for _, flag := range []string{"--help", "-h"} {
		stdout, stderr, code := runInProcess(t, flag)
		if code != 0 {
			t.Fatalf("%s: exit = %d, want 0", flag, code)
		}
		if !strings.Contains(stdout, "Options:") || !strings.Contains(stdout, "--version") {
			t.Fatalf("%s: stdout = %q", flag, stdout)
		}
		if stderr != "" {
			t.Fatalf("%s: stderr = %q, want empty", flag, stderr)
		}
	}
}

func TestRunVersionPrintsTheVersion(t *testing.T) {
	stdout, _, code := runInProcess(t, "--version")
	if code != 0 {
		t.Fatalf("exit = %d, want 0", code)
	}
	want := "ow-translate " + versionString() + "\n"
	if stdout != want {
		t.Fatalf("stdout = %q, want %q", stdout, want)
	}
	if !strings.HasPrefix(versionString(), "0.") {
		t.Fatalf("version = %q", versionString())
	}
}

func TestRunRejectsAnUnknownOption(t *testing.T) {
	stdout, stderr, code := runInProcess(t, "--nope")
	if code != 1 {
		t.Fatalf("exit = %d, want 1", code)
	}
	if !strings.Contains(stderr, "invalid option --nope") || !strings.Contains(stderr, "usage:") {
		t.Fatalf("stderr = %q", stderr)
	}
	if stdout != "" {
		t.Fatalf("stdout = %q, want empty", stdout)
	}
}

func TestRunRejectsTwoDirectories(t *testing.T) {
	_, stderr, code := runInProcess(t, "one", "two")
	if code != 2 {
		t.Fatalf("exit = %d, want 2", code)
	}
	if !strings.Contains(stderr, "usage: ow-translate <directory>") {
		t.Fatalf("stderr = %q", stderr)
	}
}

func TestRunPrintsTheWrapperForAProject(t *testing.T) {
	directory := t.TempDir()
	if err := os.WriteFile(filepath.Join(directory, "main.py"), []byte("print('hi')\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code := runInProcess(t, directory)
	if code != 0 {
		t.Fatalf("exit = %d, stderr = %q", code, stderr)
	}
	for _, want := range []string{"let project =", "let language = \"python\"", "main.py"} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("stdout does not contain %q:\n%s", want, stdout)
		}
	}
}

func TestRunReportsAMissingDirectory(t *testing.T) {
	_, stderr, code := runInProcess(t, filepath.Join(t.TempDir(), "gone"))
	if code != 1 {
		t.Fatalf("exit = %d, want 1", code)
	}
	if !strings.Contains(stderr, "ow-translate: ") {
		t.Fatalf("stderr = %q", stderr)
	}
}

func TestRunAFileIsNotADirectory(t *testing.T) {
	file := filepath.Join(t.TempDir(), "main.py")
	if err := os.WriteFile(file, []byte("print(1)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	_, stderr, code := runInProcess(t, file)
	if code != 1 || !strings.Contains(stderr, "not a directory") {
		t.Fatalf("exit = %d, stderr = %q", code, stderr)
	}
}
