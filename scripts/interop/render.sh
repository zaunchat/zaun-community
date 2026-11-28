#!/usr/bin/env bash
# Show how the plain terminal CLI (no API, no JSON) renders the items each profile holds.
# Called by run.sh after the experiment; can also be run alone against an existing work dir:
#   SIMPLEX_BIN_DIR=... ./render.sh > render.txt
# Runs in its own isolated network namespace with only the local SMP server started.
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
: "${SIMPLEX_BIN_DIR:?set SIMPLEX_BIN_DIR}"
if [[ "${INTEROP_IN_NETNS:-}" != 1 ]]; then
  export INTEROP_IN_NETNS=1
  exec unshare -rn --kill-child "$0" "$@"
fi
ip link set lo up 2>/dev/null || true
BIN=$SIMPLEX_BIN_DIR
SMP_CFG_DIR=${SMP_CFG_DIR:-$BIN/smp1/cfg}
XFTP_CFG_DIR=${XFTP_CFG_DIR:-$BIN/xftp1/cfg}
SMP_PORT=${SMP_PORT:-15223}
XFTP_PORT=${XFTP_PORT:-15443}
WORK=${INTEROP_WORK_DIR:-$BIN/interop}
if [[ -f $BIN/ldpath ]]; then export NIX_LD_LIBRARY_PATH=$(cat "$BIN/ldpath"); fi
SMP="smp://$(cat "$SMP_CFG_DIR/fingerprint")@127.0.0.1:$SMP_PORT"
XFTP="xftp://$(cat "$XFTP_CFG_DIR/fingerprint")@127.0.0.1:$XFTP_PORT"
COMMON=(-s "$SMP" --xftp-server "$XFTP" --smp-proxy never --smp-proxy-fallback no -y)

SMP_SERVER_CFG_PATH=$SMP_CFG_DIR SMP_SERVER_LOG_PATH=$WORK/smp-log \
  "$BIN/smp-server" start >>"$WORK/logs/smp-server.log" 2>&1 &
SMP_PID=$!
trap 'kill $SMP_PID 2>/dev/null || true' EXIT
sleep 2
render() { # name command ; long lines (size probes) are cut to 160 chars
  echo "### $1: $2"
  "$BIN/simplex-chat" -d "$WORK/db/$1" "${COMMON[@]}" -e "$2" -t 2 2>&1 | cut -c1-160
}
render bob "/tail @alice 200"
render cath "/tail #zaunpub 300"
render dan "/tail #zaunpub 300"
render relay "/tail #zaunpub 300"
