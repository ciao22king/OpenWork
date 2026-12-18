#!/usr/bin/env bash
# Install the prebuilt OpenWork CLI on Termux (Android).
set -eu

fail() {
  echo "Error: $*" >&2
  exit 1
}

usage() {
  cat >&2 <<'EOF'
Usage: termux-install.sh [--update] [--jobs N]
  --update   Download the latest binary again.
  --jobs N   Accepted for compatibility; no build runs.
EOF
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

UPDATE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --update) UPDATE=1; shift ;;
    --jobs)
      if [ $# -lt 2 ]; then usage; exit 2; fi
      shift 2 ;;
    --jobs=*) shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage; exit 2 ;;
  esac
done

ARCH=$(uname -m)
case "$ARCH" in
  aarch64) ASSET="ow-android-aarch64" ;;
  *) fail "No prebuilt OpenWork CLI is available for $ARCH." ;;
esac

BIN="${PREFIX:-/data/data/com.termux/files/usr}/bin"
TARGET="$BIN/ow"
if [ "$UPDATE" = "0" ] && [ -x "$TARGET" ] && "$TARGET" --version >/dev/null 2>&1; then
  echo "ow is already installed at $TARGET. Run with --update to download it again."
  "$TARGET" --version
  exit 0
fi

URL="${OW_RELEASE_URL:-https://github.com/ciao22king/OpenWork/releases/latest/download}/$ASSET"
TEMP=$(mktemp "${TMPDIR:-${PREFIX:-/data/data/com.termux/files/usr}/tmp}/openwork-ow.XXXXXX")
cleanup() {
  rm -f "$TEMP"
}
trap cleanup EXIT HUP INT TERM

echo "Downloading $ASSET..."
if command -v curl >/dev/null 2>&1; then
  curl -fL --retry 3 -o "$TEMP" "$URL" || fail "download failed: $URL"
elif command -v wget >/dev/null 2>&1; then
  wget -O "$TEMP" "$URL" || fail "download failed: $URL"
else
  fail "curl or wget is required. Run: pkg install curl"
fi
chmod 755 "$TEMP"
"$TEMP" --version || fail "the downloaded binary does not run."
mkdir -p "$BIN"
mv "$TEMP" "$TARGET"
chmod 755 "$TARGET"
echo "Installed $TARGET"
"$TARGET" --version
