# One command per line, typed on the serial console by install-screenshot.sh (DEBUG_CMDS).
echo ===DBG-START
id; cat /proc/cmdline | tr ' ' '\n' | grep -i pikko
ls -la /run/user/1000/ /run/user/1000/pikko
cat /run/user/1000/pikko/apps.env /run/user/1000/pikko/trusted.env
dpkg -l | grep -iE 'qt6-wayland|libqt6wayland|calamares|libqt6core' | cut -c1-120
ls /usr/lib/x86_64-linux-gnu/qt6/plugins/ /usr/lib/x86_64-linux-gnu/qt6/plugins/wayland-shell-integration
sudo env XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1 QT_QPA_PLATFORM=wayland QT_LOGGING_RULES='qt.qpa.*=true;qt.qpa.wayland*=true' timeout 40 calamares -d 2>&1 | head -80
env XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1 QT_QPA_PLATFORM=wayland QT_LOGGING_RULES='qt.qpa.wayland*=true' timeout 20 calamares -d 2>&1 | head -40
which wayland-info weston-info; ls /usr/libexec/pikko /run/pikko-installer
sudo journalctl -b --no-pager | grep -iE 'pikko-installer|pikko-install' | cut -c1-200 | tail -20
echo ===DBG-END
