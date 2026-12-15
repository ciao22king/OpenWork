#!/usr/bin/env bash
# Install OpenWork on Termux (Android), adapting to the device.
set -eu

fail() {
  echo "Error: $*" >&2
  exit 1
}

usage() {
  cat >&2 <<'EOF'
Usage: termux-install.sh [--update] [--jobs N]
  --update   Rebuild after git pull --ff-only.
  --jobs N   Override build parallelism.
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
JOBS_OVERRIDE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --update) UPDATE=1; shift ;;
    --jobs)
      if [ $# -lt 2 ]; then usage; exit 2; fi
      JOBS_OVERRIDE="$2"; shift 2 ;;
    --jobs=*) JOBS_OVERRIDE="${1#--jobs=}"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage; exit 2 ;;
  esac
done

if command -v ow >/dev/null 2>&1 && [ "$UPDATE" = "0" ]; then
  echo "ow is already installed. Run with --update to rebuild."
  exit 0
fi

# Wake lock handling.
WAKE_LOCKED=0
if command -v termux-wake-lock >/dev/null 2>&1; then
  termux-wake-lock && WAKE_LOCKED=1
fi
unlock() {
  if [ "$WAKE_LOCKED" = "1" ] && command -v termux-wake-unlock >/dev/null 2>&1; then
    termux-wake-unlock
  fi
}
trap unlock EXIT HUP INT TERM

START=$(date +%s)

# Step 1: detect device profile.
echo "step 1 of 4: detect device profile"
ARCH=$(uname -m)
CPUS=$(nproc)
RAM_KB=$(awk '/^MemTotal:/ {print $2}' /proc/meminfo)
RAM_GB=$(awk -v kb="$RAM_KB" 'BEGIN{printf "%.1f", kb/1048576}')
FREE_HOME_KB=$(df -k "$HOME" | awk 'NR==2 {print $4}')
FREE_HOME_GB=$(awk -v kb="$FREE_HOME_KB" 'BEGIN{printf "%.1f", kb/1048576}')
FREE_PREFIX_KB=$(df -k "$PREFIX" | awk 'NR==2 {print $4}')
FREE_PREFIX_GB=$(awk -v kb="$FREE_PREFIX_KB" 'BEGIN{printf "%.1f", kb/1048576}')
echo "phone profile: $ARCH, $CPUS cores, ${RAM_GB} GB RAM, ${FREE_HOME_GB} GB free in \$HOME, ${FREE_PREFIX_GB} GB free in \$PREFIX"

# Fail early on low resources.
RAM_MB=$((RAM_KB / 1024))
if [ "$RAM_MB" -lt 1024 ]; then
  fail "Only ${RAM_MB} MB RAM available; need at least 1 GB. Close other apps or use a device with more RAM."
fi
FREE_HOME_MB=$((FREE_HOME_KB / 1024))
if [ "$FREE_HOME_MB" -lt 3072 ]; then
  fail "Only ${FREE_HOME_GB} GB free in \$HOME; need at least 3 GB. Free up space by removing unused packages (pkg clean) or large files."
fi

# Choose parallelism.
if [ -n "$JOBS_OVERRIDE" ]; then
  JOBS="$JOBS_OVERRIDE"
elif [ -n "${OW_JOBS:-}" ]; then
  JOBS="$OW_JOBS"
else
  if [ "$RAM_MB" -lt 2048 ]; then
    JOBS=1
  elif [ "$RAM_MB" -lt 4096 ]; then
    JOBS=2
  else
    JOBS=$CPUS
    if [ "$JOBS" -gt 4 ]; then JOBS=4; fi
  fi
fi

# Keep memory low and shrink the binary.
export CARGO_PROFILE_RELEASE_DEBUG=false
export CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

# Locate or clone source.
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
if [ -z "$ROOT" ] && [ -d "$HOME/OpenWork" ] && [ -f "$HOME/OpenWork/Cargo.toml" ]; then
  ROOT="$HOME/OpenWork"
fi
if [ -z "$ROOT" ]; then
  git clone https://github.com/ciao22king/OpenWork.git "$HOME/OpenWork"
  ROOT="$HOME/OpenWork"
fi

cd "$ROOT" || fail "could not enter $ROOT"

if [ "$UPDATE" = "1" ]; then
  git pull --ff-only
fi

# Step 2: install packages.
echo "step 2 of 4: install Rust, Go, clang and binutils — a few minutes"
pkg update
pkg upgrade -y
pkg install -y rust golang clang binutils git

# Install the std package that matches this device's architecture.
case "$ARCH" in
  aarch64) STD_PKG="rust-std-aarch64-linux-android" ;;
  armv7l|arm) STD_PKG="rust-std-armv7-linux-androideabi" ;;
  x86_64) STD_PKG="rust-std-x86-64-linux-android" ;;
  i686) STD_PKG="rust-std-i686-linux-android" ;;
  *) fail "Unsupported architecture: $ARCH" ;;
esac
pkg install -y "$STD_PKG"

# Verify rust and its std package agree, and that rlibs are present.
RUSTC_VER=$(rustc --version | awk '{print $2}')
STD_VER=$(dpkg-query -W -f='${Version}' "$STD_PKG" 2>/dev/null || echo "")
STD_VER_NUM=$(printf '%s' "$STD_VER" | cut -d- -f1)
RLIB_COUNT=$(find "$PREFIX/lib/rustlib" -path '*/lib/libstd-*.rlib' 2>/dev/null | wc -l | tr -d ' ')
if [ "$RUSTC_VER" != "$STD_VER_NUM" ]; then
  echo "Error: Rust compiler version ($RUSTC_VER) does not match $STD_PKG ($STD_VER)." >&2
  echo "Repair with: pkg upgrade -y && pkg install -y rust $STD_PKG" >&2
  exit 1
fi
if [ "$RLIB_COUNT" -lt 1 ]; then
  echo "Error: no libstd-*.rlib found under $PREFIX/lib/rustlib/*/lib." >&2
  echo "Repair with: pkg upgrade -y && pkg install -y rust $STD_PKG" >&2
  exit 1
fi
echo "Rust $RUSTC_VER and $STD_PKG $STD_VER match; $RLIB_COUNT rlib(s) present."

# Step 3: build.
echo "step 3 of 4: build OpenWork — may take a while"
cargo build --release -p openwork-runner -j "$JOBS"

# Step 4: install and verify.
echo "step 4 of 4: install and verify"
install -m 755 target/release/ow "$PREFIX/bin/ow"
ow --version

END=$(date +%s)
ELAPSED=$((END - START))
echo "Elapsed: ${ELAPSED}s"
echo "Keep the phone charging during the build."
