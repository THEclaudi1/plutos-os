use std::path::{Path, PathBuf};

use pikko_app_bridge::roots::Roots;

fn roots() -> Roots {
    Roots {
        home: PathBuf::from("/home/kavin"),
        drives: vec![],
    }
}

#[test]
fn sibling_prefix_is_not_inside() {
    let r = roots();
    assert!(r.contains(Path::new("/home/kavin")));
    assert!(r.contains(Path::new("/home/kavin/Documents/a.txt")));
    assert!(!r.contains(Path::new("/home/kavin2")));
    assert!(!r.contains(Path::new("/home/kavin2/a.txt")));
    assert!(!r.contains(Path::new("/home")));
}

#[test]
fn drive_mount_is_inside() {
    let r = roots();
    assert!(!r.contains(Path::new("/media/kavin/USB/a.txt")));
    let r = r.with_drives(vec![PathBuf::from("/media/kavin/USB")]);
    assert!(r.contains(Path::new("/media/kavin/USB")));
    assert!(r.contains(Path::new("/media/kavin/USB/photos/a.jpg")));
    assert!(!r.contains(Path::new("/media/kavin/USB2/a.jpg")));
    assert!(r.contains(Path::new("/home/kavin/x")), "home stays");
    // Taking the drive away takes its folders out.
    let r = r.with_drives(vec![]);
    assert!(!r.contains(Path::new("/media/kavin/USB/a.jpg")));
}

#[test]
fn etc_is_outside() {
    let r = roots().with_drives(vec![PathBuf::from("/media/kavin/USB")]);
    for p in [
        "/etc/passwd",
        "/",
        "/proc/self",
        "/home/kavin/../../etc",
        "relative/path",
        "",
    ] {
        assert!(!r.contains(Path::new(p)), "{p}");
    }
}
