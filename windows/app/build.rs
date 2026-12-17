// Embeds the Windows manifest that asks for administrator rights. Shrinking C:
// and writing a USB stick both need them.
fn main() {
    println!("cargo:rerun-if-changed=assistant.rc");
    println!("cargo:rerun-if-changed=assistant.manifest");
    #[cfg(windows)]
    {
        embed_resource::compile("assistant.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
