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

# Modules: a program split over files, compiled and run as a project.
mkdir -p modules/lib
printf 'let visits = 0\nfn hello(name) {\nset visits = visits + 1\nreturn "hi " + name\n}\n' >modules/lib/greet.ow
printf 'import "lib/greet.ow" as greet\nprint greet.hello("Ada")\nprint greet.visits\n' >modules/main.ow
same "hi Ada
1" "$("$OW" run modules/main.ow)" "run a multi-file program"
"$OW" check modules/main.ow >/dev/null || fail "check rejects a multi-file program"
"$OW" fmt modules/main.ow | grep -q '^import "lib/greet.ow" as greet$' ||
  fail "fmt does not keep the import line"
same "42" "$(printf 'import "modules/lib/greet.ow" as greet\nprint 42\n' | "$OW" run -)" \
  "stdin imports resolve against the working directory"
mkdir modules-out
"$OW" compile modules -o modules-out/app.ow >/dev/null ||
  fail "compile rejects an .ow project"
grep -q 'let language = "openwork"' modules-out/app.ow ||
  fail "the .ow wrapper does not record the openwork language"
grep -q 'lib/greet.ow' modules-out/app.ow ||
  fail "the .ow wrapper does not list its modules"
same "hi Ada
1" "$("$OW" run modules-out/app.ow)" "run a compiled .ow project"
"$OW" check modules-out/app.ow >/dev/null || fail "check rejects the .ow wrapper"
"$OW" verify modules-out/app.ow >/dev/null || fail "verify rejects the .ow wrapper"
printf 'import "missing.ow"\nprint 1\n' >modules/main.ow
if "$OW" compile modules -o modules-out/broken.ow >/dev/null 2>modules-error.txt; then
  fail "compile accepts an .ow project with a missing module"
fi
grep -q 'cannot find module' modules-error.txt ||
  fail "compile does not explain the missing module"
[ ! -f modules-out/broken.ow ] || fail "compile wrote a wrapper for a broken project"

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

# Options of `run` combine, and a wrong option says what to do.
"$OW" run --show-command --time hello.ow >/dev/null 2>&1 ||
  fail "run --show-command --time does not work"
if "$OW" run --nope hello.ow >/dev/null 2>flags.txt; then
  fail "run accepts an unknown option"
fi
grep -q 'unknown option `--nope`' flags.txt || fail "run does not name the unknown option"
grep -q 'ow --help' flags.txt || fail "run does not point at the help"
if "$OW" run hello.ow other.ow >/dev/null 2>two.txt; then
  fail "run accepts two files"
fi
grep -q 'after `--`' two.txt || fail "run does not explain where app arguments go"

# An empty file is a valid, silent app.
: >empty.ow
"$OW" run empty.ow >empty.txt 2>&1 || fail "run an empty app"
[ -s empty.txt ] && fail "an empty app writes output"

# A file name with spaces and accents works, with and without --write.
printf 'if true {\nprint "café"\n}\n' >"naïve café.ow"
"$OW" run "naïve café.ow" | grep -q 'café' || fail "run a file with a unicode name"
"$OW" fmt -w "naïve café.ow" >/dev/null || fail "fmt -w a file with a unicode name"
grep -q '  print "café"' "naïve café.ow" || fail "fmt -w does not format the file"
case "$(ls -A)" in
  *".tmp-"*) fail "fmt -w leaves a temporary file behind" ;;
esac

# A long path works.
deep="a-very-long-folder-name/another-long-folder-name/yet-another-long-folder-name"
mkdir -p "$deep"
printf 'print "deep"\n' >"$deep/deep.ow"
"$OW" run "$deep/deep.ow" | grep -q deep || fail "run a file in a deep path"
"$OW" check "$deep/deep.ow" >/dev/null || fail "check a file in a deep path"

# A big file runs and prints every line.
i=0
: >big.ow
while [ "$i" -lt 4000 ]; do
  echo "print $i" >>big.ow
  i=$((i + 1))
done
"$OW" run big.ow >big.txt || fail "run a big file"
[ "$(wc -l <big.txt | tr -d ' ')" = "4000" ] || fail "a big file loses lines"
grep -q '^3999$' big.txt || fail "a big file does not reach the last line"

# Standard input with nothing in it is an empty app, not an error.
"$OW" run - </dev/null >/dev/null || fail "run from a closed standard input"

# `new` refuses a folder that holds files and leaves nothing behind.
mkdir -p taken
printf 'keep\n' >taken/keep.txt
if "$OW" new taken --lang python >/dev/null 2>taken.txt; then
  fail "new writes into a folder that is not empty"
fi
grep -q 'not empty' taken.txt || fail "new does not say the folder is not empty"
[ "$(ls -A taken)" = "keep.txt" ] || fail "new changes a folder it refuses"

# The cache of a project that is gone is cleaned.
"$OW" clean --dry-run >clean.txt || fail "clean --dry-run"
grep -q 'cache folders' clean.txt || fail "clean does not report what it found"

# A process stopped by a signal reports 128 plus the signal number.
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) ;;
  *)
    rm -rf sig-project
    "$OW" new sig-project --lang shell >/dev/null
    printf '#!/bin/sh\nkill -TERM $$\n' >sig-project/main.sh
    "$OW" compile sig-project >/dev/null
    set +e
    "$OW" run sig-project.ow >/dev/null 2>sig.txt
    code=$?
    set -e
    [ "$code" = "143" ] || fail "a signal gives $code instead of 143"
    grep -q 'SIGTERM' sig.txt || fail "the signal message does not name SIGTERM"
    ;;
esac

# The development loop: test, repl, watch.
mkdir -p devloop/lib
printf 'fn double(x) { return x * 2 }\n' >devloop/lib/math.ow
cat >devloop/math_test.ow <<'EOF'
import "lib/math.ow" as math
fn test_double() {
  assert_eq(42, math.double(21))
  assert_snapshot("report", "double 21 = 42\n")
}
fn test_input_is_eof() { assert_eq("", input()) }
EOF
if "$OW" test devloop >devloop-test.txt 2>&1; then
  fail "test passes with a missing snapshot"
