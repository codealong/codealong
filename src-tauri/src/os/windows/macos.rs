//! The windows on macOS. The panels (panel.rs): each a non-activating NSPanel, made from the
//! window Tauri made by swapping its class, at the level and on the Spaces its `Config` says. And
//! what AppKit and WebKit are asked of any window: a page's focus handed back, what its drawing
//! side has, a picture of it, the title bar a board window draws under.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{msg_send, sel, AnyThread, ClassType, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSGlassEffectView, NSGlassEffectViewStyle, NSMainMenuWindowLevel, NSPanel, NSResponder, NSScreen, NSStatusWindowLevel, NSTrackingArea, NSTrackingAreaOptions, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowDidBecomeKeyNotification, NSWindowLevel, NSWindowOcclusionState, NSWindowOrderingMode, NSWindowStyleMask};
use objc2_foundation::{NSArgumentDomain, NSMutableDictionary, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use tauri::WebviewWindow;

use super::PageView;
use crate::panel::{Config, Keys, Level, Spaces, Steps, Top};
use crate::geometry::{Rect, Screen};

impl Level {
    /// The level as AppKit counts it.
    pub fn raw(self) -> NSWindowLevel {
        match self {
            Level::Lines => NSStatusWindowLevel - 1,
            Level::Card | Level::Kept | Level::FloatingBar | Level::Outline => NSStatusWindowLevel,
            Level::Peek => NSStatusWindowLevel + 1,
            Level::DockedBar => NSMainMenuWindowLevel + 2,
            Level::Quick => NSMainMenuWindowLevel + 3,
        }
    }
}

impl Spaces {
    /// The collection behaviour that says so.
    pub fn behavior(self) -> NSWindowCollectionBehavior {
        let everywhere = NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::IgnoresCycle;
        match self {
            Spaces::Stationary => everywhere | NSWindowCollectionBehavior::Stationary,
            Spaces::Transient => everywhere | NSWindowCollectionBehavior::Transient,
        }
    }
}

/// AppKit is the main thread's. Off it there's no marker, so the caller does nothing, as these
/// functions always have; a debug build stops instead, to say who called.
fn main_thread() -> Option<MainThreadMarker> {
    let mtm = MainThreadMarker::new();
    debug_assert!(mtm.is_some(), "panel.rs was called off the main thread, where AppKit isn't to be called");
    mtm
}

/// Whether this is the main thread, for a caller that may be on either.
pub fn on_main_thread() -> bool {
    MainThreadMarker::new().is_some()
}

/// The window's NSWindow, on the main thread only.
fn ns(w: &WebviewWindow) -> Option<&NSWindow> {
    main_thread()?;
    let ptr = w.ns_window().ok()? as *const NSWindow;
    // SAFETY: Tauri hands out the window's own NSWindow, which lives as long as the window,
    // and this is the main thread, where AppKit expects to be called.
    unsafe { ptr.as_ref() }
}

/// The panels that have the keyboard or are taking it, by their address: the docked bar, while
/// it shows a session to answer, the peek, the sessions kept on the desktop. They answer AppKit
/// truthfully about being key; the others say they are (`Keys`). The floating bar and the cards
/// on the desktop are never here.
static ENGAGED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn engaged(this: *const AnyObject) -> bool {
    ENGAGED.lock().is_ok_and(|e| e.contains(&(this as usize)))
}

/// Whether the panel answers truthfully about being key (`on`), or says it is.
fn engage(n: &NSWindow, on: bool) {
    note(n as *const NSWindow as usize, on);
}

fn note(this: usize, on: bool) {
    if let Ok(mut e) = ENGAGED.lock() {
        e.retain(|x| *x != this);
        if on {
            e.push(this);
        }
    }
}

/// The NSPanel subclass for a way with the keyboard, made the first time it's asked for. It
/// overrides only what that way answers differently from a panel.
fn class(keys: Keys, unconstrained: bool) -> &'static AnyClass {
    extern "C" fn yes(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    extern "C" fn no(_: &AnyObject, _: Sel) -> Bool {
        Bool::NO
    }
    extern "C" fn if_engaged(this: &AnyObject, _: Sel) -> Bool {
        Bool::new(engaged(this))
    }
    extern "C" fn is_key(this: &AnyObject, _: Sel) -> Bool {
        if !engaged(this) {
            return Bool::YES;
        }
        // SAFETY: NSWindow's own `- (BOOL)isKeyWindow`, asked of the panel it was asked of.
        unsafe { msg_send![super(this, NSPanel::class()), isKeyWindow] }
    }
    extern "C" fn as_asked(_: &AnyObject, _: Sel, frame: NSRect, _: *const AnyObject) -> NSRect {
        frame
    }
    static CLASSES: Mutex<Vec<(Keys, bool, &'static AnyClass)>> = Mutex::new(Vec::new());
    let mut classes = CLASSES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, made)) = classes.iter().find(|(k, u, _)| *k == keys && *u == unconstrained) {
        return made;
    }
    let way = match keys {
        Keys::WhenAsked => "KeyWhenAsked",
        Keys::OnClick => "KeyOnClick",
        Keys::Always => "KeyAlways",
    };
    let name = CString::new(format!("CodealongPanel{way}{}", if unconstrained { "Unconstrained" } else { "" })).expect("a class name without a NUL");
    let made = match ClassBuilder::new(&name, NSPanel::class()) {
        Some(mut builder) => {
            // SAFETY: the overrides match NSWindow's `- (BOOL)canBecome…Window`,
            // `- (BOOL)isKeyWindow` and
            // `- (NSRect)constrainFrameRect:(NSRect)frame toScreen:(NSScreen *)screen`.
            unsafe {
                match keys {
                    Keys::WhenAsked => builder.add_method(sel!(canBecomeKeyWindow), if_engaged as extern "C" fn(_, _) -> _),
                    Keys::OnClick | Keys::Always => builder.add_method(sel!(canBecomeKeyWindow), yes as extern "C" fn(_, _) -> _),
                }
                builder.add_method(sel!(canBecomeMainWindow), no as extern "C" fn(_, _) -> _);
                if keys != Keys::Always {
                    builder.add_method(sel!(isKeyWindow), is_key as extern "C" fn(_, _) -> _);
                }
                if unconstrained {
                    builder.add_method(sel!(constrainFrameRect:toScreen:), as_asked as extern "C" fn(_, _, _, _) -> _);
                }
            }
            builder.register()
        }
        None => AnyClass::get(&name).unwrap_or(NSPanel::class()),
    };
    classes.push((keys, unconstrained, made));
    made
}

