# Build environment for pikko-labwc: Ubuntu's labwc source package, rebuilt
# under the name pikko-labwc. Nothing is copied in; build-run.sh mounts this
# folder at /pkg. wlroots' build dependencies are here too: build.sh builds
# Ubuntu's wlroots source, plus the fixes in wlroots-patches/, into labwc.
FROM ubuntu:26.04

ENV DEBIAN_FRONTEND=noninteractive
RUN sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/ubuntu.sources \
 && apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates quilt devscripts dpkg-dev fakeroot \
 && apt-get build-dep -y labwc wlroots \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /pkg
CMD ["bash", "build.sh"]
