// Programmsymbol und Versionsinfos in die Windows-exe einbetten.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "App-Umgebung");
        res.set("FileDescription", "App-Umgebung – Rust-Apps als Tabs");
        // Quelle für Updates in der App-Umgebung
        res.set("Repository", env!("CARGO_PKG_REPOSITORY"));
        if !cfg!(windows) {
            res.set_windres_path("x86_64-w64-mingw32-windres");
            res.set_ar_path("x86_64-w64-mingw32-ar");
        }
        // Nur für die Umgebung selbst, nicht für die Prüflinge in examples/
        if let Err(e) = res.compile_for("app-umgebung") {
            println!("cargo:warning=Programmsymbol nicht eingebettet: {e}");
        }
    }
}
