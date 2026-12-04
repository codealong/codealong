//! Headless OS queries about running apps (by bundle ID on macOS: active, activate, frontmost
//! other app, LaunchServices process check) and an app's Finder icon as straight RGBA.
//! Tauri-dependent app controls (`hide`, `set_dock_icon`, `opened_links`, `claim_links`) stay in
//! the desktop crate (`src-tauri/src/os/apps/`), which re-exports this module.

use std::path::Path;

#[cfg(target_os = "macos")]
mod imp {
    use std::path::Path;

    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
    use objc2_foundation::NSString;

    /// Whether the app with this bundle ID is the active one, the app whose menus are in the menu bar.
    /// Asked afresh each time, from any thread: a running app's record is as it was when it was
    /// fetched, so each ask fetches it again.
    pub fn is_active(bundle_id: &str) -> bool {
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle_id));
        apps.count() > 0 && apps.objectAtIndex(0).isActive()
    }

    /// Asks the running app with this bundle ID to come forward. On the main thread.
    pub fn activate(bundle_id: &str) {
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle_id));
        if apps.count() > 0 {
            #[allow(deprecated)]
            let _ = apps.objectAtIndex(0).activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }

    /// Brings the running app with this bundle ID back to the front even when called from a
    /// non-active CLI process (e.g. restoring focus after an already-running Chrome steals it).
    pub fn activate_force(bundle_id: &str) {
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle_id));
        if apps.count() > 0 {
            #[allow(deprecated)]
            let _ = apps.objectAtIndex(0).activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
        }
    }

    /// The app currently in front, by its bundle ID.
    pub fn frontmost() -> Option<String> {
        objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?.bundleIdentifier().map(|i| i.to_string())
    }

    /// The app in front, by its bundle ID, when it isn't Codealong and has one.
    pub fn frontmost_other() -> Option<String> {
        let id = frontmost()?;
        let own = NSRunningApplication::currentApplication().bundleIdentifier().map(|i| i.to_string());
        (own.as_deref() != Some(id.as_str())).then_some(id)
    }

    /// Whether macOS's LaunchServices opened this process: it knows the copy it opened from its first
    /// moment, before it has said it's running, and nothing else (install.rs).
    pub fn opened_by_macos(pid: u32) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid as libc::pid_t).is_some()
    }

    /// An app's icon as the Finder shows it, `px` square, as straight RGBA, top row first.
    pub fn icon(app: &Path, px: usize) -> Option<Vec<u8>> {
        use objc2::AllocAnyThread;
        use objc2_app_kit::{NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImageInterpolation, NSWorkspace};
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let side = px as isize;
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&app.to_string_lossy()));
        // 8 bits a sample, RGBA, rows packed: the layout `pixels` reads.
        // SAFETY: with no planes given AppKit allocates the pixels itself and owns them, sized by the
        // numbers here, which agree with each other (4 samples of 8 bits are the 32 bits of a pixel
        // and the `px * 4` bytes of a row); the color space's name is AppKit's constant.
        let rep = unsafe { NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(NSBitmapImageRep::alloc(), std::ptr::null_mut(), side, side, 8, 4, true, false, NSDeviceRGBColorSpace, side * 4, 32) }?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        ctx.setImageInterpolation(NSImageInterpolation::High);
        let all = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(px as f64, px as f64));
        // An empty source rect draws the whole image, from the representation that best fits.
        icon.drawInRect_fromRect_operation_fraction(all, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)), NSCompositingOperation::Copy, 1.0);
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        let data = rep.bitmapData();
        if data.is_null() || rep.bytesPerRow() != side * 4 {
            return None;
        }
        // SAFETY: the pixels aren't null and their rows are `px * 4` bytes, both just checked, and
        // there are `px` rows, as asked for above: that many bytes are the rep's, which is alive until
        // this returns and which nothing draws into again; `straight` copies them out.
        let premultiplied = unsafe { std::slice::from_raw_parts(data, px * px * 4) };
        Some(super::straight(premultiplied))
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::path::Path;

    pub fn is_active(_bundle_id: &str) -> bool {
        false
    }

    pub fn activate(_bundle_id: &str) {}

    pub fn activate_force(_bundle_id: &str) {}

    pub fn frontmost() -> Option<String> {
        None
    }

    pub fn frontmost_other() -> Option<String> {
        None
    }

    /// Never asked: no binary is in an app bundle off macOS (install.rs).
    pub fn opened_by_macos(_pid: u32) -> bool {
        false
    }

    /// The editor menus show editors by name alone.
    pub fn icon(_app: &Path, _px: usize) -> Option<Vec<u8>> {
        None
    }
}

pub fn is_active(bundle_id: &str) -> bool {
    imp::is_active(bundle_id)
}

pub fn activate(bundle_id: &str) {
    imp::activate(bundle_id)
}

pub fn activate_force(bundle_id: &str) {
    imp::activate_force(bundle_id)
}

pub fn frontmost() -> Option<String> {
    imp::frontmost()
}

pub fn frontmost_other() -> Option<String> {
    imp::frontmost_other()
}

pub fn opened_by_macos(pid: u32) -> bool {
    imp::opened_by_macos(pid)
}

pub fn icon(app: &Path, px: usize) -> Option<Vec<u8>> {
    imp::icon(app, px)
}

/// Premultiplied RGBA, as AppKit draws, made straight, as menus and canvases take it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn straight(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as u32;
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
            [un(p[0]), un(p[1]), un(p[2]), p[3]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiplies_what_appkit_draws() {
        // Opaque stays, clear goes to zero, half-covered comes back to its color.
        assert_eq!(straight(&[10, 20, 30, 255, 5, 5, 5, 0, 64, 32, 0, 128]), [10, 20, 30, 255, 0, 0, 0, 0, 128, 64, 0, 128]);
    }
}
