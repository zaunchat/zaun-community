# shellcheck shell=bash
# Shared helpers for the local SimpleX server scripts. Sourced, not run.
# These scripts run LOCAL servers for development and tests only. Never point tests at
# public SimpleX servers.

set -euo pipefail

die() { echo "local-smp: $*" >&2; exit 1; }

# The base directory for every local server's state (configs, keys, logs, pid files).
LOCAL_SIMPLEX_DIR="${LOCAL_SIMPLEX_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/zaun-local-simplex}"

# Sets `key = value` inside one [SECTION] of an ini file (the key must already be there).
ini_set() { # file section key value
  local file=$1 section=$2 key=$3 value=$4
  sed -i "/^\[$section\]/,/^\[/{s|^#\{0,1\} \{0,1\}$key = .*|$key = $value|}" "$file"
  grep -q "^$key = $value\$" "$file" || die "could not set $key in [$section] of $file"
}

# Waits until 127.0.0.1:$1 accepts TCP connections, or fails after ~30 s.
wait_for_port() {
  local port=$1
  for _ in $(seq 1 60); do
    if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then return 0; fi
    sleep 0.5
  done
  return 1
}

# Fails when something already listens on 127.0.0.1:$1.
port_free() {
  ! (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null
}

# Starts "$@" in the background, logging to $dir/run.log, recording the pid in $dir/pid.
start_bg() { # dir command...
  local dir=$1; shift
  nohup "$@" >"$dir/run.log" 2>&1 </dev/null &
  echo $! >"$dir/pid"
}

# Stops the process recorded in $1/pid, if it is still running.
stop_bg() {
  local dir=$1 pid
  [ -f "$dir/pid" ] || { echo "not running (no pid file in $dir)"; return 0; }
  pid=$(cat "$dir/pid")
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid"
    for _ in $(seq 1 20); do kill -0 "$pid" 2>/dev/null || break; sleep 0.25; done
    kill -0 "$pid" 2>/dev/null && kill -9 "$pid"
    echo "stopped pid $pid"
  else
    echo "not running (stale pid $pid)"
  fi
  rm -f "$dir/pid"
}

is_running() { [ -f "$1/pid" ] && kill -0 "$(cat "$1/pid")" 2>/dev/null; }
