#!/bin/sh
# The oldest Rust version the project supports is written in Cargo.toml and in
# the documents. They must agree, and CI must build with that version.
# Usage: scripts/check-msrv.sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

declared=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' framework/Cargo.toml)
runner=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' runner/Cargo.toml)
[ -n "$declared" ] || fail "framework/Cargo.toml has no rust-version"
[ "$declared" = "$runner" ] ||
  fail "framework/Cargo.toml says $declared, runner/Cargo.toml says $runner"

grep -q "Rust $declared" README.md ||
  fail "README.md does not name Rust $declared as the oldest version"

if [ -n "${WORKFLOW_MSRV:-}" ]; then
  # Cargo writes `1.70`, a toolchain name is `1.70.0`: compare the same thing.
  wanted=${WORKFLOW_MSRV%.0}
  [ "$wanted" = "$declared" ] ||
    fail "the workflow builds with Rust $WORKFLOW_MSRV, the crates need $declared"
fi

echo "OK MSRV: Rust $declared in the crates and in the documents"
