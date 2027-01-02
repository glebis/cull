fn main() {
    println!("cargo:rustc-check-cfg=cfg(cull_native_smoke)");
    println!("cargo:rerun-if-env-changed=CULL_NATIVE_INTERACTION_SMOKE");
    if std::env::var("CULL_NATIVE_INTERACTION_SMOKE").as_deref() == Ok("1")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
    {
        println!("cargo:rustc-cfg=cull_native_smoke");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/develop.m");
        println!("cargo:rerun-if-changed=src/master.m");
        println!("cargo:rerun-if-changed=src/pdf.m");
        println!("cargo:rerun-if-changed=src/thumbnail.m");
        println!("cargo:rerun-if-changed=src/export_metadata.m");
        println!("cargo:rerun-if-changed=src/orientation.m");
        println!("cargo:rustc-link-lib=framework=Vision");
        cc::Build::new()
            .file("src/orientation.m")
            .file("src/pdf.m")
            .file("src/thumbnail.m")
            .file("src/export_metadata.m")
            .file("src/master.m")
            .opt_level(3)
            .flag("-fno-strict-aliasing")
            .file("src/develop.m")
            .flag("-fobjc-arc")
            .compile("cull_develop");
        for framework in ["CoreImage", "CoreGraphics", "ImageIO", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    tauri_build::build()
}
