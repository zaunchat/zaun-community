#!/usr/bin/env bash
# The soak test: real clients and hosted bots against a real zaun-host on a LOCAL relay for a
# long session, through restarts, a crash, a self-update, network cuts and a relay restart.
#
#   scripts/soak/run.sh [quick|nightly]     # quick: ~8 min of workload; nightly: ~90 min
#
# It prepares, then runs `cargo test -p zaun-host --test it -- --ignored live_soak::soak`:
#   - a local smp-server and xftp-server (official simplexmq binaries; downloaded unless
#     SMP_SERVER_BIN and XFTP_SERVER_BIN are set), on their own ports and state directory;
#   - the previous stable zaun-host release (the newest stable release older than this build),
#     from GitHub releases, its release.json signature checked against the release key in
#     crates/zaun-host/src/update/trust.rs and its tarball against release.json's SHA-256;
#   - official bots from https://zaunchat.github.io/official-bots/catalog.json, each package
#     checked against the catalog's SHA3-256;
#   - the recorder bot (crates/zaun-host/tests/soak/recorder, needs the wasm32-wasip2 target).
#
# Environment (all optional):
#   ZAUN_SOAK_MINUTES, ZAUN_SOAK_SEED, ZAUN_SOAK_CLIENTS, ZAUN_SOAK_RATE   the run's shape
#   ZAUN_SOAK_OUT       report and logs (default target/soak/<date>-<mode>)
#   ZAUN_SOAK_FROM      previous release tag (vX.Y.Z), or "none" for no update scenario
#   ZAUN_SOAK_OFFICIAL  official app ids, comma-separated, or "none"
#   ZAUN_SOAK_DESYNC=1  also force ratchet desyncs (a client's store rolled back)
#   SIMPLEXMQ_VERSION   relay release to download (default 7.1.0); SMP_PORT, XFTP_PORT
#   ZAUN_SOAK_HOST_BIN  a zaun-host binary to soak instead of this tree's (same version)
#   CARGO               the cargo to build and run with (default: cargo)
#   GH_TOKEN            sent to api.github.com only (the release list), against its rate limit
# Nothing here talks to a public SimpleX server; downloads come from GitHub releases and pages.
set -euo pipefail

mode=${1:-quick}
case "$mode" in quick | nightly) ;; *) echo "usage: $0 [quick|nightly]" >&2; exit 2 ;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
CARGO=${CARGO:-cargo}
out=${ZAUN_SOAK_OUT:-$root/target/soak/$(date -u +%Y%m%d-%H%M%S)-$mode}
mkdir -p "$out"
out=$(cd "$out" && pwd)
dl="$out/downloads"
mkdir -p "$dl"
say() { echo "soak: $*" >&2; }
fetch() { curl --fail --location --proto '=https' --tlsv1.2 --silent --show-error --retry 3 "$@"; }

# --- Relays --------------------------------------------------------------------------------
if [ -z "${SMP_SERVER_BIN:-}" ] || [ -z "${XFTP_SERVER_BIN:-}" ]; then
  scripts/local-smp/download.sh "${SIMPLEXMQ_VERSION:-7.1.0}" "$(uname -m)" "$dl/simplex-bin" > /dev/null
  export SMP_SERVER_BIN="$dl/simplex-bin/smp-server" XFTP_SERVER_BIN="$dl/simplex-bin/xftp-server"
fi
export LOCAL_SIMPLEX_DIR="$out/relays"
export SMP_PORT=${SMP_PORT:-15330} XFTP_PORT=${XFTP_PORT:-15540}
# shellcheck disable=SC2317,SC2329 # run by the EXIT trap
stop_relays() {
  scripts/local-smp/smp-server.sh stop > /dev/null 2>&1 || true
  scripts/local-smp/xftp-server.sh stop > /dev/null 2>&1 || true
}
trap stop_relays EXIT
ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start | tail -n 1)
ZAUN_LIVE_XFTP=$(scripts/local-smp/xftp-server.sh start | tail -n 1)
export ZAUN_LIVE_SMP ZAUN_LIVE_XFTP
export ZAUN_SOAK_SMP_SCRIPT="$root/scripts/local-smp/smp-server.sh"
say "relays: $ZAUN_LIVE_SMP $ZAUN_LIVE_XFTP"

# --- The build under test ------------------------------------------------------------------
say "building zaun-host and the soak test"
$CARGO build -p zaun-host --bin zaun-host
$CARGO test -p zaun-host --test it --no-run
target=$($CARGO metadata --no-deps --format-version 1 | jq -r .target_directory)
mkdir -p "$out/bin"
# ZAUN_SOAK_HOST_BIN soaks another build of the host (same version) with this test.
cp "${ZAUN_SOAK_HOST_BIN:-$target/debug/zaun-host}" "$out/bin/zaun-host-under-test"
export ZAUN_SOAK_HOST_BIN="$out/bin/zaun-host-under-test"
version=$("$ZAUN_SOAK_HOST_BIN" version | awk '{print $2}')
say "build under test: zaun-host $version"

# --- The recorder bot ----------------------------------------------------------------------
recorder=crates/zaun-host/tests/soak/recorder
$CARGO build --release --target wasm32-wasip2 --manifest-path "$recorder/Cargo.toml" \
  --target-dir "$target/guests"
