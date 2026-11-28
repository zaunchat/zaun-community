# zaun-host container image (optional packaging; the binary alone is enough).
# Build from the zaun-community checkout. simplex-client is a pinned git dependency
# (Cargo.toml/Cargo.lock), so the build stage fetches it from GitHub:
#   podman build -f deploy/Dockerfile -t zaun-host .     # or: docker build ...
# First run, then serve (no ports to publish; the volume holds keys and data):
#   podman run --rm -it -v zaun-host:/var/lib/zaun-host zaun-host \
#     init --data-dir /var/lib/zaun-host        # add --smp 'smp://<fp>@<relay>' for other servers
#   podman run -d --restart unless-stopped --memory 512m -v zaun-host:/var/lib/zaun-host zaun-host
# For arm64 (Raspberry Pi 4/5): add --platform linux/arm64 (buildx), or build on the Pi.

FROM docker.io/library/rust:1.99.1-bookworm AS build
# Use the image's toolchain as is: without this, rustup reads rust-toolchain.toml and
# downloads the components listed there (clippy, rustfmt, rust-src), which a release build
# does not need.
ENV RUSTUP_TOOLCHAIN=1.99.1
WORKDIR /src/zaun-community
COPY . .
RUN cargo build --release --locked -p zaun-host \
 && strip target/release/zaun-host

FROM docker.io/library/debian:bookworm-slim
RUN groupadd --system --gid 10001 zaun-host \
 && useradd --system --uid 10001 --gid 10001 --no-create-home --home-dir /var/lib/zaun-host \
      --shell /usr/sbin/nologin zaun-host \
 && install -d -o 10001 -g 10001 -m 0700 /var/lib/zaun-host
COPY --from=build /src/zaun-community/target/release/zaun-host /usr/local/bin/zaun-host
USER 10001:10001
VOLUME ["/var/lib/zaun-host"]
ENV ZAUN_HOST_CONFIG=/var/lib/zaun-host/zaun-host.toml
ENTRYPOINT ["/usr/local/bin/zaun-host"]
CMD ["run"]
