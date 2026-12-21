#!/bin/sh
# Sign OpenWork release assets with whatever credentials the
# maintainer has configured. Everything is optional and degrades
# with a clear message: without certificates this script only
# writes SHA256SUMS (and says so). Secrets come from the
# environment or the OS keychain, never from this repository.
#
# Usage: scripts/sign-release.sh <asset-dir>
#
# Environment:
#   OW_SIGN_WINDOWS_CERT   path to an Authenticode .pfx (or set
#                          OW_SIGN_WINDOWS_THUMBPRINT for a cert in
#                          the Windows store); password in
#                          OW_SIGN_WINDOWS_PASSWORD
#   OW_SIGN_MACOS_IDENTITY "Developer ID Application: Name (TEAMID)"
#   OW_NOTARY_PROFILE      notarytool keychain profile name
#                          (xcrun notarytool store-credentials)
#   OW_SIGN_MINIKEY        minisign secret key file (Linux assets)
#   OW_SIGN_GPG_KEY        GPG key id for detached signatures
#
# See docs/release.md for what each platform needs and costs.
set -eu

dir=${1:-}
if [ -z "$dir" ] || [ ! -d "$dir" ]; then
  echo "usage: scripts/sign-release.sh <asset-dir>" >&2
  exit 2
fi
cd "$dir"

signed=0
skipped=0
note_skip() {
  echo "skip: $1"
  skipped=$((skipped + 1))
}

# --- Windows Authenticode (signtool, timestamped) -------------------
for exe in *.exe; do
  [ -e "$exe" ] || continue
  if ! command -v signtool >/dev/null 2>&1; then
    note_skip "$exe: signtool not found (Windows SDK); not signed"
    continue
  fi
  if [ -n "${OW_SIGN_WINDOWS_CERT:-}" ]; then
    signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 \
      /f "$OW_SIGN_WINDOWS_CERT" /p "${OW_SIGN_WINDOWS_PASSWORD:-}" "$exe"
    signed=$((signed + 1))
  elif [ -n "${OW_SIGN_WINDOWS_THUMBPRINT:-}" ]; then
    signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 \
      /sha1 "$OW_SIGN_WINDOWS_THUMBPRINT" "$exe"
    signed=$((signed + 1))
  else
    note_skip "$exe: no Authenticode certificate configured (OW_SIGN_WINDOWS_CERT or OW_SIGN_WINDOWS_THUMBPRINT); SmartScreen will warn. See docs/release.md"
  fi
done

# --- macOS codesign + notarization ----------------------------------
for app in *.app *.dmg; do
  [ -e "$app" ] || continue
  if ! command -v codesign >/dev/null 2>&1; then
    note_skip "$app: codesign not found (run on macOS); not signed"
    continue
  fi
  if [ -z "${OW_SIGN_MACOS_IDENTITY:-}" ]; then
    note_skip "$app: no Developer ID identity configured (OW_SIGN_MACOS_IDENTITY); Gatekeeper will block. See docs/release.md"
    continue
  fi
  codesign --force --options runtime --timestamp \
    --sign "$OW_SIGN_MACOS_IDENTITY" "$app"
  signed=$((signed + 1))
  if [ -n "${OW_NOTARY_PROFILE:-}" ] && command -v xcrun >/dev/null 2>&1; then
    xcrun notarytool submit "$app" --keychain-profile "$OW_NOTARY_PROFILE" --wait
    xcrun stapler staple "$app" || echo "note: stapling $app failed (DMGs staple, bare apps do not)"
  else
    note_skip "$app: signed but not notarized (set OW_NOTARY_PROFILE); Gatekeeper may still block"
  fi
done

# --- Checksums, then detached signatures over them ------------------
# Hash every regular file except the sums and signature files
# themselves. Sorted, so the file is reproducible.
rm -f SHA256SUMS
for file in *; do
  [ -f "$file" ] || continue
  case "$file" in
    SHA256SUMS|SHA256SUMS.minisig|SHA256SUMS.asc|*.minisig|*.asc) continue ;;
  esac
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file"
  else
    shasum -a 256 "$file"
  fi
done | sort -k 2 > SHA256SUMS
echo "wrote SHA256SUMS ($(wc -l < SHA256SUMS | tr -d ' ') assets)"

if [ -n "${OW_SIGN_MINIKEY:-}" ] && command -v minisign >/dev/null 2>&1; then
  minisign -S -s "$OW_SIGN_MINIKEY" -m SHA256SUMS
  signed=$((signed + 1))
elif [ -n "${OW_SIGN_MINIKEY:-}" ]; then
  note_skip "SHA256SUMS: minisign not found; sums are unsigned"
else
  note_skip "SHA256SUMS: no minisign key configured (OW_SIGN_MINIKEY); sums are unsigned"
fi

if [ -n "${OW_SIGN_GPG_KEY:-}" ] && command -v gpg >/dev/null 2>&1; then
  gpg --batch --yes --armor --detach-sign --local-user "$OW_SIGN_GPG_KEY" SHA256SUMS
  signed=$((signed + 1))
elif [ -n "${OW_SIGN_GPG_KEY:-}" ]; then
  note_skip "SHA256SUMS: gpg not found; no detached signature"
fi

echo "sign-release: $signed signature(s) applied, $skipped skipped (see above)"
echo "Upload SHA256SUMS (and its .minisig/.asc when present) with the release assets."
