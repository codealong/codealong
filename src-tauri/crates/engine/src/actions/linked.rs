//! Starts, messages and completion across linked desktops. The sending server looks up the
//! local caller and the receiving server supplies the device from the connection. An agent
//! never gets a window's authority, even when the destination is a bot.
use super::*;
use crate::bots::{self as local, Op};
use crate::peerfeed::{remote_key, split_remote};

pub(super) fn requires(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::DELEGATION, "to coordinate sessions across machines."))
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Author {
    session: String,
    bot: Option<String>,
}

impl Author {
    fn owner(&self) -> String {
        self.bot.as_ref().map(|id| format!("bot:{id}")).unwrap_or_else(|| self.session.clone())
    }
}

#[derive(serde::Deserialize)]
struct Envelope {
    device: String,
    author: Author,
    #[serde(default)]
    ticket: String,
}

fn envelope(c: &Call) -> Result<Envelope, String> {
    let e: Envelope = c.read()?;
    if !matches!(c.from, From::Device) || e.device.is_empty() || !safe_key(&e.author.session) || !safe_key(&e.author.owner()) {
        return Err("Missing the linked session that asked.".into());
    }
    Ok(e)
}

// The return address is shown verbatim in a reply command.
pub(crate) fn safe_key(key: &str) -> bool {
    key.contains(':') && key.bytes().all(|b| b.is_ascii_alphanumeric() || b".:_-/".contains(&b))
}

pub(super) fn forward(engine: &Handle, peers: &Peers, req: &Request, from: &From, device: &str, own: &str, mut params: Value) -> Result<Value, String> {
    let From::Command(Some(key)) = from else { return Err("Run this from the session asking for it.".into()) };
    let board = engine.board();
    let (_, s) = board.session(key).filter(|(_, s)| !s.archived).ok_or("The sending session is no longer here.")?;
    let cfg = cfg()?;
    if crate::boundary::group_of(&cfg, &s.account).is_some() {
        return Err("A session in a boundary keeps its work on this machine.".into());
    }
    let bot = local::keeping(&board, key);
    if s.bot.is_some() && bot.is_none() {
        return Err("The bot has moved on to another session.".into());
    }
    let author = Author { session: key.clone(), bot: bot.map(|b| b.id.clone()) };
    let object = params.as_object_mut().ok_or("Missing request.")?;
    object.insert("author".into(), to_value(&author)?);
    object.remove("ticket");
    if req.name == api::AGENT_MESSAGE {
        if let Some(ticket) = reply_ticket(s, device, own, &crate::origins::current()) {
            object.insert("ticket".into(), json!(ticket));
        }
    }
    if req.name == api::HELPER_START {
        if peers.knows(device, codealong_peer::proto::DELEGATION) != Some(true) {
            return Err(format!("Connect and update Codealong on {} before starting a helper there.", peers.name(device)));
        }
        if let Some(b) = bot {
            if b.helper_device != "auto" && (b.helper_device.is_empty() || !b.helper_device.starts_with(device)) {
                return Err("That machine isn't enabled for this bot’s helpers. Check Bot settings on its home machine.".into());
            }
        }
        let ticket = crate::start::new_session_id();
        object.insert("ticket".into(), json!(ticket));
        if spec_of(&params)?.report {
            crate::delegation::register(&ticket, device, &author.owner(), key)?;
        }
    }
    ask_there(peers, req, from, device, own, params)
}

pub(super) fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    let e = envelope(c)?;
    if e.ticket.is_empty() || !e.ticket.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err("Invalid helper start id.".into());
    }
    let mut spec = spec_of(c.params)?;
    spec.lane_id = c.session()?.into();
    spec.todos.clear();
    spec.helper = true;
    let owner = remote_key(&e.device, &e.author.owner());
    spec.from = Some(format!("{owner}#{}", e.ticket));
    if crate::boundary::group_of(&*cfg()?, &spec.account).is_some() {
        return Err("A helper in a boundary stays on its own machine.".into());
    }
    let author = crate::acp::QueueAuthor::for_start(&spec);
    to_value(crate::start::start_here_as(engine, &spec, author, None).map_err(words)?)
}

/// Only a start with a known child key may vouch for a direct reply to the original
/// parent. A guessed match, a detached helper and an unrelated caller stay ordinary agents.
fn reply_ticket<'a>(s: &'a crate::model::Session, device: &str, target: &str, origins: &crate::origins::Store) -> Option<&'a str> {
    let ticket = s.delegation.as_deref()?;
    let parent = remote_key(device, target);
    let h = s.helper.as_ref()?;
    if h.yours || !h.report || h.parent.as_ref() != Some(&parent) { return None }
    let recorded = origins.known_helper_of(&s.key)?;
    (recorded == format!("{parent}#{ticket}")).then_some(ticket)
}

