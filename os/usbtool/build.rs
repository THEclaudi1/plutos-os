// Embeds the release public key (the base64 line of os/keys/pikko-image.pub) when the file
// exists. Without it the tool has no key and refuses every image (fail closed).
use std::path::Path;

fn main() {
    let key = Path::new("../keys/pikko-image.pub");
    println!("cargo:rerun-if-changed=../keys/pikko-image.pub");
    let Ok(text) = std::fs::read_to_string(key) else {
        return;
    };
    let line = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("untrusted comment:"));
    if let Some(line) = line {
        println!("cargo:rustc-env=PIKKO_IMAGE_PUBKEY_B64={line}");
    }
}
