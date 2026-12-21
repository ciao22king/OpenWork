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
	".py":    true,
	".js":    true,
	".ts":    true,
	".rb":    true,
	".pl":    true,
	".php":   true,
	".java":  true,
	".kt":    true,
	".cs":    true,
	".dart":  true,
	".swift": true,
	".lua":   true,
	".r":     true,
	".exs":   true,
	".sh":    true,
	".rs":    true,
	".go":    true,
	".c":     true,
	".cc":    true,
	".cpp":   true,
	".cxx":   true,
	".ow":    true,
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
	Language string
}

// languageForExtension maps a file extension to its language name.
func languageForExtension(extension string) string {
	switch strings.ToLower(extension) {
	case ".py":
		return "python"
	case ".js":
		return "javascript"
	case ".ts":
		return "typescript"
	case ".rb":
		return "ruby"
	case ".pl":
		return "perl"
	case ".php":
		return "php"
	case ".java":
		return "java"
	case ".kt":
		return "kotlin"
	case ".sh":
		return "shell"
	case ".cs":
		return "csharp"
	case ".dart":
		return "dart"
	case ".swift":
		return "swift"
	case ".lua":
		return "lua"
	case ".r":
		return "r"
	case ".exs":
		return "elixir"
	case ".go":
		return "go"
	case ".c":
		return "c"
	case ".cc", ".cpp", ".cxx":
		return "cpp"
	case ".rs":
		return "rust"
	case ".ow":
		return "openwork"
	default:
		return "unknown"
	}
}

// Generate scans root and returns the text of the `.ow` wrapper.
var lastSelectedLanguage string
var lastIgnoredLanguages string

func Generate(root string) (string, error) {
	sources, err := Scan(root)
	if err != nil {
		return "", err
	}
	if len(sources) == 0 {
		// Check for compiled Elixir files that are not runnable as scripts.
		hasEx := false
		filepath.Walk(root, func(path string, info os.FileInfo, err error) error {
			if err != nil || info.IsDir() {
				return nil
			}
			if strings.EqualFold(filepath.Ext(path), ".ex") {
				hasEx = true
			}
			return nil
		})
		if hasEx {
			return "", userError(
				"compiled .ex files are not supported; use an .exs script instead (e.g. main.exs)",
			)
		}
		return "", userError(
			"no supported source files found in %s (supported: .ow, .py, .js, .ts, .rb, .pl, .php, .java, .kt, .cs, .swift, .dart, .go, .c, .cc, .cpp, .cxx, .rs, .lua, .r, .exs, .sh)",
			root,
		)
	}
	startup, err := decideStartup(root, sources)
	if err != nil {
		return "", err
	}
	language := projectLanguage(sources, startup)
	lastSelectedLanguage = language
	present := []string{}
	for _, candidate := range []string{"python", "javascript", "typescript", "ruby", "perl", "php", "java", "kotlin", "csharp", "swift", "dart", "go", "c", "cpp", "rust", "lua", "r", "elixir", "shell", "openwork"} {
		for _, source := range sources {
			if source.Language == candidate {
				present = append(present, candidate)
				break
			}
		}
	}
	ignored := []string{}
	for _, item := range present {
		if item != language {
			ignored = append(ignored, item)
		}
	}
	lastIgnoredLanguages = strings.Join(ignored, ", ")
	return Wrapper(root, sources, language, startup), nil
}

func LastSelectedLanguage() string { return lastSelectedLanguage }
func LastIgnoredLanguages() string { return lastIgnoredLanguages }

// decideStartup picks the startup file for a project, using the fixed order
// Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift,
// Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell, and finally OpenWork
// itself: a project that already compiled as another language keeps that
// language when .ow files appear next to it, and a project made only of
// .ow files compiles to a wrapper that runs its entry module. It returns
// an empty string
// when no runnable language is present.
func decideStartup(root string, sources []Source) (string, error) {
	for _, language := range []string{"python", "javascript", "typescript", "ruby", "perl", "php", "java", "kotlin", "csharp", "swift", "dart", "go", "c", "cpp", "rust", "lua", "r", "elixir", "shell", "openwork"} {
		var candidates []Source
		for _, source := range sources {
			if source.Language == language {
				candidates = append(candidates, source)
			}
		}
		if len(candidates) == 0 {
			continue
		}
		startup, err := decideForLanguage(root, language, candidates)
		if err != nil {
			return "", err
		}
		if startup != "" {
			return startup, nil
		}
	}
	return "", nil
}

