#!/usr/bin/env bash
# End-to-end API suite against a throwaway server and generated fixtures. Never touches your files.
#   tests/run_e2e.sh [path/to/stash]        (default: target/release/stash)
# Needs: python3, ffmpeg. The embedding model is downloaded on first run; set STASH_MODEL_CACHE=<dir>
# to reuse it between runs (CI caches that directory).
set -euo pipefail
cd "$(dirname "$0")/.."
BIN="${1:-target/release/stash}"
PORT="${STASH_E2E_PORT:-8099}"
PW='correct-horse-9'
T="$(mktemp -d)"
trap 'kill "${PID:-0}" 2>/dev/null || true; rm -rf "$T"' EXIT

mkdir -p "$T/fixtures" "$T/cfg"
python3 tests/mkfix.py "$T/fixtures" >/dev/null
if [ -n "${STASH_MODEL_CACHE:-}" ] && [ -d "$STASH_MODEL_CACHE" ]; then cp -R "$STASH_MODEL_CACHE" "$T/cfg/models"; fi
cat > "$T/stash.toml" <<TOML
[server]
listen = "127.0.0.1:$PORT"
config_dir = "$T/cfg"
[[roots]]
path = "$T/fixtures"
[index]
load_threshold = 0
TOML

"$BIN" --config "$T/stash.toml" user add admin --password "$PW" --role admin >/dev/null
STASH_TRUSTED_PROXIES=127.0.0.1 "$BIN" --config "$T/stash.toml" >"$T/server.log" 2>&1 &
PID=$!
for _ in $(seq 1 50); do curl -sf "http://127.0.0.1:$PORT/health" >/dev/null && break; sleep 0.2; done
curl -sf "http://127.0.0.1:$PORT/health" >/dev/null || { echo "server did not start"; cat "$T/server.log"; exit 1; }

rc=0
STASH_E2E_TRUSTED_PROXY=1 python3 tests/api_smoke.py "http://127.0.0.1:$PORT" "$T/fixtures" admin "$PW" || rc=$?
if [ $rc -ne 0 ]; then echo "--- server log ---"; tail -40 "$T/server.log"; fi
if [ -n "${STASH_MODEL_CACHE:-}" ] && [ -d "$T/cfg/models" ]; then mkdir -p "$STASH_MODEL_CACHE" && cp -R "$T/cfg/models/." "$STASH_MODEL_CACHE/"; fi
exit $rc
