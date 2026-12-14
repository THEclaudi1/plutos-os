#!/bin/bash
# pikko-branding package and pikko-boot-theme test. Runs as root in the test image.
# Exits 0 and prints "BRANDING TEST OK" when every check passes.
set -u
export PIKKO_BOOT_THEME_NO_REGEN=1
FAILS=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1 ($2)"; FAILS=$((FAILS+1)); }
check() { local name=$1; shift; local why; if why=$("$@" 2>&1); then pass "$name"; else fail "$name" "$(echo "$why" | tail -n 5 | tr '\n' ' ')"; fi; }

DEB=$(ls /pkg/pikko-branding_*_all.deb 2>/dev/null | head -n 1)
BIN=/usr/sbin/pikko-boot-theme
PLY=/usr/share/plymouth/themes/pikko/pikko.plymouth
DROPIN=/etc/default/grub.d/90-pikko.cfg

# Hash of everything the helper may touch (names, kinds, link targets, contents).
tree_hash() {
  { find /etc/default /var/lib/dpkg/alternatives /etc/alternatives /usr/share/plymouth/themes/default.plymouth \
      /var/lib/pikko-boot-theme -xdev -printf '%p %y %l\n' 2>/dev/null
    find /etc/default /var/lib/dpkg/alternatives /var/lib/pikko-boot-theme -xdev -type f -exec sha256sum {} + 2>/dev/null
  } | LC_ALL=C sort | sha256sum | cut -d' ' -f1
}

if [ -z "$DEB" ] || ! dpkg -i "$DEB" >/tmp/dpkg-i.log 2>&1; then
  fail package_installs "no package or dpkg -i failed: $(tail -n 3 /tmp/dpkg-i.log 2>/dev/null)"
  echo "BRANDING TEST FAILED ($FAILS)"; exit 1
fi
mkdir -p /etc/default/grub.d

t_dry_run() {
  local before after
  before=$(tree_hash)
  $BIN --dry-run enable >/tmp/dry.out 2>&1 || { cat /tmp/dry.out; return 1; }
  $BIN --dry-run disable >>/tmp/dry.out 2>&1 || { cat /tmp/dry.out; return 1; }
  after=$(tree_hash)
  [ "$before" = "$after" ] || { echo "tree changed"; return 1; }
  grep -q '^Would:' /tmp/dry.out || { echo "dry run printed no plan"; return 1; }
  [ ! -e $DROPIN ] || { echo "drop-in exists"; return 1; }
}
check dry_run_changes_nothing t_dry_run

t_enable() {
  $BIN enable >/tmp/en.out 2>&1 || { cat /tmp/en.out; return 1; }
  update-alternatives --query default.plymouth | grep -qx "Value: $PLY" || { echo "alternative not pikko"; return 1; }
  [ "$(readlink -f /usr/share/plymouth/themes/default.plymouth)" = "$PLY" ] || { echo "link not pikko"; return 1; }
  local keys; keys=$(sed -n 's/^\([A-Z_]*\)=.*/\1/p' $DROPIN | sort | tr '\n' ' ')
  [ "$keys" = "GRUB_DEFAULT GRUB_SAVEDEFAULT GRUB_THEME GRUB_TIMEOUT GRUB_TIMEOUT_STYLE " ] || { echo "keys: $keys"; return 1; }
  grep -qx 'GRUB_THEME=/usr/share/grub/themes/pikko/theme.txt' $DROPIN || return 1
  grep -qx 'GRUB_TIMEOUT_STYLE=menu' $DROPIN && grep -qx 'GRUB_TIMEOUT=5' $DROPIN \
    && grep -qx 'GRUB_DEFAULT=saved' $DROPIN && grep -qx 'GRUB_SAVEDEFAULT=true' $DROPIN || { echo "values wrong"; return 1; }
  # btrfs: four keys, no GRUB_SAVEDEFAULT (a fake findmnt stands in for a btrfs /boot).
  mkdir -p /tmp/fakebin
  printf '#!/bin/sh\necho btrfs\n' > /tmp/fakebin/findmnt; chmod +x /tmp/fakebin/findmnt
  PATH=/tmp/fakebin:$PATH $BIN enable >/dev/null 2>&1 || return 1
  keys=$(sed -n 's/^\([A-Z_]*\)=.*/\1/p' $DROPIN | sort | tr '\n' ' ')
  [ "$keys" = "GRUB_DEFAULT GRUB_THEME GRUB_TIMEOUT GRUB_TIMEOUT_STYLE " ] || { echo "btrfs keys: $keys"; return 1; }
  $BIN enable >/dev/null 2>&1   # back to the non-btrfs drop-in
  $BIN disable >/dev/null 2>&1
}
check enable_sets_alternative_and_drop_in t_enable

t_twice() {
  $BIN enable >/dev/null 2>&1 || return 1
  local a b; a=$(tree_hash)
  $BIN enable >/tmp/en2.out 2>&1 || { cat /tmp/en2.out; return 1; }
  b=$(tree_hash)
  [ "$a" = "$b" ] || { echo "second enable changed the tree"; return 1; }
  $BIN disable >/dev/null 2>&1
}
check enable_twice_is_identical t_twice