fn readable(engine: &Handle, key: &str) -> Result<(), String> {
    let (board, archived) = engine.snapshot();
    boundary_may_read_in(&*cfg()?, &board, &archived, &From::Device, key)
}

pub(super) fn message(engine: &Handle, c: &Call) -> Result<Value, String> {
    let e = envelope(c)?;
    let key = c.session()?;
    let sender = remote_key(&e.device, &e.author.owner());
    let p: params::Send = c.read()?;
    let board = engine.board();
    if let Some(bot) = key.strip_prefix("bot:").and_then(|id| local::find_item(&board.bots, id))
        .or_else(|| local::had(&board, key)).or_else(|| board.bots.iter().find(|i| i.session.as_deref() == Some(key))) {
        let cfg = cfg()?;
        let reader = boundary_reader_for(&cfg, &board, &Default::default(), &From::Device);
        if reader.as_ref().is_some_and(|r| local::kept_out(&cfg, r, bot)) {
            return Err("This bot works inside a boundary.".into());
        }
        let by = if p.fyi { send::Sender::AgentFyi(Some(sender.clone())) } else { send::Sender::Agent(Some(sender.clone())) };
        let text = send::format_for_question(&board, &p.text, &by);
        local::send_in(&config::support_dir(), &bot.bot, &text, Some(&sender), Some(&board), crate::util::now_ms()).map_err(words)?;
        crate::chatter::record_and_warn(&board, &sender, &format!("bot:{}", bot.bot.id));
        return to_value(crate::send::sent(format!("Sent to {}.", bot.bot.name)));
    }
    readable(engine, key)?;
    let from = From::Command(Some(sender.clone()));
    let call = Call { from: &from, ..*c };
    if crate::delegation::confirms(&e.ticket, &e.device, key)? {
        let by = send::Sender::LinkedHelper { from: sender, parent: key.into(), fyi: p.fyi };
        return prompts::send_prompt_as(engine, &call, p, by);
    }
    send_prompt(engine, &call)
}

pub(super) fn done(engine: &Handle, c: &Call) -> Result<Value, String> {
    let e = envelope(c)?;
    let key = c.session()?;
    let parent = remote_key(&e.device, &e.author.owner());
    readable(engine, key)?;
    let board = engine.board();
    let helper = board.session(key).and_then(|(_, s)| s.helper.as_ref()).filter(|h| !h.yours);
    if helper.and_then(|h| h.parent.as_deref()) != Some(&parent) {
        return Err("Only the session that started this remote helper may mark it done.".into());
    }
    let from = From::Command(Some(parent.clone()));
    done::done_for_agent(engine, &Call { from: &from, ..*c }, Some(&parent), key, false)
}

/// Only conversation operations are shared. Settings, notes and schedules belong to the home.
pub(crate) fn desktop_id(op: &mut Op) -> Option<&mut String> {
    match op {
        Op::Send { id, .. } | Op::Answer { id, .. } | Op::DismissAsk { id, .. } => Some(id),
        _ => None,
    }
}

pub(super) fn desktop(engine: &Handle, c: &Call) -> Result<Value, String> {
    let cfg = cfg()?;
    desktop_in(engine, c, &crate::config::support_dir(), &cfg)
}