fi
grep -q 'ow test -u' devloop-test.txt || fail "test does not explain snapshots"
"$OW" test -u devloop >/dev/null 2>&1 || fail "test -u does not create snapshots"
[ -f devloop/__snapshots__/math_test-report.snap ] || fail "snapshot file missing"
"$OW" test devloop | grep -q '2 passed; 0 failed' || fail "test summary wrong"
"$OW" test --json devloop | grep -q '"passed":2' || fail "test --json wrong"
printf 'let total = 40\ntotal + 2\nfn double(x) {\n  return x * 2\n}\ndouble(total)\n:quit\n' |
  "$OW" repl >devloop-repl.txt || fail "repl piped input fails"
grep -qx '42' devloop-repl.txt || fail "repl does not print expression values"
grep -qx '80' devloop-repl.txt || fail "repl does not keep functions"
printf 'print "one"\n' >devloop/app.ow
"$OW" run --watch devloop/app.ow >devloop-watch.txt 2>devloop-watch.err &
watch_pid=$!
sleep 1
printf 'print "two"\n' >devloop/app.ow
sleep 2
kill "$watch_pid" 2>/dev/null || true
wait "$watch_pid" 2>/dev/null || true
grep -qx 'one' devloop-watch.txt || fail "watch does not run the app first"
grep -qx 'two' devloop-watch.txt || fail "watch does not rerun on change"
grep -q 'ow watch' devloop-watch.err || fail "watch does not announce runs"

# `ow doctor` reports the environment and never crashes.
"$OW" doctor --allow-missing >doctor.txt || fail "doctor --allow-missing exits 1"
grep -q 'tools found' doctor.txt || fail "doctor does not summarize the tools"
"$OW" doctor --lang python >doctor-python.txt ||
  fail "doctor --lang python exits 1 on this machine"
grep -q '^python ' doctor-python.txt || fail "doctor --lang python does not name python"
if "$OW" doctor --lang cobol >/dev/null 2>doctor-bad.txt; then
  fail "doctor accepts an unknown language"
fi
grep -q 'unknown language' doctor-bad.txt || fail "doctor does not name the unknown language"
if "$OW" doctor --nope >/dev/null 2>doctor-flag.txt; then
  fail "doctor accepts an unknown option"
fi
grep -q 'ow doctor --help' doctor-flag.txt || fail "doctor does not point at its help"
"$OW" doctor --json --allow-missing >doctor.json || fail "doctor --json exits 1"
grep -q '"languages"' doctor.json || fail "doctor --json has no languages field"
grep -q '"missing"' doctor.json || fail "doctor --json has no missing field"

# Automatic dependencies: local fixtures only, no network.
if command -v python3 >/dev/null 2>&1; then
  mkdir -p deps-py/vendor deps-out-py
  python3 - <<'PYEOF'
import zipfile
with zipfile.ZipFile("deps-py/vendor/owhello-1.0-py3-none-any.whl", "w") as z:
    z.writestr("owhello/__init__.py", 'VALUE = "hello from local wheel"\n')
    z.writestr("owhello-1.0.dist-info/METADATA", "Metadata-Version: 2.1\nName: owhello\nVersion: 1.0\n")
    z.writestr("owhello-1.0.dist-info/WHEEL", "Wheel-Version: 1.0\nRoot-Is-Purelib: true\nTag: py3-none-any\n")
    z.writestr("owhello-1.0.dist-info/RECORD", "")
PYEOF
  cat >deps-py/main.py <<'EOF'
# /// script
# requires-python = ">=3.9"
# dependencies = ["./vendor/owhello-1.0-py3-none-any.whl"]
# ///
import owhello
print(owhello.VALUE)
EOF
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" compile deps-py -o deps-out-py/deps-py.ow >/dev/null ||
    fail "compile python deps project"
  grep -q 'let dependencies = "python:' deps-out-py/deps-py.ow ||
    fail "wrapper does not record python dependencies"
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" run deps-out-py/deps-py.ow >deps-py.txt 2>deps-py.err ||
    fail "run python deps project"
  grep -qx 'hello from local wheel' deps-py.txt || fail "python dependency not importable"
  grep -q 'installing 1 python dependency' deps-py.err ||
    fail "first run does not announce the install"
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" run --offline deps-out-py/deps-py.ow >deps-py2.txt 2>deps-py2.err ||
    fail "offline rerun of python deps project"
  grep -qx 'hello from local wheel' deps-py2.txt || fail "offline rerun output wrong"
  if grep -q 'installing' deps-py2.err; then
    fail "second run reinstalls python dependencies"
  fi
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" info deps-out-py/deps-py.ow >deps-info.txt ||
    fail "info python deps project"
  grep -q 'deps:' deps-info.txt || fail "info does not report dependencies"
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" clean >deps-clean.txt || fail "clean dependency cache"
  grep -q 'dependency environments' deps-clean.txt || fail "clean does not report dependency environments"
fi
if command -v node >/dev/null 2>&1 && command -v npm >/dev/null 2>&1; then
  mkdir -p deps-js/local-left deps-out-js
  printf '%s\n' '{"name":"deps-js","private":true,"type":"module","dependencies":{"ow-left":"file:./local-left"}}' >deps-js/package.json
  printf '%s\n' 'import { value } from "ow-left";' 'console.log(value);' >deps-js/main.js
  printf '%s\n' '{"name":"ow-left","version":"1.0.0","type":"module","exports":"./index.js"}' >deps-js/local-left/package.json
  printf '%s\n' 'export const value = "hello from local npm package";' >deps-js/local-left/index.js
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" compile deps-js -o deps-out-js/deps-js.ow >/dev/null ||
    fail "compile js deps project"
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" run deps-out-js/deps-js.ow >deps-js.txt 2>deps-js.err ||
    fail "run js deps project"
  grep -qx 'hello from local npm package' deps-js.txt || fail "js dependency not importable"
  OW_CACHE_DIR="$PWD/deps-cache" "$OW" run --offline deps-out-js/deps-js.ow >deps-js2.txt 2>deps-js2.err ||
    fail "offline rerun of js deps project"
  if grep -q 'installing' deps-js2.err; then
    fail "second run reinstalls js dependencies"
  fi
