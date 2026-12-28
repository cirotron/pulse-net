fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/SUBSYSTEM:WINDOWS");
            println!("cargo:rustc-link-arg-bins=/ENTRY:mainCRTStartup");
        } else {
            println!("cargo:rustc-link-arg-bins=-mwindows");
        }
        #[cfg(windows)]
        {
            println!("cargo:rerun-if-changed=assets/pulse-net.ico");
            let mut res = winresource::WindowsResource::new();
            res.set_icon_with_id("assets/pulse-net.ico", "1");
            if let Err(e) = res.compile() {
                panic!("No se pudo compilar el recurso de icono Windows: {}", e);
            }
        }
    }
}
