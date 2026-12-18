fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Speed Download Manager");
        res.set("FileDescription", "Speed Download Manager");
        res.set("CompanyName", "Muhammad Khairil");
        res.set("LegalCopyright", "Muhammad Khairil (@karfeedd) - Gratis");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon resource failed: {}", e);
        }
    }
}