/// Keeps macOS overlay scrollbars on in this process when System Settings › Appearance › Show
/// scroll bars is at its automatic default (unset or `"Automatic"`), so plugging in a wheel mouse
/// doesn't turn every scrollable pane into a 17px permanent track. An explicit `"Always"` (often
/// chosen for accessibility) or `"WhenScrolling"` is left alone. Must run before Tauri builds
/// `NSApplication` and its `WKWebView`s; lives only in the volatile `NSArgumentDomain` (never
/// written to the app's plist), so switching System Settings to `"Always"` while Codealong is
/// running takes effect after a relaunch.
pub fn prefer_overlay_scrollbars() {
    let defaults = NSUserDefaults::standardUserDefaults();
    let current = defaults.stringForKey(&NSString::from_str("AppleShowScrollBars")).map(|s| s.to_string());
    prefer_overlay_scrollbars_for(&defaults, current.as_deref());
}

/// Applies the `NSArgumentDomain` override on `defaults` when `current` says macOS is on
/// Automatic, keeping any other entries in `NSArgumentDomain` intact.
fn prefer_overlay_scrollbars_for(defaults: &NSUserDefaults, current: Option<&str>) {
    if !super::should_force_overlay(current) {
        return;
    }
    // SAFETY: NSArgumentDomain is a constant Foundation string, and NSString implements NSCopying
    // and is an NSObject subclass.
    unsafe {
        let existing = defaults.volatileDomainForName(NSArgumentDomain);
        let merged = NSMutableDictionary::dictionaryWithDictionary(&existing);
        let key = NSString::from_str("AppleShowScrollBars");
        let value = NSString::from_str("WhenScrolling");
        merged.setObject_forKey(&*value, ProtocolObject::from_ref(&*key));
        defaults.setVolatileDomain_forName(&merged, NSArgumentDomain);
    }
}

/// The silent owner class for the panel tracking area that keeps background mouse moves flowing
/// under overlay scrollbars (`attach_background_tracking`): handles the callbacks with no-ops so
/// it never duplicates WebKit's own event handling.
fn tracking_owner_class() -> &'static AnyClass {
    extern "C" fn ignore(_: &AnyObject, _: Sel, _: *const AnyObject) {}
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let name = c"CodealongTrackingOwner";
        match ClassBuilder::new(name, NSObject::class()) {
            Some(mut builder) => {
                // SAFETY: matches NSResponder's mouse-tracking callbacks (`- (void)mouse…:(NSEvent *)`).
                unsafe {
                    builder.add_method(sel!(mouseMoved:), ignore as extern "C" fn(_, _, _));
                    builder.add_method(sel!(mouseEntered:), ignore as extern "C" fn(_, _, _));
                    builder.add_method(sel!(mouseExited:), ignore as extern "C" fn(_, _, _));
                }
                builder.register()
            }
            None => AnyClass::get(name).unwrap_or(NSObject::class()),
        }
    })
}

/// A process-lifetime silent owner for panel tracking areas: `NSTrackingArea` keeps an unretained
/// pointer to its owner, so keeping one instance alive on the main thread ensures it never dangles.
fn tracking_owner() -> Retained<NSObject> {
    thread_local! {
        static OWNER: OnceCell<Retained<NSObject>> = const { OnceCell::new() };
    }
    OWNER.with(|cell| {
        cell.get_or_init(|| {
            let cls = tracking_owner_class();
            // SAFETY: `cls` is a subclass of NSObject (or NSObject itself) whose `new` returns a
            // retained instance.
            unsafe { msg_send![cls, new] }
        })
        .clone()
    })
}

/// Builds the `ActiveAlways` tracking area that keeps AppKit requesting background mouse moves
/// when WebKit switches its own tracking area to `ActiveInKeyWindow` under overlay scrollbars
/// (windows.md).
fn background_tracking_area() -> Retained<NSTrackingArea> {
    let owner = tracking_owner();
    let options = NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::InVisibleRect;
    // SAFETY: `owner` lives in `OWNER` for the process lifetime and implements the tracking
    // callbacks; `unmake` also removes the area from its view before teardown.
    unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, options, Some(&*owner), None) }
}

thread_local! {
    /// The silent `ActiveAlways` tracking area attached to each background-hovering panel's
    /// content view (`make`, removed in `unmake`), keyed by its NSWindow address.
    static TRACKING: RefCell<HashMap<usize, Retained<NSTrackingArea>>> = RefCell::new(HashMap::new());
}

fn attach_background_tracking(n: &NSWindow) {
    let Some(view) = n.contentView() else { return };
    let key = n as *const NSWindow as usize;
    let area = background_tracking_area();
    TRACKING.with(|areas| {
        if let Some(old) = areas.borrow_mut().insert(key, area.clone()) {
            view.removeTrackingArea(&old);
        }
    });
    view.addTrackingArea(&area);
}

fn detach_background_tracking(n: &NSWindow) {
    let key = n as *const NSWindow as usize;
    let old = TRACKING.with(|areas| areas.borrow_mut().remove(&key));
    if let (Some(area), Some(view)) = (old, n.contentView()) {
        view.removeTrackingArea(&area);
    }
}

