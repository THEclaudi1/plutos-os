# UI image for the Plutos desktop: Node, Playwright's browsers and the fonts the
# shell uses (Inter and IBM Plex from Ubuntu's packages, never fetched; Unbounded is
# mounted by ui-run.sh from desktop/fonts/unbounded).
# Builds, lints and Playwright tests for desktop/ui run here; nothing is
# copied in (desktop/docker/ui-run.sh mounts the repository at /src).
#   desktop/docker/ui-run.sh npm ci
FROM ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db AS fonts
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends fonts-inter fonts-ibm-plex \
 && rm -rf /var/lib/apt/lists/*

# v1.65.1-resolute (Ubuntu 26.04), confirmed with `docker manifest inspect`.
FROM mcr.microsoft.com/playwright:v1.65.1-resolute@sha256:dcf385f7a31aa1cbb0a7a0c97a539142bf70480b661f89f26a774ec1fe2edd1d
COPY --from=fonts /usr/share/fonts/truetype /usr/share/fonts/truetype
COPY --from=fonts /usr/share/fonts/opentype /usr/share/fonts/opentype
RUN fc-cache -f
WORKDIR /src/desktop/ui
CMD ["bash"]
