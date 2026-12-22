//! The pages custom dashboard sections draw (the engine's dashboards/), served to the windows at
//! `codealong-dash://localhost/<dashboard id>.<section id>` for a sandboxed frame
//! (src/ui/dashboards/CustomSection.tsx).
//!
//! An agent writes the page, and may have built it from text strangers wrote (an advisory, an
//! issue), so it's kept from everything but itself. Its own policy (`POLICY`) lets it run its
//! scripts and styles and show pictures written into it, and nothing else: no network, so it can't
//! send what it's shown anywhere, and no frames or forms. Served from a scheme of its own, it
//! doesn't take the main window's policy, as a page written into a frame (`srcdoc`) would, which
//! would stop its scripts. The frame's sandbox gives it an origin of its own, and Tauri gives only
//! a window's main frame its calls (`initialization_script` is main-frame only), so it reaches the
//! window by messages alone (`BRIDGE`).
//!
//! That last holds where the webview keeps a script to the main frame: WKWebView on macOS and
//! WebKitGTK on Linux do (wry's `for_main_only`), but wry's WebView2 backend puts every start-up
//! script into every frame (webview2/mod.rs, wry 0.58), so on Windows a page could be given
//! Tauri's calls. There no page is served (`served_on`), until WebView2 is shown to keep them out.

use std::sync::atomic::{AtomicUsize, Ordering};

use tauri::http::{header, Response, StatusCode};

use crate::{os, view};

/// What a page may do.
const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

/// What a page starts with: `window.codealong`, and the window's colors as it gives them.
const BRIDGE: &str = include_str!("dashbridge.js");
/// The most pages read at once, across every window: each waits on the server, on a thread of its
/// own. One asked for past that is told to load again in a moment.
const MOST_READS: usize = 8;
static READING: AtomicUsize = AtomicUsize::new(0);

const BASE: &str = "<style>:root{color-scheme:light dark}body{margin:0;font:13px/18px -apple-system,system-ui,sans-serif;color:var(--ink);background:transparent}</style>";

/// Whether this OS's webview keeps the app's calls out of a page's frame.
pub fn served_on(os: os::Os) -> bool {
    !matches!(os, os::Os::Windows)
}

pub fn serve(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    let path = request.uri().path().trim_start_matches('/').to_string();
    if READING.fetch_add(1, Ordering::SeqCst) >= MOST_READS {
        READING.fetch_sub(1, Ordering::SeqCst);
        // A page's own policy doesn't stop it loading again.
        let busy = "<!doctype html><meta http-equiv=\"refresh\" content=\"2\"><p style=\"font:12px system-ui;color:gray\">Loading…</p>";
        let r = Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).header(header::CONTENT_TYPE, "text/html; charset=utf-8").header("Content-Security-Policy", POLICY).body(busy.as_bytes().to_vec());
        responder.respond(r.unwrap_or_else(|_| Response::new(Vec::new())));
        return;
    }
    std::thread::spawn(move || {
        let page = if served_on(os::current()) { page(&path) } else { Err("Custom sections aren't shown on Windows yet.".to_string()) };
        let (status, body) = match page {
            Ok(html) => (StatusCode::OK, html),
            Err(why) => (StatusCode::NOT_FOUND, format!("<!doctype html><p style=\"font:12px system-ui;color:gray\">{}</p>", escaped(&why))),
        };
        let response = Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header("Content-Security-Policy", POLICY)
            .header(header::CACHE_CONTROL, "no-store")
            .body(body.into_bytes());
        READING.fetch_sub(1, Ordering::SeqCst);
        responder.respond(response.unwrap_or_else(|_| {
            let mut r = Response::new(Vec::new());
            *r.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            r
        }));
    });
}

/// The page a path names, `<dashboard id>.<section id>`, with the bridge put in.
fn page(path: &str) -> Result<String, String> {
    let (id, section) = path.split_once('.').ok_or_else(|| "No such page.".to_string())?;
    let html: String = view::call_as("dashboard_template", serde_json::json!({ "id": id, "section": section }))?;
    Ok(with_bridge(&html))
}

/// A page with the bridge in its head, before any script of its own: after its `<head>`, else
/// its `<html>`, else its doctype, else at its start.
pub fn with_bridge(html: &str) -> String {
    let inject = format!("{BASE}<script>{BRIDGE}</script>");
    let lower = html.to_ascii_lowercase();
    // The tag itself, not one that starts the same (`<header>` isn't `<head>`).
    let after_tag = |tag: &str| {
        let at = lower.match_indices(tag).map(|(at, _)| at).find(|&at| lower[at + tag.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace()))?;
        lower[at..].find('>').map(|end| at + end + 1)
    };
    match after_tag("<head").or_else(|| after_tag("<html")).or_else(|| after_tag("<!doctype")) {
        Some(at) => format!("{}{inject}{}", &html[..at], &html[at..]),
        None => format!("<!doctype html><meta charset=\"utf-8\">{inject}{html}"),
    }
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_goes_in_before_the_pages_own_scripts() {
        let bridged = |html: &str| with_bridge(html).replace(&format!("{BASE}<script>{BRIDGE}</script>"), "[bridge]");
        assert_eq!(bridged("<!DOCTYPE html><html lang=en><head><title>x</title><script>a()</script></head>"), "<!DOCTYPE html><html lang=en><head>[bridge]<title>x</title><script>a()</script></head>");
        assert_eq!(bridged("<html><body>hi</body></html>"), "<html>[bridge]<body>hi</body></html>");
        assert_eq!(bridged("<header>Top</header>"), "<!doctype html><meta charset=\"utf-8\">[bridge]<header>Top</header>");
        assert_eq!(bridged("<div id=chart></div><script>draw()</script>"), "<!doctype html><meta charset=\"utf-8\">[bridge]<div id=chart></div><script>draw()</script>");
    }

    #[test]
    fn no_page_is_served_where_the_webview_gives_every_frame_its_calls() {
        assert!(served_on(os::Os::MacOs) && served_on(os::Os::Linux));
        assert!(!served_on(os::Os::Windows));
    }

    #[test]
    fn a_page_reaches_nothing_but_itself() {
        for kept in ["default-src 'none'", "connect-src 'none'", "frame-src 'none'", "form-action 'none'"] {
            assert!(POLICY.contains(kept), "{kept}");
        }
        assert!(!POLICY.contains("http"), "no network source is allowed");
    }
}