t_disable() {
  local before after
  # Start 0: a bare system with no other boot theme registered.
  before=$(tree_hash)
  $BIN enable >/dev/null 2>&1 || return 1
  $BIN disable >/tmp/dis0.out 2>&1 || { cat /tmp/dis0.out; return 1; }
  after=$(tree_hash)
  [ "$before" = "$after" ] || { echo "bare start: tree differs"; return 1; }
  # Stand-ins for Ubuntu's own themes.
  local t
  for t in a:100 b:150; do
    mkdir -p "/usr/share/plymouth/themes/fake-${t%%:*}"
    : > "/usr/share/plymouth/themes/fake-${t%%:*}/fake.plymouth"
    update-alternatives --install /usr/share/plymouth/themes/default.plymouth default.plymouth \
      "/usr/share/plymouth/themes/fake-${t%%:*}/fake.plymouth" "${t##*:}" >/dev/null 2>&1
  done
  # Start 1: automatic mode (as installed).
  update-alternatives --auto default.plymouth >/dev/null 2>&1
  before=$(tree_hash)
  $BIN enable >/dev/null 2>&1 || return 1
  $BIN disable >/tmp/dis.out 2>&1 || { cat /tmp/dis.out; return 1; }
  after=$(tree_hash)
  [ "$before" = "$after" ] || { echo "auto start: tree differs"; return 1; }
  [ ! -e $DROPIN ] || { echo "drop-in left"; return 1; }
  update-alternatives --query default.plymouth | grep -q "Alternative: $PLY" && { echo "pikko alternative left"; return 1; }
  # Start 2: a hand-picked alternative must come back as picked.
  local other; other=$(update-alternatives --query default.plymouth | sed -n 's/^Alternative: //p' | grep -v pikko | tail -n 1)
  [ -n "$other" ] || { echo "no other alternative to pick"; return 1; }
  update-alternatives --set default.plymouth "$other" >/dev/null 2>&1
  before=$(tree_hash)
  $BIN enable >/dev/null 2>&1 || return 1
  $BIN disable >/dev/null 2>&1 || return 1
  after=$(tree_hash)
  [ "$before" = "$after" ] || { echo "manual start: tree differs"; return 1; }
  update-alternatives --query default.plymouth | grep -qx "Value: $other" || { echo "previous pick not restored"; return 1; }
  update-alternatives --auto default.plymouth >/dev/null 2>&1
  $BIN disable >/dev/null 2>&1   # disable when already off is fine
}
check disable_restores_previous_alternative_and_removes_drop_in t_disable

t_status() {
  [ "$($BIN status)" = disabled ] || { echo "expected disabled at start"; return 1; }
  $BIN enable >/dev/null 2>&1 || return 1
  [ "$($BIN status)" = enabled ] || { echo "expected enabled"; return 1; }
  $BIN disable >/dev/null 2>&1 || return 1
  [ "$($BIN status)" = disabled ] || { echo "expected disabled after disable"; return 1; }
}
check status_reports_both_states t_status

t_package() {
  local d; d=$(mktemp -d)
  dpkg-deb -e "$DEB" "$d" || return 1
  local extra; extra=$(ls "$d" | grep -E '^(preinst|postinst|prerm|postrm|config)$' || true)
  [ -z "$extra" ] || { echo "maintainer scripts: $extra"; return 1; }
  dpkg-deb -f "$DEB" Architecture | grep -qx all || { echo "arch"; return 1; }
  dpkg-deb -f "$DEB" Depends | grep -q 'plymouth, plymouth-label, grub-common' || { echo "Depends"; return 1; }
  dpkg-deb -f "$DEB" Recommends | grep -q 'fonts-inter' || { echo "Recommends"; return 1; }
  local c; c=$(dpkg -c "$DEB")
  for p in ./usr/share/plymouth/themes/pikko/pikko.plymouth ./usr/share/grub/themes/pikko/theme.txt ./usr/sbin/pikko-boot-theme; do
    echo "$c" | grep -q " $p\$" || { echo "missing $p"; return 1; }
  done
  # Installing changed nothing about the boot: no drop-in, no alternative.
  [ ! -e $DROPIN ] || { echo "install wrote the drop-in"; return 1; }
  update-alternatives --query default.plymouth | grep -q "Alternative: $PLY" && { echo "install registered the alternative"; return 1; }
  lintian --fail-on error "$DEB" || return 1
  # Purge leaves /etc/default/grub.d alone.
  echo marker > /etc/default/grub.d/10-test.cfg
  local before after; before=$(find /etc/default/grub.d -type f -exec sha256sum {} + | sort | sha256sum)
  dpkg -P pikko-branding >/tmp/purge.log 2>&1 || { cat /tmp/purge.log; return 1; }
  after=$(find /etc/default/grub.d -type f -exec sha256sum {} + | sort | sha256sum)
  [ "$before" = "$after" ] || { echo "purge touched /etc/default/grub.d"; return 1; }
  [ ! -e /usr/sbin/pikko-boot-theme ] || { echo "files left after purge"; return 1; }
}
check package_has_no_maintainer_scripts_and_installs_clean t_package

if [ "$FAILS" -eq 0 ]; then echo "BRANDING TEST OK"; exit 0; fi
echo "BRANDING TEST FAILED ($FAILS)"; exit 1