func decideForLanguage(root, language string, candidates []Source) (string, error) {
	switch language {
	case "python":
		for _, source := range candidates {
			if path.Base(source.Relative) == "main.py" {
				return source.Relative, nil
			}
		}
		for _, source := range candidates {
			if path.Base(source.Relative) == "__main__.py" {
				return source.Relative, nil
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .py files and no main.py or __main__.py",
		)
	case "javascript":
		for _, name := range []string{"main.js", "index.js", "app.js"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .js files and no main.js, index.js or app.js",
		)
	case "typescript":
		for _, name := range []string{"main.ts", "index.ts", "app.ts"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .ts files and no main.ts, index.ts or app.ts",
		)
	case "ruby":
		for _, name := range []string{"main.rb", "app.rb"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .rb files and no main.rb or app.rb",
		)
	case "perl":
		for _, name := range []string{"main.pl", "app.pl"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .pl files and no main.pl or app.pl",
		)
	case "php":
		for _, name := range []string{"main.php", "index.php"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .php files and no main.php or index.php",
		)
	case "java":
		for _, source := range candidates {
			if path.Base(source.Relative) == "Main.java" {
				content, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(source.Relative)))
				if err == nil && declaresJavaMain(string(content)) {
					return source.Relative, nil
				}
			}
		}
		mainFiles := []Source{}
		for _, source := range candidates {
			content, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(source.Relative)))
			if err == nil && declaresJavaMain(string(content)) {
				mainFiles = append(mainFiles, source)
			}
		}
		if len(mainFiles) == 1 {
			return mainFiles[0].Relative, nil
		}
		if len(mainFiles) == 0 {
			return "", userError(
				"cannot determine the startup file: no .java file declares a static `main` method (public static void main or static void main)",
			)
		}
		return "", userError(
			"cannot determine the startup file: several .java files declare a static `main` method; rename the entry file to Main.java",
		)
	case "kotlin":
		for _, name := range []string{"Main.kt", "main.kt"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .kt files and no Main.kt or main.kt",
		)
	case "csharp":
		csprojFiles := []string{}
		entries, err := os.ReadDir(root)
		if err == nil {
			for _, entry := range entries {
				if !entry.IsDir() && strings.HasSuffix(entry.Name(), ".csproj") {
					csprojFiles = append(csprojFiles, entry.Name())
				}
			}
		}
		if len(csprojFiles) == 0 {
			return "", userError(
				"cannot determine the startup file: C# projects require a .csproj file; add one, for example with `dotnet new console`",
			)
		}
		sort.Strings(csprojFiles)
		if len(csprojFiles) == 1 {
			return csprojFiles[0], nil
		}
		// Several project files: take the one named like the folder. Taking the
		// first name in alphabetical order would build an arbitrary project.
		// The folder name comes from the file system, so it needs the
		// platform separator: `path.Base` reads only `/` and would keep a
		// Windows path whole.
		folder := filepath.Base(filepath.Clean(root))
		for _, name := range csprojFiles {
			if strings.TrimSuffix(name, ".csproj") == folder {
				return name, nil
			}
		}
		return "", userError(
			"cannot determine the startup file: %d .csproj files (%s) and none is named like the folder %q; rename one to %s.csproj or keep a single .csproj",
			len(csprojFiles), strings.Join(csprojFiles, ", "), folder, folder,
		)
	case "swift":
		for _, name := range []string{"main.swift"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .swift files and no main.swift",
		)
	case "dart":
		for _, source := range candidates {
			if source.Relative == "main.dart" {
				return source.Relative, nil
			}
		}
		for _, source := range candidates {
			if source.Relative == "bin/main.dart" {
				return source.Relative, nil
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .dart files and no main.dart or bin/main.dart",
		)
	case "go":
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		for _, source := range candidates {
			if path.Base(source.Relative) == "main.go" {
				content, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(source.Relative)))
				if err != nil {
					return "", err
				}
				if strings.HasPrefix(strings.TrimSpace(string(content)), "package main") {
					if _, err := os.Stat(filepath.Join(root, "go.mod")); err != nil {
						return "", userError(
							"cannot determine the startup file: several .go files require a go.mod module",
						)
					}
					return source.Relative, nil
				}
			}
		}
		return "", userError(
			"cannot determine the startup file: several .go files without a main.go with `package main`",
		)
	case "c":
		for _, source := range candidates {
			if path.Base(source.Relative) == "main.c" {
				return source.Relative, nil
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .c files and no main.c",
		)
	case "cpp":
		for _, name := range []string{"main.cpp", "main.cc", "main.cxx"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several C++ files and no main.cpp, main.cc or main.cxx",
		)
	case "rust":
		if _, err := os.Stat(filepath.Join(root, "Cargo.toml")); err == nil {
			return "Cargo.toml", nil
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .rs files and no Cargo.toml",
		)
	case "lua":
		for _, name := range []string{"main.lua", "init.lua"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .lua files and no main.lua or init.lua",
		)
	case "r":
		for _, name := range []string{"main.R", "main.r", "app.R", "app.r"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .R/.r files and no main.R or app.R",
		)
	case "elixir":
		for _, name := range []string{"main.exs", "app.exs"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .exs files and no main.exs or app.exs",
		)
	case "shell":
		for _, name := range []string{"main.sh", "run.sh"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .sh files and no main.sh or run.sh",
		)
	case "openwork":
		for _, name := range []string{"main.ow", "app.ow"} {
			for _, source := range candidates {
				if path.Base(source.Relative) == name {
					return source.Relative, nil
				}
			}
		}
		if len(candidates) == 1 {
			return candidates[0].Relative, nil
		}
		return "", userError(
			"cannot determine the startup file: several .ow files and no main.ow or app.ow",
		)
	}
	return "", nil
}

