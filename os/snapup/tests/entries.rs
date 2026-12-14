use pikko_snapup::entries::*;

#[test]
fn versions_sort_numerically_newest_first() {
    let d = tempfile::tempdir().unwrap();
    for v in ["6.8.0-9-generic", "6.8.0-45-generic", "6.10.0-1-generic"] {
        std::fs::write(d.path().join(format!("vmlinuz-{v}")), b"k").unwrap();
        std::fs::write(d.path().join(format!("initrd.img-{v}")), b"i").unwrap();
    }
    std::fs::write(d.path().join("vmlinuz-6.9.0-1-generic"), b"k").unwrap(); // no initramfs: not bootable
    assert_eq!(
        kernel_versions(d.path()).unwrap(),
        ["6.10.0-1-generic", "6.8.0-45-generic", "6.8.0-9-generic"]
    );
}

#[test]
fn rootflags_follow_root_flags() {
    assert_eq!(subvol_for("@"), "@");
    assert_eq!(subvol_for("u12"), "@roots/u12");
    assert!(cmdline("abc-1", "u12").contains("root=UUID=abc-1 rootflags=subvol=@roots/u12 rw"));
}

#[test]
fn words_that_could_break_a_menu_are_refused() {
    for bad in ["", ".hidden", "a b", "a/b", "a\"b", "a;b", "../x"] {
        assert!(!safe_word(bad), "{bad:?}");
    }
    assert!(safe_word("u1000") && safe_word("@") && safe_word("6.8.0-45-generic"));
}

#[test]
fn the_installed_roots_menu_boots_its_own_versioned_kernel_from_roots_at() {
    let menu = render(
        &[RootEntry {
            name: "@".into(),
            versions: vec!["6.8.0-2-generic".into(), "6.8.0-1-generic".into()],
        }],
        "abc-1",
    );
    assert!(
        menu.contains(
            "linux /roots/@/vmlinuz-6.8.0-2-generic root=UUID=abc-1 rootflags=subvol=@ rw"
        ),
        "{menu}"
    );
    assert!(
        menu.contains("initrd /roots/@/initrd.img-6.8.0-2-generic\n"),
        "{menu}"
    );
    assert!(menu.contains("--id pikko-@-6.8.0-1-generic"), "{menu}");
    assert!(
        !menu.contains("/boot/vmlinuz") && !menu.contains("/roots/@/vmlinuz "),
        "{menu}"
    );
}
