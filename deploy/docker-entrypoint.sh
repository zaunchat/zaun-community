#!/bin/sh
# zaun-host container entrypoint: on the first `run`, create the data directory (keys,
# database, config) before serving, so one `docker run` is enough.
#
# ZAUN_HOST_SMP and ZAUN_HOST_XFTP (space-separated smp:// and xftp:// addresses) choose the
# servers at that first init; unset means the official SimpleX servers. They are read only
# when the config does not exist yet: later, edit zaun-host.toml in the volume.
set -eu

if [ "${1:-run}" = run ] || [ "${1:-}" = serve ]; then
    if [ ! -e "$ZAUN_HOST_CONFIG" ]; then
        servers=""
        for smp in ${ZAUN_HOST_SMP:-}; do servers="$servers --smp $smp"; done
        for xftp in ${ZAUN_HOST_XFTP:-}; do servers="$servers --xftp $xftp"; done
        # shellcheck disable=SC2086 # word splitting of $servers is intended
        /usr/local/bin/zaun-host init --data-dir "$ZAUN_HOST_DATA_DIR" $servers
    fi
fi

exec /usr/local/bin/zaun-host "$@"
