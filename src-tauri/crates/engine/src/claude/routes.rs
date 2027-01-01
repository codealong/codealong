//! The ways a prompt reaches a Claude Code session, from its registry entry. Its own are the
//! background service's socket (daemon.rs), the session's (peer.rs) and the Claude app (app.rs).

use std::path::Path;

use super::app::InApp;
use super::daemon::Background;
use super::peer::Message;
use super::registry::RegistryEntry;
use crate::model::{Session, Surface};
use crate::send::Route;
use std::path::PathBuf;
use super::{holds_in, keys_reach, live, live_mode, record, transcript, unqueue, ClaudeCode, SEND_NOW};
use super::conversation::last_prompt_taken_back;
use super::pending::press_in;
use crate::harness::Adapter as _;
use super::daemon::daemon_socket;
use super::registry::session_entry;
use crate::config::AccountCfg;
use serde_json::Value;

/// Claude Code's ways in, best first, from its registry entry and whether its daemon runs.
/// Pure, so the choice has tests. A live session: its daemon for a background job, its
/// terminal, then its cross-session socket; one that isn't running: the Claude app for an app
/// session, else a terminal that resumes it.
pub fn claude_routes(session: &Session, registry: Option<&RegistryEntry>, home: &Path, daemon: Option<&Path>, mode: Option<String>) -> Vec<Route> {
    if !session.live {
        return vec![if session.surface == Surface::App { InApp.into() } else { Route::Resume }];
    }
    let mut out = Vec::new();
    let kind = registry.and_then(|r| r.kind.as_deref());
    let job = registry.and_then(|r| r.job_id.as_deref());
    if let (Some("bg"), Some(job), Some(socket)) = (kind, job, daemon) {
        out.push(Background { socket: socket.to_path_buf(), key_file: home.join("daemon/control.key"), job: job.to_string() }.into());
    }
    if session.surface == Surface::Cli && kind != Some("bg") {
        if let Some(pid) = session.pid {
            out.push(Route::Type { pid });
        }
    }
    let peer = registry.filter(|r| r.peer_protocol == Some(1)).and_then(|r| Some((r.messaging_socket.as_deref()?, r.session_id.as_str())));
    if let Some((socket, id)) = peer {
        out.push(Message { socket: socket.to_string(), session_id: id.to_string(), mode }.into());
    }
    out
}

impl crate::harness::Sending for ClaudeCode {
    fn routes(&self, account: &crate::config::AccountCfg, s: &crate::model::Session) -> Vec<crate::send::Route> {
        let home = account.home_path();
        // One that isn't running has no registry entry or socket to read: it's resumed, or goes on
        // in its app. Asked of stopped sessions for every board (nudges.rs `stopped_primaries`).
        if !s.live {
            return claude_routes(s, None, &home, None, None);
        }
        let registry = session_entry(&home, s);
        let mode = live_mode(account, s, registry.as_ref());
        claude_routes(s, registry.as_ref(), &home, daemon_socket(&home).as_deref(), mode)
    }
    fn takes_between_steps(&self) -> bool { true }

    /// Its send-now key, typed after the prompt where keys reach it (`sends_now_with`). A
    /// Claude app session takes messages only on its socket, where `priority: "now"` waits for
    /// a running command as `next` does, then ends the turn and starts another on the message.
    fn steers(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        keys_reach(ctx, s)
    }

