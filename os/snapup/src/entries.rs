//! `/boot/grub/pikko-entries.cfg`: one menu entry per kernel of each bootable root. Entries name
//! versioned kernel files only (`vmlinuz-<ver>`), never the `vmlinuz` link, because a kernel
//! package can move that link under a root that is not the newest. `rootflags` follow Spike C's
//! ROOT_FLAGS: `subvol=@` for the install's own root, `subvol=@roots/<name>` for a snapshot.
use std::cmp::Ordering;
use std::io;
use std::path::Path;

/// The name of the installed root's own entry (and of its kernel folder).
pub const BASE_ROOT: &str = "@";

/// One bootable root: its name and its kernel versions, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootEntry {
    pub name: String,
    pub versions: Vec<String>,
}

/// The kernel command line of Spike C's ROOT_FLAGS, with the installer's own options.
pub fn cmdline(root_uuid: &str, name: &str) -> String {
    format!(
        "root=UUID={root_uuid} rootflags=subvol={} rw quiet splash panic=5 pikko.root={name}",
        subvol_for(name)
    )
}

/// The btrfs path (from the top level) of a root.
pub fn subvol_for(name: &str) -> String {
    if name == BASE_ROOT {
        BASE_ROOT.to_string()
    } else {
        format!("@roots/{name}")
    }
}

/// Orders kernel versions like `sort -V` for the usual `6.8.0-45-generic` form: numbers by
/// value, the rest as text.
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    fn parts(s: &str) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        let mut num = String::new();
        let mut txt = String::new();
        let flush = |num: &mut String, txt: &mut String, out: &mut Vec<(u64, String)>| {
            if !num.is_empty() || !txt.is_empty() {
                out.push((num.parse().unwrap_or(0), std::mem::take(txt)));
                num.clear();
            }
        };
        for c in s.chars() {
            if c.is_ascii_digit() {
                if !txt.is_empty() {
                    flush(&mut num, &mut txt, &mut out);
                }
                num.push(c);
            } else {
                txt.push(c);
            }
        }
        flush(&mut num, &mut txt, &mut out);
        out
    }
    parts(a).cmp(&parts(b))
}

/// Kernel versions in a root's kernel folder that have both a kernel and an initramfs, newest first.
pub fn kernel_versions(dir: &Path) -> io::Result<Vec<String>> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let name = e?.file_name().to_string_lossy().into_owned();
        if let Some(ver) = name.strip_prefix("vmlinuz-")
            && dir.join(format!("initrd.img-{ver}")).exists()
            && safe_word(ver)
        {
            v.push(ver.to_string());
        }
    }
    v.sort_by(|a, b| version_cmp(b, a));
    Ok(v)
}

/// Words that may appear in a menu file: letters, digits and `._+-@`.
pub fn safe_word(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-@".contains(c))
}

/// The menu file. Newest kernel of each root first; older ones follow as their own entries.
pub fn render(roots: &[RootEntry], root_uuid: &str) -> String {
    let mut s =
        String::from("# Written by pikko-snapup. Kernels are named by version; do not edit.\n");
    for r in roots {
        for ver in &r.versions {
            s.push_str(&format!(
                "menuentry \"Plutos ({name}, {ver})\" --id pikko-{name}-{ver} {{\n  linux /roots/{name}/vmlinuz-{ver} {cmd}\n  initrd /roots/{name}/initrd.img-{ver}\n}}\n",
                name = r.name,
                cmd = cmdline(root_uuid, &r.name),
            ));
        }
    }
    s
}
