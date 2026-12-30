//! Another app's window, read and pressed through macOS's Accessibility: a button on a sheet the
//! app shows, as Chrome shows "Allow remote debugging?" (the engine's devtools/allow.rs), and one
//! of its windows brought over its others, as Screen Sharing's on one of your machines (the app's
//! screens.rs). macOS lets a process do it only once you've turned its app on in System Settings ›
//! Privacy & Security › Accessibility (`trusted`). Only macOS: elsewhere nothing asks for it, and
//! both fail with `only_on_macos`.

/// What `press_on_sheet` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// None of the app's windows shows the sheet.
    NotShown,
    Pressed,
    /// The sheet is shown, and `may` said not to press.
    Left,
    /// The button went before it could be pressed: the sheet was answered meanwhile.
    Gone,
}

pub use imp::{press_on_sheet, raise_window, trusted};

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;

    use anyhow::{bail, Result};
    use objc2::rc::Retained;
    use objc2_foundation::NSString;

    use super::Pressed;

    type CFTypeRef = *const c_void;

    /// `CFDictionaryKeyCallBacks` and `CFDictionaryValueCallBacks`, only ever passed by address.
    #[repr(C)]
    struct Callbacks {
        _opaque: [u8; 0],
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCreateSystemWide() -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: CFTypeRef, value: *mut CFTypeRef) -> i32;
        fn AXUIElementPerformAction(element: CFTypeRef, action: CFTypeRef) -> i32;
        fn AXUIElementSetAttributeValue(element: CFTypeRef, attribute: CFTypeRef, value: CFTypeRef) -> i32;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        static kAXTrustedCheckOptionPrompt: CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, at: isize) -> CFTypeRef;
        fn CFDictionaryCreate(allocator: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, count: isize, keys_cb: *const Callbacks, values_cb: *const Callbacks) -> CFTypeRef;
        static kCFBooleanTrue: CFTypeRef;
        static kCFBooleanFalse: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: Callbacks;
        static kCFTypeDictionaryValueCallBacks: Callbacks;
    }

    /// How long one question to the app may take, where Accessibility's own is 6 s: an app that
    /// doesn't answer (a busy Chrome) is looked at again next time.
    const ASK_WAIT_S: f32 = 1.0;

    /// `kAXErrorInvalidUIElement`: the element is no longer there.
    const GONE: i32 = -25202;

    /// How many of a sheet's elements are looked through at most: Chrome's prompt has 13.
    const MOST: usize = 200;

    /// A Core Foundation object of ours, released when dropped.
    struct Owned(CFTypeRef);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: an object we hold a reference to (a Create or Copy, or retained).
            unsafe { CFRelease(self.0) }
        }
    }

    /// None for null, which is never wrapped: dropped, it would be released, and CFRelease
    /// crashes on null.
    fn owned(cf: CFTypeRef) -> Option<Owned> {
        (!cf.is_null()).then(|| Owned(cf))
    }

    /// A string as Core Foundation takes one: NSString is toll-free bridged to CFString.
    fn cf_string(s: &str) -> Retained<NSString> {
        NSString::from_str(s)
    }

    fn as_cf(s: &NSString) -> CFTypeRef {
        s as *const NSString as CFTypeRef
    }

    /// Whether macOS lets this process use Accessibility. With `ask`, where it doesn't, macOS
    /// asks you to turn it on and lists the app in System Settings for you to.
    pub fn trusted(ask: bool) -> bool {
        // SAFETY: constants of the frameworks; the dictionary is ours (+1) and released when
        // dropped, and Accessibility only reads it.
        unsafe {
            let key = kAXTrustedCheckOptionPrompt;
            let value = if ask { kCFBooleanTrue } else { kCFBooleanFalse };
            let Some(options) = owned(CFDictionaryCreate(std::ptr::null(), &key, &value, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks)) else { return false };
            AXIsProcessTrustedWithOptions(options.0) != 0
        }
    }

    /// `element`'s attribute `name`, where it has it and answers.
    fn attribute(element: &Owned, name: &str) -> Option<Owned> {
        let name = cf_string(name);
        let mut value: CFTypeRef = std::ptr::null();
        // SAFETY: an element we hold; the value, when it's given, is ours (+1).
        let err = unsafe { AXUIElementCopyAttributeValue(element.0, as_cf(&name), &mut value) };
        if err == 0 { owned(value) } else { None }
    }

    /// `element`'s attribute `name` as text, where it's a string.
    fn text(element: &Owned, name: &str) -> Option<String> {
        let value = attribute(element, name)?;
        // SAFETY: a CFString is toll-free bridged to NSString, which we only read.
        unsafe { (CFGetTypeID(value.0) == CFStringGetTypeID()).then(|| (*(value.0 as *const NSString)).to_string()) }
    }

    /// The elements of `element`'s attribute `name` (`AXWindows`, `AXChildren`), each retained.
    fn elements(element: &Owned, name: &str) -> Vec<Owned> {
        let Some(array) = attribute(element, name) else { return Vec::new() };
        // SAFETY: an array we hold; each element of it is retained before the array goes.
        unsafe {
            if CFGetTypeID(array.0) != CFArrayGetTypeID() {
                return Vec::new();
            }
            (0..CFArrayGetCount(array.0)).filter_map(|i| owned(CFRetain(CFArrayGetValueAtIndex(array.0, i)))).collect()
        }
    }

    /// Whether the element is named `want`: its title, or its description where it has none.
    fn named(element: &Owned, want: &str) -> bool {
        text(element, "AXTitle").as_deref() == Some(want) || text(element, "AXDescription").as_deref() == Some(want)
    }

    /// The button named `button` on `sheet`, when the sheet has the heading `heading`: looked for
    /// level by level, at most `MOST` elements.
    fn button_on(sheet: &Owned, heading: &str, button: &str) -> Option<Owned> {
        let (mut headed, mut found, mut seen) = (false, None, 0);
        let mut level = elements(sheet, "AXChildren");
        while !level.is_empty() && seen < MOST {
            let mut next = Vec::new();
            for e in level {
                seen += 1;
                let role = text(&e, "AXRole");
                if role.as_deref() == Some("AXHeading") && named(&e, heading) {
                    headed = true;
                } else if role.as_deref() == Some("AXButton") && found.is_none() && named(&e, button) {
                    found = Some(e);
                    continue;
                }
                next.extend(elements(&e, "AXChildren"));
            }
            level = next;
        }
        found.filter(|_| headed)
    }

    /// App `pid`'s windows, the frontmost first. Fails where macOS doesn't let Codealong use
    /// Accessibility.
    fn windows(pid: u32) -> Result<Vec<Owned>> {
        if !trusted(false) {
            bail!("Codealong isn't allowed to use Accessibility");
        }
        static TIMEOUT: std::sync::Once = std::sync::Once::new();
        // SAFETY: the system-wide element sets the wait for every element this process asks.
        TIMEOUT.call_once(|| unsafe {
            if let Some(all) = owned(AXUIElementCreateSystemWide()) {
                AXUIElementSetMessagingTimeout(all.0, ASK_WAIT_S);
            }
        });
        // SAFETY: creates an element for the app, ours (+1), whatever the pid.
        let app = owned(unsafe { AXUIElementCreateApplication(pid as i32) });
        Ok(app.map(|app| elements(&app, "AXWindows")).unwrap_or_default())
    }

    /// Puts one of app `pid`'s windows over its others, out of the Dock if it was there: the one
    /// `pick` says, from their titles. False when it picks none. The app stays where it is: it's
    /// for the caller to bring forward.
    pub fn raise_window(pid: u32, pick: impl FnOnce(&[String]) -> Option<usize>) -> Result<bool> {
        let windows = windows(pid)?;
        let titles: Vec<String> = windows.iter().map(|w| text(w, "AXTitle").unwrap_or_default()).collect();
        let Some(window) = pick(&titles).and_then(|i| windows.get(i)) else { return Ok(false) };
        let (minimized, raise) = (cf_string("AXMinimized"), cf_string("AXRaise"));
        // SAFETY: an element we hold, with an attribute's or an action's name and a constant. A
        // window that can't be minimized turns the first down, which leaves it as it was.
        let err = unsafe {
            AXUIElementSetAttributeValue(window.0, as_cf(&minimized), kCFBooleanFalse);
            AXUIElementPerformAction(window.0, as_cf(&raise))
        };
        if err != 0 {
            bail!("Accessibility didn't raise the window (error {err})");
        }
        Ok(true)
    }

    /// What pressing `button` came to, by what Accessibility answered: one that went between being
    /// found and being pressed (`may` can take a while on a busy Mac) is no failure.
    fn came_to(err: i32, button: &str) -> Result<Pressed> {
        match err {
            0 => Ok(Pressed::Pressed),
            GONE => Ok(Pressed::Gone),
            _ => bail!("Accessibility didn't press {button} (error {err})"),
        }
    }

    /// Presses the button named `button` on a sheet with the heading `heading` that one of app
    /// `pid`'s windows shows, once `may` says to, asked only when there's one. Fails where macOS
    /// doesn't let Codealong use Accessibility, and where the press doesn't go through.
    pub fn press_on_sheet(pid: u32, heading: &str, button: &str, may: impl FnOnce() -> bool) -> Result<Pressed> {
        for window in windows(pid)? {
            let sheets = elements(&window, "AXChildren").into_iter().filter(|c| text(c, "AXRole").as_deref() == Some("AXSheet"));
            for sheet in sheets {
                let Some(found) = button_on(&sheet, heading, button) else { continue };
                if !may() {
                    return Ok(Pressed::Left);
                }
                let press = cf_string("AXPress");
                // SAFETY: an element we hold, and an action's name.
                let err = unsafe { AXUIElementPerformAction(found.0, as_cf(&press)) };
                return came_to(err, button);
            }
        }
        Ok(Pressed::NotShown)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A null that a Core Foundation call gives back is none, and nothing is released.
        #[test]
        fn null_is_never_released() {
            assert!(owned(std::ptr::null()).is_none());
        }

        /// A button that went before it was pressed is no failure; one that's there and can't be
        /// pressed is (-25204: the app didn't answer, -25206: it takes no press).
        #[test]
        fn a_button_that_went_is_no_failure() {
            assert_eq!(came_to(0, "Allow").unwrap(), Pressed::Pressed);
            assert_eq!(came_to(-25202, "Allow").unwrap(), Pressed::Gone);
            for err in [-25204, -25206] {
                assert_eq!(came_to(err, "Allow").unwrap_err().to_string(), format!("Accessibility didn't press Allow (error {err})"));
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use anyhow::Result;

    use super::Pressed;

    /// Nowhere else has macOS's Accessibility to allow.
    pub fn trusted(_ask: bool) -> bool {
        false
    }

    pub fn press_on_sheet(_pid: u32, _heading: &str, _button: &str, _may: impl FnOnce() -> bool) -> Result<Pressed> {
        Err(crate::os::only_on_macos("Pressing a button in another app's window"))
    }

    pub fn raise_window(_pid: u32, _pick: impl FnOnce(&[String]) -> Option<usize>) -> Result<bool> {
        Err(crate::os::only_on_macos("Raising another app's window"))
    }
}