/// The class a window had before `make` swapped it.
pub struct Original(&'static AnyClass);

/// Turns a window into a non-activating panel, the only kind macOS puts on another app's
/// full-screen Space. Tauri makes windows, so the class is swapped after the fact, and before
/// the window is first shown: one shown as a window stays off full-screen Spaces. WebKit asks
/// again whether the window is key each time it's ordered on screen, which `show` does after
/// this, so the page counts as active from its first showing.
///
/// Then it's put at its level, on every Space and over full-screen apps, kept out of ⌘` and the
/// Window menu, and still up when Codealong is hidden (⌘H), without bringing its other windows
/// back.
///
/// Returns the class it replaced, which a window must get back before it's destroyed
/// (`unmake`). The bar, its peek, the quick panel and the lines never are.
pub fn make(w: &WebviewWindow, config: Config) -> Option<Original> {
    let n = ns(w)?;
    let original = swap(n, config.keys, config.unconstrained);
    if original.is_some() && config.keys != Keys::Always {
        attach_background_tracking(n);
    }
    match (config.steps, original.is_some()) {
        (Steps::Two, made) => {
            if made && config.tooltips {
                n.setAllowsToolTipsWhenApplicationIsInactive(true);
            }
            place(n, config);
        }
        (Steps::One, true) => {
            place(n, config);
            if config.tooltips {
                n.setAllowsToolTipsWhenApplicationIsInactive(true);
            }
        }
        (Steps::One, false) => {}
    }
    original
}

/// The class, and what makes a panel of it.
fn swap(n: &NSWindow, keys: Keys, unconstrained: bool) -> Option<Original> {
    let obj: &AnyObject = n;
    let panel = class(keys, unconstrained);
    let original = obj.class();
    // NSPanel keeps no storage of its own beyond NSWindow's, so the swap needs no more room
    // than tao's window already has; if that ever changes, the window stays a plain window.
    if panel.instance_size() > original.instance_size() {
        return None;
    }
    // SAFETY: the object is tao's NSWindow subclass, at least as large as the panel class,
    // which only adds methods. tao reads its own ivar only when focusability changes, which
    // these windows never do after they're made.
    unsafe { set_class(obj, panel) };
    n.setStyleMask(n.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    // Panels hide when their app deactivates unless told not to.
    n.setHidesOnDeactivate(false);
    Some(Original(original))
}

/// Where it floats.
fn place(n: &NSWindow, config: Config) {
    n.setLevel(config.level.raw());
    n.setCollectionBehavior(n.collectionBehavior() | config.spaces.behavior());
    n.setExcludedFromWindowsMenu(true);
    n.setCanHide(false);
}

/// Takes a panel off the screen and gives its window back the class `make` replaced, so it can
/// be destroyed. WebKit watches the window through key-value observing, which is itself a swap
/// of the window's class (to `NSKVONotifying_TaoWindow`) made when the page went in; taking the
/// page out of a window with the panel's class instead raises "Cannot remove an observer …
/// because it is not registered", an exception that aborts the app.
pub fn unmake(w: &WebviewWindow, original: Original) {
    let Some(n) = ns(w) else { return };
    detach_background_tracking(n);
    n.orderOut(None);
    engage(n, false);
    n.setStyleMask(n.styleMask() & !NSWindowStyleMask::NonactivatingPanel);
    // SAFETY: the class the object had before, which `make` checked is no larger than it.
    unsafe { set_class(n, original.0) };
}

/// Changes an object's class. objc2's own `AnyObject::set_class` wants both classes to be of one
/// size and, in a debug build, stops the app when they aren't: tao's window has an ivar NSPanel
/// hasn't, so no debug build got as far as its first panel. A smaller class is fine: the object
/// keeps the room it was made with.
///
/// # Safety
///
/// The object has room for all of the new class's storage, and answers whatever it's asked from
/// then on as the class it had would.
unsafe fn set_class(object: &AnyObject, class: &AnyClass) {
    // SAFETY: both are live, and the caller holds to the rest.
    unsafe { objc2::ffi::object_setClass(object as *const AnyObject as *mut AnyObject, class) };
}

/// Brings the panel up without making it key or activating Codealong, whichever app is in front.
pub fn show(w: &WebviewWindow) {
    if let Some(n) = ns(w) {
        n.orderFrontRegardless();
    }
}

/// Orders the panel in over every other app, without activating Codealong. With `keys` it takes
/// the keyboard too; without, whatever app you're in keeps it, and the panel says it's key, as
/// one up from a hover does.
pub fn present(w: &WebviewWindow, keys: bool) {
    let Some(n) = ns(w) else { return };
    // WebKit reads whether the window is key as it's ordered on screen.
    engage(n, keys);
    n.orderFrontRegardless();
    if keys {
        take_keys(w);
    }
}

/// Takes the window off the screen. It has the keyboard no more, if it had.
pub fn hide(w: &WebviewWindow) {
    if let Some(n) = ns(w) {
        n.orderOut(None);
        engage(n, false);
    }
}

/// Runs `f` with a window and its page's view, on the main thread: any window's, not only a
/// panel's.
pub fn with_page(w: &WebviewWindow, f: impl FnOnce(&NSWindow, &NSResponder) + Send + 'static) {
    let window = w.clone();
    let _ = w.with_webview(move |webview| {
        let Some(n) = ns(&window) else { return };
        let ptr = webview.inner() as *const NSResponder;
        // SAFETY: on macOS `inner` is the webview's WKWebView, an NSResponder that lives as
        // long as the window; this runs on the main thread.
        if let Some(view) = unsafe { ptr.as_ref() } {
            f(n, view);
        }
    });
}

/// Makes the panel the key window, and its webview the first responder, so the page's keys
/// reach what it focused. Codealong stays inactive: the app you're in keeps its menu bar.
pub fn take_keys(w: &WebviewWindow) {
    let Some(n) = ns(w) else { return };
    engage(n, true);
    n.makeKeyWindow();
    with_page(w, |n, view| {
        n.makeFirstResponder(Some(view));
    });
}

/// Hands the keyboard back to the app you're in, with the panel still up. A key panel gives
/// the keyboard up when it's ordered out and at no other time AppKit offers, but one ordered
/// out, even for a single turn of the run loop, has WebKit hide what its page shows until it
/// draws again: the docked bar vanished as it closed and came back partway through its closing
/// (2026-10-05). So an unseen panel takes the keyboard from it and is the one ordered out
/// (`relay`). From then on the panel says it's key, as it does whenever it hasn't the keyboard,
/// so its page still gets the pointer. Should the unseen panel fail to take the keyboard, the
/// panel itself is ordered out and in again, as it was before there was one.
pub fn drop_keys(w: &WebviewWindow) {
    let Some(n) = ns(w) else { return };
    if engaged(n as *const NSWindow as *const AnyObject) && n.isKeyWindow() {
        // Saying it's key before the keyboard goes, so WebKit, asking as it goes, finds the page
        // still active.
        engage(n, false);
        if !hand_over(n) {
            // Ordered out while it still answers truthfully, so AppKit sees a key panel going.
            engage(n, true);
            n.orderOut(None);
        }
    }
    engage(n, false);
    // WebKit reads whether the window is key as it's ordered on screen.
    n.orderFrontRegardless();
}

thread_local! {
    /// The unseen panel that takes the keyboard from a panel giving it up, made the first time
    /// one does and kept. AppKit's, so the main thread's.
    static RELAY: OnceCell<Option<Retained<NSPanel>>> = const { OnceCell::new() };
}

/// The unseen panel: a clear point that lets every click through, at the bottom left of the main
/// screen, a non-activating panel that can be key, on every Space and over full-screen apps as
/// the others are, so ordering it in never takes you to another Space, and shown and hidden at
/// once. None if it couldn't be made a panel that can be key.
fn relay(mtm: MainThreadMarker) -> Option<Retained<NSPanel>> {
    RELAY.with(|r| {
        r.get_or_init(|| {
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
            let p = NSPanel::initWithContentRect_styleMask_backing_defer(mtm.alloc(), rect, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false);
            // SAFETY: it's only ever ordered out, never closed, and kept in RELAY; AppKit
            // releasing it on a close as well would release it twice.
            unsafe { p.setReleasedWhenClosed(false) };
            swap(&p, Keys::Always, false)?;
            p.setOpaque(false);
            p.setBackgroundColor(Some(&NSColor::clearColor()));
            p.setHasShadow(false);
            p.setIgnoresMouseEvents(true);
            p.setAnimationBehavior(NSWindowAnimationBehavior::None);
            p.setCollectionBehavior(Spaces::Transient.behavior());
            p.setExcludedFromWindowsMenu(true);
            p.setCanHide(false);
            Some(p)
        })
        .clone()
    })
}

/// The unseen panel takes the keyboard from `from`, at its level, and is ordered out, which
/// gives the keyboard back to the app you're in, all in one turn of the run loop. Whether it
/// took it.
fn hand_over(from: &NSWindow) -> bool {
    let Some(relay) = main_thread().and_then(relay) else { return false };
    relay.setLevel(from.level());
    relay.orderFrontRegardless();
    relay.makeKeyWindow();
    let took = relay.isKeyWindow();
    relay.orderOut(None);
    took
}

/// Another of Codealong's windows has the keyboard: the quick panel, a board window. While
/// another app has it, Codealong has no key window.
pub fn other_is_key(w: &WebviewWindow) -> bool {
    let (Some(mtm), Some(n)) = (main_thread(), ns(w)) else { return false };
    NSApplication::sharedApplication(mtm).keyWindow().is_some_and(|k| !std::ptr::eq(&*k, n))
}

/// Whether the window has the keyboard, as AppKit has it: the application's key window, which a
/// panel's own `isKeyWindow` doesn't say while it isn't engaged (`is_key`), nor its page's
/// `document.hasFocus()`.
pub fn has_keys(w: &WebviewWindow) -> bool {
    let (Some(mtm), Some(n)) = (main_thread(), ns(w)) else { return false };
    NSApplication::sharedApplication(mtm).keyWindow().is_some_and(|k| std::ptr::eq(&*k, n))
}

/// Moves the panel to another level.
pub fn set_level(w: &WebviewWindow, level: Level) {
    if let Some(n) = ns(w) {
        n.setLevel(level.raw());
    }
}

/// Whether the window takes the pointer's clicks and moves or lets them through to what's under it.
pub fn set_clickable(w: &WebviewWindow, clickable: bool) {
    if let Some(n) = ns(w) {
        n.setIgnoresMouseEvents(!clickable);
    }
}

/// Shows and hides the window at once, without AppKit's scaling it in: what it draws is placed
/// by the screen, and is off its place while the window is scaled.
pub fn no_animation(w: &WebviewWindow) {
    if let Some(n) = ns(w) {
        n.setAnimationBehavior(NSWindowAnimationBehavior::None);
    }
}

/// How much of the window shows through: 0 leaves it up, where it was, and unseen.
pub fn set_alpha(w: &WebviewWindow, alpha: f64) {
    if let Some(n) = ns(w) {
        if n.alphaValue() != alpha {
            n.setAlphaValue(alpha);
        }
    }
}

/// Whether the window draws all of itself (`true`, as a window does), or lets what's behind it
/// show where it draws nothing, as Tauri's `transparent` makes one at its start: glass (glass.rs)
/// is a window's that doesn't. Run on the main thread, from any.
pub fn set_opaque(w: &WebviewWindow, opaque: bool) {
    let window = w.clone();
    let _ = w.run_on_main_thread(move || {
        if let Some(n) = ns(&window) {
            n.setOpaque(opaque);
        }
    });
}

thread_local! {
    /// The glass `set_glass_under` put under part of a window, by the window's label. AppKit's,
    /// so only ever touched on the main thread.
    static UNDER: RefCell<HashMap<String, Retained<NSView>>> = RefCell::new(HashMap::new());
}

/// Puts macOS's glass under part of the window, behind its page: `margin` points in from each
/// edge, with `radius` corners, following the window's size; or takes it away (`None`). For a
/// window whose page draws a card with room round it for its shadow (the quick panel): Tauri's
/// effects (glass.rs) fill the whole window, and would frost the room round the card too. Liquid
/// Glass (NSGlassEffectView) from macOS 26, before it the sidebar's vibrancy (NSVisualEffectView,
/// rounded with the private `setCornerRadius:` that window-vibrancy uses too, and left out where
/// it isn't there, as square corners would show past the card's). Run on the main thread, from any.
pub fn set_glass_under(w: &WebviewWindow, under: Option<(f64, f64)>) {
    let window = w.clone();
    let label = w.label().to_string();
    let run = move || {
        let Some(mtm) = main_thread() else { return };
        UNDER.with(|views| {
            let mut views = views.borrow_mut();
            match under {
                None => {
                    if let Some(view) = views.remove(&label) {
                        view.removeFromSuperview();
                    }
                }
                Some(_) if views.contains_key(&label) => {}
                Some((margin, radius)) => {
                    let Some(content) = ns(&window).and_then(|n| n.contentView()) else { return };
                    let bounds = content.bounds();
                    let frame = NSRect::new(NSPoint::new(margin, margin), NSSize::new((bounds.size.width - 2.0 * margin).max(0.0), (bounds.size.height - 2.0 * margin).max(0.0)));
                    let view: Retained<NSView> = if AnyClass::get(c"NSGlassEffectView").is_some() {
                        let glass = NSGlassEffectView::initWithFrame(mtm.alloc(), frame);
                        glass.setStyle(NSGlassEffectViewStyle::Regular);
                        glass.setCornerRadius(radius);
                        Retained::into_super(glass)
                    } else {
                        let blur = NSVisualEffectView::initWithFrame(mtm.alloc(), frame);
                        if !blur.respondsToSelector(sel!(setCornerRadius:)) {
                            return;
                        }
                        blur.setMaterial(NSVisualEffectMaterial::Sidebar);
                        blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
                        // A panel that's never key still draws it as it is in front.
                        blur.setState(NSVisualEffectState::Active);
                        // SAFETY: NSVisualEffectView answers it (asked just above); it takes a CGFloat.
                        let () = unsafe { msg_send![&*blur, setCornerRadius: radius] };
                        Retained::into_super(blur)
                    };
                    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
                    content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
                    views.insert(label, view);
                }
            }
        });
    };
    if on_main_thread() {
        run();
    } else {
        let _ = w.run_on_main_thread(run);
    }
}

/// Ordered in, wherever it is.
pub fn is_visible(w: &WebviewWindow) -> bool {
    ns(w).map(|n| n.isVisible()).unwrap_or(false)
}

/// Ordered in and some part of it on screen. These sit above ordinary windows, so when one is
/// ordered in but can't be seen, macOS kept it off the Space in front.
pub fn on_screen(w: &WebviewWindow) -> bool {
    ns(w).map(|n| n.isVisible() && n.occlusionState().contains(NSWindowOcclusionState::Visible)).unwrap_or(true)
}

/// A rectangle as AppKit gives it, in screen points.
pub(crate) fn rect(r: NSRect) -> Rect {
    Rect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height }
}

/// A window's frame, in screen points: any window's, not only a panel's.
pub fn frame(w: &WebviewWindow) -> Option<Rect> {
    ns(w).map(|n| rect(n.frame()))
}

/// The view a window's page is in: wry's web view, in the content view it gives the window.
fn page_view(n: &NSWindow) -> Option<Retained<NSView>> {
    let class = AnyClass::get(c"WKWebView")?;
    n.contentView()?.subviews().iter().find(|v| v.isKindOfClass(class))
}

/// Where a window's page is, in screen points: its whole frame, since the board windows draw
/// their pages under an Overlay title bar and the panels have none. A cropped window's page
/// reaches past it (`crop`).
pub fn content(w: &WebviewWindow) -> Option<Rect> {
    let n = ns(w)?;
    Some(rect(match page_view(n) {
        Some(view) => n.convertRectToScreen(view.convertRect_toView(view.bounds(), None)),
        None => n.frame(),
    }))
}

/// A rectangle as AppKit takes it.
pub fn ns_rect(r: Rect) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.w, r.h))
}

