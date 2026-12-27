#!/bin/bash
# Shows a PC's tabs in the Mac app's window, end to end: agterm for Windows' development build
# stands in for the PC on this Mac, with its own state folder and port. Usage:
#   scripts/pc-tabs-check.sh <output folder>
# With AGTERM_PC_CODE set to a real PC's pairing code, uses that PC instead.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$1
mkdir -p "$out"
code=${AGTERM_PC_CODE:-}
if [ -z "$code" ]; then
    (cd windows && cargo build --bins 2>&1 | tail -1)
    # Short: a Unix socket's path has 104 characters at most.
    state=$(mktemp -d /tmp/agpc.XXXX)
    secret=$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=')
    port=47996
    echo "{\"secret\":\"$secret\",\"port\":$port}" > "$state/worker.json"
    chmod 600 "$state/worker.json"
    rm -f "$out/drop"
    export AGTERM_STATE_DIR=$state AGTERM_WORKER_DIR=$state
    # The check asks for a dropped connection by making the file `drop`.
    (
        trap 'kill $worker 2>/dev/null; exit' TERM
        windows/target/debug/agterm --worker 2>> "$out/worker.log" & worker=$!
        until [ -e "$out/drop" ]; do sleep 0.2; done
        kill $worker; sleep 4
        windows/target/debug/agterm --worker 2>> "$out/worker.log" & worker=$!
        wait $worker
    ) &
    runner=$!
    unset AGTERM_STATE_DIR AGTERM_WORKER_DIR
    trap 'kill $runner 2>/dev/null; pkill -f "$PWD/windows/target/debug/agterm" 2>/dev/null; rm -rf "$state"' EXIT
    json="{\"host\":\"127.0.0.1\",\"name\":\"INTELGAMER\",\"port\":$port,\"secret\":\"$secret\",\"system\":\"windows\"}"
    code="agterm-mac:$(printf %s "$json" | base64 | tr '+/' '-_' | tr -d '=\n')"
    sleep 1
fi
AGTERM_PC_CHECK=$code AGTERM_SELFTEST=$out .build/debug/AgTerm
