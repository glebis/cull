fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/develop.m");
        println!("cargo:rerun-if-changed=src/master.m");
        cc::Build::new()
            .file("src/master.m")
            .opt_level(3)
            .flag("-fno-strict-aliasing")
            .file("src/develop.m")
            .flag("-fobjc-arc")
            .compile("cull_develop");
        for framework in ["CoreImage", "CoreGraphics", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    tauri_build::build()
}
