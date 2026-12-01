//! Desktop/Tauri app controls on macOS (hiding, Dock icon, opened links, claiming URL schemes).
//! Headless AppKit queries (`is_active`, `activate`, `frontmost_other`, `opened_by_macos`, `icon`)
//! live in `codealong_sys::os::app_info` and are re-exported by `os::apps`.

use std::path::Path;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

/// Hides Codealong, as ⌘H does: its board windows go, the panels stay (panel.rs `place`).
pub fn hide(app: &tauri::AppHandle) -> bool {
    let _ = app.hide();
    true
}

/// The running app's icon in the Dock, from a PNG: the bundled idle icon stays neutral, and only
/// the running application's icon changes.
pub fn set_dock_icon(app: &tauri::AppHandle, png: &'static [u8]) -> tauri::Result<()> {
    use objc2::AnyThread;
    use objc2_app_kit::NSImage;
    use objc2_foundation::NSData;
    app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let data = NSData::with_bytes(png);
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            // SAFETY: AppKit requires the main thread, which the marker says this is, and
            // the image is one that decoded.
            unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)); }
        } else {
            eprintln!("Couldn't decode the Codealong status icon.");
        }
    })
}

/// The links macOS asked Codealong to open: a click, in another app, on a link of a scheme the
/// app's Info.plist claims (`codealong://…`). They come as an event of the app's, ahead of the
/// one that says it finished launching when the click is what launched it.
pub fn opened_links(event: &tauri::RunEvent) -> Vec<String> {
    match event {
        tauri::RunEvent::Opened { urls } => urls.iter().map(|u| u.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// Has macOS open `scheme`'s links with the app at `bundle` from now on, whichever other app
/// claims the scheme too. LaunchServices keeps the choice by the app's bundle ID, through that
/// app being replaced and the other one registering again, asks nobody for a scheme that's an
/// app's own (it does for the web's and mail's), and answers at once
/// (`.claude/rules/tauri.md`). What goes wrong is only said: the links then open in whichever
/// app macOS picks, the one registered last.
pub fn claim_links(bundle: &Path, scheme: &str) {
    let app = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(&bundle.to_string_lossy()));
    let said = scheme.to_string();
    let done = block2::RcBlock::new(move |error: *mut objc2_foundation::NSError| {
        // SAFETY: AppKit hands the completion an NSError it owns for the call, or null.
        if let Some(e) = unsafe { error.as_ref() } {
            eprintln!("Couldn't have macOS open {said}:// links here: {}", e.localizedDescription());
        }
    });
    objc2_app_kit::NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(&app, &NSString::from_str(scheme), Some(&done));
}
