#!/bin/sh
cd "$(dirname "$0")" || exit 1
if [ ! -f sample.ow ]; then
  echo "sample.ow not found"
  exit 1
fi
./ow run sample.ow
