// Package translator turns a project directory into an OpenWork wrapper.
//
// The wrapper does not contain the source code. It only lists the project
// files, so you keep coding in your own language and tools. The scan uses one
// goroutine per subdirectory.
package translator

import (
	"fmt"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
	"sync"
)

// Workers is the maximum number of directories read at the same time.
const Workers = 8

var supportedExtensions = map[string]bool{
	".py":  true,
	".rs":  true,
	".go":  true,
	".c":   true,
	".cc":  true,
	".cpp": true,
	".cxx": true,
}

var skippedDirectories = map[string]bool{
	"target":       true,
	"build":        true,
	"dist":         true,
	"vendor":       true,
	"node_modules": true,
}

// Source is one source file of the project.
type Source struct {
	Relative string
}

// Generate scans root and returns the text of the `.ow` wrapper.
func Generate(root string) (string, error) {
	sources, err := Scan(root)
	if err != nil {
		return "", err
	}
	if len(sources) == 0 {
		return "", fmt.Errorf(
			"no supported source files found in %s (supported: .py, .rs, .go, .c, .cc, .cpp, .cxx)",
			root,
		)
	}
	return Wrapper(root, sources), nil
}

// Scan finds the supported source files under root, sorted by relative path.
func Scan(root string) ([]Source, error) {
	info, err := os.Stat(root)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() {
		return nil, fmt.Errorf("not a directory: %s", root)
	}

	var (
		mutex    sync.Mutex
		sources  []Source
		firstErr error
		waiting  sync.WaitGroup
	)
	semaphore := make(chan struct{}, Workers)

	var walk func(directory, prefix string)
	walk = func(directory, prefix string) {
		semaphore <- struct{}{}
		entries, err := os.ReadDir(directory)
		<-semaphore

		mutex.Lock()
		if err != nil && firstErr == nil {
			firstErr = err
		}
		mutex.Unlock()
		if err != nil {
			return
		}

		for _, entry := range entries {
			name := entry.Name()
			if strings.HasPrefix(name, ".") {
				continue
			}
			full := filepath.Join(directory, name)
			relative := name
			if prefix != "" {
				relative = path.Join(prefix, name)
			}
			if entry.IsDir() {
				if skippedDirectories[name] {
					continue
				}
				waiting.Add(1)
				go func(directory, relative string) {
					defer waiting.Done()
					walk(directory, relative)
				}(full, relative)
				continue
			}
			if !entry.Type().IsRegular() {
				continue
			}
			if !supportedExtensions[strings.ToLower(filepath.Ext(name))] {
				continue
			}
			mutex.Lock()
			sources = append(sources, Source{Relative: relative})
			mutex.Unlock()
		}
	}

	walk(root, "")
	waiting.Wait()

	if firstErr != nil {
		return nil, firstErr
	}
	sort.Slice(sources, func(left, right int) bool {
		return sources[left].Relative < sources[right].Relative
	})
	return sources, nil
}

// Wrapper builds the text of the `.ow` file for a project.
func Wrapper(root string, sources []Source) string {
	project := projectName(root)
	var file strings.Builder
	fmt.Fprintf(&file, "# OpenWork wrapper for the project in `%s`.\n", project)
	file.WriteString("# Created by `ow compile`. The source code is not copied and not translated.\n")
	file.WriteString("# The code stays in its own files: build and run it with its own tools.\n")
	file.WriteString("#\n")
	fmt.Fprintf(&file, "# Project: %s\n", project)
	fmt.Fprintf(&file, "# Sources: %d\n", len(sources))
	for _, source := range sources {
		fmt.Fprintf(&file, "#   %s\n", source.Relative)
	}
	file.WriteString("\n")

	fmt.Fprintf(&file, "let project = %s\n", quote(project))
	fmt.Fprintf(&file, "let source_count = %d\n", len(sources))
	file.WriteString("print \"Project: \" + project\n")
	file.WriteString("print \"Sources: \" + str(source_count)\n")
	for _, source := range sources {
		fmt.Fprintf(&file, "print %s\n", quote("  "+source.Relative))
	}
	return file.String()
}

// projectName is the directory name. `.` and `..` resolve to the real path.
func projectName(root string) string {
	cleaned := filepath.Clean(root)
	name := filepath.Base(cleaned)
	if name != "." && name != ".." {
		return name
	}
	absolute, err := filepath.Abs(cleaned)
	if err != nil {
		return name
	}
	return filepath.Base(absolute)
}

func quote(value string) string {
	var quoted strings.Builder
	quoted.WriteByte('"')
	for _, character := range value {
		switch character {
		case '"':
			quoted.WriteString("\\\"")
		case '\\':
			quoted.WriteString("\\\\")
		case '\n':
			quoted.WriteString("\\n")
		case '\r':
			quoted.WriteString("\\r")
		case '\t':
			quoted.WriteString("\\t")
		default:
			quoted.WriteRune(character)
		}
	}
	quoted.WriteByte('"')
	return quoted.String()
}
