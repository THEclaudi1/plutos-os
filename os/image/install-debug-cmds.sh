echo ===DBG-START
dpkg -l | grep -i qml6 | cut -c1-100
ls /usr/lib/x86_64-linux-gnu/qt6/qml /usr/lib/x86_64-linux-gnu/qt6/qml/QtQuick | tr '\n' ' '
sudo ls -la /root/.cache/calamares/ /run/pikko-installer /usr/share/pikko-live/calamares/branding/pikko | head -60
sudo grep -iE 'qml|notes|error|warn|fail' /root/.cache/calamares/session.log | cut -c1-250 | tail -40
sudo journalctl -b --no-pager -o cat | grep -iE 'qml|Notes|file:///' | cut -c1-250 | tail -30
echo ===DBG-END
