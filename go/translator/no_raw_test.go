package translator

import (
	"os"
	"strings"
	"testing"
)

func TestNoNewRawUserFacingErrors(t *testing.T) {
	allowBytes, err := os.ReadFile("raw_allowlist.txt")
	if err != nil {
		t.Fatal(err)
	}
	allowed := map[string]bool{}
	for _, l := range strings.Split(string(allowBytes), "\n") {
		allowed[strings.TrimSpace(l)] = true
	}
	files := []string{"translator.go", "../cmd/ow-translate/main.go"}
	for _, f := range files {
		b, err := os.ReadFile(f)
		if err != nil {
			t.Fatal(err)
		}
		for i, line := range strings.Split(string(b), "\n") {
			s := strings.TrimSpace(line)
			hasHelper := strings.Contains(s, "userError")
			isRaw := !hasHelper && (strings.Contains(s, "fmt.Errorf") || strings.Contains(s, "errors.New") || (strings.Contains(s, "Fprintln") && strings.Contains(s, "os.Stderr")))
			if isRaw && !allowed[s] {
				t.Fatalf("%s:%d: new raw user-facing error not in allowlist: %s", f, i+1, s)
			}
		}
	}
}
