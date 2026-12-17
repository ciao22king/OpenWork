#!/usr/bin/env bash
# Install the `ow` command for the current user.
# Local:  ./setup.sh
# Remote: curl -fsSL https://raw.githubusercontent.com/ciao22king/OpenWork/main/setup.sh | sh
# Set OW_PREFIX to change the install folder, OW_REF to pick a branch or tag,
# and OW_RELEASE_URL to override the release download base URL.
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
BINTEMP=""
BINSAMPLE=""
cleanup() {
  if [ -n "$TEMP" ]; then
    rm -rf "$TEMP"
  fi
  if [ -n "$SAMPLE" ]; then
    rm -rf "$SAMPLE"
  fi
  if [ -n "$BINTEMP" ]; then
    rm -rf "$BINTEMP"
  fi
  if [ -n "$BINSAMPLE" ]; then
    rm -rf "$BINSAMPLE"
  fi
}
trap cleanup EXIT HUP INT TERM

PREFIX=${OW_PREFIX:-$HOME/.local}
BINDIR=$PREFIX/bin

detect_asset() {
  arch=$(uname -m)
  case "${PREFIX:-}" in
    *com.termux*)
      case "$arch" in
        aarch64) echo "ow-android-aarch64" ;;
        *) echo "" ;;
      esac
      return 0
      ;;
  esac
  case "$(uname -s)" in
    Linux)
      case "$arch" in
        x86_64|amd64) echo "ow-linux-x64" ;;
        *) echo "" ;;
      esac
      ;;
    Darwin)
      case "$arch" in
        arm64|aarch64) echo "ow-macos-arm64" ;;
        x86_64) echo "ow-macos-x64" ;;
        *) echo "" ;;
      esac
      ;;
    *) echo "" ;;
  esac
}

print_path_hint() {
  case ":${PATH:-}:" in
    *":$BINDIR:"*) ;;
    *)
      echo "Add this folder to PATH, then open a new terminal:"
      echo "  export PATH=\"$BINDIR:\$PATH\""
      ;;
  esac
}

install_binary() {
  asset=$(detect_asset)
  if [ -z "$asset" ] || ! command -v curl >/dev/null 2>&1; then
    return 1
  fi
  url="${OW_RELEASE_URL:-https://github.com/ciao22king/OpenWork/releases/latest/download}/$asset"
  BINTEMP=$(mktemp -d "${TMPDIR:-/tmp}/openwork-setup.XXXXXX")
  BINSAMPLE=$(mktemp -d "${TMPDIR:-/tmp}/openwork-sample.XXXXXX")
  echo "Downloading $asset..."
  if ! curl -fsSL --retry 3 -o "$BINTEMP/ow" "$url"; then
    echo "Prebuilt download is not available; building from source."
    return 1
  fi
  chmod +x "$BINTEMP/ow"
  if ! "$BINTEMP/ow" --version; then
    echo "Prebuilt binary does not run; building from source."
    return 1
  fi
  printf 'print "OpenWork is ready."\n' > "$BINSAMPLE/hello.ow"
  if ! "$BINTEMP/ow" check "$BINSAMPLE/hello.ow" >/dev/null || ! "$BINTEMP/ow" run "$BINSAMPLE/hello.ow" >/dev/null; then
    echo "Prebuilt binary failed the smoke test; building from source."
    return 1
  fi
  mkdir -p "$BINDIR" || fail "could not create $BINDIR."
  cp "$BINTEMP/ow" "$BINDIR/ow" || fail "could not copy the binary to $BINDIR."
  chmod +x "$BINDIR/ow"
  echo
  echo "Installed $BINDIR/ow"
  print_path_hint
  return 0
}

if install_binary; then
  exit 0
fi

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
  curl -fsSL "https://codeload.github.com/ciao22king/OpenWork/tar.gz/$REF" | tar -xz -C "$TEMP" ||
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

mkdir -p "$BINDIR" || fail "could not create $BINDIR."
cp "$BINARY" "$BINDIR/ow" || fail "could not copy the binary to $BINDIR."
chmod +x "$BINDIR/ow"

echo
echo "Installed $BINDIR/ow"
print_path_hint
