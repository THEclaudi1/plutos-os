# Builds the pikko .deb inside Ubuntu 26.04, then installs and tests it in a clean image.
FROM ubuntu:26.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl build-essential pkg-config libxkbcommon-dev libflatpak-dev && rm -rf /var/lib/apt/lists/*
RUN curl -sSf --retry 5 --retry-all-errors --connect-timeout 30 https://sh.rustup.rs -o /tmp/rustup.sh && sh /tmp/rustup.sh -y --profile minimal --default-toolchain 1.93.1
ENV PATH=/root/.cargo/bin:$PATH
RUN cargo install cargo-deb --version ~2.12 --locked
# The helper's Wayland bindings read os/pikko-labwc/protocols/*.xml, so the
# tree keeps its layout.
COPY os/pikko-labwc/protocols/ /src/os/pikko-labwc/protocols/
COPY core/ /src/core/
WORKDIR /src/core
RUN cargo build --release --workspace && cargo deb -p agentd --no-build --output /out/

FROM ubuntu:26.04 AS test
RUN apt-get update && apt-get install -y --no-install-recommends systemd procps sudo binutils && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/ /debs/
COPY core/docker/package-test.sh /package-test.sh
CMD ["sh", "/package-test.sh"]