fi
# Offline with no prepared cache is a clear error, never a download.
mkdir -p deps-remote deps-out-remote
printf 'print("hi")\n' >deps-remote/main.py
printf 'requests==2.32.3\n' >deps-remote/requirements.txt
OW_CACHE_DIR="$PWD/deps-cache-empty" "$OW" compile deps-remote -o deps-out-remote/deps-remote.ow >/dev/null ||
  fail "compile remote deps project"
if OW_CACHE_DIR="$PWD/deps-cache-empty" "$OW" run --offline deps-out-remote/deps-remote.ow >/dev/null 2>deps-offline.err; then
  fail "offline run without cache succeeds"
fi
grep -q 'offline mode' deps-offline.err || fail "offline error is not clear"

# Single-file apps: the wrapper alone runs, with modules and assets.
mkdir -p single/demo/lib single/demo/assets single/alone single/out
printf '%s\n' 'import "lib/util.ow" as util' 'print util.greet("Ada")' 'print asset_text("words.txt")' >single/demo/main.ow
printf '%s\n' 'fn greet(name) {' '  return "hello " + name' '}' >single/demo/lib/util.ow
printf 'words here' >single/demo/assets/words.txt
"$OW" compile single/demo -o single/out/demo.ow >single-compile.txt ||
  fail "compile single-file ow project"
grep -q 'Embedded 3 files' single-compile.txt || fail "compile does not report embedding"
cp single/out/demo.ow single/alone/
rm -rf single/demo
(cd single/alone && OW_CACHE_DIR="$PWD/../cache" "$OW" run demo.ow >run.txt) ||
  fail "run single-file ow app alone"
grep -qx 'hello Ada' single/alone/run.txt || fail "embedded module did not run"
grep -qx 'words here' single/alone/run.txt || fail "embedded asset did not read"
(cd single/alone && "$OW" verify demo.ow >/dev/null) ||
  fail "verify single-file app without certificate"
(cd single/alone && "$OW" info demo.ow >info.txt) ||
  fail "info single-file app without certificate"
grep -q 'embedded:  3 files' single/alone/info.txt || fail "info does not list embedded files"
# A tampered payload is refused.
sed 's/d29yZHMgaGVyZQ==/d29yZHMgaGVyZQ==x/' single/alone/demo.ow >single/alone/tampered.ow
if (cd single/alone && "$OW" run tampered.ow >/dev/null 2>tampered.err); then
  fail "tampered single-file app runs"
fi
grep -q 'embedded' single/alone/tampered.err || fail "tamper error is not clear"
# --no-embed keeps the reference-only wrapper.
mkdir -p single/legacy single/legacy-out
printf '%s\n' 'print "legacy"' >single/legacy/main.ow
"$OW" compile single/legacy -o single/legacy-out/legacy.ow --no-embed >/dev/null ||
  fail "compile --no-embed"
if grep -q 'embedded_format' single/legacy-out/legacy.ow; then
  fail "--no-embed wrapper carries a bundle"
fi
"$OW" run single/legacy-out/legacy.ow >single-legacy.txt ||
  fail "run legacy wrapper"
grep -qx 'legacy' single-legacy.txt || fail "legacy wrapper output wrong"
if command -v python3 >/dev/null 2>&1; then
  mkdir -p single/pyapp single/pyalone single/pyout
  printf '%s\n' 'import pathlib' 'print(pathlib.Path("data.txt").read_text().strip())' >single/pyapp/main.py
  printf 'py data\n' >single/pyapp/data.txt
  printf 'SECRET=1\n' >single/pyapp/.env
  OW_CACHE_DIR="$PWD/single/cache" "$OW" compile single/pyapp -o single/pyout/pyapp.ow >single-py-compile.txt ||
    fail "compile single-file python project"
  grep -q '.env (hidden)' single-py-compile.txt || fail "compile does not report excluded .env"
  if grep -q 'SECRET' single/pyout/pyapp.ow; then
    fail "secret travelled in the single file"
  fi
  cp single/pyout/pyapp.ow single/pyalone/
  rm -rf single/pyapp
  (cd single/pyalone && OW_CACHE_DIR="$PWD/../cache" "$OW" run pyapp.ow >run.txt) ||
    fail "run single-file python app alone"
  grep -qx 'py data' single/pyalone/run.txt || fail "embedded python data missing"
fi

# Trust: permissions, consent, secrets and secret scanning.
mkdir -p trust/demo/data trust/home trust/out
printf '%s\n' 'print read("data/note.txt")' 'print secret("API_KEY")' >trust/demo/main.ow
printf 'hello-data' >trust/demo/data/note.txt
printf '%s\n' '[permissions]' 'read = ["data/**"]' 'secrets = ["API_KEY"]' >trust/demo/openwork.toml
printf 'value-123\n' | HOME="$PWD/trust/home" OW_SECRET_BACKEND=file "$OW" secret set demo API_KEY >trust-set.txt 2>trust-set.err ||
  fail "secret set"
grep -q 'unencrypted' trust-set.err || fail "file fallback is not declared"
HOME="$PWD/trust/home" OW_SECRET_BACKEND=file "$OW" secret list demo >trust-list.txt ||
  fail "secret list"
grep -qx 'API_KEY' trust-list.txt || fail "secret list wrong"
if grep -q 'value-123' trust-list.txt; then fail "secret list shows the value"; fi
HOME="$PWD/trust/home" "$OW" compile trust/demo -o trust/out/demo.ow >trust-compile.txt ||
  fail "compile app with permissions"
