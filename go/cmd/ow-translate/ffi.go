//go:build cgo

package main

/*
#include <stdlib.h>
*/
import "C"

import (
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

//export LastSelectedLanguage
func LastSelectedLanguage() *C.char {
	return C.CString(translator.LastSelectedLanguage())
}

//export LastIgnoredLanguages
func LastIgnoredLanguages() *C.char {
	return C.CString(translator.LastIgnoredLanguages())
}
