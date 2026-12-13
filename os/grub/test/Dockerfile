# Test image only (runs as root). Tag it with "sp3" when building locally.
# GRUB is booted for real: a grub-mkrescue ISO under QEMU (TCG, UEFI) on the
# container's own architecture. No KVM.
FROM ubuntu:26.04
ENV DEBIAN_FRONTEND=noninteractive
RUN set -e; arch="$(dpkg --print-architecture)"; \
    if [ "$arch" = "arm64" ]; then pk="grub-efi-arm64-bin qemu-system-arm qemu-efi-aarch64"; \
    else pk="grub-efi-amd64-bin qemu-system-x86 ovmf"; fi; \
    apt-get update && apt-get install -y --no-install-recommends \
      grub-common $pk xorriso mtools python3 python3-pil \
      fonts-inter ca-certificates shellcheck \
    && rm -rf /var/lib/apt/lists/*
COPY os/grub /src/grub
RUN chmod +x /src/grub/test/run.sh /src/grub/test/qmp.py /src/grub/test/analyze.py; \
    chmod +x /src/grub/build-theme.sh 2>/dev/null || true
CMD ["/src/grub/test/run.sh"]
