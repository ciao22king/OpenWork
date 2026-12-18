#!/usr/bin/env bash
# Check the prebuilt Termux installer without a phone or a network.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/openwork-termux-test.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

bin="$work/bin"
release="$work/release"
prefix="$work/com.termux/files/usr"
mkdir -p "$bin" "$release" "$prefix/bin" "$prefix/tmp"
cat > "$bin/uname" <<'SCRIPT'
#!/bin/sh
case "$1" in
  -m) printf '%s\n' "${FAKE_ARCH:-aarch64}" ;;
  *) printf '%s\n' Linux ;;
esac
SCRIPT
chmod +x "$bin/uname"

write_release() {
  marker="$1"
  arch="${2:-aarch64}"
  cat > "$release/ow-android-$arch" <<SCRIPT
#!/bin/sh
case "\$1" in
  --version) echo "ow 0.0.2 ($marker)" ;;
  *) exit 0 ;;
esac
SCRIPT
  chmod +x "$release/ow-android-$arch"
}

run_installer() {
  env -i PATH="$bin:/usr/bin:/bin" \
    PREFIX="$prefix" \
    TMPDIR="$prefix/tmp" \
    OW_RELEASE_URL="file://$release" \
    FAKE_ARCH="${FAKE_ARCH:-aarch64}" \
    bash "$root/scripts/termux-install.sh" "$@"
}

write_release fresh
run_installer >/dev/null
"$prefix/bin/ow" --version | grep -q 'fresh'

# A broken existing binary must be replaced even without --update.
printf '#!/bin/sh\nexit 1\n' > "$prefix/bin/ow"
chmod +x "$prefix/bin/ow"
write_release repaired
run_installer >/dev/null
"$prefix/bin/ow" --version | grep -q 'repaired'

# A working binary stays until --update asks for a new download.
write_release newer
run_installer >/dev/null
"$prefix/bin/ow" --version | grep -q 'repaired'
run_installer --update >/dev/null
"$prefix/bin/ow" --version | grep -q 'newer'

# A non-arm64 phone gets a clear error and no install.
write_release bad x86_64
if FAKE_ARCH=x86_64 run_installer --update >"$work/err.log" 2>&1; then
  echo "FAIL: unsupported architecture was accepted" >&2
  exit 1
fi
grep -q 'No prebuilt OpenWork CLI' "$work/err.log"

echo "termux-install.sh tests passed"