/// Puts the window, and its page with it, at a frame: one that was cropped (`crop`) is whole again.
pub fn set_frame(w: &WebviewWindow, r: Rect) {
    let Some(n) = ns(w) else { return };
    let Some(view) = page_view(n).filter(|v| is_cropped(v)) else {
        n.setFrame_display(ns_rect(r), true);
        return;
    };
    n.setFrame_display(ns_rect(r), false);
    view.setFrame(ns_rect(Rect { x: 0.0, y: 0.0, ..r }));
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
}

/// Whether `crop` has a page keep its size: wry's follows its window's.
fn is_cropped(page: &NSView) -> bool {
    page.autoresizingMask() == NSAutoresizingMaskOptions::ViewNotSizable
}

/// Makes the window only as big as `part` of its page, or as big as the page again (`None`). The
/// page stays as it is, at its size and its place on the screen, so WebKit lays nothing out and
/// draws nothing again, and what shows doesn't move (windows.md has how that was checked).
///
/// It's for a window whose page is mostly clear: macOS takes a web page to cover all of its
/// window, what it leaves clear and lets clicks through included, and Apple Pay's sheet doesn't
/// ask for Touch ID under one. Only the window's frame counts: a mask or a clipping view doesn't
/// help.
pub fn crop(w: &WebviewWindow, part: Option<Rect>) {
    let Some(n) = ns(w) else { return };
    let (Some(view), Some(page)) = (page_view(n), content(w)) else { return };
    match part {
        Some(part) if rect(n.frame()) != part => {
            view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewNotSizable);
            n.setFrame_display(ns_rect(part), false);
            view.setFrame(ns_rect(Rect { x: page.x - part.x, y: page.y - part.y, ..page }));
        }
        None if is_cropped(&view) => set_frame(w, page),
        _ => {}
    }
}

