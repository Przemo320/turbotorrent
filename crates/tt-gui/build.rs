fn main() {
    println!("cargo:rerun-if-changed=../../assets/app_icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::path::Path::new("../../assets/app_icon.ico").exists()
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/app_icon.ico")
            .set("ProductName", "TurboTorrent")
            .set("FileDescription", "TurboTorrent — klient BitTorrent dla Windows")
            .set("ProductVersion", "1.0.0")
            .set("FileVersion", "1.0.0");
        if std::env::var("HOST").unwrap_or_default().contains("linux") {
            res.set_windres_path("x86_64-w64-mingw32-windres")
                .set_ar_path("x86_64-w64-mingw32-ar");
        }
        res.compile().expect("Błąd zasobów ikony TurboTorrent");
    }
}
