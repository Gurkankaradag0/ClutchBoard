//! Embeds the icon and version information Windows shows for the executable, its shortcuts and
//! the taskbar.

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The version fields come from CARGO_PKG_VERSION.
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/icons/icon.ico")
            .set("ProductName", "ClutchBoard")
            // Task Manager names the process by its description.
            .set("FileDescription", "ClutchBoard")
            .set("CompanyName", "Gürkan Karadağ")
            .set("LegalCopyright", "Gürkan Karadağ")
            .set("OriginalFilename", "clutchboard.exe")
            .set("InternalName", "clutchboard");
        if let Err(error) = resource.compile() {
            panic!("Windows resources not embedded: {error}");
        }
    }
}