// declaresJavaMain reports whether the source declares a Java `main` method.
// The modifiers do not matter: `public static void main`, `static void main`
// and `public static final void main` all work.
func declaresJavaMain(content string) bool {
	for _, line := range strings.Split(content, "\n") {
		if comment := strings.Index(line, "//"); comment >= 0 {
			line = line[:comment]
		}
		if strings.Contains(line, "void main(") || strings.Contains(line, "void main (") {
			return true
		}
	}
	return false
}

// projectLanguage returns the language recorded for the whole project.
func projectLanguage(sources []Source, startup string) string {
	if startup != "" {
		if path.Base(startup) == "Cargo.toml" {
			return "rust"
		}
		if strings.HasSuffix(startup, ".csproj") {
			return "csharp"
		}
		return languageForExtension(path.Ext(startup))
	}
	languages := map[string]bool{}
	for _, source := range sources {
		languages[source.Language] = true
	}
	if len(languages) == 1 {
		for language := range languages {
			return language
		}
	}
	return "mixed"
}

// Scan finds the supported source files under root, sorted by relative path.
func Scan(root string) ([]Source, error) {
	info, err := os.Stat(root)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() {
		return nil, userError("not a directory: %s", root)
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
			// A Swift package manifest is not a script: `swift Package.swift`
			// does nothing useful, so the manifest is never a source.
			if name == "Package.swift" {
				continue
			}
			extension := strings.ToLower(filepath.Ext(name))
			if !supportedExtensions[extension] {
				continue
			}
			// A wrapper written by an earlier compile into the project
			// folder is not a source of the project.
			if extension == ".ow" && isGeneratedWrapper(full) {
				continue
			}
			mutex.Lock()
			sources = append(sources, Source{
				Relative: relative,
				Language: languageForExtension(extension),
			})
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
func Wrapper(root string, sources []Source, language, entry string) string {
	project := projectName(root)
	safeProject := sanitizeComment(project)
	var file strings.Builder
	fmt.Fprintf(&file, "# OpenWork wrapper for the project in %s.\n", safeProject)
	file.WriteString("# Created by ow compile. The source code is not copied and not translated.\n")
	file.WriteString("# The code stays in its own files: build and run it with its own tools.\n")
	file.WriteString("#\n")
	fmt.Fprintf(&file, "# Project: %s\n", safeProject)
	fmt.Fprintf(&file, "# Language: %s\n", language)
	if entry != "" {
		fmt.Fprintf(&file, "# Entry: %s\n", sanitizeComment(entry))
	}
	fmt.Fprintf(&file, "# Sources: %d\n", len(sources))
	for _, source := range sources {
		fmt.Fprintf(&file, "#   %s (%s)\n", sanitizeComment(source.Relative), source.Language)
	}
	file.WriteString("\n")

	fmt.Fprintf(&file, "let project = %s\n", quote(project))
	fmt.Fprintf(&file, "let language = %s\n", quote(language))
	fmt.Fprintf(&file, "let entry = %s\n", quote(entry))
	fmt.Fprintf(&file, "let source_count = %d\n", len(sources))
	file.WriteString("print \"Project: \" + project\n")
	file.WriteString("print \"Language: \" + language\n")
	if entry != "" {
		file.WriteString("print \"Entry: \" + entry\n")
	}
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

func sanitizeComment(value string) string {
	value = strings.ReplaceAll(value, "\n", " ")
	value = strings.ReplaceAll(value, "\r", " ")
	value = strings.ReplaceAll(value, "\t", " ")
	return value
}

func quote(value string) string {
	var quoted strings.Builder
	quoted.WriteByte('"')
	runes := []rune(value)
	for index := 0; index < len(runes); index++ {
		character := runes[index]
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
		case '$':
			// `${` starts string interpolation in .ow. A file or project name
			// can contain it, so write the literal text `$` `{` instead.
			if index+1 < len(runes) && runes[index+1] == '{' {
				quoted.WriteString("\\${")
				index++
			} else {
				quoted.WriteByte('$')
			}
		default:
			quoted.WriteRune(character)
		}
	}
	quoted.WriteByte('"')
	return quoted.String()
}

// isGeneratedWrapper reports whether a .ow file is a wrapper this package
// wrote, recognized by its first line.
func isGeneratedWrapper(file string) bool {
	content, err := os.ReadFile(file)
	if err != nil {
		return false
	}
	return strings.HasPrefix(string(content), "# OpenWork wrapper for the project in ")
}
