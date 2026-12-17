# Builds every Plutos package at one version inside Ubuntu 26.04, then installs
# them in a clean ubuntu:26.04 and runs the package tests (plan Task 15). From
# the repository root, on the build machine of each architecture:
#   docker build -f os/docker/release-package.Dockerfile \
#     --build-arg PIKKO_VERSION=0.4.0 -t pikko-release-pkg .
#   docker run --rm -v "$PWD/prev-debs:/prev-debs:ro" pikko-release-pkg
# The test image holds the debs in /debs (the release workflow copies them out).
# Native architecture only: there is no cross build (an arm64 set is built on an
# arm64 machine). Same pinned base as desktop/docker/package.Dockerfile.
FROM ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db AS build
ENV DEBIAN_FRONTEND=noninteractive
# deb-src and the labwc build dependencies are for pikko-labwc (SP2), which is
# Ubuntu's labwc source package rebuilt, with Ubuntu's wlroots source (plus
# os/pikko-labwc/wlroots-patches) built into it, so wlroots' build deps too.
RUN sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/ubuntu.sources \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl pkg-config file gnupg dpkg-dev \
      quilt devscripts fakeroot \
      grub-common fonts-inter librsvg2-bin \
      libgtk-4-dev libgtk4-layer-shell-dev libwebkitgtk-6.0-dev libvte-2.91-gtk4-dev libflatpak-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libheif-dev \
      libpam0g-dev libclang-dev libgcr-3-dev \
      nodejs npm \
 && apt-get build-dep -y labwc wlroots \
 && rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf --retry 5 --retry-all-errors --connect-timeout 30 https://sh.rustup.rs -o /tmp/rustup.sh \
      && sh /tmp/rustup.sh -y --profile minimal --default-toolchain 1.93.1
ENV PATH=/root/.cargo/bin:$PATH
RUN cargo install cargo-deb --version ~2.12 --locked
WORKDIR /src
COPY core/ core/
COPY desktop/ desktop/
COPY os/ os/
COPY brand/ brand/
# The release tag's version (without the leading v), the same for every package (R6).
ARG PIKKO_VERSION
# The Plutos apt site's PUBLIC keyring, so pikko-os-image can ship an enabled apt
# source. Empty on a pre-release or development build (the source ships disabled).
ARG PIKKO_APT_KEYRING_FILE=
RUN test -n "$PIKKO_VERSION" \
 && PIKKO_APT_KEYRING="${PIKKO_APT_KEYRING_FILE:+/src/$PIKKO_APT_KEYRING_FILE}" \
    bash os/docker/release-build.sh "$PIKKO_VERSION" /out

FROM ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db AS test
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends binutils dpkg-dev apt-utils ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/ /debs/
COPY os/docker/release-package-test.sh /release-package-test.sh
CMD ["bash", "/release-package-test.sh"]
