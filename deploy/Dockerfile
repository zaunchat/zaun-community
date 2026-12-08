# zaun-host container image: a static musl binary on Alpine, running as an unprivileged user.
#
# GitHub Actions builds and publishes it for amd64 and arm64 (.github/workflows/docker.yml):
#   docker pull ghcr.io/zaunchat/zaun-host:latest
#
# The first start creates the keys, database and config in the volume, then serves. No ports
# to publish: the host only connects out to SimpleX servers (the official ones by default;
# ZAUN_HOST_SMP / ZAUN_HOST_XFTP name others at that first start).
#   docker run -d --name zaun-host --restart unless-stopped --memory 512m \
#     -v zaun-host:/var/lib/zaun-host ghcr.io/zaunchat/zaun-host
#   docker exec zaun-host zaun-host address     # the address members and owners connect to
#
# deploy/compose.yaml does the same with `docker compose`. To build it yourself instead:
#   docker build -f deploy/Dockerfile -t zaun-host .

ARG RUST_IMAGE=docker.io/library/rust:1.99.1-alpine3.24
ARG RUNTIME_IMAGE=docker.io/library/alpine:3.24

FROM ${RUST_IMAGE} AS build
# A C compiler for the bundled SQLite and zstd; musl-dev for the static link.
RUN apk add --no-cache build-base musl-dev
# Use the image's toolchain as is: without this, rustup reads rust-toolchain.toml and
# downloads the components listed there (clippy, rustfmt, rust-src), which a release build
# does not need.
ENV RUSTUP_TOOLCHAIN=1.99.1 \
    CARGO_TERM_COLOR=never \
    CARGO_PROFILE_RELEASE_STRIP=symbols
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p zaun-host \
 && install -D -m 0755 target/release/zaun-host /out/zaun-host

# The bare binary, for `docker build --target binary --output type=local,dest=out`
# (a release takes the binary from the image instead: .github/workflows/docker.yml).
FROM scratch AS binary
COPY --from=build /out/zaun-host /zaun-host

FROM ${RUNTIME_IMAGE}
# ca-certificates for the TLS to SimpleX servers; tini reaps and forwards signals so
# `docker stop` closes the store cleanly.
RUN apk add --no-cache ca-certificates tini \
 && addgroup -S -g 10001 zaun-host \
 && adduser -S -D -H -u 10001 -G zaun-host -h /var/lib/zaun-host -s /sbin/nologin zaun-host \
 && install -d -o 10001 -g 10001 -m 0700 /var/lib/zaun-host
COPY --from=build /out/zaun-host /usr/local/bin/zaun-host
COPY --chmod=0755 deploy/docker-entrypoint.sh /usr/local/bin/docker-entrypoint
USER 10001:10001
WORKDIR /var/lib/zaun-host
VOLUME ["/var/lib/zaun-host"]
ENV ZAUN_HOST_DATA_DIR=/var/lib/zaun-host \
    ZAUN_HOST_CONFIG=/var/lib/zaun-host/zaun-host.toml
LABEL org.opencontainers.image.title="zaun-host" \
      org.opencontainers.image.description="Runs Zaun communities over post-quantum SimpleX connections" \
      org.opencontainers.image.source="https://github.com/zaunchat/zaun-community" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
ENTRYPOINT ["/sbin/tini", "--", "/usr/local/bin/docker-entrypoint"]
CMD ["run"]
