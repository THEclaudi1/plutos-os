# pikko-ubuntu-desktop: a real Ubuntu desktop install for the conversion tests (Task 10).
# ubuntu:26.04 + ubuntu-desktop-minimal + the stub debs of Task 1 + two users with files.
# Build context is os/docker (see convert-tests/desktop-image.sh):
#   docker build -f os/docker/convert-tests/ubuntu-desktop.Dockerfile -t pikko-ubuntu-desktop os/docker
# Test only. Never run it without a container boundary.
FROM ubuntu:26.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends ubuntu-desktop-minimal gnome-keyring systemd greetd \
      dpkg-dev util-linux ca-certificates findutils coreutils \
 && rm -rf /var/lib/apt/lists/*
COPY stubs/build-stubs.sh /opt/stubs/build-stubs.sh
RUN /opt/stubs/build-stubs.sh /opt/stubs/debs >/dev/null \
 && dpkg -i /opt/stubs/debs/*.deb
COPY convert-tests/prepare-desktop.sh /opt/prepare-desktop.sh
RUN bash /opt/prepare-desktop.sh && touch /etc/pikko-test-container
# apt lists are needed again by t_removal (apt-get -s remove); they are fetched there.
CMD ["bash"]
