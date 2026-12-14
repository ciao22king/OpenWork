#!/usr/bin/env bash
# Install OpenWork on Termux (Android).
set -eu

fail() {
  echo "Error: $*" >&2
  exit 1
}

# Refuse to run outside Termux.
TERMUX=0
case "${PREFIX:-}" in
  *com.termux*) TERMUX=1 ;;
esac
if [ "$TERMUX" = "0" ] && [ -d /data/data/com.termux/files/usr ]; then
  TERMUX=1
fi
if [ "$TERMUX" = "0" ]; then
  fail "This script only runs inside Termux."
fi

pkg update
pkg install -y rust golang clang binutils git

# Use local source if available, otherwise clone.
ROOT=""
if [ -n "${0:-}" ] && [ -f "$0" ]; then
  CANDIDATE=$(cd "$(dirname "$0")/.." && pwd)
  if [ -f "$CANDIDATE/Cargo.toml" ] && [ -d "$CANDIDATE/runner" ]; then
    ROOT=$CANDIDATE
  fi
fi
if [ -z "$ROOT" ] && [ -f Cargo.toml ] && [ -d runner ]; then
  ROOT=$(pwd)
fi
if [ -z "$ROOT" ]; then
  TMP=$(mktemp -d "${TMPDIR:-/tmp}/openwork-termux.XXXXXX")
  git clone https://github.com/ciao22king/OpenWork.git "$TMP/OpenWork"
  ROOT="$TMP/OpenWork"
fi

cd "$ROOT"
cargo build --release -p openwork-runner
install -m 755 target/release/ow "$PREFIX/bin/ow"
ow --version