grep -q 'let permissions = ' trust/out/demo.ow || fail "permissions not recorded in wrapper"
if grep -q 'value-123' trust/out/demo.ow; then fail "secret embedded in wrapper"; fi
mkdir -p trust/out/data
printf 'hello-data' >trust/out/data/note.txt
if HOME="$PWD/trust/home" OW_SECRET_BACKEND=file "$OW" run trust/out/demo.ow </dev/null >/dev/null 2>trust-refused.err; then
  fail "compiled app runs without consent"
fi
grep -q 'consent' trust-refused.err || fail "consent refusal is not clear"
HOME="$PWD/trust/home" OW_SECRET_BACKEND=file "$OW" run --yes trust/out/demo.ow >trust-run.txt ||
  fail "run with --yes"
grep -qx 'hello-data' trust-run.txt || fail "declared read did not work"
grep -qx 'value-123' trust-run.txt || fail "secret was not injected"
HOME="$PWD/trust/home" OW_SECRET_BACKEND=file "$OW" run trust/out/demo.ow >trust-remembered.txt ||
  fail "remembered consent does not run"
HOME="$PWD/trust/home" "$OW" info trust/out/demo.ow >trust-info.txt || fail "info with permissions"
grep -q 'secrets:       API_KEY' trust-info.txt || fail "info does not show permissions"
# Secret scan: redacted findings, exit 1, strict compile refuses.
mkdir -p trust/leaky
printf '%s\n' 'let k = "ghp_0123456789abcdefghij0123456789"' 'print k' >trust/leaky/main.ow
if "$OW" scan trust/leaky >trust-scan.txt 2>trust-scan.err; then
  fail "scan of leaky project succeeds"
fi
grep -q 'github-token' trust-scan.err || fail "scan does not name the rule"
if grep -q 'ghp_0123' trust-scan.err; then fail "scan prints the secret value"; fi
if "$OW" compile trust/leaky -o trust/out/leaky.ow --strict-secrets >/dev/null 2>trust-strict.err; then
  fail "strict compile of leaky project succeeds"
fi
grep -q 'strict-secrets' trust-strict.err || fail "strict refusal is not clear"
"$OW" scan trust/demo >trust-clean.txt || fail "scan of clean project fails"
grep -q 'No likely secrets' trust-clean.txt || fail "clean scan output wrong"

# Automations: scheduling, notifications, history, dry run, crash opt-in.
mkdir -p auto/home auto/app
printf '%s\n' 'print "auto-hello"' 'print notify("Auto title", "Auto body")' >auto/app/demo.ow
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" OW_NOTIFY_LOG="$PWD/auto/notify.log" \
  "$OW" run auto/app/demo.ow >auto-run.txt || fail "automation run"
grep -qx 'auto-hello' auto-run.txt || fail "automation run output wrong"
grep -q 'Auto title' auto/notify.log || fail "notify did not reach the log backend"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" history >auto-history.txt ||
  fail "history"
grep -q 'demo manual exit 0' auto-history.txt || fail "history does not record the run"
auto_id="$(sed -n '1s/ .*//p' auto-history.txt)"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" logs "$auto_id" >auto-logs.txt ||
  fail "logs"
grep -q 'auto-hello' auto-logs.txt || fail "logs do not contain captured output"
# Dry run validates without executing: the side-effect file must not appear.
printf '%s\n' 'write("auto-side-effect.txt", "x")' 'print "ran"' >auto/app/side.ow
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" run --dry-run auto/app/side.ow \
  >auto-dry.txt || fail "dry run"
grep -q 'nothing was executed' auto-dry.txt || fail "dry run output unclear"
if [ -e auto-side-effect.txt ]; then fail "dry run executed the app"; fi
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" run --report-file auto/report.json \
  auto/app/demo.ow >/dev/null 2>auto-report.err || fail "run --report-file"
grep -q '"app":"demo"' auto/report.json || fail "report content wrong"
# Schedule CRUD and run-now.
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" OW_NOTIFY_LOG="$PWD/auto/notify.log" \
  "$OW" schedule add auto/app/demo.ow --daily 09:00 --name auto-demo >auto-add.txt 2>auto-add.err ||
  fail "schedule add"
grep -q 'Scheduled `auto-demo`' auto-add.txt || fail "schedule add output wrong"
grep -q 'daemon is not running' auto-add.err || fail "schedule add does not warn about the daemon"
if HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" \
  "$OW" schedule add auto/app/demo.ow --cron "61 9 * * *" >/dev/null 2>auto-badcron.err; then
  fail "invalid cron accepted"
fi
grep -q 'outside 0-59' auto-badcron.err || fail "invalid cron error unclear"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" schedule list >auto-list.txt ||
  fail "schedule list"
grep -q 'auto-demo demo cron' auto-list.txt || fail "schedule list wrong"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" OW_NOTIFY_LOG="$PWD/auto/notify.log" \
  "$OW" schedule run-now auto-demo >auto-runnow.txt || fail "schedule run-now"
grep -qx 'auto-hello' auto-runnow.txt || fail "run-now output wrong"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" schedule disable auto-demo >/dev/null ||
  fail "schedule disable"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" schedule enable auto-demo >/dev/null ||
  fail "schedule enable"
# The daemon fires a due schedule: move next_run into the recent past
# (inside the missed grace) and let `ow service run` pick it up.
auto_now="$(date +%s)"
awk -F '\t' -v OFS='\t' -v t="$((auto_now - 2))" '{$12=t; print}' \
  auto/home/.openwork/schedules.tsv >auto/schedules.tsv
mv auto/schedules.tsv auto/home/.openwork/schedules.tsv
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" OW_NOTIFY_LOG="$PWD/auto/notify.log" \
  OW_SCHEDULER_TICK_MS=200 "$OW" service run >auto-daemon.txt 2>&1 &
