#!/usr/bin/env bash
set -eu
if [ "$#" -gt 0 ]; then
  python3 - "$1" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    data = f.read()
try:
    obj = json.loads(data)
    print(json.dumps(obj, indent=2))
except json.JSONDecodeError as exc:
    print(f"json: invalid JSON: {exc}", file=sys.stderr)
    sys.exit(1)
PY
else
  data=$(cat)
  python3 - "$data" <<'PY'
import json, sys
try:
    obj = json.loads(sys.argv[1])
    print(json.dumps(obj, indent=2))
except json.JSONDecodeError as exc:
    print(f"json: invalid JSON: {exc}", file=sys.stderr)
    sys.exit(1)
PY
fi
