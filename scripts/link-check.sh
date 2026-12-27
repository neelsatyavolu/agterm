#!/bin/bash
# Connects computers signed in to one account by clicking Allow, end to end on one Mac: a local
# Teams server with throwaway sign-ins, a second copy of the debug app as another Mac, and agterm
# for Windows' development build as the PC. Mac → Mac, Mac → PC, then PC → Mac. Usage:
#   scripts/link-check.sh <output folder>     (after swift build, and npm install in teams/)
set -euo pipefail
cd "$(dirname "$0")/.."
out=$1
mkdir -p "$out"
rm -f "$out"/{stop,window-socket}
app=$PWD/.build/debug/AgTerm
state=$(mktemp -d /tmp/aglink.XXXX)
web=8798
export AGTERM_TEAMS_URL=http://localhost:$web
(cd windows && cargo build --bins 2>&1 | tail -1)
pids=()
trap 'touch "$out/stop"; sleep 1; kill ${pids[@]+"${pids[@]}"} 2>/dev/null; pkill -f "$PWD/windows/target/debug/agterm" 2>/dev/null; rm -rf "$state"' EXIT

(cd teams && npx wrangler d1 execute agmux-teams --local --persist-to "$state/d1" --file=./schema.sql > "$out/server.log" 2>&1)
(cd teams && exec npx wrangler dev --port $web --persist-to "$state/d1" --var DEV_AUTH:true --var APP_ORIGIN:$AGTERM_TEAMS_URL >> "$out/server.log" 2>&1) &
pids+=($!)
until curl -s -o /dev/null "$AGTERM_TEAMS_URL/api/dev/status"; do sleep 0.3; done

# post <path> <json> <field>
post() {
    curl -s -o "$state/reply" -X POST -H 'content-type: application/json' -H "origin: $AGTERM_TEAMS_URL" -d "$2" "$AGTERM_TEAMS_URL$1"
    python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["data"].get(sys.argv[2]))' "$state/reply" "$3"
}
# A device token for a computer of that name, as the browser sign-in gives one.
sign_in() {
    local code
    code=$(post /api/auth/device/start "{\"deviceId\":\"$1\",\"label\":\"agterm on $1\"}" code)
    post /api/dev/login "{\"name\":\"You\",\"linkCode\":\"$code\"}" linked > /dev/null
    post /api/auth/device/claim "{\"code\":\"$code\"}" token
}
here=$(sign_in check-here) mac=$(sign_in check-mac) pc=$(sign_in check-pc)

secret() { openssl rand -base64 32 | tr '+/' '-_' | tr -d '='; }
# The other Mac and its worker.
key=$(secret) port=47995
json="{\"host\":\"127.0.0.1\",\"name\":\"check-mac\",\"port\":$port,\"secret\":\"$key\"}"
AGTERM_TEAMS_TOKEN=$mac AGTERM_LINK_CODE="agterm-mac:$(printf %s "$json" | base64 | tr '+/' '-_' | tr -d '=\n')" \
    AGTERM_SHARE_HOST=1 AGTERM_SELFTEST=$out AGTERM_STATE_DIR=$state/mac "$app" > "$out/mac.log" 2>&1 &
pids+=($!)
until [ -s "$out/window-socket" ]; do sleep 0.2; done
AGTERM_MAC_SECRET=$key "$app" --sessions-helper --socket "/tmp/agterm-$(id -u)/link-check.sock" --build check \
    --mac-listen $port --mac-name check-mac --window "$(cat "$out/window-socket")" 2> "$out/worker.log" &
pids+=($!)
# The PC: its worker, and the test that answers and asks for it.
mkdir -p "$state/pc"
echo "{\"secret\":\"$(secret)\",\"port\":47994}" > "$state/pc/worker.json"
export AGTERM_WORKER_DIR=$state/pc
AGTERM_STATE_DIR=$state/pc windows/target/debug/agterm --worker 2> "$out/pc-worker.log" &
pids+=($!)
(cd windows && AGTERM_STATE_DIR=$state/pc AGTERM_TEAMS_TOKEN=$pc exec cargo test -q --lib links_with_a_mac -- --ignored --nocapture > "$out/pc.log" 2>&1) &
test=$!
unset AGTERM_WORKER_DIR

AGTERM_TEAMS_TOKEN=$here AGTERM_LINK_CHECK=check-mac,check-pc AGTERM_SELFTEST=$out AGTERM_STATE_DIR=$state/here "$app" | grep selftest || true
wait $test || true
grep -E 'link:|panicked|test result' "$out/pc.log"