export ZAUN_SOAK_RECORDER="$target/guests/wasm32-wasip2/release/zaun_soak_recorder.wasm"

# --- The previous stable release -----------------------------------------------------------
from=${ZAUN_SOAK_FROM:-}
if [ -z "$from" ]; then
  # The newest stable release older than this build (a dev build counts as its base version).
  base=${version%%-*}
  auth=()
  [ -n "${GH_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GH_TOKEN")
  from=$(fetch "${auth[@]}" "https://api.github.com/repos/zaunchat/zaun-community/releases?per_page=50" \
    | jq -r '.[] | select(.prerelease == false and .draft == false) | .tag_name' \
    | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' \
    | while read -r t; do
        v=${t#v}
        if [ "$v" != "$base" ] && [ "$(printf '%s\n%s\n' "$v" "$base" | sort -V | head -n1)" = "$v" ]; then echo "$t"; fi
        if [ "$v" = "$base" ] && [ "$version" != "$base" ]; then echo "$t"; fi
      done | sort -V | tail -n 1)
fi
if [ -n "$from" ] && [ "$from" != none ]; then
  arch=$(uname -m)
  rel="$dl/release-$from"
  mkdir -p "$rel"
  base_url="https://github.com/zaunchat/zaun-community/releases/download/$from"
  tarball="zaun-host-$from-$arch-linux-musl.tar.gz"
  for f in release.json release.json.sig "$tarball"; do fetch -o "$rel/$f" "$base_url/$f"; done
  # release.json is signed by a key this build trusts (Ed25519, raw key in trust.rs).
  keys=$(grep -o '0x[0-9a-f][0-9a-f]' crates/zaun-host/src/update/trust.rs | sed 's/^0x//' | tr -d '\n')
  base64 -d "$rel/release.json.sig" > "$rel/sig.bin"
  verified=false
  for ((i = 0; i + 64 <= ${#keys}; i += 64)); do
    printf '302a300506032b6570032100%s' "${keys:i:64}" | tr 'a-f' 'A-F' | basenc --base16 -d > "$rel/key.der"
    if openssl pkeyutl -verify -pubin -keyform DER -inkey "$rel/key.der" -rawin \
      -in "$rel/release.json" -sigfile "$rel/sig.bin" > /dev/null 2>&1; then verified=true; fi
  done
  [ "$verified" = true ] || { say "release.json of $from: bad signature"; exit 1; }
  want=$(jq -r --arg f "$tarball" '.artifacts[] | select(.file == $f) | .sha256' "$rel/release.json")
  got=$(sha256sum "$rel/$tarball" | cut -d' ' -f1)
  if [ -z "$want" ] || [ "$want" != "$got" ]; then
    say "$tarball: SHA-256 $got, release.json says $want"
    exit 1
  fi
  tar -C "$rel" -xzf "$rel/$tarball"
  export ZAUN_SOAK_FROM_BIN="$rel/zaun-host-$from-$arch-linux-musl/zaun-host"
  export ZAUN_SOAK_FROM_VERSION=${from#v}
  say "previous release: $from (signature and SHA-256 verified)"
else
  say "no update scenario"
fi

# --- Official bots -------------------------------------------------------------------------
official=${ZAUN_SOAK_OFFICIAL:-chat.zaun.counting,chat.zaun.moderation,chat.zaun.welcome,chat.zaun.giveaway,chat.zaun.tickets}
if [ "$official" != none ]; then
  bots="$dl/bots"
  mkdir -p "$bots"
  fetch -o "$bots/catalog.full.json" https://zaunchat.github.io/official-bots/catalog.json
  jq --arg want "$official" '.bots |= map(select(.app_id as $a | ($want | split(",")) | index($a)))' \
    "$bots/catalog.full.json" > "$bots/catalog.json"
  for app in ${official//,/ }; do
    url=$(jq -r --arg a "$app" '.bots[] | select(.app_id == $a) | .latest.stable.url' "$bots/catalog.json")
    sha3=$(jq -r --arg a "$app" '.bots[] | select(.app_id == $a) | .latest.stable.sha3' "$bots/catalog.json")
    if [ -z "$url" ] || [ "$url" = null ]; then
      say "$app is not in the catalog"
      exit 1
    fi
    fetch -o "$bots/$app.zbot" "$url"
    got=$(openssl dgst -sha3-256 -r "$bots/$app.zbot" | cut -d' ' -f1)
    [ "$got" = "$sha3" ] || { say "$app: SHA3-256 $got, the catalog says $sha3"; exit 1; }
  done
  export ZAUN_SOAK_BOTS="$bots"
  say "official bots: $official (SHA3-256 verified against the catalog)"
fi

# --- Run -----------------------------------------------------------------------------------
export ZAUN_SOAK_MODE=$mode ZAUN_SOAK_OUT="$out" RUST_BACKTRACE=1
say "running ($mode); report in $out/summary.md"
status=0
$CARGO test -p zaun-host --test it -- --ignored --nocapture --exact live_soak::soak \
  > "$out/test.log" 2>&1 || status=$?
tail -n 5 "$out/test.log" >&2 || true
[ -f "$out/summary.md" ] && cat "$out/summary.md"
exit "$status"
