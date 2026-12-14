#!/usr/bin/env bash
# Build OpenWork and install the `ow` command for the current user.
# Local:  ./setup.sh
# Remote: curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/setup.sh | sh
# Set OW_PREFIX to change the install folder, OW_REF to pick a branch.
set -eu

fail() {
  echo "Error: $*" >&2
  exit 1
}

need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    fail "$1 is missing. $2"
  fi
}

TEMP=""
SAMPLE=""
cleanup() {
  if [ -n "$TEMP" ]; then
    rm -rf "$TEMP"
  fi
  if [ -n "$SAMPLE" ]; then
    rm -rf "$SAMPLE"
  fi
}
trap cleanup EXIT HUP INT TERM

# Find the source: next to this file, in the current folder, or download it.
ROOT=""
if [ -n "${0:-}" ] && [ -f "$0" ]; then
  CANDIDATE=$(cd "$(dirname "$0")" && pwd)
  if [ -f "$CANDIDATE/Cargo.toml" ] && [ -d "$CANDIDATE/runner" ] && [ -d "$CANDIDATE/go" ]; then
    ROOT=$CANDIDATE
  fi
fi
if [ -z "$ROOT" ] && [ -f Cargo.toml ] && [ -d runner ] && [ -d go ]; then
  ROOT=$(pwd)
fi
if [ -z "$ROOT" ]; then
  need curl "Install curl to download OpenWork."
  need tar "Install tar to unpack OpenWork."
  TEMP=$(mktemp -d "${TMPDIR:-/tmp}/openwork-setup.XXXXXX")
  REF=${OW_REF:-main}
  echo "Downloading OpenWork ($REF)..."
  curl -fsSL "https://codeload.github.com/ciao22king/OpenWork/tar.gz/refs/heads/$REF" | tar -xz -C "$TEMP" ||
    fail "could not download the source. Check the network and OW_REF."
  ROOT=$(find "$TEMP" -mindepth 1 -maxdepth 1 -type d | head -n 1)
  [ -n "$ROOT" ] || fail "the download did not contain the source."
fi
cd "$ROOT" || fail "could not enter $ROOT."
[ -f Cargo.toml ] || fail "Cargo.toml not found. Set OW_REF to a branch of ciao22king/OpenWork."

# rustup installs cargo here, but some shells do not load the profile yet.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  PATH="$HOME/.cargo/bin:$PATH"
fi

TERMUX=0
case "${PREFIX:-}" in
  *com.termux*) TERMUX=1 ;;
esac
if [ "$TERMUX" = "0" ] && [ -d /data/data/com.termux/files/usr ]; then
  TERMUX=1
fi

if [ "$TERMUX" = "1" ]; then
  if ! command -v cargo >/dev/null 2>&1 || ! command -v go >/dev/null 2>&1 || { ! command -v cc >/dev/null 2>&1 && ! command -v gcc >/dev/null 2>&1 && ! command -v clang >/dev/null 2>&1; }; then
    fail "pkg install rust golang clang binutils"
  fi
else
  need cargo "Install Rust from https://rustup.rs and open a new terminal."
  need go "Install Go 1.21 or newer from https://go.dev/dl/."
  if ! command -v cc >/dev/null 2>&1 && ! command -v gcc >/dev/null 2>&1 && ! command -v clang >/dev/null 2>&1; then
    fail "No C compiler found. Install GCC or Clang."
  fi
fi

echo "Rust:  $(rustc --version 2>/dev/null || echo unknown)"
echo "Go:    $(go version 2>/dev/null || echo unknown)"
echo

echo "Building the release runner..."
cargo build --release -p openwork-runner || fail "the build failed."

BINARY=target/release/ow
[ -f "$BINARY" ] || fail "the build did not create $BINARY."

echo "Testing the new binary..."
"$BINARY" --version || fail "the new binary does not run."
"$BINARY" check examples/hello.ow || fail "the new binary cannot check examples/hello.ow."
"$BINARY" run examples/hello.ow >/dev/null || fail "the new binary cannot run examples/hello.ow."

SAMPLE=$(mktemp -d "${TMPDIR:-/tmp}/openwork-sample.XXXXXX")
"$BINARY" compile ./sample -o "$SAMPLE/sample.ow" >/dev/null || fail "ow compile failed."
"$BINARY" verify "$SAMPLE/sample.ow" >/dev/null || fail "ow verify failed."
echo "The compiled sample matches its certificate."

PREFIX=${OW_PREFIX:-$HOME/.local}
BINDIR=$PREFIX/bin
mkdir -p "$BINDIR" || fail "could not create $BINDIR."
cp "$BINARY" "$BINDIR/ow" || fail "could not copy the binary to $BINDIR."
chmod +x "$BINDIR/ow"

echo
echo "Installed $BINDIR/ow"
case ":${PATH:-}:" in
  *":$BINDIR:"*) ;;
  *)
    echo "Add this folder to PATH, then open a new terminal:"
    echo "  export PATH=\"$BINDIR:\$PATH\""
    ;;
esac