auto_daemon_pid=$!
auto_fired=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  sleep 0.5
  if HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" history --json 2>/dev/null |
    grep -q '"trigger":"scheduled"'; then
    auto_fired=1
    break
  fi
done
kill "$auto_daemon_pid" 2>/dev/null || true
wait "$auto_daemon_pid" 2>/dev/null || true
[ "$auto_fired" = 1 ] || fail "daemon did not run the due schedule"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" schedule remove auto-demo >/dev/null ||
  fail "schedule remove"
# Secret values are redacted from history logs.
mkdir -p auto/secretapp
printf '%s\n' '[permissions]' 'secrets = ["API_KEY"]' 'notify = true' >auto/secretapp/openwork.toml
printf '%s\n' 'print secret("API_KEY")' >auto/secretapp/main.ow
printf 'topsecret-value\n' | HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" \
  OW_SECRET_BACKEND=file "$OW" secret set main API_KEY >/dev/null 2>&1 || fail "secret set (auto)"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" OW_SECRET_BACKEND=file \
  "$OW" run auto/secretapp/main.ow >auto-secret-run.txt || fail "secret app run"
grep -qx 'topsecret-value' auto-secret-run.txt || fail "secret not injected (auto)"
if grep -rq 'topsecret-value' auto/home/.openwork/runs; then
  fail "secret value stored in history logs"
fi
grep -rq '\[redacted\]' auto/home/.openwork/runs || fail "redaction marker missing in history"
# Crash reporting: off by default, redacted local report when on.
printf '%s\n' 'print missing_variable' >auto/app/bad.ow
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" run auto/app/bad.ow >/dev/null 2>&1 &&
  fail "bad app succeeds"
if [ -d auto/home/.openwork/crashes ]; then fail "crash report written while opt-in is off"; fi
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" config crash-reporting on \
  >/dev/null 2>auto-crash-on.err || fail "crash-reporting on"
grep -q 'stay on this machine' auto-crash-on.err || fail "crash opt-in does not explain locality"
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" run auto/app/bad.ow >/dev/null 2>&1 &&
  fail "bad app succeeds (crash on)"