    fn sends_now_with(&self) -> Option<&'static str> {
        Some(SEND_NOW)
    }

    /// By the `enqueue` its transcript gets as the box takes the message while a turn runs.
    fn queued_as(&self, account: &crate::config::AccountCfg, s: &crate::model::Session, text: &str, since: i64) -> Option<String> {
        transcript::queued_as(&self.records(account, s).into_iter().next()?, text, since)
    }

    /// Its send-now key pressed with nothing in the box, as the hint under what it holds in its
    /// terminal offers: in the terminal it runs in, or a background job's through its account's
    /// service. Its turn goes on with everything it holds: a running command moves to the
    /// background, and a reply it's writing stops where it is (2.1.358, tmux and a background job,
    /// 2026-12-30; 2.1.307 cut the command short, as Escape does). Something typed into a
    /// terminal's box and not sent would go too.
    fn steer_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<String> {
        if !s.queued.iter().any(|m| m.id == id) {
            anyhow::bail!("Claude Code doesn't hold that message any more: its turn has taken it in.");
        }
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        press_in(&home, s, &registry, crate::launch::Key::Keys(SEND_NOW), "Send it now from there.")?;
        let held = s.queued.len();
        Ok(if held > 1 { format!("“{}” takes the {held} messages it held now.", s.title) } else { format!("“{}” takes it now.", s.title) })
    }

    /// It stops a reply it's writing, and in older versions a running command (`steer_queued`).
    fn steer_queued_stops(&self) -> bool {
        true
    }

    /// ↑ in its box, which gives back everything of yours it holds, emptied with keys that don't
    /// stop the turn, and the others typed in again (unqueue.rs): in the terminal it runs in, or a
    /// background job's through its account's service. Only while its turn runs and asks you
    /// nothing, since a question or a prompt to allow takes ↑ as its own. A draft typed into a
    /// terminal's box and not sent is emptied with them.
    fn remove_queued(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, id: &str) -> anyhow::Result<crate::harness::Unqueued> {
        if !s.queued.iter().any(|m| m.id == id) {
            anyhow::bail!("Claude Code doesn't hold that message any more: its turn has taken it in.");
        }
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        match registry.status.as_str() {
            "busy" => {}
            "waiting" => anyhow::bail!("{} waits on you in its terminal, which would take ↑ as an answer: answer it first.", crate::send::quoted(&s.title)),
            _ => anyhow::bail!("Its turn has ended, so it has taken in what it held."),
        }
        let way = if s.attach_command.is_some() {
            let job = registry.job_id.ok_or_else(|| anyhow::anyhow!("Claude Code didn't record which job it is."))?;
            let socket = daemon_socket(&home).ok_or_else(|| anyhow::anyhow!("Its account's background service isn't running."))?;
            unqueue::Way::Job { socket, key_file: home.join("daemon/control.key"), job }
        } else {
            let pid = s.pid.ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
            let Some(host) = crate::launch::terminal_host(pid, Path::new(&s.cwd))? else {
                anyhow::bail!("It isn't in a terminal Codealong can press keys in ({}). Take it out there: ↑ brings back what it holds.", crate::launch::presses_keys_in());
            };
            unqueue::Way::Tab { host, pid, cwd: PathBuf::from(&s.cwd) }
        };
        unqueue::remove(&mut unqueue::Live { path: record(self, ctx, s)?, way }, &s.title, id)
    }

    /// Typed text goes through the same path as a prompt argument: `@"<path>"` attaches a file.
    fn typed_attachments(&self) -> crate::attachments::Style {
        crate::attachments::Style::Mention
    }

    /// `!` at the start of its box is bash mode, a paste led by one too (.claude/rules/claude-send.md).
    fn typed_shell_commands(&self) -> bool {
        true
    }

    /// A prompt Claude Code took back may be in its input box again, where what's typed would
    /// be added to it and both go as one prompt.
    fn clears_before_typing(&self, account: &AccountCfg, s: &Session) -> bool {
        last_prompt_taken_back(account, s)
    }

    /// Every live session listens on a socket for other sessions' messages.
    fn takes_messages(&self) -> bool {
        true
    }

    fn would_hold_messages(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        let registry = session_entry(&ctx.account.home_path(), s);
        holds_in(live_mode(ctx.account, s, registry.as_ref()).as_deref())
    }

    fn reply_shown(&self, hook: &Value, home: &str) -> bool {
        live::shown(hook, home);
        true
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::registry::parse_registry;
    use crate::model::{Harness, Status};
    use crate::send::{ensure_not_waiting, Sender};
    use serde_json::{json, Value};

    fn session(surface: Surface, status: Status, live: bool, pid: Option<u32>) -> Session {
        Session { surface, status, live, pid, title: "Fix the build".into(), cwd: "/tmp".into(), ..Session::new(Harness::Claude, "claude", "abc") }
    }

    /// The ways `send` would try, with the registry and daemon given rather than read.
    fn route_for(s: &Session, registry: Option<&RegistryEntry>, home: &Path, daemon: Option<&Path>) -> anyhow::Result<Vec<Route>> {
        ensure_not_waiting(s, &Sender::You)?;
        Ok(claude_routes(s, registry, home, daemon, None))
    }

    fn registry(extra: Value) -> RegistryEntry {
        let mut r = json!({ "pid": 42, "sessionId": "abc", "cwd": "/tmp", "peerProtocol": 1, "messagingSocketPath": "/tmp/cc-socks/42.sock", "kind": "interactive" });
        r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        parse_registry(&r.to_string()).unwrap()
    }

    /// The session's socket, as a way in.
    fn socket(mode: Option<&str>) -> Route {
        Message { socket: "/tmp/cc-socks/42.sock".into(), session_id: "abc".into(), mode: mode.map(String::from) }.into()
    }

    #[test]
    fn answers_a_question_its_reply_asks_like_any_prompt() {
        let mut s = session(Surface::Cli, Status::Needs, true, Some(42));
        s.asks = true;
        let routes = route_for(&s, Some(&registry(json!({ "status": "idle" }))), Path::new("/h"), None).unwrap();
        assert_eq!(routes, vec![Route::Type { pid: 42 }, socket(None)]);
    }

    #[test]
    fn types_into_a_terminal_session_and_falls_back_to_its_socket() {
        let s = session(Surface::Cli, Status::Working, true, Some(42));
        let routes = route_for(&s, Some(&registry(json!({}))), Path::new("/h"), None).unwrap();
        assert_eq!(routes, vec![Route::Type { pid: 42 }, socket(None)]);
    }

    #[test]
    fn tells_the_socket_route_the_mode_the_session_runs_in() {
        let s = session(Surface::App, Status::Unread, true, Some(42));
        let routes = claude_routes(&s, Some(&registry(json!({ "entrypoint": "claude-desktop" }))), Path::new("/h"), None, Some("bypassPermissions".into()));
        assert_eq!(routes, vec![socket(Some("bypassPermissions"))]);
    }

    /// Codealong switched it from Bypass to Auto with Shift+Tab, which its transcript gets only
    /// with its next prompt: a message claiming Bypass, the mode it left, is one Auto holds
    /// (2.1.358, 2027-01-01). Nor does the session claim Bypass for what it sends meanwhile.
    #[test]
    fn goes_by_the_mode_it_was_switched_to_since_its_last_prompt() {
        use crate::harness::{Permissions as _, Sending as _};
        let home = crate::fixtures::scratch("switched-mode");
        for dir in ["sessions", "projects/-tmp"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::fs::write(home.join("sessions/42.json"), json!({ "pid": 42, "sessionId": "abc", "cwd": "/tmp", "peerProtocol": 1, "messagingSocketPath": "/tmp/cc-socks/42.sock", "kind": "interactive" }).to_string()).unwrap();
        std::fs::write(home.join("projects/-tmp/abc.jsonl"), json!({ "type": "user", "permissionMode": "bypassPermissions", "sessionId": "abc", "message": { "role": "user", "content": "Fix the build" } }).to_string() + "\n").unwrap();
        let account: crate::config::AccountCfg = serde_json::from_value(json!({ "name": "claude", "harness": "claude", "home": home.to_string_lossy() })).unwrap();
        let ctx = crate::harness::Ctx::of(&account);
        let in_mode = |id: &str, expected: bool| {
            let mode = crate::claude::session_mode(id).unwrap().with_id(id);
            Session { mode: Some(crate::model::SessionMode { expected, ..mode }), ..session(Surface::Cli, Status::Idle, true, Some(42)) }
        };
        let (recorded, switched) = (in_mode("bypassPermissions", false), in_mode("auto", true));
        assert_eq!(ClaudeCode.routes(&account, &recorded).pop(), Some(socket(Some("bypassPermissions"))));
        assert!(ClaudeCode.would_hold_messages(&ctx, &recorded) && ClaudeCode.skips_permission_prompts(&ctx, &recorded));
        assert_eq!(ClaudeCode.routes(&account, &switched).pop(), Some(socket(Some("auto"))));
        assert!(!ClaudeCode.would_hold_messages(&ctx, &switched) && !ClaudeCode.skips_permission_prompts(&ctx, &switched));
        // Switched to Bypass, it's sent messages as one in it, and claims it only once it says so.
        std::fs::write(home.join("projects/-tmp/abc.jsonl"), json!({ "type": "user", "permissionMode": "auto", "sessionId": "abc", "message": { "role": "user", "content": "Fix the build" } }).to_string() + "\n").unwrap();
        let switched = in_mode("bypassPermissions", true);
        assert_eq!(ClaudeCode.routes(&account, &switched).pop(), Some(socket(Some("bypassPermissions"))));
        assert!(!ClaudeCode.skips_permission_prompts(&ctx, &switched));
    }

    #[test]
    fn reaches_claude_app_sessions_only_through_their_socket() {
        let s = session(Surface::App, Status::Unread, true, Some(42));
        let routes = route_for(&s, Some(&registry(json!({ "entrypoint": "claude-desktop" }))), Path::new("/h"), None).unwrap();
        assert_eq!(routes, vec![socket(None)]);
    }

    #[test]
    fn hands_background_jobs_to_the_daemon_first() {
        let s = session(Surface::Cli, Status::Idle, true, Some(42));
        let reg = registry(json!({ "kind": "bg", "jobId": "6e07c149" }));
        let routes = route_for(&s, Some(&reg), Path::new("/h"), Some(Path::new("/tmp/d/control.sock"))).unwrap();
        assert_eq!(routes, vec![Background { socket: "/tmp/d/control.sock".into(), key_file: Path::new("/h").join("daemon/control.key"), job: "6e07c149".into() }.into(), socket(None)]);
        // Without the daemon running, the job's socket still takes it.
        let routes = route_for(&s, Some(&reg), Path::new("/h"), None).unwrap();
        assert_eq!(routes, vec![socket(None)]);
    }

    #[test]
    fn runs_a_shell_command_only_where_its_typed_into_the_box() {
        use crate::send::{shell_command, shell_routes};
        let typed_routes = |routes| shell_routes(&crate::claude::ClaudeCode, routes);
        assert!(shell_command("! make test") && shell_command("  !ls") && !shell_command("Run `! ls` for me"));
        // An image the prompt opens with is a mention in the box, not bash mode, so a session
        // that isn't running is resumed on it.
        assert!(!shell_command("![image](images/0123456789abcdef.png) why no Run here?"));
        assert!(shell_command("![image] ls") && shell_command("![x](elsewhere/a.png)"));
        // A terminal session's terminal; never its socket, where the agent would get the words.
        let s = session(Surface::Cli, Status::Idle, true, Some(42));
        assert_eq!(typed_routes(claude_routes(&s, Some(&registry(json!({}))), Path::new("/h"), None, None)), vec![Route::Type { pid: 42 }]);
        // A background job's daemon pastes it into the job's box.
        let reg = registry(json!({ "kind": "bg", "jobId": "6e07c149" }));
        let job = Background { socket: "/tmp/d/control.sock".into(), key_file: Path::new("/h").join("daemon/control.key"), job: "6e07c149".into() };
        assert_eq!(typed_routes(claude_routes(&s, Some(&reg), Path::new("/h"), Some(Path::new("/tmp/d/control.sock")), None)), vec![job.into()]);
        // A Claude app session, or one that isn't running, has no box to type it into.
        let app = session(Surface::App, Status::Idle, true, Some(42));
        assert!(typed_routes(claude_routes(&app, Some(&registry(json!({ "entrypoint": "claude-desktop" }))), Path::new("/h"), None, None)).is_empty());
        let stopped = session(Surface::Cli, Status::Stopped, false, None);
        assert!(typed_routes(claude_routes(&stopped, None, Path::new("/h"), None, None)).is_empty());
    }

    /// A run past a message the session holds for your OK goes by its socket, whatever kind of
    /// session it is: never typed into its terminal, where Return denies the message, nor handed
    /// to a background job's service, whose `reply` went in as a typed prompt (2.1.337, 2026-12-05).
    #[test]
    fn goes_past_a_held_message_by_the_socket_alone() {
        let anyone = session(Surface::Cli, Status::Needs, true, Some(42));
        let past = |routes: Vec<Route>| routes.into_iter().filter(|r| matches!(r, Route::Own(own) if own.goes_past_a_held_message(&anyone, true))).collect::<Vec<_>>();
        let bypass = Some("bypassPermissions".to_string());
        let terminal = session(Surface::Cli, Status::Needs, true, Some(42));
        assert_eq!(past(claude_routes(&terminal, Some(&registry(json!({}))), Path::new("/h"), None, bypass.clone())), vec![socket(Some("bypassPermissions"))]);
        let job = registry(json!({ "kind": "bg", "jobId": "6e07c149" }));
        assert_eq!(past(claude_routes(&terminal, Some(&job), Path::new("/h"), Some(Path::new("/tmp/d/control.sock")), bypass.clone())), vec![socket(Some("bypassPermissions"))]);
        let app = session(Surface::App, Status::Needs, true, Some(42));
        assert_eq!(past(claude_routes(&app, Some(&registry(json!({ "entrypoint": "claude-desktop" }))), Path::new("/h"), None, bypass)), vec![socket(Some("bypassPermissions"))]);
        // With no socket it knows, there's no way past it.
        assert!(past(claude_routes(&terminal, Some(&registry(json!({ "peerProtocol": 2 }))), Path::new("/h"), None, None)).is_empty());
    }

    #[test]
    fn skips_a_socket_of_a_protocol_it_doesnt_know() {
        let s = session(Surface::App, Status::Idle, true, Some(42));
        let routes = route_for(&s, Some(&registry(json!({ "peerProtocol": 2 }))), Path::new("/h"), None).unwrap();
        assert!(routes.is_empty());
    }

    #[test]
    fn resumes_sessions_that_arent_running() {
        let s = session(Surface::Cli, Status::Stopped, false, None);
        assert_eq!(route_for(&s, None, Path::new("/h"), None).unwrap(), vec![Route::Resume]);
        let s = session(Surface::App, Status::Idle, false, None);
        assert_eq!(route_for(&s, None, Path::new("/h"), None).unwrap(), vec![InApp.into()]);
    }
}
