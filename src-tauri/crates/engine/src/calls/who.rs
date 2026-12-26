//! Who a call is from, and the calls that are only some callers' to make: your user's and never an
//! agent's (`user_only`, and `team_caller` for a project's team), or a click's in one of Codealong's
//! own windows (`app_only`). Each call that isn't anyone's asks one of these first.

use super::Ctx;

/// Who made a `calls::call` request, verified at the server socket (`server.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Caller {
    /// Direct in-process call (tests only; socket calls always resolve to `Pid` or `Unverified`).
    #[default]
    User,
    /// Socket connection from OS process `pid` (`os::sock::peer_pid`).
    Pid(u32),
    /// Socket connection whose OS peer PID could not be read (`os::sock::peer_pid` returned None).
    Unverified,
    /// Known agent session key (for tests).
    Agent(String),
}

/// Refuses calls that only your user may make (putting a session under a bot) when the caller
/// resolves to an agent session or cannot be verified.
pub(super) fn ensure_user_caller(c: &Ctx) -> Result<(), String> {
    user_only(c, "Only your user can put a session under a bot: in Codealong, or with `codealong bot attach` in their own terminal.")
}

pub(super) fn user_only(c: &Ctx, refused: &str) -> Result<(), String> {
    if caller_session(c)?.is_some() { return Err(refused.into()); }
    Ok(())
}

/// Refuses a call that only your click in one of Codealong's own windows makes (a PR's merge box,
/// a bot's ask's merge): from an agent's session, as `user_only` does, and from any process that isn't an app
/// connected to this server as its view (`views::list`), as the server saw it (`views::seen_as_app`),
/// such as a script or a schedule's shell check, which no command of `codealong` stands for.
pub(super) fn app_only(c: &Ctx, refused: &str) -> Result<(), String> {
    user_only(c, refused)?;
    match c.caller {
        Caller::Pid(pid) if !crate::views::is_window(pid) => Err(refused.into()),
        _ => Ok(()),
    }
}

/// Refuses anything about a call (call.rs) that isn't asked in one of Codealong's own windows: it
/// turns the microphone on and sends what it hears to a voice's provider, on an account's plan.
pub(super) fn yours_to_call(c: &Ctx) -> Result<(), String> {
    app_only(c, "A call is yours to make, in Codealong's windows: it turns this Mac's microphone on.")
}

/// Whether the call is one of Codealong's own windows' (`app_only`), for a call that's open to
/// others in part.
pub(super) fn by_app(c: &Ctx) -> bool {
    app_only(c, "").is_ok()
}

pub(super) fn caller_session(c: &Ctx) -> Result<Option<String>, String> {
    match &c.caller {
        Caller::User => Ok(None),
        Caller::Agent(key) => Ok(Some(key.clone())),
        Caller::Unverified => Err("Couldn't verify caller process.".into()),
        Caller::Pid(pid) => {
            let (board, archived) = c.engine.snapshot();
            crate::caller::caller_session_for_pid(&board, archived.iter().map(|(_, s)| s), *pid)
        }
    }
}

pub(super) fn team_caller(c: &Ctx) -> Result<(), String> {
    ensure_user_caller(c).map_err(|_| "Only a person in Codealong can use project sharing.".into())
}

/// The teammate's session a key names, for a person to read; none for any other key.
pub(super) fn theirs(c: &Ctx, key: &str) -> Result<Option<crate::sharing::teamlanes::Key>, String> {
    let key = crate::sharing::teamlanes::Key::parse(key);
    if key.is_some() { team_caller(c)?; }
    Ok(key)
}

/// `asked` is a click in the app's own windows: whatever else calls the server isn't you, and
/// macOS's question on another machine isn't its to bring up.
pub(super) fn app_only_asked(c: &Ctx, asked: bool) -> Result<(), String> {
    if asked { app_only(c, "A file in a folder macOS protects is shown only by a click in Codealong's windows.") } else { Ok(()) }
}