/// Every screen, the one with the menu bar first.
pub fn screens() -> Vec<Screen> {
    let Some(mtm) = main_thread() else { return Vec::new() };
    let all = NSScreen::screens(mtm);
    (0..all.count()).map(|i| all.objectAtIndex(i)).map(|s| Screen { frame: rect(s.frame()), visible: rect(s.visibleFrame()) }).collect()
}

/// The top of every screen, the one with the menu bar first.
pub fn tops() -> Vec<Top> {
    let Some(mtm) = main_thread() else { return Vec::new() };
    let all = NSScreen::screens(mtm);
    (0..all.count())
        .map(|i| all.objectAtIndex(i))
        .map(|s| Top {
            screen: Screen { frame: rect(s.frame()), visible: rect(s.visibleFrame()) },
            safe_top: s.safeAreaInsets().top,
            sides: (s.auxiliaryTopLeftArea().size.width, s.auxiliaryTopRightArea().size.width),
            id: display_id(&s),
        })
        .collect()
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFUUIDCreateString(allocator: *const c_void, uuid: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

/// The display a screen shows, by the UUID macOS keeps its arrangement under. Its number
/// (`NSScreenNumber`) can change when it's plugged in again, and two of one model share a name.
fn display_id(s: &NSScreen) -> String {
    let Some(number) = s.deviceDescription().objectForKey(&NSString::from_str("NSScreenNumber")) else { return String::new() };
    // SAFETY: AppKit keeps the screen's number as an NSNumber.
    let number: u32 = unsafe { msg_send![&*number, unsignedIntValue] };
    // SAFETY: both are created here, so they're released here; a display that's gone has no UUID.
    unsafe {
        let uuid = CGDisplayCreateUUIDFromDisplayID(number);
        if uuid.is_null() {
            return number.to_string();
        }
        let text = CFUUIDCreateString(std::ptr::null(), uuid);
        CFRelease(uuid);
        if text.is_null() {
            return number.to_string();
        }
        // A CFString is an NSString.
        let id = (*(text as *const NSString)).to_string();
        CFRelease(text);
        id
    }
}

/// Where the pointer is, in screen points.
pub fn pointer() -> Option<(f64, f64)> {
    main_thread()?;
    let p = NSEvent::mouseLocation();
    Some((p.x, p.y))
}

/// The mouse's main button is down, whichever app has the click.
pub fn button_down() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

/// Shift is down, whichever app has the keyboard.
pub fn shift_down() -> bool {
    NSEvent::modifierFlags_class().contains(objc2_app_kit::NSEventModifierFlags::Shift)
}

// ---- What AppKit and WebKit are asked of any window ----

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

/// Hands a page its focus again, which makes WebKit ask AppKit afresh whether it's focused and its
/// window key, once `report` has what AppKit says of the window (caret.rs). On the main thread.
pub fn refocus_page(w: &WebviewWindow, report: impl FnOnce(Option<String>) + Send + 'static) {
    with_page(w, move |ns, view| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let first = match ns.firstResponder() {
            None => "nothing".to_string(),
            Some(f) if std::ptr::eq(&*f, view) => "the page".to_string(),
            Some(f) => format!("a {}", f.class().name().to_string_lossy()),
        };
        let key = ns.isKeyWindow();
        report(Some(format!("key window {}, Codealong active {}, first responder {first}", yes(key), yes(NSApplication::sharedApplication(mtm).isActive()))));
        // Taking the page's focus and handing it back makes WebKit ask whether it's focused.
        ns.makeFirstResponder(None);
        ns.makeFirstResponder(Some(view));
        // And a key window WebKit missed becoming key is said to again, which makes it ask
        // whether the window is key; AppKit's own state doesn't change.
        if key {
            // SAFETY: an AppKit constant, read on the main thread.
            let name = unsafe { NSWindowDidBecomeKeyNotification };
            // SAFETY: posting a notification about the window, which is alive and key.
            unsafe { NSNotificationCenter::defaultCenter().postNotificationName_object(name, Some(ns.as_ref())) };
        }
    });
}

/// What AppKit and WebKit's drawing side say of a page, for the pointer probe (pointer.rs), which
/// `read` gets on the main thread.
pub fn read_page(w: &WebviewWindow, read: impl FnOnce(PageView) + Send + 'static) {
    with_page(w, move |ns, page| {
        let any: &AnyObject = page;
        let Some(view) = any.downcast_ref::<NSView>() else { return };
        // The page's box on the screen, so the pointer can be counted from its top left as the
        // page counts it.
        let host = rect(ns.convertRectToScreen(view.convertRect_toView(view.bounds(), None)));
        let p = NSEvent::mouseLocation();
        // A testing SPI, so asked for only where WebKit answers to it.
        let tree: Option<Retained<NSString>> = if page.respondsToSelector(sel!(_scrollingTreeAsText)) {
            // SAFETY: WKWebView's `_scrollingTreeAsText` takes nothing and returns an NSString;
            // this is the main thread.
            unsafe { msg_send![page, _scrollingTreeAsText] }
        } else {
            None
        };
        let active = MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive());
        read(PageView { host, pointer: (p.x, p.y), scrolling_tree: tree.map(|t| t.to_string()), window: rect(ns.frame()), active, key: ns.isKeyWindow() });
    });
}

