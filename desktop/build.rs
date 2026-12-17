fn main() {
    println!("cargo:rerun-if-changed=assets/relay.ico");
    println!("cargo:rerun-if-changed=assets/relay.rc");
    println!("cargo:rerun-if-env-changed=RELAY_DESKTOP_WINDOWS_PACKAGE_PREVIEW");
    println!("cargo:rustc-check-cfg=cfg(relay_windows_icon)");
    // Native Windows build embeds the same brand as the tray and package metadata.
    // Cross-target cargo check from another OS doesn't require a Windows resource compiler.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/relay.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the Relay Windows icon");
        println!("cargo:rustc-cfg=relay_windows_icon");
    }
}
