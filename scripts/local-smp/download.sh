#!/usr/bin/env bash
# Downloads the official simplexmq server binaries (smp-server, xftp-server) for one release.
#
#   scripts/local-smp/download.sh 7.1.0 [x86_64|aarch64] [DEST]
#
# DEST defaults to ./simplex-bin. UBUNTU selects the build (22_04 default, or 24_04).
# Binaries come from https://github.com/simplex-chat/simplexmq/releases (the official
# releases); their SHA-256 sums are printed so you can compare them with the release page.
# They are dynamically linked (gmp, openssl, zlib, libffi); on NixOS run them with
# NIX_LD_LIBRARY_PATH set.
set -euo pipefail

VERSION="${1:?usage: $0 VERSION [x86_64|aarch64] [DEST]}"
VERSION="${VERSION#v}"
ARCH="${2:-$(uname -m)}"
DEST="${3:-simplex-bin}"
UBUNTU="${UBUNTU:-22_04}"
case "$ARCH" in
  x86_64|amd64|x86-64) SUFFIX="x86-64" ;;
  aarch64|arm64) SUFFIX="aarch64" ;;
  *) echo "unsupported architecture: $ARCH (x86_64 or aarch64)" >&2; exit 2 ;;
esac
BASE="https://github.com/simplex-chat/simplexmq/releases/download/v$VERSION"

mkdir -p "$DEST"
for name in smp-server xftp-server; do
  url="$BASE/$name-ubuntu-$UBUNTU-$SUFFIX"
  echo "fetching $url" >&2
  curl --fail --location --proto '=https' --tlsv1.2 --silent --show-error \
    --output "$DEST/$name.part" "$url"
  mv "$DEST/$name.part" "$DEST/$name"
  chmod 0755 "$DEST/$name"
done
(cd "$DEST" && sha256sum smp-server xftp-server)
echo "export SMP_SERVER_BIN=$(cd "$DEST" && pwd)/smp-server XFTP_SERVER_BIN=$(cd "$DEST" && pwd)/xftp-server"
