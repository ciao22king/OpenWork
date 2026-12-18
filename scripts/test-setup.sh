#!/usr/bin/env bash
# Check the asset that setup.sh chooses on each platform without a network.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/openwork-setup-test.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

bin="$work/bin"
release="$work/release"
mkdir -p "$bin" "$release"
cat > "$bin/uname" <<'SCRIPT'
#!/bin/sh
case "$1" in
  -m) printf '%s\n' "${FAKE_ARCH:-x86_64}" ;;
  -s) printf '%s\n' "${FAKE_OS:-Linux}" ;;
  *) printf '%s\n' "${FAKE_OS:-Linux}" ;;
esac
SCRIPT
chmod +x "$bin/uname"

for asset in ow-linux-x64 ow-macos-arm64 ow-macos-x64 ow-android-aarch64; do
  cat > "$release/$asset" <<SCRIPT
#!/bin/sh
case "\$1" in
  --version) echo "ow 0.0.2 (build 1)" ;;
  check|run) exit 0 ;;
  *) exit 0 ;;
esac
SCRIPT
  chmod +x "$release/$asset"
done

run_setup() {
  label="$1"; shift
  log="$work/$label.log"
  if ! env -i PATH="$bin:/usr/bin:/bin" \
      OW_RELEASE_URL="file://$release" \
      TMPDIR="$work" \
      "$@" bash "$root/setup.sh" >"$log" 2>&1; then
    cat "$log" >&2
    echo "FAIL: setup.sh failed for $label" >&2
    exit 1
  fi
}

# Termux sets HOME inside com.termux, even when OW_PREFIX is not set.
run_setup termux \
  HOME="$work/com.termux/files/home" \
  FAKE_OS=Linux FAKE_ARCH=aarch64
grep -q 'Downloading ow-android-aarch64...' "$work/termux.log"
test -x "$work/com.termux/files/home/.local/bin/ow"

run_setup linux \
  HOME="$work/linux-home" \
  OW_PREFIX="$work/linux-prefix" \
  FAKE_OS=Linux FAKE_ARCH=x86_64
grep -q 'Downloading ow-linux-x64...' "$work/linux.log"
test -x "$work/linux-prefix/bin/ow"

run_setup macos-arm \
  HOME="$work/mac-home" \
  OW_PREFIX="$work/mac-prefix" \
  FAKE_OS=Darwin FAKE_ARCH=arm64
grep -q 'Downloading ow-macos-arm64...' "$work/macos-arm.log"
test -x "$work/mac-prefix/bin/ow"

echo "setup.sh asset tests passed"
