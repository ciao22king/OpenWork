#!/bin/bash
cd "$(dirname "$0")"
if [ ! -f sample.ow ]; then
  echo "sample.ow not found"
  exit 1
fi
./ow run sample.ow