ls auto/home/.openwork/crashes/*.json >/dev/null 2>&1 || fail "crash report not written when on"
grep -q '"kind":"openwork-crash-report"' auto/home/.openwork/crashes/*.json ||
  fail "crash report content wrong"
if grep -q "$PWD" auto/home/.openwork/crashes/*.json; then
  fail "crash report contains a full user path"
fi
HOME="$PWD/auto/home" OW_HOME="$PWD/auto/home/.openwork" "$OW" config crash-reporting off >/dev/null ||
  fail "crash-reporting off"


# Per-app data and declared arguments.
mkdir -p data8/demo data8/home
cat >data8/demo/openwork.toml <<'EOF'
kind = "cli"
[permissions]
read = []
write = []
env = []
[[args]]
name = "count"
type = "number"
default = 3
[[args]]
name = "mode"
type = "choice"
choices = ["fast", "slow"]
required = true
[[args]]
name = "verbose"
type = "bool"
EOF
cat >data8/demo/main.ow <<'EOF'
print "count=" + str(arg("count"))
print "mode=" + arg("mode")
print "verbose=" + str(arg("verbose"))
print "pos=" + str(args())
let n = kv_get("runs", 0) + 1
kv_set("runs", n)
print "runs=" + str(n)
write(data_dir() + "/note.txt", "inside")
print read(data_dir() + "/note.txt")
print env("OW_ARG_MODE")
EOF
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" compile data8/demo -o data8/demo.ow --force >/dev/null ||
  fail "compile data8 demo"
grep -q 'let arguments = ' data8/demo.ow || fail "arguments not recorded in wrapper"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" info data8/demo.ow >data8-info.txt ||
  fail "info data8"
grep -q -- '--mode <choice> (fast|slow) (required)' data8-info.txt || fail "info does not show arguments"
grep -q 'data dir:' data8-info.txt || fail "info does not show data dir"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run --yes data8/demo.ow -- --mode fast --verbose extra >data8-run.txt ||
  fail "run data8 demo"
grep -qx 'count=3' data8-run.txt || fail "typed default wrong"
grep -qx 'mode=fast' data8-run.txt || fail "typed choice wrong"
grep -qx 'verbose=true' data8-run.txt || fail "typed bool wrong"
grep -qx 'pos=\[extra\]' data8-run.txt || fail "positional args wrong"
grep -qx 'runs=1' data8-run.txt || fail "kv store wrong"
grep -qx 'inside' data8-run.txt || fail "data dir read/write under permissions wrong"
grep -qx 'fast' data8-run.txt || fail "OW_ARG env wrong"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/demo.ow -- --mode fast >data8-run2.txt ||
  fail "rerun data8 demo"
grep -qx 'runs=2' data8-run2.txt || fail "kv store does not persist"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/demo.ow -- --help >data8-help.txt ||
  fail "app --help"
grep -q -- '--count <number>' data8-help.txt || fail "app --help does not list arguments"
if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/demo.ow -- --mode medium >/dev/null 2>data8-bad.err; then
  fail "bad choice accepted"
fi
grep -q 'must be one of fast, slow' data8-bad.err || fail "bad choice error unclear"
if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/demo.ow >/dev/null 2>data8-req.err; then
  fail "missing required argument accepted"
fi
grep -q 'is required' data8-req.err || fail "required error unclear"
# SQLite when the system tool exists; a clear error when it does not.
cat >data8/db.ow <<'EOF'
db_exec("CREATE TABLE IF NOT EXISTS notes (body TEXT)")
db_exec("INSERT INTO notes VALUES (?)", ["x'); DROP TABLE notes; --"])
print db_query("SELECT count(*) AS c FROM notes")[0].c
EOF
if command -v sqlite3 >/dev/null 2>&1; then
  HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/db.ow >data8-db.txt ||
    fail "db run"
  grep -qx '1' data8-db.txt || fail "db injection-safe insert wrong"
else
  if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" run data8/db.ow >/dev/null 2>data8-db.err; then
    fail "db run without sqlite3 succeeds"
  fi
  grep -q 'sqlite3' data8-db.err || fail "missing sqlite3 error unclear"
fi
# ow data: list, export, clear, restore, tamper refusal.
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data list >data8-list.txt ||
  fail "data list"
grep -q '^demo' data8-list.txt || fail "data list misses demo"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data export demo data8/demo.owdata >/dev/null ||
  fail "data export"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data backup demo >/dev/null ||
  fail "data backup"
# Restore drill: the latest backup verifies without touching data.
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data verify demo >data8-verify.txt ||
  fail "data verify latest backup"
grep -q 'restore cleanly' data8-verify.txt || fail "data verify output unclear"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data verify demo data8/demo.owdata >/dev/null ||
  fail "data verify exported archive"
if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data import demo data8/demo.owdata >/dev/null 2>data8-import.err; then
  fail "import over existing data without --force succeeds"
fi
grep -q -- '--force' data8-import.err || fail "import refusal does not mention --force"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data clear demo --yes >/dev/null ||
  fail "data clear"
HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data restore demo --yes >/dev/null ||
  fail "data restore"
test -f data8/home/.openwork/data/demo/kv.json || fail "restore did not bring kv.json back"
printf 'x' >>data8/demo.owdata
if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data import demo data8/demo.owdata --force >/dev/null 2>data8-tamper.err; then
  fail "tampered archive imported"
fi
grep -q 'truncated or damaged\|sha256' data8-tamper.err || fail "tamper error unclear"
if HOME="$PWD/data8/home" OW_HOME="$PWD/data8/home/.openwork" "$OW" data verify demo data8/demo.owdata >/dev/null 2>data8-verify.err; then
  fail "tampered archive verifies"
fi
grep -q 'truncated or damaged\|verification failed' data8-verify.err ||
  fail "verify tamper error unclear"
# CSV built-ins end to end.
cat >csv9.ow <<'EOF'
let people = csv_parse("name;age\nAda;41\n\"Bo, Jr.\";7\n", {"delimiter": ";", "headers": true})
print people[1]["name"]
print num(people[0]["age"]) + 1
print csv_stringify(people)
EOF
"$OW" run csv9.ow >csv9.txt || fail "csv run"
grep -qx 'Bo, Jr.' csv9.txt || fail "csv headers parse wrong"
grep -qx '42' csv9.txt || fail "csv num conversion wrong"
grep -qx 'name,age' csv9.txt || fail "csv stringify header wrong"
grep -qx '"Bo, Jr.",7' csv9.txt || fail "csv stringify quoting wrong"
"$OW" data --help >data8-data-help.txt || fail "data --help"
grep -q 'ow data export' data8-data-help.txt || fail "data help incomplete"
grep -q 'ow data verify' data8-data-help.txt || fail "data help misses verify"
"$OW" completions bash | grep -q 'data' || fail "bash completion misses data"



# HTTP client: a local server only, no external network. python3 is
# already optional in this script, so the section runs where it exists.
if command -v python3 >/dev/null 2>&1; then
  mkdir -p http9/home http9/guarded
  cat >http9/server.py <<'PYEOF'
import os
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, body, extra=None):
        data = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", "text/plain")
        self.send_header("X-Test", "yes")
        for name, value in extra or []:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/hello":
            self.reply(200, "hello-http")
        elif self.path == "/redirect":
            self.reply(302, "", [("Location", "/hello")])
        else:
            self.reply(404, "missing")

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length).decode()
        self.reply(200, "%s|%s|%s" % (
            self.headers.get("Content-Type", "-"),
            body,
            self.headers.get("X-Client", "-"),
        ))


server = HTTPServer(("127.0.0.1", 0), Handler)
port_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), "port.txt")
with open(port_file, "w") as handle:
    handle.write(str(server.server_address[1]))
# Never outlive the test run, even when a check fails midway.
threading.Timer(120, lambda: os._exit(0)).start()
server.serve_forever()
PYEOF
  python3 http9/server.py &
  http_pid=$!
  trap 'kill "$http_pid" 2>/dev/null || true; rm -rf "$WORK"' EXIT HUP INT TERM
  http_tries=0
  while [ ! -f http9/port.txt ] && [ "$http_tries" -lt 50 ]; do
    sleep 0.2
    http_tries=$((http_tries + 1))
  done
  [ -f http9/port.txt ] || fail "the local HTTP server did not start"
  http_base="http://127.0.0.1:$(cat http9/port.txt)"
  cat >http9/app.ow <<'EOF'
let base = arg(0)
let res = http_get(base + "/hello", {"headers": {"X-Client": "ow-test"}})
print res.status
print res.headers["x-test"]
print res.body
let posted = http_post(base + "/echo", "ping", {"headers": {"Content-Type": "text/plain", "X-Client": "ow-test"}})
print posted.body
let jsoned = http_request("POST", base + "/echo", {"json": {"name": "Ada", "n": 3}})
print jsoned.body
let moved = http_get(base + "/redirect")
print moved.body
print moved.url
EOF
  HOME="$PWD/http9/home" OW_HOME="$PWD/http9/home/.openwork" \
    "$OW" run http9/app.ow -- "$http_base" >http9/out.txt ||
    fail "http run against the local server"
  grep -qx '200' http9/out.txt || fail "http_get status wrong"
  grep -qx 'yes' http9/out.txt || fail "http_get response headers wrong"
  grep -qx 'hello-http' http9/out.txt || fail "http_get body wrong"
  grep -qx 'text/plain|ping|ow-test' http9/out.txt ||
    fail "http_post body or headers wrong"
  grep -Fqx 'application/json|{"name":"Ada","n":3}|-' http9/out.txt ||
    fail "http_request json option wrong"
  grep -qx "$http_base/hello" http9/out.txt ||
    fail "http redirect final url wrong"
  # The declared net permission gates the same call: allowed host runs,
  # undeclared host is denied before connecting.
  cat >http9/guarded/main.ow <<'EOF'
let res = http_get(arg(0) + "/hello")
print res.body
EOF
  printf '%s\n' '[permissions]' 'net = ["127.0.0.1"]' >http9/guarded/openwork.toml
  HOME="$PWD/http9/home" OW_HOME="$PWD/http9/home/.openwork" \
    "$OW" run http9/guarded/main.ow -- "$http_base" >http9/allowed.txt ||
    fail "declared net host was refused"
  grep -qx 'hello-http' http9/allowed.txt || fail "declared net host body wrong"
  printf '%s\n' '[permissions]' 'net = ["example.com"]' >http9/guarded/openwork.toml
  if HOME="$PWD/http9/home" OW_HOME="$PWD/http9/home/.openwork" \
    "$OW" run http9/guarded/main.ow -- "$http_base" >http9/denied.txt 2>http9/denied.err; then
    fail "undeclared net host was allowed"
  fi
  grep -q 'permission denied' http9/denied.err ||
    fail "net denial is not a permission error"
  grep -q 'net' http9/denied.err || fail "net denial does not name the permission"
  kill "$http_pid" 2>/dev/null || true
  wait "$http_pid" 2>/dev/null || true
else
  echo "skip: http checks need python3 for the local server"
fi


# Per-app updates: manifest fixture on file://, checksum gate,
# permission-change consent, rollback, history, SHA256SUMS verify,
# and the release-channel generator in dry-run.
mkdir -p upd/proj upd/remote upd/home
cat >upd/proj/main.ow <<'EOF'
print "demo v1"
EOF
cat >upd/proj/openwork.toml <<EOF
version = "1.0.0"

[update]
url = "file://$PWD/upd/remote/update.json"
EOF
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" compile upd/proj -o upd/demo.ow >/dev/null || fail "compile update demo"
grep -q 'let version = "1.0.0"' upd/demo.ow || fail "wrapper has no version"
grep -q 'let update = ' upd/demo.ow || fail "wrapper has no update source"
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" info upd/demo.ow >upd/info.txt || fail "info update demo"
grep -q 'version:   1.0.0' upd/info.txt || fail "info hides the app version"
# The v2 single file is a compiled wrapper of its own.
mkdir -p upd/proj2
cat >upd/proj2/main.ow <<'EOF'
print "demo v2"
EOF
printf '%s\n' 'version = "2.0.0"' '' '[update]' "url = \"file://$PWD/upd/remote/update.json\"" \
  >upd/proj2/openwork.toml
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" compile upd/proj2 -o upd/remote/demo.ow >/dev/null || fail "compile v2"
if command -v sha256sum >/dev/null 2>&1; then
  upd_hash=$(sha256sum upd/remote/demo.ow | cut -d' ' -f1)
else
  upd_hash=$(shasum -a 256 upd/remote/demo.ow | cut -d' ' -f1)
fi
printf '{"version":"2.0.0","url":"demo.ow","sha256":"%s","notes":"second"}\n' \
  "$upd_hash" >upd/remote/update.json
# --check reports and changes nothing.
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow --check >upd/check.txt || fail "update --check"
grep -q 'update available 1.0.0 -> 2.0.0' upd/check.txt || fail "check hides the update"
grep -q 'let version = "1.0.0"' upd/demo.ow || fail "--check changed the app"
# A wrong checksum is refused and changes nothing.
printf '{"version":"2.0.0","url":"demo.ow","sha256":"%064d"}\n' 0 \
  >upd/remote/update.json
if HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow >upd/bad.txt 2>upd/bad.err; then
  fail "update with a wrong checksum was installed"
fi
grep -q 'checksum mismatch' upd/bad.err || fail "checksum refusal is unclear"
grep -q 'let version = "1.0.0"' upd/demo.ow || fail "refused update changed the app"
# The good update installs, keeps data, and records history.
printf '{"version":"2.0.0","url":"demo.ow","sha256":"%s"}\n' \
  "$upd_hash" >upd/remote/update.json
mkdir -p upd/home/.openwork/data/proj
printf 'keep-me' >upd/home/.openwork/data/proj/state.txt
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow >upd/done.txt || fail "update install"
grep -q 'Updated proj 1.0.0 -> 2.0.0' upd/done.txt || fail "update did not report"
grep -q 'let version = "2.0.0"' upd/demo.ow || fail "app was not replaced"
same "keep-me" "$(cat upd/home/.openwork/data/proj/state.txt)" "update touched app data"
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow >upd/again.txt || fail "update when current"
grep -q 'is up to date' upd/again.txt || fail "current app not reported up to date"
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" history proj >upd/history.txt || fail "history after update"
grep -q 'updated' upd/history.txt || fail "update missing from history"
# Rollback restores v1, and again goes forward to v2.
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" rollback upd/demo.ow >upd/rollback.txt || fail "rollback"
grep -q 'let version = "1.0.0"' upd/demo.ow || fail "rollback did not restore v1"
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" rollback upd/demo.ow >/dev/null || fail "rollback forward"
grep -q 'let version = "2.0.0"' upd/demo.ow || fail "second rollback did not go forward"
# Permission changes block without consent and pass with --yes.
mkdir -p upd/proj3
cat >upd/proj3/main.ow <<'EOF'
print "demo v3"
EOF
printf '%s\n' 'version = "3.0.0"' '' '[permissions]' 'read = ["data/**"]' '' \
  '[update]' "url = \"file://$PWD/upd/remote/update.json\"" >upd/proj3/openwork.toml
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" compile upd/proj3 -o upd/remote/demo.ow --force >/dev/null || fail "compile v3"
if command -v sha256sum >/dev/null 2>&1; then
  upd_hash=$(sha256sum upd/remote/demo.ow | cut -d' ' -f1)
else
  upd_hash=$(shasum -a 256 upd/remote/demo.ow | cut -d' ' -f1)
fi
printf '{"version":"3.0.0","url":"demo.ow","sha256":"%s"}\n' \
  "$upd_hash" >upd/remote/update.json
if HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow </dev/null >upd/perm.txt 2>upd/perm.err; then
  fail "permission-changing update installed without consent"
fi
grep -q 'let version = "2.0.0"' upd/demo.ow || fail "blocked update changed the app"
HOME="$PWD/upd/home" OW_HOME="$PWD/upd/home/.openwork" \
  "$OW" update upd/demo.ow --yes >/dev/null || fail "update --yes with new permissions"
grep -q 'let version = "3.0.0"' upd/demo.ow || fail "--yes update did not install v3"
# SHA256SUMS verification for a downloaded asset.
mkdir -p upd/release
printf 'asset-bytes' >upd/release/ow-linux-x64
if command -v sha256sum >/dev/null 2>&1; then
  (cd upd/release && sha256sum ow-linux-x64 >SHA256SUMS)
else
  (cd upd/release && shasum -a 256 ow-linux-x64 >SHA256SUMS)
fi
"$OW" verify upd/release/ow-linux-x64 >upd/verify.txt || fail "verify asset sums"
grep -q 'matches SHA256SUMS' upd/verify.txt || fail "verify sums message wrong"
printf 'tampered' >upd/release/ow-linux-x64
if "$OW" verify upd/release/ow-linux-x64 >/dev/null 2>&1; then
  fail "verify accepted a tampered asset"
fi
# Release channels dry-run from a fixture: diff shown, nothing written.
if command -v python3 >/dev/null 2>&1; then
  cat >upd/release.json <<EOF
{"tag_name":"v9.9.9","assets":[
 {"name":"ow-windows-x64.exe","browser_download_url":"https://example.com/ow-windows-x64.exe","digest":"sha256:$(printf 'a%.0s' $(seq 64))"},
 {"name":"ow-macos-arm64","browser_download_url":"https://example.com/ow-macos-arm64","digest":"sha256:$(printf 'b%.0s' $(seq 64))"},
 {"name":"ow-macos-x64","browser_download_url":"https://example.com/ow-macos-x64","digest":"sha256:$(printf 'c%.0s' $(seq 64))"},
 {"name":"ow-linux-x64","browser_download_url":"https://example.com/ow-linux-x64","digest":"sha256:$(printf 'd%.0s' $(seq 64))"}
]}
EOF
  scoop_before=$(cat "$ROOT/packaging/scoop/openwork.json")
  python3 "$ROOT/scripts/release-channels.py" --tag v9.9.9 \
    --fixture upd/release.json >upd/channels.txt 2>upd/channels.err ||
    fail "release-channels dry-run"
  grep -q 'PackageVersion: 9.9.9' upd/channels.txt || fail "winget diff missing"
  grep -q 'dry-run' upd/channels.txt || fail "channels did not stay a dry-run"
  same "$scoop_before" "$(cat "$ROOT/packaging/scoop/openwork.json")" \
    "dry-run wrote the scoop manifest"
  sh "$ROOT/scripts/sign-release.sh" upd/release >upd/sign.txt ||
    fail "sign-release without credentials"
  grep -q 'wrote SHA256SUMS' upd/sign.txt || fail "sign-release wrote no sums"
  grep -q 'skip:' upd/sign.txt || fail "sign-release hid its skips"
fi


# Language server: a scripted LSP session over stdio.
if command -v python3 >/dev/null 2>&1; then
  mkdir -p lsp/lib
  cat >lsp/lib/util.ow <<'EOF'
fn greet(name) {
  return "Hello " + name
}
EOF
  cat >lsp/app.ow <<'EOF'
import "lib/util.ow" as util
print util.greet("Ada")
let broken =
EOF
  OW_BIN="$OW" LSP_DIR="$PWD/lsp" python3 - <<'PYEOF' || fail "lsp session"
import json, os, subprocess, sys
ow = os.environ["OW_BIN"]
root = os.environ["LSP_DIR"]
uri = "file://" + root + "/app.ow"
text = open(root + "/app.ow").read()
proc = subprocess.Popen([ow, "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
def send(message):
    body = json.dumps(message).encode()
    proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    proc.stdin.flush()
def read():
    length = None
    while True:
        line = proc.stdout.readline().decode().strip()
        if not line:
            break
        if line.lower().startswith("content-length:"):
            length = int(line.split(":", 1)[1])
    return json.loads(proc.stdout.read(length))
send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
init = read()
caps = init["result"]["capabilities"]
assert caps["hoverProvider"] and caps["definitionProvider"], caps
assert "referencesProvider" not in caps and "renameProvider" not in caps
send({"jsonrpc": "2.0", "method": "initialized", "params": {}})
send({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
    "textDocument": {"uri": uri, "languageId": "openwork", "version": 1, "text": text}}})
note = read()
assert note["method"] == "textDocument/publishDiagnostics", note
diags = note["params"]["diagnostics"]
assert len(diags) == 1 and diags[0]["source"] == "ow", diags
send({"jsonrpc": "2.0", "id": 2, "method": "textDocument/definition", "params": {
    "textDocument": {"uri": uri}, "position": {"line": 1, "character": 12}}})
definition = read()["result"]
assert definition["uri"].endswith("/lib/util.ow"), definition
assert definition["range"]["start"] == {"line": 0, "character": 3}, definition
send({"jsonrpc": "2.0", "id": 3, "method": "textDocument/completion", "params": {
    "textDocument": {"uri": uri}, "position": {"line": 1, "character": 11}}})
items = read()["result"]
assert [item["label"] for item in items] == ["greet"], items
send({"jsonrpc": "2.0", "id": 4, "method": "shutdown"})
assert read()["result"] is None
send({"jsonrpc": "2.0", "method": "exit"})
assert proc.wait(timeout=10) == 0
PYEOF
fi

echo "All CLI checks passed."
