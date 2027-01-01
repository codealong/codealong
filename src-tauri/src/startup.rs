//! What a page asks waits until the app has started.
//!
//! Tauri makes the main window, whose page loads and asks for the board, the bar's place and where
//! updates stand, and only then runs `setup` (lib.rs `run`), which makes the other windows and
//! manages what the commands read, one after another. On macOS and Linux that's never seen: a page
//! is heard by the main thread's loop, which waits for `setup` to end. On Windows WebView2 makes a
//! webview only while its thread handles messages, so wry handles them for each window `setup`
//! makes, and what the pages already up ask is among them (`.claude/rules/tauri.md`). A command
//! then ran halfway through: `update_status` found no `Updates` and ended the app, as a panic under
//! WebView2's call does, and the others found a window's state missing, or half its saved windows.
//!
//! So commands come in through one door, which opens as `setup` ends, in the order they were
//! asked. Nothing in `setup` may wait on a page's command, as nothing could on a Mac.
//!
//! What else Windows hands the thread meanwhile (a window's events, a menu's, the work other
//! threads post to it) tao keeps until `setup` is done, so only commands need this.

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use tauri::ipc::Invoke;
use tauri::{App, Runtime};

type Asked = Box<dyn FnOnce() + Send>;

/// Whether `setup` is done: what pages asked before, in order, until it is.
#[derive(Clone)]
pub struct Startup(Arc<Mutex<Option<Vec<Asked>>>>);

impl Default for Startup {
    fn default() -> Self {
        Startup(Arc::new(Mutex::new(Some(Vec::new()))))
    }
}

impl Startup {
    /// The app's `setup`, which answers what the pages asked meanwhile as its last step.
    pub fn setup<R: Runtime>(&self, setup: impl FnOnce(&mut App<R>) -> Result<(), Box<dyn Error>> + Send + 'static) -> impl FnOnce(&mut App<R>) -> Result<(), Box<dyn Error>> + Send + 'static {
        let startup = self.clone();
        move |app| {
            setup(app)?;
            startup.done();
            Ok(())
        }
    }

    /// The app's handler of the pages' commands, which has none of them before `setup` is done.
    pub fn commands<R: Runtime>(&self, answer: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
        let (startup, answer) = (self.clone(), Arc::new(answer));
        move |invoke| {
            let mut waiting = startup.0.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(asked) = waiting.as_mut() else {
                drop(waiting);
                return answer(invoke);
            };
            let answer = answer.clone();
            asked.push(Box::new(move || {
                // Tauri says this itself of one the handler doesn't know, but not of one that waited.
                let (resolver, name) = (invoke.resolver.clone(), invoke.message.command().to_string());
                if !answer(invoke) {
                    resolver.reject(format!("Command {name} not found"));
                }
            }));
            true
        }
    }

    /// Opens the door, and answers what waited at it. The lock isn't held meanwhile: a command may
    /// make a window, and so hear the next one.
    fn done(&self) {
        let asked = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        for answer in asked.into_iter().flatten() {
            answer();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse};
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
    use tauri::webview::InvokeRequest;
    use tauri::{Manager, WebviewWindow, WebviewWindowBuilder};

    use super::*;

    /// What `setup` manages last, as `Updates` is.
    struct Last(&'static str);

    /// A page's command, as WebView2 hands one over on Windows while `setup` makes a window.
    fn ask(page: &WebviewWindow<MockRuntime>, cmd: &str) -> Receiver<Result<serde_json::Value, serde_json::Value>> {
        let (tx, rx) = channel();
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: crate::page_origin(None).parse().unwrap(),
            body: InvokeBody::default(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        let answered = move |_, _, answer, _, _| {
            tx.send(match answer {
                InvokeResponse::Ok(body) => Ok(body.deserialize().unwrap()),
                InvokeResponse::Err(e) => Err(e.0),
            })
            .unwrap();
        };
        AsRef::<tauri::Webview<MockRuntime>>::as_ref(page).clone().on_message(request, Box::new(answered));
        rx
    }

    /// Reads what `setup` manages last the way that ends the app without it (`state`), and says
    /// which command did.
    fn answer(invoke: Invoke<MockRuntime>) -> bool {
        let name = invoke.message.command().to_string();
        if name == "unknown" {
            return false;
        }
        let last = invoke.message.webview_ref().state::<Last>().0;
        invoke.resolver.resolve(format!("{name}: {last}"));
        true
    }

    /// `App::run_iteration` is the one way to have the mock app run `setup` and come back.
    #[allow(deprecated)]
    fn start(app: &mut App<MockRuntime>) {
        app.run_iteration(|_, _| {});
    }

    /// The app ended as it started on Windows: the main window's page asked where updates stand
    /// while `setup` was making the other windows, before it managed `Updates`.
    #[test]
    fn a_page_that_asks_before_setup_is_done_is_answered_once_it_is() {
        let startup = Startup::default();
        let (told, heard) = channel();
        let setup = move |app: &mut App<MockRuntime>| {
            let page = WebviewWindowBuilder::new(app, "main", Default::default()).build()?;
            let asked = ["first", "unknown", "second"].map(|cmd| ask(&page, cmd));
            assert!(asked.iter().all(|a| a.try_recv().is_err()), "answered before setup was done");
            app.manage(Last("managed"));
            told.send(asked)?;
            Ok(())
        };
        let mut app = mock_builder().setup(startup.setup(setup)).invoke_handler(startup.commands(answer)).build(mock_context(noop_assets())).unwrap();
        start(&mut app);
        let answers = heard.recv().unwrap().map(|a| a.try_recv().expect("answered as setup ended"));
        assert_eq!(answers, [Ok("first: managed".into()), Err("Command unknown not found".into()), Ok("second: managed".into())]);
        // From then on each is answered as it's asked.
        let page = app.get_webview_window("main").unwrap();
        assert_eq!(ask(&page, "later").try_recv().unwrap(), Ok("later: managed".into()));
        assert_eq!(ask(&page, "unknown").try_recv().unwrap(), Err("Command unknown not found".into()));
    }

    #[test]
    fn what_waited_is_answered_in_the_order_it_was_asked() {
        let startup = Startup::default();
        let (tx, rx) = channel();
        for n in 0..3 {
            let (tx, door) = (tx.clone(), startup.clone());
            startup.0.lock().unwrap().as_mut().unwrap().push(Box::new(move || {
                // Another can come in while one is answered: the door is open, and not locked.
                assert!(door.0.try_lock().unwrap().is_none());
                tx.send(n).unwrap();
            }));
        }
        assert!(rx.try_recv().is_err());
        startup.done();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [0, 1, 2]);
    }

    /// Nothing starts the app on Windows before a release does, so the app itself is held to it
    /// here: its `setup` and its commands both go through the door.
    #[test]
    fn the_app_hears_its_pages_only_through_the_door() {
        for (call, through) in [(".setup(", ".setup(startup.setup("), (".invoke_handler(", ".invoke_handler(startup.commands(")] {
            let calls: Vec<&str> = include_str!("lib.rs").lines().map(str::trim).filter(|l| l.starts_with(call)).collect();
            assert!(calls.len() == 1 && calls[0].starts_with(through), "lib.rs `run` has {calls:?}, where a page's command must wait for setup: {through}…)");
        }
    }
}
