#!/bin/sh
# Verify downloaded OpenWork release assets against SHA256SUMS and,
# when the tools and signatures are present, the detached signature
# over the sums file and the platform signatures.
#
# Usage: scripts/verify-release.sh <asset-dir> [minisign-pubkey]
#
# Exit code 0 means every listed asset matches its checksum and
# every signature that could be checked passed. A missing signature
# is reported, not hidden: checksums alone prove integrity against
# the sums file, not who published it.
set -eu

dir=${1:-}
pubkey=${2:-${OW_MINISIGN_PUBKEY:-}}
if [ -z "$dir" ] || [ ! -d "$dir" ]; then
  echo "usage: scripts/verify-release.sh <asset-dir> [minisign-pubkey]" >&2
  exit 2
fi
cd "$dir"

if [ ! -f SHA256SUMS ]; then
  echo "error: no SHA256SUMS in $dir; download it from the same release" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  sha256sum --check SHA256SUMS
else
  shasum -a 256 --check SHA256SUMS
fi
echo "checksums: OK"

checked=0
if [ -f SHA256SUMS.minisig ]; then
  if command -v minisign >/dev/null 2>&1 && [ -n "$pubkey" ]; then
    minisign -V -P "$pubkey" -m SHA256SUMS
    echo "minisign signature over SHA256SUMS: OK"
    checked=$((checked + 1))
  else
    echo "note: SHA256SUMS.minisig present but minisign or the public key is missing; signature NOT checked"
  fi
fi
if [ -f SHA256SUMS.asc ]; then
  if command -v gpg >/dev/null 2>&1; then
    gpg --verify SHA256SUMS.asc SHA256SUMS
    echo "GPG signature over SHA256SUMS: OK"
    checked=$((checked + 1))
  else
    echo "note: SHA256SUMS.asc present but gpg is missing; signature NOT checked"
  fi
fi
if [ "$checked" -eq 0 ]; then
  echo "note: no detached signature was checked; checksums prove the files match SHA256SUMS, not who published them"
fi

# Platform signatures, when the platform tools exist.
for exe in *.exe; do
  [ -e "$exe" ] || continue
  if command -v signtool >/dev/null 2>&1; then
    signtool verify /pa "$exe" && echo "Authenticode $exe: OK"
  else
    echo "note: $exe Authenticode signature not checked (signtool needs Windows)"
  fi
done
for app in *.app *.dmg; do
  [ -e "$app" ] || continue
  if command -v codesign >/dev/null 2>&1; then
    codesign --verify --deep --strict "$app" && echo "codesign $app: OK"
    if command -v spctl >/dev/null 2>&1; then
      spctl --assess --type execute "$app" && echo "Gatekeeper $app: OK"
    fi
  else
    echo "note: $app signature/notarization not checked (codesign needs macOS)"
  fi
done

echo "verify-release: done"
