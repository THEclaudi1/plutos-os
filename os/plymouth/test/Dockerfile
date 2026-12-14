# Test image only (runs as root). Tag it with "sp3" when building locally.
FROM ubuntu:26.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      plymouth plymouth-x11 plymouth-label plymouth-label-ft \
      xvfb xdotool imagemagick fonts-inter ca-certificates procps \
      nodejs librsvg2-bin \
    && rm -rf /var/lib/apt/lists/*
COPY os/plymouth/pikko /src/pikko
COPY os/plymouth/render-frames.mjs /repo/os/plymouth/render-frames.mjs
COPY desktop/fonts/unbounded /repo/desktop/fonts/unbounded
# The animation frames are made at build time, not committed.
RUN node /repo/os/plymouth/render-frames.mjs /src/pikko
COPY os/plymouth/test/run.sh os/plymouth/test/shot.sh /test/
RUN chmod +x /test/run.sh /test/shot.sh
CMD ["/test/run.sh"]
