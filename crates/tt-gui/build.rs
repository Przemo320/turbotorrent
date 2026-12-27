fn main() {
    println!("cargo:rerun-if-changed=../../assets/app_icon.ico");
    println!("cargo:rerun-if-env-changed=TT_APP_VERSION");
    let ver = std::env::var("TT_APP_VERSION")
        .ok()
        .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    println!("cargo:rustc-env=TT_APP_VERSION={ver}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::path::Path::new("../../assets/app_icon.ico").exists()
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/app_icon.ico")
            .set("ProductName", "TurboTorrent")
            .set("FileDescription", "TurboTorrent — klient BitTorrent dla Windows")
            .set("ProductVersion", &ver)
            .set("FileVersion", &ver);
        if std::env::var("HOST").unwrap_or_default().contains("linux") {
            res.set_windres_path("x86_64-w64-mingw32-windres")
                .set_ar_path("x86_64-w64-mingw32-ar");
        }
        res.compile().expect("Błąd zasobów ikony TurboTorrent");
    }
}
