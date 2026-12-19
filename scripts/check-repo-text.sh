#!/bin/sh
# Two checks on the tracked files:
# 1. no Italian word is left in the text or in a file name;
# 2. every language in the README table exists in `ow languages` and has a CI
#    job that runs it.
# Usage: scripts/check-repo-text.sh [path-to-ow]
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
ow=${1:-}
if [ -n "$ow" ]; then
  case $ow in
    /* | [A-Za-z]:*) ;;
    *) ow=$(cd "$(dirname "$ow")" && pwd)/$(basename "$ow") ;;
  esac
fi

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# Italian words that do not appear in English. Words that are also English
# ("come", "con", "per", "una") are left out on purpose.
italian='della|delle|degli|nella|nello|negli|dalla|dallo|dagli|sulla|sullo|sugli|sono|questo|questa|questi|queste|perché|cioè|esempio|esempi|linguaggio|variabile|funzione|programma|messaggio|errore|valore|stringa|quindi|allora|invece|senza|sempre|ancora|soltanto|così|più|può|viene|vengono|anche|essere|oppure'

list=$(mktemp "${TMPDIR:-/tmp}/ow-text.XXXXXX")
trap 'rm -f "$list"' EXIT HUP INT TERM
git ls-files >"$list"

# --- 1. No Italian word in a file name or in a text file -------------------
hits=0
while IFS= read -r file; do
  [ -f "$file" ] || continue
  case $file in
    *.png | *.jpg | *.jpeg | *.gif | *.ico | *.zip | *.gz | *.tar) continue ;;
    # These files hold the word lists themselves, so they are not text to check.
    scripts/check-repo-text.sh | scripts/ci-check-docs.sh) continue ;;
    # The launcher shows Italian translations next to the English text.
    launcher/src/main.ts | launcher/src/i18n.ts) continue ;;
    # F-Droid and fastlane store one folder of text per language.
    fastlane/metadata/android/it-IT/*) continue ;;
  esac
  if printf '%s\n' "$file" | grep -Eiwq "$italian"; then
    echo "Italian word in a file name: $file"
    hits=$((hits + 1))
  fi
  found=$(grep -nEiw "$italian" "$file" 2>/dev/null || true)
  if [ -n "$found" ]; then
    printf '%s\n' "$found" | sed "s|^|$file:|"
    hits=$((hits + 1))
  fi
done <"$list"
[ "$hits" = 0 ] || fail "Italian text is left in the tracked files"
echo "OK: no Italian word in the tracked files"

# --- 2. Every README language exists and has a CI job ---------------------
langs=$(sed -n 's/^\([A-Za-z+#]*\) | .*/\1/p' README.md | grep -vx 'Language')
[ -n "$langs" ] || fail "the README language table is missing"

count=0
for name in $langs; do
  count=$((count + 1))
  key=$(printf '%s' "$name" | tr 'A-Z' 'a-z')
  case $key in
    c#) key=csharp ;;
    c++) key=cpp ;;
  esac

  if [ -n "$ow" ]; then
    "$ow" languages | grep -Fq "$name" ||
      fail "the README lists $name but 'ow languages' does not"
  fi

  # Dart and Kotlin share one job, and Swift has its own; every other
  # language has its own entry in the `languages` matrix of the workflow.
  case $key in
    dart | kotlin)
      grep -q '^  sdks:' .github/workflows/ci.yml &&
        grep -q 'Dart and Kotlin' .github/workflows/ci.yml ||
        fail "$name has no CI job"
      ;;
    swift)
      grep -q '^  swift:' .github/workflows/ci.yml || fail "$name has no CI job"
      ;;
    *)
      grep -oE 'lang: \[[^]]*\]' .github/workflows/ci.yml |
        sed 's/lang: \[//; s/\]//; s/, /\n/g' |
        grep -qx "$key" ||
        fail "$name has no entry in the languages matrix of the workflow"
      ;;
  esac
done
[ "$count" = 19 ] || fail "the README lists $count languages, expected 19"
echo "OK: all $count README languages exist and have a CI job"
