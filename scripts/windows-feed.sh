#!/bin/bash
# Writes the update feed agterm for Windows reads (windows/src/update/feed.rs): the release as a
# JSON string, and that string's EdDSA signature by the Sparkle key.
# Usage: scripts/windows-feed.sh <version> <zip> <download url> <private key file> <output.json>
# Release notes come from stdin.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# = 5 ] || { sed -n 2,5p "$0" >&2; exit 1; }
NOTES="$(cat)"
export NOTES
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
python3 - "$1" "$2" "$3" > "$work/release.txt" <<'PY'
import hashlib, json, os, sys
version, path, url = sys.argv[1:]
data = open(path, "rb").read()
print(json.dumps({"version": version, "url": url, "size": len(data), "sha256": hashlib.sha256(data).hexdigest(),
                  "notes": os.environ["NOTES"].strip()}, ensure_ascii=False), end="")
PY
signature="$(.build/artifacts/sparkle/Sparkle/bin/sign_update -p --ed-key-file "$4" "$work/release.txt")"
python3 - "$work/release.txt" "$signature" > "$5" <<'PY'
import json, sys
print(json.dumps({"release": open(sys.argv[1], encoding="utf-8", newline="").read(), "signature": sys.argv[2]}, indent=2))
PY
