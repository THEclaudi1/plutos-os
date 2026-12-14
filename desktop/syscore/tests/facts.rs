use pikko_syscore::facts::*;

#[test]
fn secure_boot_bytes() {
    assert_eq!(secure_boot(&[6, 0, 0, 0, 1]), Some(true));
    assert_eq!(secure_boot(&[6, 0, 0, 0, 0]), Some(false));
    assert_eq!(secure_boot(&[]), None);
    assert_eq!(secure_boot(&[6, 0, 0, 0]), None);
}

#[test]
fn firewall_conf() {
    assert_eq!(firewall_enabled("# c\nENABLED=yes\nIPV6=yes\n"), Some(true));
    assert_eq!(firewall_enabled("ENABLED=no\n"), Some(false));
    assert_eq!(firewall_enabled("IPV6=yes\n"), None);
}

const LVM_MOUNTINFO: &str = "\
24 1 253:1 / / rw,relatime shared:1 - ext4 /dev/mapper/vgpikko-root rw\n\
25 24 259:1 / /boot/efi rw,relatime shared:2 - vfat /dev/nvme0n1p1 rw\n";

fn node(name: &str, uuid: &str, slaves: &[&str]) -> DmNode {
    DmNode {
        name: name.into(),
        uuid: uuid.into(),
        slaves: slaves.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn lvm_on_luks_is_encrypted() {
    let nodes = [
        node("vgpikko-root", "LVM-abc", &["cryptroot"]),
        node("cryptroot", "CRYPT-LUKS2-0123-cryptroot", &["nvme0n1p3"]),
    ];
    assert_eq!(root_encryption(LVM_MOUNTINFO, &nodes), Tri::Yes);
}

#[test]
fn plain_root_is_not_encrypted() {
    let m = "24 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw\n";
    assert_eq!(root_encryption(m, &[]), Tri::No);
    // LVM without LUKS underneath is not encrypted either.
    let nodes = [node("vgpikko-root", "LVM-abc", &["nvme0n1p3"])];
    assert_eq!(root_encryption(LVM_MOUNTINFO, &nodes), Tri::No);
}

#[test]
fn unreadable_mountinfo_is_unknown() {
    assert_eq!(root_encryption("", &[]), Tri::Unknown);
    assert_eq!(root_encryption("garbage", &[]), Tri::Unknown);
    // Mapper root that the node list does not describe.
    assert_eq!(root_encryption(LVM_MOUNTINFO, &[]), Tri::Unknown);
}

#[test]
fn about_title_converted_and_image() {
    let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nVERSION_ID=\"26.04\"\n";
    assert_eq!(
        about_title(ubuntu, "Desktop"),
        "Plutos OS Desktop on Ubuntu 26.04 LTS"
    );
    let pikko = "NAME=\"Plutos OS\"\nID=pikko\nVERSION_ID=\"1\"\n";
    assert_eq!(about_title(pikko, "Desktop"), "Plutos OS Desktop");
}

#[test]
fn hardware_memory_one_decimal() {
    let cpu = "processor\t: 0\nmodel name\t: AMD Ryzen 5 5600U\nprocessor\t: 1\nmodel name\t: AMD Ryzen 5 5600U\n";
    let mem = "MemTotal:        7970000 kB\nMemFree:  100 kB\n";
    let h = hardware(cpu, mem, Some("ThinkPad E14\n"));
    assert_eq!(h.cpu, "AMD Ryzen 5 5600U");
    assert_eq!(h.memory, "7.6 GB");
    assert_eq!(h.model.as_deref(), Some("ThinkPad E14"));
    assert_eq!(hardware(cpu, mem, None).model, None);
}
