# Test image only (runs as root). Build from the repo root:
#   docker build -f os/branding/test/Dockerfile -t pikko-branding-test .
FROM ubuntu:26.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      plymouth plymouth-label grub-common fonts-inter \
      dpkg-dev lintian util-linux ca-certificates nodejs librsvg2-bin \
    && rm -rf /var/lib/apt/lists/*
COPY os/plymouth/pikko /repo/os/plymouth/pikko
COPY os/plymouth/render-frames.mjs /repo/os/plymouth/render-frames.mjs
COPY desktop/fonts/unbounded /repo/desktop/fonts/unbounded
COPY os/grub/build-theme.sh /repo/os/grub/build-theme.sh
COPY os/grub/pikko /repo/os/grub/pikko
COPY os/branding /repo/os/branding
RUN sh /repo/os/branding/build-package.sh /pkg
COPY os/branding/test/run.sh /test/run.sh
RUN chmod +x /test/run.sh
CMD ["/test/run.sh"]
