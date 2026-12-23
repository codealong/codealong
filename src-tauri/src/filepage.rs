//! HTML pages a session made, shown in the file preview (src/ui/filePreview/) at
//! `codealong-page://localhost/<token>/.page/`, in a frame sandboxed to its scripts alone, with the
//! pictures, styles and scripts the page itself names beside it (the engine's sentfile/html.rs
//! checks the page for each). A page can come from anywhere an agent got it, so it's kept as a
//! dashboard's are (dashpage.rs, which says why each part of that holds): a policy of its own
//! that reaches no network, an origin of its own, and none of the app's calls, which is why none
//! is served where the webview would give a frame those (Windows).
//!
//! Which page a token is for is kept here, not said in the address, where another page could
//! write a file's path. One from another machine is there with all it names: the page came whole
//! before it was shown, and what it names is brought as the frame asks for it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use codealong_engine::{api::FileAt, sentfile::html};
use tauri::http::{header, Response, StatusCode};

use crate::{dashpage, sentfiles, view};

/// What a page may do: run what it has, load what it names, and nothing over the network.
const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' codealong-page:; style-src 'unsafe-inline' codealong-page:; img-src codealong-page: data: blob:; media-src codealong-page: data: blob:; font-src codealong-page: data:; connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'";

/// How many pages stay open to their frames, the latest.
const OPEN: usize = 24;

/// On this machine the window knows the folder or worktree. For a remote page, only
/// the machine it came from decides that, by the session's own record.
#[derive(Clone, Debug, serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged)]
pub enum PageFrom {
    Remote { key: String, at: FileAt },
    Folder { folder: PathBuf },
    Session { roots: Vec<PathBuf> },
}

#[derive(Clone)]
struct Page {
    token: String,
    /// The page here: itself, or the copy that came.
    path: PathBuf,
    asked: bool,
    from: PageFrom,
}

static PAGES: Mutex<VecDeque<Page>> = Mutex::new(VecDeque::new());

/// Opens a page to a frame, and gives the token its address has.
pub fn open(path: PathBuf, asked: bool, from: PageFrom) -> Result<String, String> {
    open_in(path, asked, from, &crate::util::home())
}

fn open_in(path: PathBuf, asked: bool, mut from: PageFrom, home: &Path) -> Result<String, String> {
    if !dashpage::served_on(crate::os::current()) {
        return Err("Pages aren’t shown on Windows yet: open it in your browser.".into());
    }
    if !path.is_absolute() || page_mime(&path) != Some(HTML) {
        return Err("That isn’t an HTML page.".into());
    }
    // A local folder keeps the spelling in the reply (often ~/…), even after listing it
    // gave us the page's full path. A remote spelling belongs to the machine that wrote it.
    let expand = |p: &mut PathBuf| *p = crate::util::expand_in(&p.to_string_lossy(), home);
    match &mut from {
        PageFrom::Folder { folder } => expand(folder),
        PageFrom::Session { roots } => roots.iter_mut().for_each(expand),
        PageFrom::Remote { .. } => {}
    }
    let mut token = [0u8; 16];
    crate::os::system::random_bytes(&mut token);
    let token: String = token.iter().map(|b| format!("{b:02x}")).collect();
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    pages.push_back(Page { token: token.clone(), path, asked, from });
    while pages.len() > OPEN {
        pages.pop_front();
    }
    Ok(token)
}

const HTML: &str = "text/html; charset=utf-8";

/// What a page, or a file it loads, is served as; none for one it can't.
fn page_mime(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" => HTML,
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "vtt" => "text/vtt; charset=utf-8",
        "ogg" => "audio/ogg",
        _ => return crate::util::media_mime(path),
    })
}

/// Bounded worker pool for `codealong-page://` requests so a page with many assets or a looping
/// script never spawns unbounded OS threads while keeping every legitimate asset request queued.
const WORKERS: usize = 4;

type Job = (String, Option<String>, tauri::UriSchemeResponder);

fn pool() -> &'static mpsc::Sender<Job> {
    static POOL: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..WORKERS {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("filepage-{i}")).spawn(move || {
                loop {
                    let job = {
                        let Ok(guard) = rx.lock() else { break };
                        match guard.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        }
                    };
                    let (path, range, responder) = job;
                    responder.respond(respond(&path, range.as_deref()).unwrap_or_else(sentfiles::status_only));
                }
            });
        }
        tx
    })
}

pub fn serve(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    let path = request.uri().path().to_string();
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    if let Err(err) = pool().send((path, range, responder)) {
        err.0.2.respond(sentfiles::status_only(StatusCode::SERVICE_UNAVAILABLE));
    }
}

