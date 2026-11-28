#!/usr/bin/env bash
# Runs a LOCAL smp-server (official simplexmq binary) for development and tests.
#
#   scripts/local-smp/smp-server.sh start    # init on first use, start, print the address
#   scripts/local-smp/smp-server.sh address  # print smp://<fingerprint>@127.0.0.1:<port>
#   scripts/local-smp/smp-server.sh status | stop | reset
#
# Environment:
#   SMP_SERVER_BIN   the smp-server binary (default: smp-server on PATH; see download.sh)
#   SMP_PORT         TCP port (default 15230)
#   SMP_DIR          state directory (default $LOCAL_SIMPLEX_DIR/smp-$SMP_PORT)
#   LOCAL_SIMPLEX_DIR  base for state (default ${XDG_CACHE_HOME:-~/.cache}/zaun-local-simplex)
# On NixOS the prebuilt binary needs NIX_LD_LIBRARY_PATH (gmp, openssl, zlib, libffi) set.
#
# The server is created with --no-password (anyone who can reach the port may create
# queues) and `host = 127.0.0.1`. Note: smp-server binds [::]:PORT whatever `host` says;
# `host` only sets the printed address. Firewall the port if the machine is reachable.
# Use it for tests only: `ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh address)`.
# shellcheck source=scripts/local-smp/common.sh
source "$(dirname "$0")/common.sh"

BIN="${SMP_SERVER_BIN:-smp-server}"
PORT="${SMP_PORT:-15230}"
DIR="${SMP_DIR:-$LOCAL_SIMPLEX_DIR/smp-$PORT}"
export SMP_SERVER_CFG_PATH="$DIR/cfg" SMP_SERVER_LOG_PATH="$DIR/log"

address() {
  [ -f "$DIR/cfg/fingerprint" ] || die "not initialized: run '$0 start' first"
  echo "smp://$(tr -d '[:space:]' <"$DIR/cfg/fingerprint")@127.0.0.1:$PORT"
}

init() {
  command -v "$BIN" >/dev/null || [ -x "$BIN" ] || die "smp-server not found: set SMP_SERVER_BIN"
  mkdir -p "$DIR"
  "$BIN" init --ip 127.0.0.1 --no-password --disable-web -y >"$DIR/init.log" 2>&1 \
    || { cat "$DIR/init.log" >&2; die "smp-server init failed"; }
  ini_set "$DIR/cfg/smp-server.ini" TRANSPORT host 127.0.0.1
  ini_set "$DIR/cfg/smp-server.ini" TRANSPORT port "$PORT"
}

case "${1:-}" in
  start)
    is_running "$DIR" && { address; exit 0; }
    port_free "$PORT" || die "127.0.0.1:$PORT is in use: pick another SMP_PORT"
    [ -f "$DIR/cfg/smp-server.ini" ] || init
    start_bg "$DIR" "$BIN" start
    wait_for_port "$PORT" || { tail -20 "$DIR/run.log" >&2; die "smp-server did not start"; }
    echo "smp-server pid $(cat "$DIR/pid") listening on port $PORT (log $DIR/run.log)" >&2
    address ;;
  address) address ;;
  status) if is_running "$DIR"; then echo "running pid $(cat "$DIR/pid")"; address; else echo "stopped"; fi ;;
  stop) stop_bg "$DIR" ;;
  reset) stop_bg "$DIR"; rm -rf -- "$DIR"; echo "removed $DIR" ;;
  *) echo "usage: $0 start|address|status|stop|reset" >&2; exit 2 ;;
esac
