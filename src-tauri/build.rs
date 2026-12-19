fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri_build::build();
    if std::env::var("CARGO_CFG_TARGET_OS")? == "linux" {
        println!("cargo:rerun-if-changed=src/display.c");
        let drm = pkg_config::probe_library("libdrm")?;
        let webkit = pkg_config::Config::new()
            .cargo_metadata(false)
            .probe("webkit2gtk-4.1")?;
        cc::Build::new()
            .includes(drm.include_paths)
            .includes(webkit.include_paths)
            .file("src/display.c")
            .compile("pard_display");
        // Only the desktop binary supplies the WebKit vblank fallback (ADR-0002).
        println!("cargo:rustc-link-arg-bin=pard=-Wl,--export-dynamic-symbol=drmWaitVBlank");
    }
    Ok(())
}
