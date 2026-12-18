package translator

import "fmt"

// userError formats a user-facing error. The command-line program and the
// Rust FFI layer add the program name once, so the message stays clean.
func userError(format string, args ...any) error {
	return fmt.Errorf(format, args...)
}
