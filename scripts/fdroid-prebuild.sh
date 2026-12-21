#!/usr/bin/env bash
# Prepare the Android project for the F-Droid flavor build.
#
# F-Droid runs Gradle directly, so this script builds the frontend, the ow
# CLI and translator libraries for all four ABIs, and the Tauri Gradle files
# before Gradle runs assembleFdroidRelease. The GitHub workflow
# .github/workflows/fdroid.yml runs the same script.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

export PATH="$HOME/.cargo/bin:$PATH"

log() { printf '\n==> %s\n' "$*"; }

find_ndk() {
  local candidate
  for candidate in \
    "${ANDROID_NDK_HOME:-}" \
    "${ANDROID_NDK_ROOT:-}" \
    "${ANDROID_NDK:-}" \
    "${NDK:-}"; do
    if [ -n "$candidate" ] && [ -d "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
  if [ -n "$sdk" ] && [ -d "$sdk/ndk" ]; then
    local latest=""
    for candidate in "$sdk"/ndk/*/; do
      if [ -d "$candidate" ]; then
        latest="${candidate%/}"
      fi
    done
    if [ -n "$latest" ]; then
      printf '%s\n' "$latest"
      return 0
    fi
  fi
  return 1
}

if ! NDK="$(find_ndk)"; then
  echo "error: Android NDK not found. Set ANDROID_NDK_HOME, ANDROID_NDK_ROOT or ANDROID_HOME." >&2
  exit 1
fi

case "$(uname -s)" in
  Darwin) HOST_TAG="darwin-x86_64" ;;
  MINGW*|MSYS*|CYGWIN*) HOST_TAG="windows-x86_64" ;;
  *) HOST_TAG="linux-x86_64" ;;
esac

TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/$HOST_TAG/bin"
if [ ! -d "$TOOLCHAIN" ]; then
  echo "error: NDK toolchain not found: $TOOLCHAIN" >&2
  exit 1
fi
log "Android NDK: $NDK"

if ! command -v cargo >/dev/null 2>&1; then
  log "Installing Rust stable with rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain stable
  export PATH="$HOME/.cargo/bin:$PATH"
fi

if command -v rustup >/dev/null 2>&1; then
  log "Installing the Android Rust targets"
  rustup target add \
    aarch64-linux-android \
    armv7-linux-androideabi \
    i686-linux-android \
    x86_64-linux-android
fi

if ! command -v go >/dev/null 2>&1; then
  echo "error: Go is required to build libow_translate.so." >&2
  exit 1
fi

log "Building the frontend"
(
  cd launcher
  npm ci
  npm run build
)

JNI_DIR="$REPO_ROOT/launcher/src-tauri/gen/android/app/src/main/jniLibs"
mkdir -p "$JNI_DIR"

log "Building the ow CLI and translator for Android"
export CARGO_PROFILE_RELEASE_STRIP=symbols
build_abi() {
  abi="$1"
  rust_target="$2"
  clang_prefix="$3"
  env_suffix="$4"
  goarch="$5"
  goarm="$6"
  cc="$TOOLCHAIN/${clang_prefix}24-clang"
  ar="$TOOLCHAIN/llvm-ar"
  env_upper="$(printf '%s' "$env_suffix" | tr '[:lower:]' '[:upper:]')"
  export "CC_${env_suffix}=$cc"
  export "CC_${env_upper}=$cc"
  export "AR_${env_suffix}=$ar"
  export "AR_${env_upper}=$ar"
  export CC="$cc"
  export AR="$ar"
  export "CARGO_TARGET_${env_upper}_LINKER=$cc"
  export GOOS=android
  export GOARCH="$goarch"
  export CGO_ENABLED=1
  unset GOARM
  if [ -n "$goarm" ]; then
    export GOARM="$goarm"
  fi
  CARGO_TARGET_DIR="$REPO_ROOT/target" \
    cargo build --release -p openwork-runner --target "$rust_target"
  mkdir -p "$JNI_DIR/$abi"
  cp "$REPO_ROOT/target/$rust_target/release/ow" "$JNI_DIR/$abi/libow.so"
  (
    cd go
    go build -trimpath -ldflags "-s -w" \
      -o "$JNI_DIR/$abi/libow_translate.so" ./cmd/ow-translate
  )
}

build_abi arm64-v8a aarch64-linux-android aarch64-linux-android aarch64_linux_android arm64 ""
build_abi armeabi-v7a armv7-linux-androideabi armv7a-linux-androideabi armv7_linux_androideabi arm 7
build_abi x86_64 x86_64-linux-android x86_64-linux-android x86_64_linux_android amd64 ""
build_abi x86 i686-linux-android i686-linux-android i686_linux_android 386 ""

ANDROID_DIR="$REPO_ROOT/launcher/src-tauri/gen/android"

log "Generating the Tauri Android files"
mkdir -p "$ANDROID_DIR/app/src/main/assets"
mkdir -p "$ANDROID_DIR/app/src/main/java/dev/openwork/launcher/generated"
node -e '
const fs = require("fs");
const config = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
config.plugins = config.plugins || {};
fs.writeFileSync(process.argv[2], JSON.stringify(config));
' \
  "$REPO_ROOT/launcher/src-tauri/tauri.conf.json" \
  "$ANDROID_DIR/app/src/main/assets/tauri.conf.json"

# tauri-build writes tauri.settings.gradle and app/tauri.build.gradle.kts
# during the first Android build of the library. Gradle needs both files
# before it configures the project, so build the aarch64 library once here.
cc="$TOOLCHAIN/aarch64-linux-android24-clang"
ar="$TOOLCHAIN/llvm-ar"
(
  cd launcher/src-tauri
  CC_aarch64_linux_android="$cc" \
  CC_AARCH64_LINUX_ANDROID="$cc" \
  AR_aarch64_linux_android="$ar" \
  AR_AARCH64_LINUX_ANDROID="$ar" \
  CC="$cc" \
  AR="$ar" \
  CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$cc" \
  WRY_ANDROID_PACKAGE="dev.openwork.launcher" \
  WRY_ANDROID_LIBRARY="openwork_launcher_lib" \
  WRY_ANDROID_KOTLIN_FILES_OUT_DIR="$ANDROID_DIR/app/src/main/java/dev/openwork/launcher/generated" \
  TAURI_ANDROID_PROJECT_PATH="$ANDROID_DIR" \
  TAURI_ANDROID_PACKAGE_UNESCAPED="dev.openwork.launcher" \
    cargo build --lib --release --features custom-protocol \
      --target aarch64-linux-android
)

if [ ! -f "$ANDROID_DIR/tauri.settings.gradle" ] || \
   [ ! -f "$ANDROID_DIR/app/tauri.build.gradle.kts" ]; then
  echo "error: Tauri did not generate the Gradle files." >&2
  exit 1
fi

log "F-Droid prebuild finished"
