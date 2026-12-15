#!/usr/bin/env bash
set -eu
if [ "$#" -gt 0 ]; then
  input="$1"
else
  input="/dev/stdin"
fi
python3 - "$input" <<'PY'
import json, sys
path = sys.argv[1]
try:
    if path == "/dev/stdin":
        data = sys.stdin.read()
    else:
        with open(path) as f:
            data = f.read()
    obj = json.loads(data)
    print(json.dumps(obj, indent=2))
except (OSError, json.JSONDecodeError) as exc:
    print(f"json: invalid JSON: {exc}", file=sys.stderr)
    sys.exit(1)
PY