/// One virtual folder below the token leaves room for an asset's leading `../` without
/// the browser dropping the token. A real asset name can never start with a dot.
fn respond(path: &str, range: Option<&str>) -> Result<Response<Vec<u8>>, StatusCode> {
    let (token, name) = path.trim_start_matches('/').split_once('/').ok_or(StatusCode::NOT_FOUND)?;
    let page = PAGES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.token == token).cloned().ok_or(StatusCode::NOT_FOUND)?;
    let built = Response::builder()
        .header("Content-Security-Policy", POLICY)
        // The frame has an origin of its own, which a font or a module is asked for from.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if name == ".page/" {
        let real = dunce::canonicalize(&page.path).map_err(|_| StatusCode::NOT_FOUND)?;
        if page_mime(&real) != Some(HTML) {
            return Err(StatusCode::FORBIDDEN);
        }
        if !matches!(page.from, PageFrom::Remote { .. }) && codealong_engine::sentfile::asks_first(&real) && !page.asked {
            return Err(StatusCode::FORBIDDEN);
        }
        return sentfiles::answer(&real, HTML, range, built);
    }
    let name = html::asset_name(name).ok_or(StatusCode::NOT_FOUND)?;
    let here = |scope| html::shared(&page.path, &name, page.asked, scope).ok();
    let file = match &page.from {
        PageFrom::Session { roots } => here(html::Scope::Session(roots)),
        PageFrom::Folder { folder } => here(html::Scope::Folder(folder)),
        PageFrom::Remote { key, at } => brought(key, at, &name, page.asked),
    };
    let file = file.ok_or(StatusCode::NOT_FOUND)?;
    sentfiles::answer(&file, page_mime(&file).ok_or(StatusCode::FORBIDDEN)?, range, built)
}

/// What a page on another machine names as `name`, brought here whole.
fn brought(key: &str, page: &FileAt, name: &str, asked: bool) -> Option<PathBuf> {
    let at = FileAt { asset: name.to_string(), ..page.clone() };
    let mut got = 0u64;
    loop {
        let args = serde_json::json!({ "key": key, "at": at, "asked": asked });
        let pulled: codealong_engine::calls::Pulled = view::call_as("session_file_pull", args).ok()?;
        if let Some(path) = pulled.path {
            return Some(path.into());
        }
        if pulled.got <= got {
            return None;
        }
        got = pulled.got;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_served_with_what_it_names_and_nothing_else() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let dir = std::env::temp_dir().join(format!("codealong-filepage-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("css")).unwrap();
        let page = dir.join("tour.html");
        std::fs::write(&page, "<link rel=stylesheet href='css/tour.css'><script src='tour.js'></script>").unwrap();
        for (name, text) in [("css/tour.css", "b{}"), ("tour.js", "go()"), ("other.js", "no()")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let from = || PageFrom::Session { roots: vec![dir.clone()] };
        let token = open(page.clone(), false, from()).unwrap();
        let get = |path: &str| respond(&format!("/{token}/.page/{path}"), None);
        let served = get("").unwrap();
        assert_eq!((served.headers()[header::CONTENT_TYPE].to_str().unwrap(), served.headers()["Content-Security-Policy"].to_str().unwrap()), (HTML, POLICY));
        let css = get("css%2Ftour.css").unwrap();
        assert_eq!((css.body().as_slice(), css.headers()[header::CONTENT_TYPE].to_str().unwrap()), (b"b{}".as_slice(), "text/css; charset=utf-8"));
        assert!(get("tour.js").is_ok());
        assert_eq!(get("other.js").unwrap_err(), StatusCode::NOT_FOUND);
        assert_eq!(get("../tour.html").unwrap_err(), StatusCode::NOT_FOUND);
        assert_eq!(respond("/0000/", None).unwrap_err(), StatusCode::NOT_FOUND);
        assert!(open(dir.join("tour.js"), false, from()).is_err());
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "secret").unwrap();
        let link = dir.join("tricky.html");
        crate::os::files::symlink(&secret, &link).unwrap();
        let tricky = open(link, false, from()).unwrap();
        assert_eq!(respond(&format!("/{tricky}/.page/"), None).unwrap_err(), StatusCode::FORBIDDEN);
        assert!(crate::os::as_if(crate::os::Os::Windows, || open(page, false, from())).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_page_and_its_sibling_images_keep_the_same_token() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let dir = std::env::temp_dir().join(format!("codealong-gallery-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("gallery")).unwrap();
        std::fs::create_dir_all(dir.join("images")).unwrap();
        let page = dir.join("gallery/index.html");
        std::fs::write(&page, r#"<img src="a%20b.webp"><img loading="lazy" src="../images/a%20b.webp?size=1">"#).unwrap();
        std::fs::write(dir.join("gallery/a b.webp"), "here").unwrap();
        std::fs::write(dir.join("images/a b.webp"), "sibling").unwrap();
        std::fs::write(dir.join("images/other.webp"), "other").unwrap();
        let folder = PageFrom::Folder { folder: format!("~/{}/", dir.file_name().unwrap().to_string_lossy()).into() };
        let named = open_in(page.clone(), false, folder, dir.parent().unwrap()).unwrap();
        assert_eq!(respond(&format!("/{named}/images/a%20b.webp"), None).unwrap().body(), b"sibling");
        let token = open(page, false, PageFrom::Session { roots: vec![dir.clone()] }).unwrap();
        let get = |path: &str| respond(&format!("/{token}/{path}"), None);
        assert_eq!(get(".page/a%20b.webp").unwrap().body(), b"here");
        let pic = get("images/a%20b.webp").unwrap();
        assert_eq!(pic.body(), b"sibling");
        assert_eq!(pic.headers()[header::CONTENT_TYPE], "image/webp");
        for bad in ["images/other.webp", ".page/..%2Fimages/a%20b.webp", "../images/a%20b.webp", "images/%2e%2e/a.webp"] {
            assert_eq!(get(bad).unwrap_err(), StatusCode::NOT_FOUND, "{bad}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_page_reaches_no_network() {
        assert!(POLICY.contains("default-src 'none'") && POLICY.contains("connect-src 'none'") && POLICY.contains("frame-src 'none'"));
        assert!(!POLICY.contains("http") && !POLICY.contains("codealong-file"), "nor a file it doesn't name");
    }
}
