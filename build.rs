fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico").set("ProductName", "Wing").set("FileDescription", "Wing");
        if let Err(e) = r.compile() {
            println!("cargo:warning=아이콘을 넣지 못함: {e}");
        }
    }
}
