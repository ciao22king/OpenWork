package main

/*
#include <stdlib.h>
*/
import "C"

import (
	"fmt"
	"os"
	"unsafe"

	"openwork.dev/openwork/translator"
)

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

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: ow-translate <directory>")
		os.Exit(2)
	}
	wrapper, err := translator.Generate(os.Args[1])
	if err != nil {
		fmt.Fprintf(os.Stderr, "ow-translate: %v\n", err)
		os.Exit(1)
	}
	fmt.Print(wrapper)
}
