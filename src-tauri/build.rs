fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/pdf.m");
        cc::Build::new()
            .file("src/pdf.m")
            .flag("-fobjc-arc")
            .compile("cull_pdf");
        for framework in ["CoreGraphics", "ImageIO", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    tauri_build::build()
}
