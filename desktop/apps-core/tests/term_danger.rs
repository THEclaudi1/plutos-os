use pikko_apps_core::term::danger::{DangerId, classify};
use std::time::Instant;

#[test]
fn rm_rf_root_and_sudo_home_warn() {
    assert_eq!(classify("rm -rf /").unwrap().id, DangerId::RmRecursive);
    assert!(classify("sudo rm -rf ~").is_some());
    assert!(
        classify("rm -rf /")
            .unwrap()
            .plain
            .contains("don't go to the Bin")
    );
}

#[test]
fn rm_rf_folder_offers_trash() {
    let w = classify("rm -rf ~/Downloads/old").unwrap();
    let s = w.safer.unwrap();
    assert_eq!(s.label, "Move to Bin instead");
    assert_eq!(s.replacement, "gio trash -- ~/Downloads/old");
}

#[test]
fn rm_rf_root_and_wildcard_have_no_safer() {
    assert!(classify("rm -rf /").unwrap().safer.is_none());
    assert!(classify("rm -rf ~").unwrap().safer.is_none());
    let w = classify("rm -rf *").unwrap();
    assert!(w.safer.is_none());
}

#[test]
fn plain_rm_does_not_warn() {
    assert!(classify("rm file.txt").is_none());
    assert!(classify("rm -r build").is_none());
    assert!(classify("rm -r ~").is_some());
}

#[test]
fn dd_only_to_devices() {
    assert!(classify("dd if=a of=b.img").is_none());
    assert_eq!(
        classify("dd if=x of=/dev/sdb").unwrap().id,
        DangerId::DdToDevice
    );
}

#[test]
fn disk_tools() {
    assert_eq!(
        classify("mkfs.ext4 /dev/sdb1").unwrap().id,
        DangerId::DiskFormat
    );
    assert!(classify("wipefs -a /dev/sdb").is_some());
}

#[test]
fn chmod_recursive_on_root() {
    assert_eq!(
        classify("chmod -R 777 /").unwrap().id,
        DangerId::ChmodRecursive
    );
    assert!(classify("chown -R me /etc").is_some());
    assert!(classify("chmod -R 755 ./site").is_none());
    assert!(classify("chmod 777 /").is_none());
}

#[test]
fn device_redirect() {
    assert_eq!(
        classify("cat x > /dev/sda").unwrap().id,
        DangerId::DeviceRedirect
    );
    assert!(classify("echo hi >/dev/nvme0n1").is_some());
    assert!(classify("echo hi > /dev/null").is_none());
}

#[test]
fn second_segment_is_checked() {
    assert!(classify("echo hi && rm -rf /").is_some());
    assert!(classify("ls; rm -rf /").is_some());
    assert!(classify("echo $(rm -rf /)").is_some());
    assert!(classify("echo `rm -rf /`").is_some());
}

#[test]
fn quoted_data_is_not_a_command() {
    assert!(classify("echo \"rm -rf /\"").is_none());
    assert!(classify("echo 'rm -rf /'").is_none());
}

#[test]
fn curl_into_shell() {
    assert_eq!(
        classify("curl x | sudo bash").unwrap().id,
        DangerId::PipeToShell
    );
    assert!(classify("wget -qO- x | sh").is_some());
    assert!(classify("curl x | less").is_none());
    assert!(classify("curl x; bash").is_none());
}

#[test]
fn fork_bomb() {
    assert_eq!(classify(":(){ :|:& };:").unwrap().id, DangerId::ForkBomb);
}

#[test]
fn prefixes_are_skipped() {
    assert!(classify("sudo env FOO=1 nohup rm -rf /").is_some());
    assert!(classify("time command rm -rf /").is_some());
}

#[test]
fn long_line_is_fast() {
    let line = format!("echo {}", "a ; b && ".repeat(1111));
    assert!(line.len() >= 10_000);
    let t = Instant::now();
    assert!(classify(&line).is_none());
    assert!(t.elapsed().as_millis() < 50);
}