/// A picture of a window's page as PNG, at the window's size in points (one pixel a point, so a
/// prompt's pictures stay small), which `done` gets on the main thread. WebKit draws its own page,
/// so no screen-recording permission is asked (improve.rs). False when it couldn't be asked.
pub fn picture(window: &WebviewWindow, done: impl FnOnce(Option<Vec<u8>>) + Send + 'static) -> bool {
    window.with_webview(move |webview| snapshot(webview.inner() as *const objc2_web_kit::WKWebView, done)).is_ok()
}

fn snapshot(view: *const objc2_web_kit::WKWebView, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
    use objc2_foundation::NSNumber;
    use objc2_web_kit::WKSnapshotConfiguration;
    // SAFETY: on macOS `inner` is the webview's WKWebView, which lives as long as its window,
    // and with_webview runs this on the main thread.
    let (Some(view), Some(mtm)) = (unsafe { view.as_ref() }, MainThreadMarker::new()) else {
        done(None);
        return;
    };
    let width = view.bounds().size.width;
    let config = unsafe { WKSnapshotConfiguration::new(mtm) };
    if width > 0.0 {
        unsafe { config.setSnapshotWidth(Some(&NSNumber::new_f64(width))) };
    }
    // WebKit calls the completion once; the block itself may be called again as far as it knows.
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move |image: *mut objc2_app_kit::NSImage, _error: *mut objc2_foundation::NSError| {
        // SAFETY: WebKit hands the completion an NSImage it owns for the call, or null with an error.
        let png = unsafe { image.as_ref() }.and_then(png_of);
        if let Some(done) = done.take() {
            done(png);
        }
    });
    unsafe { view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &block) };
}

