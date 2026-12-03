//! Embeds `assets/hangar.ico` as the program's icon resource on Windows, so the taskbar,
//! Alt+Tab and Explorer show Hangar's logo. Other systems take the window icon at run time.

fn main() {
    println!("cargo:rerun-if-changed=assets/hangar.rc");
    println!("cargo:rerun-if-changed=assets/hangar.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && let Err(e) =
            embed_resource::compile("assets/hangar.rc", embed_resource::NONE).manifest_optional()
    {
        // A build without the icon still runs; the window icon is set at start anyway.
        println!("cargo:warning=the Windows icon resource was not embedded: {e}");
    }
}
