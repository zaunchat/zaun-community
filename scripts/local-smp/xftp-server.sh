#!/usr/bin/env bash
# Runs a LOCAL xftp-server (official simplexmq binary) for development and tests.
#
#   scripts/local-smp/xftp-server.sh start    # init on first use, start, print the address
#   scripts/local-smp/xftp-server.sh address | status | stop | reset
#
# Environment:
#   XFTP_SERVER_BIN  the xftp-server binary (default: xftp-server on PATH; see download.sh)
#   XFTP_PORT        TCP port (default 15443)
#   XFTP_DIR         state directory (default $LOCAL_SIMPLEX_DIR/xftp-$XFTP_PORT)
#   XFTP_QUOTA       storage quota (default 1gb)
# On NixOS the prebuilt binary needs NIX_LD_LIBRARY_PATH set. Like smp-server, it binds all
# interfaces; `host = 127.0.0.1` only sets the printed address.
# shellcheck source=scripts/local-smp/common.sh
source "$(dirname "$0")/common.sh"

BIN="${XFTP_SERVER_BIN:-xftp-server}"
PORT="${XFTP_PORT:-15443}"
DIR="${XFTP_DIR:-$LOCAL_SIMPLEX_DIR/xftp-$PORT}"
export XFTP_SERVER_CFG_PATH="$DIR/cfg" XFTP_SERVER_LOG_PATH="$DIR/log"

address() {
  [ -f "$DIR/cfg/fingerprint" ] || die "not initialized: run '$0 start' first"
  echo "xftp://$(tr -d '[:space:]' <"$DIR/cfg/fingerprint")@127.0.0.1:$PORT"
}

init() {
  command -v "$BIN" >/dev/null || [ -x "$BIN" ] || die "xftp-server not found: set XFTP_SERVER_BIN"
  mkdir -p "$DIR/files"
  "$BIN" init --ip 127.0.0.1 -p "$DIR/files" -q "${XFTP_QUOTA:-1gb}" >"$DIR/init.log" 2>&1 \
    || { cat "$DIR/init.log" >&2; die "xftp-server init failed"; }
  ini_set "$DIR/cfg/file-server.ini" TRANSPORT host 127.0.0.1
  ini_set "$DIR/cfg/file-server.ini" TRANSPORT port "$PORT"
}

case "${1:-}" in
  start)
    is_running "$DIR" && { address; exit 0; }
    port_free "$PORT" || die "127.0.0.1:$PORT is in use: pick another XFTP_PORT"
    [ -f "$DIR/cfg/file-server.ini" ] || init
    start_bg "$DIR" "$BIN" start
    wait_for_port "$PORT" || { tail -20 "$DIR/run.log" >&2; die "xftp-server did not start"; }
    echo "xftp-server pid $(cat "$DIR/pid") listening on port $PORT (log $DIR/run.log)" >&2
    address ;;
  address) address ;;
  status) if is_running "$DIR"; then echo "running pid $(cat "$DIR/pid")"; address; else echo "stopped"; fi ;;
  stop) stop_bg "$DIR" ;;
  reset) stop_bg "$DIR"; rm -rf -- "$DIR"; echo "removed $DIR" ;;
  *) echo "usage: $0 start|address|status|stop|reset" >&2; exit 2 ;;
esac
