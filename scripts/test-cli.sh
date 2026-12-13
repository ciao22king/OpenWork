#!/bin/sh
# Test every `ow` command end to end.
# Usage: scripts/test-cli.sh <path-to-ow>
set -eu

OW=${1:-}
if [ -z "$OW" ]; then
  echo "usage: scripts/test-cli.sh <path-to-ow>" >&2
  exit 1
fi
if [ ! -x "$OW" ]; then
  echo "not executable: $OW" >&2
  exit 1
fi
case $OW in
  /* | [A-Za-z]:*) ;;
  *) OW=$(cd "$(dirname "$OW")" && pwd)/$(basename "$OW") ;;
esac
ROOT=$(cd "$(dirname "$0")/.." && pwd)

WORK=$(mktemp -d "${TMPDIR:-/tmp}/openwork-cli.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM
cd "$WORK"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

same() {
  # same <expected> <actual> <description>
  if [ "$1" != "$2" ]; then
    fail "$3: expected [$1], got [$2]"
  fi
}

echo "Testing $OW"

# Version, help, and unknown commands.
case $("$OW" --version) in
  "ow "*) ;;
  *) fail "--version does not print the version" ;;
esac
"$OW" --help | grep -q 'USAGE:' || fail "--help does not print the usage"
"$OW" --help run | grep -q 'USAGE:' ||
  fail "--help with arguments does not print the usage"
"$OW" --version extra | grep -q 'ow ' || fail "--version with arguments fails"
if "$OW" install app.ow >/dev/null 2>&1; then
  fail "an unknown command succeeds"
fi

# New apps: the starter and each template.
"$OW" new hello.ow >/dev/null
"$OW" check hello.ow >/dev/null || fail "check rejects a new app"
same "Hello from OpenWork!" "$("$OW" run hello.ow)" "hello template"
if "$OW" new hello.ow >/dev/null 2>&1; then
  fail "new overwrites an existing file"
fi
if "$OW" new nope.ow --template nope >/dev/null 2>&1; then
  fail "new accepts an unknown template"
fi

"$OW" new loop.ow --template loop >/dev/null
same "15" "$("$OW" run loop.ow)" "loop template"
"$OW" new function.ow --template function >/dev/null
same "42" "$("$OW" run function.ow)" "function template"
"$OW" new interview.ow --template input >/dev/null
same "Hello, Ada" \
  "$(printf 'Ada\n' | "$OW" run interview.ow)" "input template"

# Standard input and app arguments.
same "from stdin" "$(printf 'print "from stdin"\n' | "$OW" run -)" "run -"
same "first second" \
  "$(printf 'print arg(0) + " " + arg(1)\n' | "$OW" run - -- first second)" \
  "run - with arguments"
printf 'print arg(0) + " " + arg(1)\n' >args.ow
same "first second" "$("$OW" run args.ow -- first second)" "run -- with arguments"
same "first" "$(printf 'print arg(0)\n' | "$OW" run - --time -- first 2>/dev/null)" \
  "run - --time -- with arguments"
"$OW" run --time hello.ow 2>/dev/null | grep -q 'Hello from OpenWork!' ||
  fail "run --time does not run the app"

# Formatting.
printf 'let x = 2\nif x > 1 {\nprint x\n}\n' > messy.ow
"$OW" fmt messy.ow >formatted.ow
grep -q '^  print x$' formatted.ow || fail "fmt does not indent nested lines"
"$OW" check formatted.ow >/dev/null || fail "fmt output is not valid .ow"
"$OW" fmt -w messy.ow >/dev/null
cmp formatted.ow messy.ow || fail "fmt -w does not write the formatted text"
printf 'if true {\r\nprint 1\r\n}\r\n' >crlf.ow
"$OW" fmt -w crlf.ow >/dev/null
tr -d '\r' <crlf.ow >crlf.nocr
if cmp -s crlf.ow crlf.nocr; then
  fail "fmt -w drops Windows line endings"
fi

# Compile a project, then check, verify, and inspect its certificate.
mkdir project out
printf 'print("from python")\n' >project/main.py
printf 'notes\n' >project/notes.txt
"$OW" compile project -o out/app.ow >/dev/null
[ -f out/app.ow ] || fail "compile does not write the app"
[ -f out/certificate.json ] || fail "compile does not write certificate.json"
"$OW" verify out/app.ow >/dev/null || fail "verify rejects a fresh app"
"$OW" info out/app.ow | grep -q 'status:    OK,' || fail "info does not report OK"
"$OW" run out/app.ow >wrapper.txt
[ "$(tr -d '\r' < wrapper.txt)" = "from python" ] ||
  fail "the compiled app does not run its Python entry"
"$OW" run --list out/app.ow >list.txt
[ "$(head -n 1 list.txt)" = "Project: project" ] ||
  fail "--list does not print the project name"
if "$OW" compile project -o out/app.ow >/dev/null 2>&1; then
  fail "compile overwrites without --force"
fi
"$OW" compile project -o out/app.ow --force >/dev/null ||
  fail "compile --force fails"

# An edited certificate is refused.
cp out/certificate.json cert.bak
sed 's/"project": "project"/"project": "other"/' cert.bak >out/certificate.json
if "$OW" verify out/app.ow >/dev/null 2>&1; then
  fail "verify accepts an edited certificate"
fi
mv cert.bak out/certificate.json

# Several files in one command.
"$OW" check hello.ow loop.ow >/dev/null || fail "check fails with two files"
"$OW" verify out/app.ow >/dev/null || fail "verify fails after a second compile"
"$OW" info out/app.ow >/dev/null || fail "info fails with one file"
"$OW" info out/app.ow out/app.ow >/dev/null || fail "info fails with two files"

# A changed app: verify fails, info says NOT OK, run warns and still runs.
printf '\n' >>out/app.ow
if "$OW" verify out/app.ow >/dev/null 2>&1; then
  fail "verify accepts a changed app"
fi
"$OW" info out/app.ow | grep -q 'status:.*NOT OK' || fail "info misses a changed app"
"$OW" run out/app.ow >/dev/null 2>warning.txt || fail "run stops on a changed app"
grep -q 'warning' warning.txt || fail "run does not warn about a changed app"

# A renamed app and a missing certificate.
cp out/app.ow out/renamed.ow
if "$OW" verify out/renamed.ow >/dev/null 2>&1; then
  fail "verify accepts a renamed app"
fi
cp hello.ow alone.ow
if "$OW" verify alone.ow >/dev/null 2>&1; then
  fail "verify accepts a missing certificate"
fi
printf 'print "no certificate here"\n' >plain.ow
if ! "$OW" run plain.ow >/dev/null 2>plain.txt; then
  fail "run fails without a certificate"
fi
if [ -s plain.txt ]; then
  fail "run warns without a certificate"
fi

# A failed compile names the project and leaves no half-built app.
if "$OW" compile does-not-exist >/dev/null 2>missing.txt; then
  fail "compile accepts a missing directory"
fi
grep -q 'could not compile' missing.txt || fail "compile does not name the project"
mkdir certfail
mkdir certfail/certificate.json
printf 'print("x")\n' >certfail/main.py
if "$OW" compile certfail -o certfail/app.ow --force >/dev/null 2>&1; then
  fail "compile succeeds without its certificate"
fi
if [ -f certfail/app.ow ]; then
  fail "compile leaves an app without its certificate"
fi

# info prints nothing when every file fails.
if "$OW" info nothere.ow othernothere.ow >info.txt 2>/dev/null; then
  fail "info accepts missing files"
fi
if [ -s info.txt ]; then
  fail "info prints output for failed files"
fi

# Paths with spaces.
mkdir "space dir"
printf 'print "spaced"\n' >"space dir/app x.ow"
same "spaced" "$("$OW" run "space dir/app x.ow")" "path with spaces"
mkdir "space dir/project y"
printf 'print("hi")\n' >"space dir/project y/main.py"
"$OW" compile "space dir/project y" -o "space dir/out app.ow" >/dev/null ||
  fail "compile with spaces fails"
"$OW" verify "space dir/out app.ow" >/dev/null || fail "verify with spaces fails"

# Paths outside the folder, links, and hostile input.
WINDOWS=0
case $(uname -s) in
  MINGW* | MSYS* | CYGWIN*) WINDOWS=1 ;;
esac
HERE=$(pwd)
if [ "$WINDOWS" = 1 ]; then
  HERE=$(pwd -W 2>/dev/null || pwd)
fi
mkdir -p away/deep
printf 'print "away"\n' >away/deep/app.ow
same "away" "$("$OW" run away/deep/../deep/app.ow)" "path with .."
same "away" "$("$OW" run "$HERE/away/deep/app.ow")" "absolute path"
# A Windows account often cannot create a symbolic link. Test the link only
# where the system makes one.
ln -s away/deep/app.ow linked-app.ow 2>/dev/null || true
if [ -L linked-app.ow ]; then
  same "away" "$("$OW" run linked-app.ow)" "symbolic link"
  ln -s missing.ow broken-app.ow 2>/dev/null || true
  if "$OW" check broken-app.ow >/dev/null 2>&1; then
    fail "check accepts a broken link"
  fi
fi
"$OW" check away/deep/app.ow >/dev/null || fail "check outside the folder"
"$OW" fmt away/deep/app.ow >/dev/null || fail "fmt outside the folder"
mkdir target
printf 'print("t")\n' >target/a.py
"$OW" compile target -o away/deep/moved.ow >/dev/null ||
  fail "compile to another folder"
"$OW" verify away/deep/moved.ow >/dev/null ||
  fail "verify an app in another folder"

# A project must not follow a link to a source outside the project.
# Windows (MSYS) may turn `ln -s` into a file copy, which changes the
# project shape; skip the check there.
if [ "$WINDOWS" = 0 ]; then
  mkdir linkedproject linked-out
  printf 'print("inside")\n' >linkedproject/inside.py
  printf 'print("outside")\n' >away/outside.py
  ln -s ../away/outside.py linkedproject/outside.py 2>/dev/null || true
  "$OW" compile linkedproject -o linked-out/linkedproject.ow >/dev/null ||
    fail "compile with a linked source fails"
  if [ -L linkedproject/outside.py ]; then
    if "$OW" run linked-out/linkedproject.ow | grep -q 'outside.py'; then
      fail "compile follows a linked source"
    fi
  fi
fi

# A strange file name and binary input. Windows file names cannot hold a
# newline or a double quote, so this check runs on the other systems.
if [ "$WINDOWS" = 0 ]; then
  odd=$(printf 'odd\nname "q" %s.ow' 'é')
  "$OW" new "$odd" >/dev/null || fail "new with a strange name fails"
  "$OW" check "$odd" >/dev/null || fail "check with a strange name fails"
  "$OW" run "$odd" >/dev/null || fail "run with a strange name fails"
  "$OW" fmt -w "$odd" >/dev/null || fail "fmt with a strange name fails"
fi
printf '\377\376\000\001' >binary.ow
if "$OW" check binary.ow >/dev/null 2>&1; then
  fail "check accepts binary input"
fi
# A large file is read and checked without a panic.
yes '# comment line' 2>/dev/null | head -n 200000 >large.ow
"$OW" check large.ow >/dev/null || fail "check rejects a large file"
"$OW" run large.ow >/dev/null || fail "run rejects a large file"

# A second app in the same folder must not take another app's certificate
# unless --force is given.
mkdir owner-a owner-b own
printf 'print("a")\n' >owner-a/a.py
printf 'print("b")\n' >owner-b/b.py
"$OW" compile owner-a -o own/owner-a.ow >/dev/null
if "$OW" compile owner-b -o own/owner-b.ow >/dev/null 2>owner.txt; then
  fail "compile overwrites another app's certificate without force"
fi
grep -q 'belongs to `owner-a.ow`' owner.txt ||
  fail "compile does not name the certificate owner"
if [ -f own/owner-b.ow ]; then
  fail "compile writes an app before the certificate check"
fi
"$OW" compile owner-b -o own/owner-b.ow --force >force.txt 2>&1 ||
  fail "compile with force does not overwrite the certificate"
grep -q 'Overwrote' force.txt ||
  fail "compile with force does not report the overwrite"
if [ ! -f own/owner-b.ow ]; then
  fail "compile with force does not write the app"
fi

# Errors from check.
printf 'print unknownName\n' >broken.ow
if "$OW" check broken.ow >/dev/null 2>&1; then
  fail "check accepts an unknown name"
fi
if "$OW" check hello.ow broken.ow >/dev/null 2>&1; then
  fail "check hides a failure with two files"
fi
if "$OW" check not-here.ow >/dev/null 2>&1; then
  fail "check accepts a missing file"
fi
if "$OW" check hello.txt >/dev/null 2>&1; then
  fail "check accepts a file without the .ow extension"
fi

# Every example parses. The examples that need no input also run.
for example in "$ROOT"/examples/*.ow; do
  "$OW" check "$example" >/dev/null || fail "check $(basename "$example")"
done
for name in hello loops for strings functions lists; do
  "$OW" run "$ROOT/examples/$name.ow" >/dev/null || fail "run examples/$name.ow"
done

echo "All CLI checks passed."
