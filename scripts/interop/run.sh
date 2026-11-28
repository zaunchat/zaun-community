#!/usr/bin/env bash
# Zaun M4 interoperability proof of concept (ADR-0010).
#
# Runs official, unmodified SimpleX binaries (smp-server, xftp-server, simplex-chat CLI as
# relay, owner and subscribers) on local servers only, inside an unprivileged user+network
# namespace (`unshare -rn`) that has nothing but a loopback interface. No process started
# here can reach any public server, whatever the binaries' presets say.
#
# Usage:
#   SIMPLEX_BIN_DIR=/path/to/bins ./run.sh [step...]
#   steps: servers direct channel pq sizes history render   (default: all)
#
# Environment (all optional except SIMPLEX_BIN_DIR):
#   SIMPLEX_BIN_DIR   directory with simplex-chat, smp-server, xftp-server and `ldpath`
#                     (a file with NIX_LD_LIBRARY_PATH contents, for NixOS nix-ld; optional)
#   SMP_CFG_DIR       initialised smp-server config dir   (default $SIMPLEX_BIN_DIR/smp1/cfg)
#   XFTP_CFG_DIR      initialised xftp-server config dir  (default $SIMPLEX_BIN_DIR/xftp1/cfg)
#   SMP_PORT, XFTP_PORT  ports configured in those ini files (default 15223, 15443)
#   INTEROP_WORK_DIR  fresh work dir for DBs and logs; WIPED on each run
#                     (default $SIMPLEX_BIN_DIR/interop)
#   BASE_WS_PORT      first WebSocket API port (default 5301)
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
: "${SIMPLEX_BIN_DIR:?set SIMPLEX_BIN_DIR to the directory holding the official binaries}"

if [[ "${INTEROP_IN_NETNS:-}" != 1 ]]; then
  export INTEROP_IN_NETNS=1
  exec unshare -rn --kill-child "$0" "$@"
fi

BIN=$SIMPLEX_BIN_DIR
SMP_CFG_DIR=${SMP_CFG_DIR:-$BIN/smp1/cfg}
XFTP_CFG_DIR=${XFTP_CFG_DIR:-$BIN/xftp1/cfg}
SMP_PORT=${SMP_PORT:-15223}
XFTP_PORT=${XFTP_PORT:-15443}
WORK=${INTEROP_WORK_DIR:-$BIN/interop}
BASE_WS_PORT=${BASE_WS_PORT:-5301}
if [[ -f $BIN/ldpath ]]; then export NIX_LD_LIBRARY_PATH=$(cat "$BIN/ldpath"); fi

rm -rf "$WORK"
mkdir -p "$WORK/logs" "$WORK/db" "$WORK/files" "$WORK/smp-log" "$WORK/xftp-log"
LOGS=$WORK/logs

# --- network isolation ---------------------------------------------------------------
ip link set lo up
{
  echo "# network namespace check $(date -Is)"
  echo "## ip -br link"; ip -br link
  echo "## ip route (expected: empty)"; ip route || true
  echo "## TCP to a public address (expected: Network is unreachable)"
  (exec 3<>/dev/tcp/1.1.1.1/443) 2>&1 || true
} >"$LOGS/netns.txt" 2>&1
if [[ $(ip -br link | grep -vc '^lo ') -ne 0 ]] || [[ -n $(ip route) ]]; then
  echo "network namespace is not isolated, aborting" >&2; cat "$LOGS/netns.txt" >&2; exit 1
fi

PIDS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  sleep 1
  for p in "${PIDS[@]}"; do kill -9 "$p" 2>/dev/null || true; done
}
trap cleanup EXIT

# --- servers -------------------------------------------------------------------------
SMP_FP=$(cat "$SMP_CFG_DIR/fingerprint")
XFTP_FP=$(cat "$XFTP_CFG_DIR/fingerprint")
SMP="smp://$SMP_FP@127.0.0.1:$SMP_PORT"
XFTP="xftp://$XFTP_FP@127.0.0.1:$XFTP_PORT"
export SMP XFTP

SMP_SERVER_CFG_PATH=$SMP_CFG_DIR SMP_SERVER_LOG_PATH=$WORK/smp-log \
  "$BIN/smp-server" start >"$LOGS/smp-server.log" 2>&1 &
PIDS+=($!)
XFTP_SERVER_CFG_PATH=$XFTP_CFG_DIR XFTP_SERVER_LOG_PATH=$WORK/xftp-log \
  "$BIN/xftp-server" start >"$LOGS/xftp-server.log" 2>&1 &
PIDS+=($!)
sleep 2

# --- chat clients --------------------------------------------------------------------
# Every client gets ONLY the local SMP and XFTP servers (both -s and --xftp-server, so the
# preset operators are replaced entirely, see Simplex/Chat.hs `presetServers'`), and private
# routing is off so no proxy is ever chosen.
COMMON=(-s "$SMP" --xftp-server "$XFTP" --smp-proxy never --smp-proxy-fallback no -y)
declare -A PORT
start_client() { # name port [extra args...]
  local name=$1 port=$2; shift 2
  PORT[$name]=$port
  mkdir -p "$WORK/files/$name"
  "$BIN/simplex-chat" -d "$WORK/db/$name" "${COMMON[@]}" --files-folder "$WORK/files/$name" \
    --user-display-name "$name" -p "$port" "$@" >"$LOGS/cli-$name.log" 2>&1 &
  PIDS+=($!)
}
start_client relay $((BASE_WS_PORT + 0)) --relay --headless --relay-address-server "$SMP"
start_client alice $((BASE_WS_PORT + 1))
start_client bob $((BASE_WS_PORT + 2))
start_client cath $((BASE_WS_PORT + 3))
start_client dan $((BASE_WS_PORT + 4))
start_client eve $((BASE_WS_PORT + 5))

export INTEROP_WORK_DIR=$WORK
export WS_PORTS="relay=${PORT[relay]},alice=${PORT[alice]},bob=${PORT[bob]},cath=${PORT[cath]},dan=${PORT[dan]},eve=${PORT[eve]}"

set +e
node "$HERE/interop.mjs" "$@" 2>&1 | tee "$LOGS/driver.log"
RC=${PIPESTATUS[0]}
set -e

# --- render with the plain terminal CLI (how a regular CLI user sees the items) --------
cleanup
PIDS=()
INTEROP_IN_NETNS=1 "$HERE/render.sh" >"$LOGS/render.txt" 2>&1 || true

echo "driver exit code: $RC"
echo "logs: $LOGS"
exit "$RC"
