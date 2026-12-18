#!/bin/sh
# Check the documents and their link to the CI:
#  - no Italian words in the tracked text files;
#  - every language that `ow languages` lists has a row in the README table
#    and a job in the CI workflow;
#  - the README documents the minimum Rust version and has a CI section.
#
# Usage: scripts/ci-check-docs.sh <ow>
set -eu

OW=${1:-}
if [ -z "$OW" ]; then
  echo "usage: scripts/ci-check-docs.sh <ow>" >&2
  exit 2
fi
if [ ! -x "$OW" ]; then
  echo "not executable: $OW" >&2
  exit 2
fi
case $OW in
  /* | [A-Za-z]:*) ;;
  *) OW=$(cd "$(dirname "$OW")" && pwd)/$(basename "$OW") ;;
esac

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

fail() {
  echo "FAIL (docs): $*" >&2
  exit 1
}

WORK=$(mktemp -d "${TMPDIR:-/tmp}/openwork-docs.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM

# Words that belong to Italian prose and not to English prose or to code.
# "come", "solo" and "una" are English words or common names, so they stay out.
ITALIAN='della|delle|degli|nella|nelle|nello|questo|questa|questi|queste|sono|essere|anche|perché|più|può|quindi|senza|oppure|viene|vengono|fatto|deve|devono|mentre|sempre|altro|altra|altri|altre|ogni|allora|dall|fare'

echo "== no Italian words in the tracked text files"
: >"$WORK/italian.txt"
for file in $(git ls-files); do
  case $file in
    scripts/ci-check-docs.sh | scripts/check-repo-text.sh) continue ;;
    *.md)
      # Skip fenced code blocks: a test string may hold any word.
      awk '/^```/{code = !code; next} code {next} {print FILENAME ":" FNR ":" $0}' "$file"
      ;;
    *.rs | *.go | *.c | *.h | *.sh | *.command | *.ps1 | *.yml | *.yaml | *.toml | *.bat)
      grep -Hn '' "$file" || true
      ;;
    *) ;;
  esac
done >"$WORK/text.txt"
if grep -inE "(^|[^[:alnum:]_])($ITALIAN)([^[:alnum:]_]|$)" "$WORK/text.txt" >"$WORK/italian.txt"; then
  cat "$WORK/italian.txt" >&2
  fail "Italian words found; the project documents and comments are in English"
fi

echo "== the README documents the build"
grep -q '^## CI$' README.md || fail "README.md has no CI section"
grep -q 'Rust 1.75 or newer' README.md ||
  fail "README.md does not say Rust 1.75 or newer"

echo "== every language has a README row and a CI job"
"$OW" languages | awk -F '\t' 'NF >= 6 && $1 != "LANGUAGE" { print $1 }' >"$WORK/languages.txt"
count=$(wc -l <"$WORK/languages.txt" | tr -d ' ')
[ "$count" -eq 19 ] || fail "ow languages lists $count languages, expected 19"

lang_id() {
  case $1 in
    Python) echo python ;;
    JavaScript) echo javascript ;;
    TypeScript) echo typescript ;;
    Ruby) echo ruby ;;
    Perl) echo perl ;;
    PHP) echo php ;;
    Java) echo java ;;
    Kotlin) echo kotlin ;;
    'C#') echo csharp ;;
    Swift) echo swift ;;
    Dart) echo dart ;;
    Go) echo go ;;
    C) echo c ;;
    'C++') echo cpp ;;
    Rust) echo rust ;;
    Lua) echo lua ;;
    R) echo r ;;
    Elixir) echo elixir ;;
    Shell) echo shell ;;
    *) echo "" ;;
  esac
}

grep -oE 'lang: \[[^]]*\]' .github/workflows/ci.yml |
  sed 's/lang: \[//; s/\]//; s/, /\n/g' >"$WORK/jobs.txt"

while IFS= read -r name; do
  id=$(lang_id "$name")
  [ -n "$id" ] || fail "the CI has no id for the language [$name]"
  if [ "$id" = "swift" ]; then
    grep -q '^  swift:' .github/workflows/ci.yml ||
      fail "no CI job runs $name (expected the swift job)"
  else
    grep -qx "$id" "$WORK/jobs.txt" ||
      fail "no CI job runs $name (expected the id $id in a lang matrix)"
  fi
  grep -q "^$name |" README.md ||
    fail "the README table has no row for $name"
done <"$WORK/languages.txt"

echo "Documents are consistent with the CI and in English."