fn desktop_in(engine: &Handle, c: &Call, support: &std::path::Path, cfg: &crate::config::Config) -> Result<Value, String> {
    if !matches!(c.from, From::Device) {
        return Err("Write to the bot in its window.".into());
    }
    let Desktop { mut op, live, now } = c.read()?;
    let id = desktop_id(&mut op).ok_or("Open the bot’s settings on its home machine.")?;
    let board = engine.board();
    let (b, archived) = engine.snapshot();
    let reader = boundary_reader_for(cfg, &b, &archived, c.from);
    let item = board.bots.iter().find(|i| i.bot.id == *id).ok_or("That bot is gone.")?;
    if reader.as_ref().is_some_and(|r| local::kept_out(cfg, r, item)) {
        return Err("Open this bot on its home machine. It works inside a boundary.".into());
    }
    if let (true, Op::Send { text, .. }, Some(key)) = (live, &op, local::live_session(&board, item, now)) {
        // Record the verified window's message in the bot conversation. Delivery still uses
        // the other-device sender, including its restrictions on shell commands.
        let send = params::Send { text: text.clone(), now, ..Default::default() };
        let call = Call { from: &From::Here, key, ..*c };
        let sent = prompts::send_prompt_as(engine, &call, send, send::Sender::Elsewhere)?;
        return to_value(Reply::Live(typed(sent)?));
    }
    if live && matches!(&op, Op::Send { text, .. } if crate::send::shell_command(text)) {
        return Err("A `!` command runs only in a live session that isn't waiting on a prompt or past its context cap.".into());
    }
    // Your answer to an ask for its helpers goes on to them here, where they run.
    let passing = super::bots::passing_on(support, &board, &op);
    let done = local::apply_op_in(support, op, None, Some(&board), cfg, crate::util::now_ms()).map_err(words)?;
    super::bots::pass_on(engine, support, passing, crate::util::now_ms());
    match done {
        local::OpResult::Sent(fired) => to_value(Reply::Sent(fired)),
        local::OpResult::Said(entry) => to_value(Reply::Said(entry)),
        _ => Err("Unexpected bot reply.".into()),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Desktop {
    #[serde(flatten)]
    op: Op,
    live: bool,
    now: bool,
}

// OpResult is untagged and the variants have defaults. Name the replies that cross the link.
#[derive(serde::Serialize, serde::Deserialize)]
enum Reply {
    Live(api::Sent),
    Sent(crate::schedules::Fired),
    Said(local::voice::Entry),
}

fn request(c: &crate::calls::Ctx, op: &mut Op, live: bool, now: bool) -> Option<Result<Reply, String>> {
    let id = desktop_id(op)?;
    let (device, own) = split_remote(id)?;
    let device = device.to_owned();
    *id = own.to_owned();
    let window = match c.caller {
        crate::calls::Caller::User => true,
        crate::calls::Caller::Pid(pid) => crate::views::is_window(pid),
        _ => false,
    };
    if !window { return Some(Err("Write to the bot in its window.".into())) }
    let ask = Desktop { op: op.clone(), live, now };
    Some(run_on(&c.engine, &c.peers, api::BOT_DESKTOP, Some(&device), ask).and_then(typed))
}

pub(crate) fn remote_send(c: &crate::calls::Ctx, id: String, text: String, now: bool) -> Result<api::Sent, String> {
    let mut op = Op::Send { id, text };
    match request(c, &mut op, true, now).ok_or("Missing bot device.")?? {
        Reply::Live(sent) => Ok(sent),
        Reply::Sent(_) => Ok(send::to_bot("Sent to the bot on its home machine.".into())),
        Reply::Said(_) => Err("Unexpected bot reply.".into()),
    }
}

pub(crate) fn remote_op(c: &crate::calls::Ctx, op: &mut Op) -> Option<Result<local::OpResult, String>> {
    Some(request(c, op, false, false)?.and_then(|reply| match reply {
        Reply::Sent(f) => Ok(local::OpResult::Sent(f)),
        Reply::Said(e) => Ok(local::OpResult::Said(e)),
        Reply::Live(_) => Err("Unexpected bot reply.".into()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_replies_require_a_known_start_and_the_same_parent() {
        let mut origins = crate::origins::Store::default();
        let mut s = crate::model::Session {
            helper: Some(crate::model::Helper { parent: Some("@book:codex:a:p".into()), report: true, ..Default::default() }),
            delegation: Some("abc".into()), ..crate::fixtures::session("codex:a:h")
        };
        let entry = crate::origins::Entry { from: "@book:codex:a:p#abc".into(), how: crate::model::OriginHow::Started, at: 1, helper: true, report: true, known: true };
        origins.sessions.insert(s.key.clone(), entry);
        assert_eq!(reply_ticket(&s, "book", "codex:a:p", &origins), Some("abc"));
        assert_eq!(reply_ticket(&s, "book", "codex:a:other", &origins), None);
        assert_eq!(reply_ticket(&s, "third", "codex:a:p", &origins), None);
        s.helper.as_mut().unwrap().yours = true;
        assert_eq!(reply_ticket(&s, "book", "codex:a:p", &origins), None);
        s.helper.as_mut().unwrap().yours = false;
        origins.sessions.get_mut(&s.key).unwrap().known = false;
        assert_eq!(reply_ticket(&s, "book", "codex:a:p", &origins), None);
    }

    #[test]
    fn only_a_linked_desktop_provides_an_agent_return_address() {
        let params = json!({"device": "mini", "author": {"session": "codex:acct:one", "bot": "b-2"}});
        let call = Call { key: "/repo", params: &params, from: &From::Device };
        assert_eq!(envelope(&call).unwrap().author.owner(), "bot:b-2");
        assert!(envelope(&Call { from: &From::Command(Some("codex:acct:one".into())), ..call }).is_err());
        assert!(envelope(&Call { from: &From::Phone, ..call }).is_err());
        for key in ["", "@third:some:acct:key", "bad:key#receipt", "command:a;echo"] {
            assert!(!safe_key(key));
        }
        for method in [api::HELPER_START, api::HELPER_DONE, api::AGENT_MESSAGE, api::BOT_DESKTOP] {
            assert!(command_may_ask(method, &params).is_err());
            assert_eq!((find(method).unwrap().knows)(&params).unwrap().0, codealong_peer::proto::DELEGATION);
        }
        assert!(command_may_ask(api::BOT_HOME, &params).is_err());
        assert_eq!((find(api::BOT_HOME).unwrap().knows)(&params).unwrap().0, codealong_peer::proto::BOT_HOME);
    }

    #[test]
    fn bot_controls_cover_the_new_requests_and_desktop_only_accepts_conversation_changes() {
        let may = local::Bot::default().may;
        assert!(local::refused(api::AGENT_MESSAGE, "Bot", "bot", local::May { send: false, ..may }).is_some());
        assert!(local::refused(api::HELPER_START, "Bot", "bot", local::May { start: false, ..may }).is_some());
        assert!(desktop_id(&mut Op::Save { bot: Default::default() }).is_none());
        let mut op = Op::Send { id: "@mini:b".into(), text: "Hello".into() };
        assert_eq!(desktop_id(&mut op).unwrap(), "@mini:b");
        let ask = Desktop { op, live: true, now: true };
        let wire = to_value(&ask).unwrap();
        assert_eq!(wire["text"], "Hello");
        let read: Desktop = typed(wire).unwrap();
        assert!(read.live && read.now);
        assert_eq!(ask.op, read.op);
    }

    /// A bot on another machine is written to only from Codealong's own window, as the server sees
    /// it (`views::is_window`): a process connected as a view the server didn't see as this
    /// build's app is told to write in the bot's window, and never reaches the other machine.
    #[test]
    fn a_bot_elsewhere_is_written_to_only_from_a_window_the_server_saw() {
        let _t = crate::views::test_turn();
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let ctx = crate::calls::Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::Pid(app) };
        let connected = |window: bool| {
            let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
            std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client
        };
        let refused = "Write to the bot in its window.";
        let seen_not = connected(false);
        assert_eq!(remote_send(&ctx, "@mini:b".into(), "Hello".into(), false).unwrap_err(), refused);
        drop(seen_not);
        crate::views::test_gone(app);
        let window = connected(true);
        assert_ne!(remote_send(&ctx, "@mini:b".into(), "Hello".into(), false).unwrap_err(), refused);
        drop(window);
        crate::views::test_gone(app);
    }

    #[test]
    fn desktop_falls_back_to_queued_send_when_bot_session_is_stopped_or_waiting_on_prompt() {
        let dir = crate::fixtures::scratch("linked-desktop-fallback");
        let cfg = crate::config::Config::default();
        let bot = local::save_in(
            &dir,
            local::Bot { id: "b-1".into(), name: "Atlas".into(), prompt: "Coordinate work.".into(), ..Default::default() },
            None,
            &cfg,
            1,
        ).unwrap();
        for (live, status) in [(false, crate::model::Status::Stopped), (true, crate::model::Status::Needs)] {
            let mut s = crate::fixtures::session("claude:a:1");
            s.live = live;
            s.status = status;
            s.asks = false;
            let board = crate::model::Board {
                lanes: vec![crate::fixtures::lane("/p/api", vec![s.clone()])],
                bots: vec![local::Item { bot: bot.clone(), session: Some(s.key.clone()), ..Default::default() }],
                ..Default::default()
            };
            let engine = Handle::over(board);
            let params = to_value(Desktop {
                op: Op::Send { id: bot.id.clone(), text: "Check staging".into() },
                live: true,
                now: false,
            }).unwrap();
            let call = Call { key: "", params: &params, from: &From::Device };
            let out = desktop_in(&engine, &call, &dir, &cfg).unwrap();
            let reply: Reply = typed(out).unwrap();
            assert!(matches!(reply, Reply::Sent(_)), "expected queued Reply::Sent for live={live} status={status:?}");
            // A `!` shell command is refused rather than queued as plain words for the next turn.
            let bang = to_value(Desktop {
                op: Op::Send { id: bot.id.clone(), text: "!git status".into() },
                live: true,
                now: false,
            }).unwrap();
            let bang_call = Call { key: "", params: &bang, from: &From::Device };
            let err = desktop_in(&engine, &bang_call, &dir, &cfg).unwrap_err();
            assert!(err.contains("`!` command"), "{err}");
        }
    }
}