/// Runs `script` in a window's page and gives `done` what it returned, when that's a string, on
/// the main thread. False when it couldn't be asked.
pub fn ask_page(window: &WebviewWindow, script: &str, done: impl FnOnce(Option<String>) + Send + 'static) -> bool {
    let script = script.to_string();
    window.with_webview(move |webview| evaluate(webview.inner() as *const objc2_web_kit::WKWebView, &script, done)).is_ok()
}

fn evaluate(view: *const objc2_web_kit::WKWebView, script: &str, done: impl FnOnce(Option<String>) + 'static) {
    // SAFETY: as in `snapshot`.
    let Some(view) = (unsafe { view.as_ref() }) else {
        done(None);
        return;
    };
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move |result: *mut AnyObject, _error: *mut objc2_foundation::NSError| {
        // SAFETY: WebKit hands the completion the script's value for the call, or null with an error.
        let text = unsafe { result.as_ref() }.and_then(|r| r.downcast_ref::<NSString>()).map(|s| s.to_string());
        if let Some(done) = done.take() {
            done(text);
        }
    });
    unsafe { view.evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&block)) };
}

/// An image's bytes as PNG.
fn png_of(image: &objc2_app_kit::NSImage) -> Option<Vec<u8>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_foundation::NSDictionary;
    let tiff = image.TIFFRepresentation()?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(png.to_vec())
}

/// A board window's title bar: the page draws under it and its buttons over the page, the close
/// button at `buttons` when given (windows.md).
pub fn overlay_title_bar<'a, R: tauri::Runtime, M: tauri::Manager<R>>(b: tauri::WebviewWindowBuilder<'a, R, M>, buttons: Option<(f64, f64)>) -> tauri::WebviewWindowBuilder<'a, R, M> {
    let b = b.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
    match buttons {
        Some((x, y)) => b.traffic_light_position(tauri::LogicalPosition::new(x, y)),
        None => b,
    }
}

/// The app was asked to show itself with none of its windows up: its Dock icon clicked.
pub fn reopened(event: &tauri::RunEvent) -> bool {
    matches!(event, tauri::RunEvent::Reopen { .. })
}

