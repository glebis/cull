#![cfg(target_os = "macos")]

use std::process::Command;

#[test]
fn pdf_worker_reports_pages_renders_png_and_rejects_bad_requests() {
    let run = |index: &str, edge: &str| {
        Command::new(env!("CARGO_BIN_EXE_cull"))
            .args([
                "--cull-pdf-worker",
                index,
                edge,
                "tests/fixtures/pdf/crops.pdf",
            ])
            .output()
            .unwrap()
    };
    let metrics = run("0", "0");
    assert!(metrics.status.success());
    assert_eq!(
        String::from_utf8(metrics.stdout).unwrap().lines().count(),
        4
    );
    for index in ["0", "1", "2", "3"] {
        let page = run(index, "512");
        assert!(page.status.success());
        let img =
            image::load_from_memory_with_format(&page.stdout, image::ImageFormat::Png).unwrap();
        assert_eq!(img.width().max(img.height()), 512);
    }
    for (index, edge) in [("4", "512"), ("0", "4097"), ("bad", "20")] {
        assert!(!run(index, edge).status.success());
    }
}
