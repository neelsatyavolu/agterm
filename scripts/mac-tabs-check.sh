#!/bin/bash
# Shows another Mac's tabs in the Mac app's window, end to end, on one Mac: a second copy of the
# debug app plays the other Mac, with its own state folder and worker. Usage:
#   scripts/mac-tabs-check.sh <output folder>
set -euo pipefail
cd "$(dirname "$0")/.."
out=$1
mkdir -p "$out"
rm -f "$out"/{drop,stop,window-socket}
app=$PWD/.build/debug/AgTerm
state=$(mktemp -d /tmp/agmac.XXXX)
secret=$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=')
port=47995
AGTERM_SHARE_HOST=1 AGTERM_SELFTEST=$out AGTERM_STATE_DIR=$state/app "$app" > "$out/host.log" 2>&1 &
host=$!
trap 'touch "$out/stop"; kill $runner 2>/dev/null; wait $host 2>/dev/null; rm -rf "$state"' EXIT
runner=
until [ -s "$out/window-socket" ]; do sleep 0.2; done
worker() {
    AGTERM_MAC_SECRET=$secret "$app" --sessions-helper --socket "/tmp/agterm-$(id -u)/mac-tabs-check.sock" --build check \
        --mac-listen $port --mac-name agterm-check --window "$(cat "$out/window-socket")" 2>> "$out/worker.log" &
    worker=$!
}
: > "$out/worker.log"
# The check asks for a dropped connection by making the file `drop`.
(
    trap 'kill -9 $worker 2>/dev/null; exit' TERM
    worker
    until [ -e "$out/drop" ]; do sleep 0.2; done
    kill -9 $worker; sleep 4
    worker
    wait $worker
) &
runner=$!
sleep 1
json="{\"host\":\"127.0.0.1\",\"name\":\"agterm-check\",\"port\":$port,\"secret\":\"$secret\"}"
AGTERM_PC_CHECK="agterm-mac:$(printf %s "$json" | base64 | tr '+/' '-_' | tr -d '=\n')" AGTERM_SELFTEST=$out "$app" || true
touch "$out/stop"
wait $host || true
cat "$out/host.log"