/// Puts the menu bar item's mark on it (menubar.rs `put_mark`) as a template, which macOS draws
/// in the menu bar's own colors.
pub fn put_tray_mark(tray: &tray_icon::TrayIcon, mark: tray_icon::Icon) -> tray_icon::Result<()> {
    tray.set_icon_templated(Some(mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_stack_as_the_windows_do() {
        let at = Level::raw;
        // The lines are under the cards they join, and the cards no higher than the bar.
        assert!(at(Level::Lines) < at(Level::Card));
        assert!(at(Level::Card) <= at(Level::FloatingBar));
        assert!(at(Level::Card) < at(Level::DockedBar));
        assert_eq!(at(Level::Kept), at(Level::Card));
        // Docked, the bar is over the menu bar and its status items, and the peek is over the
        // floating bar and other apps' status items.
        assert!(at(Level::DockedBar) > NSMainMenuWindowLevel && at(Level::DockedBar) > NSStatusWindowLevel);
        assert!(at(Level::Peek) > at(Level::FloatingBar) && at(Level::Peek) > NSStatusWindowLevel);
        // The quick panel is over them all, the docked bar and the peek too.
        assert!(at(Level::Quick) > at(Level::DockedBar) && at(Level::Quick) > at(Level::Peek));
        // As AppKit counts them: the menu bar is 24 and its status items 25.
        assert_eq!([Level::Lines, Level::Card, Level::Kept, Level::FloatingBar, Level::Outline, Level::Peek, Level::DockedBar, Level::Quick].map(at), [24, 25, 25, 25, 25, 26, 26, 27]);
    }

    /// Which of a panel's answers a class gives itself, rather than leaving them to NSPanel.
    fn overrides(keys: Keys, unconstrained: bool) -> [bool; 4] {
        let class = class(keys, unconstrained);
        [sel!(canBecomeKeyWindow), sel!(canBecomeMainWindow), sel!(isKeyWindow), sel!(constrainFrameRect:toScreen:)].map(|s| {
            let of = |c: &AnyClass| c.instance_method(s).map(|m| m.implementation() as usize);
            of(class) != of(NSPanel::class())
        })
    }

    #[test]
    fn a_class_overrides_only_what_its_way_with_the_keyboard_answers() {
        // The bar's, the cards' and the lines': all four.
        assert_eq!(overrides(Keys::WhenAsked, true), [true, true, true, true]);
        assert_eq!(overrides(Keys::WhenAsked, false), [true, true, true, false]);
        // The peek's and a kept session's: AppKit places them as it places any window.
        assert_eq!(overrides(Keys::OnClick, false), [true, true, true, false]);
        assert!(!std::ptr::eq(class(Keys::OnClick, false), class(Keys::WhenAsked, false)));
        // The quick panel's: whether it's key is AppKit's to say.
        assert_eq!(overrides(Keys::Always, false), [true, true, false, false]);
        // Asked for again, it's the same class.
        assert!(std::ptr::eq(class(Keys::WhenAsked, true), class(Keys::WhenAsked, true)));
        assert!(!std::ptr::eq(class(Keys::WhenAsked, true), class(Keys::WhenAsked, false)));
    }

    #[test]
    fn a_window_with_storage_of_its_own_takes_a_smaller_class_and_gets_its_own_back() {
        // As tao's window, which has an ivar, takes NSPanel's class, which has none past NSWindow's.
        let mut wide = ClassBuilder::new(c"CodealongTestWide", NSObject::class()).expect("a new class");
        wide.add_ivar::<usize>(c"own");
        let (wide, narrow) = (wide.register(), ClassBuilder::new(c"CodealongTestNarrow", NSObject::class()).expect("a new class").register());
        assert!(narrow.instance_size() < wide.instance_size());
        // SAFETY: NSObject's `new`, whose result is owned.
        let object: Retained<NSObject> = unsafe { msg_send![wide, new] };
        let object: &AnyObject = &object;
        // SAFETY: neither class adds anything to NSObject's but the ivar, which nothing reads.
        unsafe { set_class(object, narrow) };
        assert_eq!(object.class(), narrow);
        // SAFETY: the class it was made with.
        unsafe { set_class(object, wide) };
        assert_eq!(object.class(), wide);
    }

    #[test]
    fn a_panel_answers_truthfully_only_while_it_has_the_keyboard() {
        // Addresses no window has.
        let (a, b) = (0x10usize, 0x20usize);
        assert!(!engaged(a as *const AnyObject));
        note(a, true);
        note(a, true);
        note(b, true);
        assert!(engaged(a as *const AnyObject) && engaged(b as *const AnyObject));
        // Taken once, however often it was given.
        note(a, false);
        assert!(!engaged(a as *const AnyObject) && engaged(b as *const AnyObject));
        note(b, false);
        assert!(!engaged(b as *const AnyObject));
    }

    #[test]
    fn every_panel_is_on_every_space_and_out_of_the_window_cycle() {
        let everywhere = NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::IgnoresCycle;
        assert_eq!(Spaces::Stationary.behavior(), everywhere | NSWindowCollectionBehavior::Stationary);
        assert_eq!(Spaces::Transient.behavior(), everywhere | NSWindowCollectionBehavior::Transient);
    }

    #[test]
    fn prefer_overlay_scrollbars_sets_argument_domain_without_dropping_other_args() {
        struct Restore(Retained<NSUserDefaults>, Retained<objc2_foundation::NSDictionary<NSString, AnyObject>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                // SAFETY: NSArgumentDomain is a constant Foundation string; restores the saved domain.
                unsafe { self.0.setVolatileDomain_forName(&self.1, NSArgumentDomain) };
            }
        }
        let defaults = NSUserDefaults::standardUserDefaults();
        // SAFETY: NSArgumentDomain is a constant Foundation string; snapshot and restore around the test.
        let saved = unsafe { defaults.volatileDomainForName(NSArgumentDomain) };
        let _guard = Restore(defaults.clone(), saved);

        let seed = NSMutableDictionary::<NSString, AnyObject>::new();
        let kept_key = NSString::from_str("CodealongTestArg");
        let kept_val = NSString::from_str("kept");
        let bar_key = NSString::from_str("AppleShowScrollBars");
        unsafe {
            seed.setObject_forKey(&*kept_val, ProtocolObject::from_ref(&*kept_key));
            defaults.setVolatileDomain_forName(&seed, NSArgumentDomain);
        }

        // Explicit Always / WhenScrolling leave NSArgumentDomain untouched.
        prefer_overlay_scrollbars_for(&defaults, Some("Always"));
        prefer_overlay_scrollbars_for(&defaults, Some("WhenScrolling"));
        let after_explicit = unsafe { defaults.volatileDomainForName(NSArgumentDomain) };
        assert!(after_explicit.objectForKey(&bar_key).is_none());
        assert!(after_explicit.objectForKey(&kept_key).is_some());

        // Automatic (or unset) adds AppleShowScrollBars=WhenScrolling while preserving other args.
        prefer_overlay_scrollbars_for(&defaults, Some("Automatic"));
        let after_auto = unsafe { defaults.volatileDomainForName(NSArgumentDomain) };
        let got = after_auto.objectForKey(&bar_key).and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string());
        let kept = after_auto.objectForKey(&kept_key).and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string());
        assert_eq!(got.as_deref(), Some("WhenScrolling"));
        assert_eq!(kept.as_deref(), Some("kept"));
    }

    #[test]
    fn background_tracking_area_requests_always_active_mouse_moves() {
        let area = background_tracking_area();
        let want = NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::InVisibleRect;
        assert_eq!(area.options(), want);
        let owner = area.owner().expect("tracking area has a silent owner");
        let cls = owner.class();
        assert!(cls.instance_method(sel!(mouseMoved:)).is_some());
        assert!(cls.instance_method(sel!(mouseEntered:)).is_some());
        assert!(cls.instance_method(sel!(mouseExited:)).is_some());
    }
}
