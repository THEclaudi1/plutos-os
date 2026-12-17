# check=skip=FromPlatformFlagConstDisallowed
# OS rig for the image work (sub-project 6). Three stages, all ubuntu:26.04:
#   kernel : linux/amd64, a known amd64 kernel and a static busybox for the self-test
#   build  : linux/amd64, everything that installs amd64 packages or builds an amd64 root
#   run    : native architecture, QEMU (TCG) so it is the only emulation layer
#   both   : amd64 hosts only, build + run packages in one image
# Nothing is copied in from the build context: os-run.sh mounts the repository at /src.
#   os/docker/os-run.sh [--privileged] [--role build|run] <cmd...>
FROM --platform=linux/amd64 ubuntu:26.04 AS kernel
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends linux-image-virtual busybox-static \
 && mkdir -p /opt/pikko-test \
 && cp "$(ls /boot/vmlinuz-* | sort -V | tail -n1)" /opt/pikko-test/vmlinuz \
 && cp /usr/bin/busybox /opt/pikko-test/busybox \
 && rm -rf /var/lib/apt/lists/*

FROM --platform=linux/amd64 ubuntu:26.04 AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl build-essential pkg-config file cpio gzip \
      mmdebstrap squashfs-tools xorriso ntfs-3g btrfs-progs dosfstools mtools e2fsprogs \
      cryptsetup-bin efibootmgr grub-efi-amd64-bin grub-pc-bin shim-signed \
      grub-efi-amd64-signed snapper parted fdisk minisign apt-utils dpkg-dev \
      shellcheck systemd jq gnupg gpgv python3-minimal \
      libgtk-4-dev libgtk4-layer-shell-dev \
 && rm -rf /var/lib/apt/lists/*
COPY --from=kernel /opt/pikko-test /opt/pikko-test
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo
ENV PATH=/usr/local/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf --retry 5 --retry-all-errors --connect-timeout 30 https://sh.rustup.rs -o /tmp/rustup.sh \
      && sh /tmp/rustup.sh -y --no-modify-path --profile minimal --default-toolchain 1.93.1 \
           --component rustfmt,clippy \
 && cargo install cargo-deb --version '~2.12' --locked \
 && rm -rf /usr/local/cargo/registry
# Session-bus mock for the notification tests (snapup-tests/t_note.sh).
RUN apt-get update \
 && apt-get install -y --no-install-recommends dbus python3-dbusmock \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
CMD ["bash"]

FROM ubuntu:26.04 AS run
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl build-essential pkg-config file cpio gzip \
      qemu-system-x86 ovmf ntfs-3g dosfstools mtools parted fdisk socat python3-dbusmock \
      shellcheck \
 && rm -rf /var/lib/apt/lists/*
COPY --from=kernel /opt/pikko-test /opt/pikko-test
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo
ENV PATH=/usr/local/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf --retry 5 --retry-all-errors --connect-timeout 30 https://sh.rustup.rs -o /tmp/rustup.sh \
      && sh /tmp/rustup.sh -y --no-modify-path --profile minimal --default-toolchain 1.93.1 \
           --component rustfmt,clippy
WORKDIR /src
CMD ["bash"]

FROM build AS both
RUN apt-get update \
 && apt-get install -y --no-install-recommends qemu-system-x86 ovmf socat python3-dbusmock \
 && rm -rf /var/lib/apt/lists/*
