#!/bin/bash
# Run the materials cases against a fresh Connect Local demo (black box, #275).
#   scripts/materials-blackbox/run.sh [out-dir]
# Needs go, node; pnpm 11.3.0 on PATH (npm i --prefix /tmp/x pnpm@11.3.0).
# Needs internet once per run: the catalogue ZIP from GitHub, unless CATALOGUE_ZIP names a local ZIP:
#   CATALOGUE_ZIP=/tmp/opt-a28c37c.zip run.sh out
# bb.py then serves it over https on 127.0.0.1 and points the module's catalogue_url at it.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
CHECKOUT=${CHECKOUT:-$HERE/../../reference/prusa-connect}
OUT=${1:-/tmp/materials-blackbox-out}
PORT=${PORT:-18080}
PASSWORD=blackboxpw1
DEMO=$CHECKOUT/bin/materials-demo

# A fresh demo every run: the install writes the declaration, the demo keeps its records under $DEMO/demo.
rm -rf "$DEMO"
(cd "$CHECKOUT/extensions/materials" && sh install.sh)

LOG=$(mktemp -t materials-demo.XXXX)
set -m
(cd "$CHECKOUT" && exec make demo DEMO_ARGS="-config $DEMO/config.yaml -dir $DEMO/demo -addr 127.0.0.1:$PORT -password $PASSWORD -flap 0 -idle") > "$LOG" 2>&1 &
PID=$!
set +m
trap 'kill -INT -$PID 2>/dev/null; wait $PID 2>/dev/null; rm -f "$LOG"' EXIT

until grep -q 'Sign in as the demo account' "$LOG"; do
	kill -0 $PID 2>/dev/null || { cat "$LOG"; exit 1; }
	sleep 2
done

rm -rf "$OUT"
python3 -I "$HERE/bb.py" --base "http://127.0.0.1:$PORT" --user demo --password "$PASSWORD" --cases "${CASES:-$HERE/cases}" --out "$OUT" ${CATALOGUE_ZIP:+--catalogue-zip "$CATALOGUE_ZIP"}
echo "responses in $OUT"
