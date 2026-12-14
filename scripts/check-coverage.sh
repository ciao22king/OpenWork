#!/bin/sh
# Fail when a measured coverage is under the minimum.
# Usage: scripts/check-coverage.sh <label> <measured-percent> <minimum-percent>
set -eu

label=${1:-}
measured=${2:-}
minimum=${3:-}
if [ -z "$label" ] || [ -z "$measured" ] || [ -z "$minimum" ]; then
  echo "usage: scripts/check-coverage.sh <label> <measured-percent> <minimum-percent>" >&2
  exit 2
fi

awk -v label="$label" -v min="$minimum" -v got="$measured" '
BEGIN {
  if (got !~ /^[0-9]+([.][0-9]+)?$/) {
    printf "%s coverage is not a number: [%s]\n", label, got
    exit 1
  }
  if (got + 0 < min + 0) {
    printf "%s coverage is %.2f%%, under the minimum of %.2f%%\n", label, got, min
    exit 1
  }
  printf "%s coverage is %.2f%% (minimum %.2f%%)\n", label, got, min
}'
