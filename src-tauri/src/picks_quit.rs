use std::collections::BTreeSet;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

#[derive(Default)]
pub(crate) struct Guard(Mutex<Pending>);

#[derive(Default)]
struct Pending {
    dirty: BTreeSet<String>,
    approved: BTreeSet<String>,
    requested: Option<String>,
}

impl Pending {
    fn next(&self) -> Option<&str> {
        // A repeated quit must not switch the recipient of an open dialog.
        self.requested.as_deref().or_else(|| {
            self.dirty
                .difference(&self.approved)
                .next()
                .map(String::as_str)
        })
    }

    fn update(&mut self, label: &str, unsaved: bool) {
        self.approved.remove(label);
        if unsaved {
            self.dirty.insert(label.to_owned());
        } else {
            self.dirty.remove(label);
        }
    }

    fn respond(&mut self, label: &str, quit: bool) -> Result<(), String> {
        if self.requested.as_deref() != Some(label) {
            return Err("No pending quit request".into());
        }
        self.requested = None;
        if quit {
            self.approved.insert(label.to_owned());
        } else {
            // Cancel in a second window also protects the first window again.
            self.approved.clear();
        }
        Ok(())
    }
}

pub(crate) fn needs_prompt(app: &AppHandle) -> bool {
    app.try_state::<Guard>()
        .is_some_and(|guard| guard.0.lock().unwrap().next().is_some())
}

pub(crate) fn forget(app: &AppHandle, label: &str) {
    if let Some(guard) = app.try_state::<Guard>() {
        let mut pending = guard.0.lock().unwrap();
        pending.update(label, false);
        if pending.requested.as_deref() == Some(label) {
            pending.requested = None;
            pending.approved.clear();
        }
    }
}

pub(crate) fn prompt(app: &AppHandle) {
    let label = {
        let guard = app.state::<Guard>();
        let mut pending = guard.0.lock().unwrap();
        let Some(label) = pending.next().map(str::to_owned) else {
            return;
        };
        pending.requested = Some(label.clone());
        label
    };
    if label == "main" {
        crate::reveal_main_window(app);
    } else if let Some(window) = app.get_webview_window(&label) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if let Err(error) = app.emit_to(label.as_str(), "picks-quit-requested", &label) {
        crate::safe_eprintln!("[picks] Could not request quit confirmation: {error}");
    }
}

#[tauri::command]
pub(crate) fn set_picks_unsaved(window: WebviewWindow, unsaved: bool) {
    window
        .state::<Guard>()
        .0
        .lock()
        .unwrap()
        .update(window.label(), unsaved);
}

#[tauri::command]
pub(crate) fn finish_picks_quit(window: WebviewWindow, quit: bool) -> Result<(), String> {
    window
        .state::<Guard>()
        .0
        .lock()
        .unwrap()
        .respond(window.label(), quit)?;
    if quit {
        // ExitRequested checks for outstanding changes in other windows.
        window.app_handle().exit(0);
    }
    Ok(())
}

// AppKit's Quit menu, Cmd-Q and Dock Quit can bypass Tauri's ExitRequested.
// Supply the optional NSApplicationDelegate veto on Tao's existing delegate.
#[cfg(target_os = "macos")]
pub(crate) fn install(app: &AppHandle) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply as Reply};
    use std::sync::OnceLock;

    static HANDLE: OnceLock<AppHandle> = OnceLock::new();
    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &NSApplication) -> Reply {
        if let Some(app) = HANDLE.get().filter(|app| needs_prompt(app)) {
            prompt(app);
            return Reply::TerminateCancel;
        }
        Reply::TerminateNow
    }

    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
        return;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let class = object.class();
    let selector = objc2::sel!(applicationShouldTerminate:);
    if class.instance_method(selector).is_some() {
        crate::safe_eprintln!("[picks] Existing termination delegate retained");
        return;
    }
    let _ = HANDLE.set(app.clone());
    // SAFETY: macOS NSUInteger is 64-bit. The method takes self, _cmd and
    // NSApplication and returns NSApplicationTerminateReply (Q@:@). Adding
    // a method cannot replace an existing implementation on this class.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            (class as *const AnyClass).cast_mut(),
            selector,
            std::mem::transmute::<
                extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> Reply,
                Imp,
            >(should_terminate),
            c"Q@:@".as_ptr(),
        )
    };
    if !added.as_bool() {
        crate::safe_eprintln!("[picks] Could not install termination delegate");
    }
}

#[cfg(test)]
mod tests {
    use super::Pending;

    #[test]
    fn only_the_prompted_window_can_confirm() {
        let mut p = Pending::default();
        p.update("main", true);
        assert!(p.respond("main", true).is_err());
        p.requested = Some("main".into());
        assert!(p.respond("window-2", true).is_err());
        assert_eq!(p.next(), Some("main"));
        p.respond("main", true).unwrap();
        assert_eq!(p.next(), None);
        p.update("main", true);
        assert_eq!(p.next(), Some("main"));
    }

    #[test]
    fn repeated_quit_keeps_the_current_recipient_until_cancel() {
        let mut p = Pending::default();
        p.update("window-2", true);
        p.requested = Some("window-2".into());
        p.update("main", true);
        assert_eq!(p.next(), Some("window-2"));
        assert!(p.respond("main", true).is_err());
        p.respond("window-2", false).unwrap();
        assert_eq!(p.next(), Some("main"));
    }

    #[test]
    fn cancelling_later_restores_protection_for_earlier_windows() {
        let mut p = Pending::default();
        p.update("main", true);
        p.update("window-2", true);
        p.requested = Some("main".into());
        p.respond("main", true).unwrap();
        assert_eq!(p.next(), Some("window-2"));
        p.requested = Some("window-2".into());
        p.respond("window-2", false).unwrap();
        assert_eq!(p.next(), Some("main"));
        p.update("main", false);
        assert_eq!(p.next(), Some("window-2"));
        p.update("window-2", false);
        assert_eq!(p.next(), None);
    }
}
