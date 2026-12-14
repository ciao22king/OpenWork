#!/bin/sh
# Print how long `ow run` takes with a cold cache and with a warm cache.
#
# Usage: sh scripts/bench.sh [path/to/ow] [language] [runs]
# The numbers come from `ow run --time`, so they include the whole call: the
# file read, the cache check, the build when the cache is cold, and the app.
set -eu

ow=${1:-target/release/ow}
language=${2:-python}
runs=${3:-5}

if [ ! -x "$ow" ]; then
  echo "no ow binary at $ow: build it with 'cargo build --release' or pass the path" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cache_root="${TMPDIR:-/tmp}/openwork/$(printf '%s' "${USER:-${USERNAME:-user}}" | tr -c 'a-zA-Z0-9_-' '_')"

"$ow" new "$work/bench" --lang "$language" >/dev/null
"$ow" compile "$work/bench" >/dev/null
wrapper="$work/bench.ow"

elapsed() {
  # `--time` prints `elapsed: N ms` on standard error and the app output on
  # standard output, which is dropped here.
  "$ow" run --time "$wrapper" 2>&1 >/dev/null | sed -n 's/^elapsed: \([0-9][0-9]*\) ms$/\1/p'
}

echo "ow: $ow"
echo "language: $language"
echo "runs: $runs"

cold=""
i=1
while [ "$i" -le "$runs" ]; do
  rm -rf "$cache_root"
  ms=$(elapsed)
  echo "cold $i: ${ms} ms"
  cold="$cold $ms"
  i=$((i + 1))
done

# One warm run to fill the cache, then the measured ones.
elapsed >/dev/null
warm=""
i=1
while [ "$i" -le "$runs" ]; do
  ms=$(elapsed)
  echo "warm $i: ${ms} ms"
  warm="$warm $ms"
  i=$((i + 1))
done

summary() {
  printf '%s\n' $2 | sort -n | awk -v label="$1" '
    { value[NR] = $1; sum += $1 }
    END {
      if (NR == 0) { printf "%s: no numbers\n", label; exit }
      middle = int((NR + 1) / 2)
      printf "%s: min %d ms, median %d ms, mean %.1f ms over %d runs\n",
        label, value[1], value[middle], sum / NR, NR
    }'
}

summary cold "$cold"
summary warm "$warm"
