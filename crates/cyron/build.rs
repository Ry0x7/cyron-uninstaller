//! Embeds the application icon and the Windows VERSIONINFO block that
//! `npm run verify:metadata` audits on every release build.
fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../assets/icons/icon.ico")
        .set("OriginalFilename", "cyron.exe")
        .set("InternalName", "cyron.exe")
        .set("FileDescription", "Windows Application Uninstaller, Disk Analyzer & Cleaner")
        .set("ProductName", "Cyron Uninstaller")
        .set("CompanyName", "Chryypt")
        .set("LegalCopyright", "Copyright © 2026 Chryypt");
    if let Err(error) = resource.compile() {
        panic!("could not embed Windows resources: {error}");
    }
}
