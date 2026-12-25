fn main() {
    println!("cargo:rerun-if-changed=assets/stream.ico");

    // The build script runs on the host, so check the target rather than
    // `cfg!(windows)`: this also covers a Windows cross-build from Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // A browser build has no Windows executable to embed an icon into.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".into());
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/stream.ico")
        .set("ProductName", "Stream")
        .set("FileDescription", "Stream - procedural 3D workspace")
        .set("OriginalFilename", "Stream.exe")
        .set("CompanyName", "Stream")
        .set("LegalCopyright", "MIT licensed")
        .set("FileVersion", &format!("{version}.0"))
        .set("ProductVersion", &format!("{version}.0"));
    resource
        .compile()
        .expect("failed to embed the Windows icon and version metadata");
}
