# Debug image for hunting compositor crashes: the rig image plus Ubuntu's
# wlroots and labwc sources rebuilt with debug info under /opt/dbg, and a
# wrapper that runs that labwc under valgrind. A use-after-free anywhere (also
# inside libwayland, which AddressSanitizer does not instrument) is reported
# with the stack that allocated and freed the memory.
#   docker build --target build -t pikko-labwc-dbg-build - <os/pikko-labwc/debug/valgrind.Dockerfile   (just the build)
#   docker build -t pikko-rig-dbg - <os/pikko-labwc/debug/valgrind.Dockerfile
# (The last stage needs the pikko-rig image: desktop/docker/rig-run.sh true builds it.)
# Run the rig tests against it with
#   RIG_IMAGE=pikko-rig-dbg desktop/docker/rig-run.sh env RIG_LABWC=/opt/dbg/labwc-valgrind.sh ...
FROM ubuntu:26.04 AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/ubuntu.sources \
 && apt-get update \
 && apt-get build-dep -y wlroots labwc \
 && apt-get install -y --no-install-recommends ca-certificates
RUN mkdir /build && cd /build \
 && apt-get source wlroots \
 && cd wlroots-*/ \
 && meson setup b --prefix=/opt/dbg --buildtype=debug -Dwerror=false -Dexamples=false \
 && ninja -C b install
RUN cd /build \
 && apt-get source labwc \
 && cd labwc-*/ \
 && PKG_CONFIG_PATH=$(echo /opt/dbg/lib/*/pkgconfig) \
    meson setup b --prefix=/opt/dbg --buildtype=debug -Dwerror=false \
 && ninja -C b install
RUN printf '%s\n' '#!/bin/bash' \
      'export LD_LIBRARY_PATH="$(echo /opt/dbg/lib/*)"' \
      'exec valgrind --error-limit=no --num-callers=40 --track-origins=no --log-file="${RIG_OUT:-/tmp}/vg.%p" /opt/dbg/bin/labwc "$@"' \
      > /opt/dbg/labwc-valgrind.sh \
 && chmod 755 /opt/dbg/labwc-valgrind.sh

# gdb wrapper: on a crash prints the stack, the surface and the listeners left
# on its unmap signal (each command is its own -ex, so one failing does not
# stop the rest).
RUN printf '%s\n' \
      'run' 'bt 25' \
      'frame 2' 'p *surface' 'p surface->role->name' 'p surface->mapped' \
      'p surface->role_resource' 'p surface->events.unmap' \
      'set $l = surface->events.unmap.listener_list.next' \
      'p/x $l' 'info symbol ((struct wl_listener *)$l)->notify' 'set $l = $l->next' \
      'p/x $l' 'info symbol ((struct wl_listener *)$l)->notify' 'set $l = $l->next' \
      'p/x $l' 'info symbol ((struct wl_listener *)$l)->notify' 'set $l = $l->next' \
      'p/x $l' 'info symbol ((struct wl_listener *)$l)->notify' \
      'p surface->events.unmap.listener_list.prev' \
      'info symbol ((struct wl_listener *)surface->events.unmap.listener_list.prev)->notify' \
      'frame 3' 'info locals' 'frame 4' 'info locals' 'frame 5' 'info locals' \
      'kill' > /opt/dbg/gdb.cmds \
 && printf '%s\n' '#!/bin/bash' \
      'export LD_LIBRARY_PATH="$(echo /opt/dbg/lib/*)"' \
      'args=(); while IFS= read -r l; do args+=(-ex "$l"); done < /opt/dbg/gdb.cmds' \
      'exec gdb -q -batch -iex "set pagination off" -iex "set debuginfod enabled off" -iex "handle SIGPIPE nostop noprint pass" "${args[@]}" --args /opt/dbg/bin/labwc "$@"' \
      > /opt/dbg/labwc-gdb.sh \
 && chmod 755 /opt/dbg/labwc-gdb.sh

FROM pikko-rig
USER root
RUN apt-get update && apt-get install -y --no-install-recommends valgrind gdb libc6-dbg && rm -rf /var/lib/apt/lists/*
COPY --from=build /opt/dbg /opt/dbg
