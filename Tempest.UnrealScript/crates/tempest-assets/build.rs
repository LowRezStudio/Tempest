// upk.exe's version resource. Code signing (.signpath) requires every signed exe to carry the
// product name and the version of the app it ships with: the Studio's bundle.sh passes it as
// TEMPEST_VERSION, the launcher and CI write it afterwards (Tempest.Launcher/scripts/stamp-version.js).
fn main() {
    println!("cargo:rerun-if-env-changed=TEMPEST_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("TEMPEST_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Tempest");
    res.set("FileDescription", "Tempest upk");
    res.set("CompanyName", "LowRezStudio");
    res.set("ProductVersion", &version);
    res.set("FileVersion", &version);
    if let Err(e) = res.compile() {
        println!("cargo:warning=upk.exe gets no version resource: {e}");
    }
}
