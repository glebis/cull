#[cfg(all(target_os = "macos", feature = "test-support"))]
mod proof {
    use cull_lib::test_support::{fixture_copy, Job};
    use std::path::PathBuf;
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    fn root() -> PathBuf {
        PathBuf::from(std::env::var_os("CULL_PROOF_ROOT").unwrap())
    }
    #[tauri::command]
    fn develop_source(route: String) -> Result<tauri::ipc::Response, String> {
        eprintln!("source {route}");
        let path = match route.as_str() {
            "jpeg" => "camera.jpg",
            "apple" => "apple",
            "compat" => "compat",
            _ => return Err("Fixture route".into()),
        };
        std::fs::read(root().join(path))
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    }
    #[tauri::command]
    async fn develop_master(job: Job, name: String) -> Result<String, String> {
        let dir = PathBuf::from(std::env::var_os("CULL_PROOF_OUT").unwrap());
        eprintln!("export {name}");
        let path = match name.as_str() {
            "portrait" => root().join("camera.jpg"),
            "print" => root().join("../3775/test.RAF"),
            _ => return Err("Fixture name".into()),
        };
        tauri::async_runtime::spawn_blocking(move || fixture_copy(&path, &dir, &name, &job))
            .await
            .map_err(|e| e.to_string())?
    }
    pub fn start() {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let _activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            &NSString::from_str("Cull isolated export verification"),
        );
        tauri::Builder::default()
            .invoke_handler(tauri::generate_handler![develop_source, develop_master])
            .setup(|app| {
                let window = WebviewWindowBuilder::new(
                    app,
                    "main",
                    WebviewUrl::App("/?developFixture=1".into()),
                )
                .inner_size(1260., 860.)
                .title("Cull Develop • isolated fixture")
                .incognito(true)
                .focused(false)
                .on_document_title_changed(|win, title| {
                    eprintln!("title {title}");
                    if title.starts_with("DONE ") {
                        win.app_handle()
                            .exit(if title == "DONE PASS" { 0 } else { 1 });
                    }
                })
                .on_page_load(|window, event| {
                    eprintln!("load {:?} {}", event.event(), event.url());
                    if event.event() == tauri::webview::PageLoadEvent::Finished {
                        window.eval(include_str!("proof.js")).unwrap();
                    }
                })
                .build()?;

                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    for _ in 0..750 {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        if window.eval("window.__proofStep?.()").is_err() {
                            return;
                        }
                    }
                    handle.exit(2);
                });
                Ok(())
            })
            .run(tauri::generate_context!("examples/tauri.conf.json"))
            .unwrap()
    }
}
fn main() {
    #[cfg(all(target_os = "macos", feature = "test-support"))]
    proof::start();
}
