package main

/*
#include <stdlib.h>
*/
import "C"

import (
	_ "embed"
	"fmt"
	"os"
	"strings"
	"unsafe"

	"openwork.dev/openwork/translator"
)

//go:embed VERSION
var versionBytes []byte

// lastError stores the most recent translator error for FFI callers.
var lastError string

//export TranslateProject
func TranslateProject(dir *C.char) *C.char {
	wrapper, err := translator.Generate(C.GoString(dir))
	if err != nil {
		lastError = err.Error()
		return nil
	}
	lastError = ""
	return C.CString(wrapper)
}

//export LastError
func LastError() *C.char {
	if lastError == "" {
		return nil
	}
	return C.CString(lastError)
}

//export FreeString
func FreeString(value *C.char) {
	if value != nil {
		C.free(unsafe.Pointer(value))
	}
}

//export LastSelectedLanguage
func LastSelectedLanguage() *C.char {
	return C.CString(translator.LastSelectedLanguage())
}

//export LastIgnoredLanguages
func LastIgnoredLanguages() *C.char {
	return C.CString(translator.LastIgnoredLanguages())
}

func usage(w *os.File) {
	fmt.Fprintln(w, "usage: ow-translate <directory>")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "Translate a project directory into an OpenWork (.ow) wrapper.")
	fmt.Fprintln(w, "Scans the directory for supported source files")
	fmt.Fprintln(w, "(.py, .rs, .go, .c, .cc, .cpp, .cxx) and prints the wrapper to stdout.")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "Options:")
	fmt.Fprintln(w, "  -h, --help     show this help and exit")
	fmt.Fprintln(w, "  --version      print the version and exit")
}

func versionString() string {
	return strings.TrimSpace(string(versionBytes))
}

func main() {
	args := os.Args[1:]
	if len(args) == 0 {
		usage(os.Stderr)
		os.Exit(2)
	}
	if len(args) == 1 {
		switch args[0] {
		case "--help", "-h":
			usage(os.Stdout)
			os.Exit(0)
		case "--version":
			fmt.Printf("ow-translate %s\n", versionString())
			os.Exit(0)
		}
		if strings.HasPrefix(args[0], "-") {
			fmt.Fprintf(os.Stderr, "ow-translate: invalid option %s\n", args[0])
			usage(os.Stderr)
			os.Exit(1)
		}
	}
	if len(args) != 1 {
		usage(os.Stderr)
		os.Exit(2)
	}
	wrapper, err := translator.Generate(args[0])
	if err != nil {
		fmt.Fprintf(os.Stderr, "ow-translate: %v\n", err)
		os.Exit(1)
	}
	fmt.Print(wrapper)
}
