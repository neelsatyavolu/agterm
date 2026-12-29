#!/bin/bash
# Chat in agterm Remote with real agents: scripts/phone-chat-check.sh agy,opencode [folder] [seconds]
# Opens each agent in a debug build's tab the way the phone does, sends it one message and prints
# whether its answer came back as Chat rows. Uses the agents' accounts and a little of their usage;
# give a folder they already trust (default: this repo). Needs agmux beside this repo, for `ws`.
set -euo pipefail
cd "$(dirname "$0")/.."
agents="$1" folder="${2:-$PWD}" seconds="${3:-70}"
out="$(mktemp -d)"
export RELAY_DIR="${RELAY_DIR:-$(cd ../agmux/remote-relay && pwd)}"
AGTERM_SELFTEST="$out" AGTERM_PHONE_CHECK=1 AGTERM_RELAY_URL=ws://127.0.0.1:8797/ws \
  .build/debug/AgTerm -remoteEnabled YES > "$out/app.log" 2>&1 &
app=$!
status=0
node scripts/phone-chat-check.mjs "$agents" "$folder" "$seconds" || status=$?
wait "$app" || true
grep "selftest:" "$out/app.log" || true
exit "$status"
