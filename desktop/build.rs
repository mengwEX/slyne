fn main() {
    println!("cargo:rerun-if-changed=Slyne.ico");
    println!("cargo:rerun-if-changed=assets/slyne.rc");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/slyne.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the Slyne Windows icon");
    }
}
