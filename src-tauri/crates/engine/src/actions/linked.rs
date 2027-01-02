//! Starts, messages and completion across linked desktops. The sending server looks up the
//! local caller and the receiving server supplies the device from the connection. An agent
//! never gets a window's authority, even when the destination is a bot.
use super::*;
use crate::bots::{self as local, Op};
use crate::peerfeed::{remote_key, split_remote};

pub(super) fn requires(params: &Value) -> Option<(&'static str, &'static str)> {
    if params.get("archive_ask").is_some() {
        return Some((codealong_peer::proto::BOT_ARCHIVE, "to archive sessions from a bot's ask there."));
    }
    if params.get("register_helper").is_some() || params.get("start_helper").is_some() {
        return Some((codealong_peer::proto::BOT_START_UNDER, "to start sessions under a bot across machines."));
    }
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
    /// Its user there let it out of a boundary (`LET_OUT`).
    #[serde(default, rename = "letOut")]
    let_out: bool,
}

/// What a message its user let out of a boundary says so by (letout/there.rs), which this machine's
/// command never does (`forward`), and another's is believed on only where it promises that
/// (`proto::LET_OUT`, peers/answer.rs).
pub(crate) const LET_OUT: &str = "letOut";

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
    let author = author_of(&board, s)?;
    if let Some(group) = crate::boundary::group_of(&cfg, &s.account) {
        if req.name == api::AGENT_MESSAGE {
            let p: params::Send = typed(params)?;
            return to_value(crate::letout::there::hold(engine, peers, s, group, &remote_key(device, own), &p.text, p.fyi)?);
        }
        return Err("A session in a boundary keeps its work on this machine.".into());
    }
    let bot = local::keeping(&board, key);
    let object = params.as_object_mut().ok_or("Missing request.")?;
    object.insert("author".into(), to_value(&author)?);
    object.remove("ticket");
    object.remove(LET_OUT);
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

/// Who the session `s` writes to another machine as: itself, and the bot it runs for.
fn author_of(board: &crate::model::Board, s: &crate::model::Session) -> Result<Author, String> {
    let bot = local::keeping(board, &s.key);
    if s.bot.is_some() && bot.is_none() {
        return Err("The bot has moved on to another session.".into());
    }
    Ok(Author { session: s.key.clone(), bot: bot.map(|b| b.id.clone()) })
}

/// Who a session on another machine answers when the session `key` here wrote to it: that session,
/// or the bot it runs for.
pub(crate) fn answers_to(engine: &Handle, key: &str) -> String {
    let board = engine.board();
    board.session(key).and_then(|(_, s)| author_of(&board, s).ok()).map_or_else(|| key.to_string(), |a| a.owner())
}

/// Sends the message `text` of the session `key`, in a boundary, to `to` on another machine, as
/// that agent's own, once its user let it out (letout/there.rs): what that machine said of it.
/// `may_go` says whether each picture may (`ask_there_sure`).
pub(crate) fn send_let_out(engine: &Handle, peers: &Peers, key: &str, to: &str, text: &str, fyi: bool, may_go: MayGo) -> Result<String, NoAnswer> {
    let board = engine.board();
    let (device, own) = split_remote(to).ok_or_else(|| NoAnswer::Not("That session isn't on another machine.".into()))?;
    let (_, s) = board.session(key).filter(|(_, s)| !s.archived).ok_or_else(|| NoAnswer::Not("The sending session is no longer here.".into()))?;
    let author = author_of(&board, s).map_err(NoAnswer::Not)?;
    let mut params = json!({ "text": text, "fyi": fyi, "author": author, LET_OUT: true });
    if let Some(ticket) = reply_ticket(s, device, own, &crate::origins::current()) {
        params["ticket"] = json!(ticket);
    }
    let req = find(api::AGENT_MESSAGE).ok_or_else(|| NoAnswer::Not("Codealong doesn't know how to send that.".into()))?;
    let said = ask_there_sure(peers, req, &From::Command(Some(key.into())), device, own, params, may_go)?;
    Ok(said.get("message").and_then(Value::as_str).unwrap_or_default().to_string())
}

/// The bot a message to `key` goes to: named itself, or by a session it has or had.
fn bot_at<'a>(board: &'a crate::model::Board, key: &str) -> Option<&'a local::Item> {
    key.strip_prefix("bot:").and_then(|id| local::find_item(&board.bots, id))
        .or_else(|| local::had(board, key)).or_else(|| board.bots.iter().find(|i| i.session.as_deref() == Some(key)))
}

/// `api::SESSION_BOUNDARY`: which boundary here keeps what's sent to a session, or to a bot, whose
/// next session has it too.
pub(super) fn boundary_of(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (key, cfg, board) = (c.session()?, cfg()?, engine.board());
    let boundary = match bot_at(&board, key) {
        Some(bot) => local::boundary_of(&cfg, bot),
        None => {
            let account = board.session(key).map(|(_, s)| s.account.as_str()).or_else(|| crate::boundary::account_of_key(key));
            crate::boundary::group_of(&cfg, account.ok_or("That isn't here.")?)
        }
    };
    to_value(api::SessionBoundary { boundary: boundary.map(|b| b.name.trim().to_string()) })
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

/// Whether the message of `e` may come in to `to`, a session or a bot here a boundary keeps: its
/// user let it out of one there, or it answers one they let out of one here (letout/there.rs).
fn comes_in(cfg: &crate::config::Config, e: &Envelope, to: &str) -> bool {
    let from = [remote_key(&e.device, &e.author.session), remote_key(&e.device, &e.author.owner())];
    e.let_out || crate::letout::there::lets_reply(cfg, &from, to)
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
    if let Some(bot) = bot_at(&board, key) {
        let cfg = cfg()?;
        let reader = boundary_reader_for(&cfg, &board, &Default::default(), &From::Device);
        if reader.as_ref().is_some_and(|r| local::kept_out(&cfg, r, bot)) && !comes_in(&cfg, &e, &format!("bot:{}", bot.bot.id)) {
            return Err("This bot works inside a boundary.".into());
        }
        let by = if p.fyi { send::Sender::AgentFyi(Some(sender.clone())) } else { send::Sender::Agent(Some(sender.clone())) };
        let text = send::format_for_question(&board, &p.text, &by);
        local::send_in(&config::support_dir(), &bot.bot, &text, Some(&sender), Some(&board), crate::util::now_ms()).map_err(words)?;
        crate::chatter::record_and_warn(&board, &sender, &format!("bot:{}", bot.bot.id));
        return to_value(crate::send::sent(format!("Sent to {}.", bot.bot.name)));
    }
    if !comes_in(&*cfg()?, &e, key) {
        readable(engine, key)?;
    } else if let Some(why) = crate::incognito::refused(&board, &engine.archived(), &From::Device, key) {
        return Err(why.into());
    }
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
    let caller_device = c.params.get("device").and_then(Value::as_str).unwrap_or_default().to_string();
    match c.read::<DesktopReq>()? {
        DesktopReq::RegisterHelper { register_helper: req } => register_helper_in(engine, support, cfg, &caller_device, req),
        DesktopReq::StartHelper { start_helper: req } => start_helper_in(engine, support, cfg, &caller_device, req),
        DesktopReq::ArchiveAsk { archive_ask: req } => archive_ask_in(engine, c, support, cfg, req),
        DesktopReq::Conv(Desktop { mut op, live, now }) => desktop_conv_in(engine, c, support, cfg, &mut op, live, now),
    }
}

fn desktop_conv_in(engine: &Handle, c: &Call, support: &std::path::Path, cfg: &crate::config::Config, op: &mut Op, live: bool, now: bool) -> Result<Value, String> {
    let id = desktop_id(op).ok_or("Open the bot’s settings on its home machine.")?;
    let board = engine.board();
    let (b, archived) = engine.snapshot();
    let reader = boundary_reader_for(cfg, &b, &archived, c.from);
    let item = board.bots.iter().find(|i| i.bot.id == *id).ok_or("That bot is gone.")?;
    if reader.as_ref().is_some_and(|r| local::kept_out(cfg, r, item)) {
        return Err("Open this bot on its home machine. It works inside a boundary.".into());
    }
    if let (true, Op::Send { text, .. }, Some(key)) = (live, &*op, local::live_session(&board, item, now)) {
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
    let passing = super::bots::passing_on(support, &board, op);
    let done = local::apply_op_in(support, op.clone(), None, Some(&board), cfg, crate::util::now_ms()).map_err(words)?;
    super::bots::pass_on(engine, support, passing, crate::util::now_ms());
    match done {
        local::OpResult::Sent(fired) => to_value(Reply::Sent(fired)),
        local::OpResult::Said(entry) => to_value(Reply::Said(entry)),
        _ => Err("Unexpected bot reply.".into()),
    }
}

fn valid_ticket(ticket: &str) -> bool {
    !ticket.is_empty() && ticket.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Registers a cross-machine helper started on `caller_device` under local bot `req.bot_id` and
/// queues a non-waking notice for the bot. Refuses bots inside a boundary.
fn register_helper_in(engine: &Handle, support: &std::path::Path, cfg: &crate::config::Config, caller_device: &str, req: RegisterHelper) -> Result<Value, String> {
    if caller_device.is_empty() || !valid_ticket(&req.ticket) {
        return Err("Invalid helper registration.".into());
    }
    let (board, archived) = engine.snapshot();
    let item = local::find_item(&board.bots, &req.bot_id).ok_or("That bot is gone.")?;
    local::available(&item.bot).map_err(words)?;
    let reader = boundary_reader_for(cfg, &board, &archived, &From::Device);
    if reader.as_ref().is_some_and(|r| local::kept_out(cfg, r, item)) {
        return Err("This bot works inside a boundary and can't take helpers from another machine.".into());
    }
    let owner = format!("bot:{}", item.bot.id);
    let session = item.session.as_deref().or(item.kept.as_deref()).unwrap_or("");
    crate::delegation::register_in(support, &req.ticket, caller_device, &owner, session)?;
    let _ = local::queue_started_under(support, &item.bot.id, &format!("ticket:{}", req.ticket), &req.lane_label, None, Some(caller_device), &[], false);
    to_value(Reply::Registered)
}

/// Starts a quick-panel helper session on this machine under either a local bot (`ticket: None`)
/// or a bot on `caller_device` (`ticket: Some(t)`).
fn start_helper_in(engine: &Handle, support: &std::path::Path, cfg: &crate::config::Config, caller_device: &str, req: StartHelper) -> Result<Value, String> {
    let mut spec = req.spec;
    spec.todos.clear();
    spec.helper = true;
    spec.report = true;
    let board = engine.board();
    let now = crate::util::now_ms();
    if let Some(ticket) = req.ticket.as_deref() {
        if caller_device.is_empty() || !valid_ticket(ticket) || !safe_key(&format!("bot:{}", req.bot_id)) {
            return Err("Invalid cross-machine helper start.".into());
        }
        if crate::boundary::group_of(cfg, &spec.account).is_some() {
            return Err("A helper in a boundary stays on its own machine.".into());
        }
        let owner = remote_key(caller_device, &format!("bot:{}", req.bot_id));
        spec.from = Some(format!("{owner}#{ticket}"));
        let author = crate::acp::QueueAuthor::from_sender(&send::Sender::You);
        let started = crate::start::start_here_as(engine, &spec, author, None).map_err(words)?;
        return to_value(Reply::Started(started));
    }
    let (item, boundaries) = local::check_start_under(&board, cfg, &req.bot_id, &spec.account, now)?;
    spec.from = Some(format!("bot:{}", item.bot.id));
    let lane_label = board.lanes.iter().find(|l| l.id == spec.lane_id).map(|l| l.callsign.clone()).unwrap_or_default();
    let author = crate::acp::QueueAuthor::from_sender(&send::Sender::You);
    let started = crate::start::start_here_as(engine, &spec, author, None).map_err(words)?;
    if let Some(ref key) = started.key {
        let _ = local::queue_started_under(support, &item.bot.id, key, &lane_label, Some(key), None, &boundaries, false);
    }
    to_value(Reply::Started(started))
}

/// Archives idle sessions chosen on a local bot's ask from a linked Mac's window.
/// Refuses bots or sessions inside a boundary (matching `desktop_conv_in`).
fn archive_ask_in(engine: &Handle, c: &Call, support: &std::path::Path, cfg: &crate::config::Config, req: ArchiveAsk) -> Result<Value, String> {
    let (board, archived) = engine.snapshot();
    let reader = boundary_reader_for(cfg, &board, &archived, c.from);
    let item = local::find_item(&board.bots, &req.bot_id).ok_or("That bot is gone.")?;
    if reader.as_ref().is_some_and(|r| local::kept_out(cfg, r, item)) {
        return Err("Open this bot on its home machine. It works inside a boundary.".into());
    }
    if let Some(r) = reader.as_ref() {
        for key in &req.keys {
            if let Some((_, s)) = engine.find_session(key) {
                if !crate::boundary::may_read(cfg, Some(r), &s.account) {
                    return Err("Open this bot on its home machine. One of these sessions works inside a boundary.".into());
                }
            }
        }
    }
    let picked = local::archive::pick_in(support, engine, &item.bot.id, &req.ask, &req.keys, crate::util::now_ms())?;
    to_value(Reply::Archived(picked))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ArchiveAsk {
    bot_id: String,
    ask: String,
    keys: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RegisterHelper {
    bot_id: String,
    ticket: String,
    lane_label: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StartHelper {
    bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ticket: Option<String>,
    spec: crate::start::StartSpec,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum DesktopReq {
    RegisterHelper { register_helper: RegisterHelper },
    StartHelper { start_helper: StartHelper },
    ArchiveAsk { archive_ask: ArchiveAsk },
    Conv(Desktop),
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
    Registered,
    Started(crate::start::Started),
    Archived(local::archive::Picked),
}

fn require_window(c: &crate::actions::Asker) -> Result<(), String> {
    let window = match *c.caller {
        crate::actions::Caller::User => true,
        crate::actions::Caller::Pid(pid) => crate::views::is_window(pid),
        _ => false,
    };
    if !window { return Err("Write to the bot in its window.".into()) }
    Ok(())
}

fn request(c: &crate::actions::Asker, op: &mut Op, live: bool, now: bool) -> Option<Result<Reply, String>> {
    let id = desktop_id(op)?;
    let (device, own) = split_remote(id)?;
    let device = device.to_owned();
    *id = own.to_owned();
    if let Err(e) = require_window(c) { return Some(Err(e)) }
    let ask = Desktop { op: op.clone(), live, now };
    Some(run_on(c.engine, c.peers, api::BOT_DESKTOP, Some(&device), ask).and_then(typed))
}

pub(crate) fn remote_register_helper(c: &crate::actions::Asker, device: &str, bot_id: String, ticket: String, lane_label: String) -> Result<(), String> {
    require_window(c)?;
    let ask = DesktopReq::RegisterHelper { register_helper: RegisterHelper { bot_id, ticket, lane_label } };
    match run_on(c.engine, c.peers, api::BOT_DESKTOP, Some(device), ask).and_then(typed)? {
        Reply::Registered => Ok(()),
        _ => Err("Unexpected bot reply.".into()),
    }
}

pub(crate) fn remote_start_helper(c: &crate::actions::Asker, device: &str, bot_id: String, ticket: Option<String>, spec: crate::start::StartSpec) -> Result<crate::start::Started, String> {
    require_window(c)?;
    let ask = DesktopReq::StartHelper { start_helper: StartHelper { bot_id, ticket, spec } };
    match run_on(c.engine, c.peers, api::BOT_DESKTOP, Some(device), ask).and_then(typed)? {
        Reply::Started(mut started) => {
            started.key = started.key.map(|k| remote_key(device, &k));
            Ok(started)
        }
        _ => Err("Unexpected bot reply.".into()),
    }
}

pub(crate) fn remote_archive(c: &crate::actions::Asker, device: &str, bot_id: String, ask: String, keys: Vec<String>) -> Result<local::archive::Picked, String> {
    require_window(c)?;
    let keys: Vec<String> = keys
        .into_iter()
        .map(|k| match split_remote(&k) {
            Some((d, own)) if d == device => own.to_string(),
            _ => k,
        })
        .collect();
    let req = DesktopReq::ArchiveAsk { archive_ask: ArchiveAsk { bot_id, ask, keys } };
    match run_on(c.engine, c.peers, api::BOT_DESKTOP, Some(device), req).and_then(typed)? {
        Reply::Archived(picked) => Ok(picked),
        _ => Err("Unexpected bot reply.".into()),
    }
}

pub(crate) fn remote_send(c: &crate::actions::Asker, id: String, text: String, now: bool) -> Result<api::Sent, String> {
    let mut op = Op::Send { id, text };
    match request(c, &mut op, true, now).ok_or("Missing bot device.")?? {
        Reply::Live(sent) => Ok(sent),
        Reply::Sent(_) => Ok(send::to_bot("Sent to the bot on its home machine.".into())),
        Reply::Said(_) | Reply::Registered | Reply::Started(_) | Reply::Archived(_) => Err("Unexpected bot reply.".into()),
    }
}

pub(crate) fn remote_op(c: &crate::actions::Asker, op: &mut Op) -> Option<Result<local::OpResult, String>> {
    Some(request(c, op, false, false)?.and_then(|reply| match reply {
        Reply::Sent(f) => Ok(local::OpResult::Sent(f)),
        Reply::Said(e) => Ok(local::OpResult::Said(e)),
        Reply::Live(_) | Reply::Registered | Reply::Started(_) | Reply::Archived(_) => Err("Unexpected bot reply.".into()),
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

    /// A bot is in a boundary only as far as its next session is sure to be.
    #[test]
    fn a_bot_is_in_a_boundary_only_where_all_of_it_is() {
        use crate::config::{BoundaryCfg, Config, GroupMemberCfg, RoutingGroupCfg};
        let group = |name: &str, on: &[&str]| RoutingGroupCfg { name: name.into(), members: on.iter().map(|a| GroupMemberCfg { account: a.to_string(), ..Default::default() }).collect(), ..Default::default() };
        let mut cfg = Config::default();
        cfg.boundaries = vec![BoundaryCfg { name: "northwind".into(), accounts: vec!["work".into(), "work2".into()], require_commercial: false, ..Default::default() }];
        cfg.routing.groups = vec![group("inside", &["work", "work2"]), group("mixed", &["work", "home"])];
        let of = |account: &str, past: &str| {
            let i = local::Item { bot: local::Bot { id: "b-1".into(), account: account.into(), ..Default::default() }, session: Some(past.into()), ..Default::default() };
            let board = crate::model::Board { bots: vec![i], ..Default::default() };
            // By the session it has, as by its own name.
            assert!(bot_at(&board, past).is_some() && bot_at(&board, "bot:b-1").is_some());
            local::boundary_of(&cfg, bot_at(&board, past).unwrap()).map(|b| b.name.clone())
        };
        let (within, outside) = ("codex:work:s1", "codex:home:s2");
        for account in ["work", "inside", "northwind"] {
            assert_eq!(of(account, within).as_deref(), Some("northwind"), "{account}");
            assert_eq!(of(account, outside), None, "{account}: a session of its ran outside");
        }
        for account in ["mixed", "", "home"] {
            assert_eq!(of(account, within), None, "{account}: its next may start outside");
        }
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
        let (engine, peers) = (Handle::over(crate::model::Board::default()), crate::peers::Peers::for_tests());
        let ctx = crate::actions::Asker { engine: &engine, peers: &peers, caller: &crate::actions::Caller::Pid(app) };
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

    #[test]
    fn desktop_start_under_gates_on_capability_validates_boundaries_and_keeps_legacy_wire() {
        // Capability gating: new start-under operations require BOT_START_UNDER, legacy conv keeps DELEGATION.
        let reg = to_value(DesktopReq::RegisterHelper {
            register_helper: RegisterHelper { bot_id: "b-1".into(), ticket: "a1b2-c3".into(), lane_label: "api (main)".into() },
        }).unwrap();
        assert_eq!(requires(&reg).unwrap().0, codealong_peer::proto::BOT_START_UNDER);
        let start_req = to_value(DesktopReq::StartHelper {
            start_helper: StartHelper {
                bot_id: "b-1".into(),
                ticket: Some("a1b2-c3".into()),
                spec: crate::start::StartSpec {
                    lane_id: "/p/api".into(),
                    account: "corp".into(),
                    place: crate::start::Place::Background,
                    prompt: "Tweak".into(),
                    model: None,
                    effort: None,
                    worktree: false,
                    todos: vec![],
                    from: None,
                    helper: true,
                    report: true,
                    incognito: false,
                    picked_by: None,
                },
            },
        }).unwrap();
        assert_eq!(requires(&start_req).unwrap().0, codealong_peer::proto::BOT_START_UNDER);
        let conv = to_value(Desktop { op: Op::Send { id: "b-1".into(), text: "Hi".into() }, live: true, now: false }).unwrap();
        assert_eq!(requires(&conv).unwrap().0, codealong_peer::proto::DELEGATION);
        assert!(matches!(typed::<DesktopReq>(conv).unwrap(), DesktopReq::Conv(_)));

        let dir = crate::fixtures::scratch("linked-start-under");
        let mut cfg = crate::config::Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "corp".into(), harness: "claude".into(), home: "/tmp/.corp".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["corp".into()], require_commercial: false, ..Default::default() });
        let open_bot = local::save_in(&dir, local::Bot { id: "b-1".into(), name: "Atlas".into(), prompt: "Coordinate.".into(), ..Default::default() }, None, &cfg, 1).unwrap();
        let boundary_bot = local::save_in(&dir, local::Bot { id: "b-corp".into(), name: "Corp".into(), account: "corp".into(), prompt: "Coordinate.".into(), ..Default::default() }, None, &cfg, 2).unwrap();
        let mut archived_bot = local::save_in(&dir, local::Bot { id: "b-arch".into(), name: "Old".into(), prompt: "Coordinate.".into(), ..Default::default() }, None, &cfg, 3).unwrap();
        archived_bot.archived_at = Some(5);
        let board = crate::model::Board {
            bots: vec![
                local::Item { bot: open_bot, ..Default::default() },
                local::Item { bot: boundary_bot, ..Default::default() },
                local::Item { bot: archived_bot, ..Default::default() },
            ],
            ..Default::default()
        };
        let engine = Handle::over(board);

        // RegisterHelper rejects missing caller device, invalid ticket, archived bot, and boundary bot.
        let bad_ticket = json!({"device": "book", "register_helper": {"bot_id": "b-1", "ticket": "bad;ticket", "lane_label": "api"}});
        assert!(desktop_in(&engine, &Call { key: "", params: &bad_ticket, from: &From::Device }, &dir, &cfg).is_err());
        let no_dev = json!({"register_helper": {"bot_id": "b-1", "ticket": "abcd-1", "lane_label": "api"}});
        assert!(desktop_in(&engine, &Call { key: "", params: &no_dev, from: &From::Device }, &dir, &cfg).is_err());
        let arch = json!({"device": "book", "register_helper": {"bot_id": "b-arch", "ticket": "abcd-1", "lane_label": "api"}});
        assert!(desktop_in(&engine, &Call { key: "", params: &arch, from: &From::Device }, &dir, &cfg).unwrap_err().contains("archived"));
        let bnd = json!({"device": "book", "register_helper": {"bot_id": "b-corp", "ticket": "abcd-1", "lane_label": "api"}});
        assert!(desktop_in(&engine, &Call { key: "", params: &bnd, from: &From::Device }, &dir, &cfg).unwrap_err().contains("boundary"));
        // Allowed non-boundary bot succeeds, registers the receipt, and queues a non-waking notice.
        let ok = json!({"device": "book", "register_helper": {"bot_id": "b-1", "ticket": "abcd-1", "lane_label": "api"}});
        let reply: Reply = typed(desktop_in(&engine, &Call { key: "", params: &ok, from: &From::Device }, &dir, &cfg).unwrap()).unwrap();
        assert!(matches!(reply, Reply::Registered));
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        assert!(runs.fired.is_empty());
        assert!(runs.of["b-1"].next_wake.iter().any(|n| n.key == "ticket:abcd-1" && n.text.contains("in api on book")));

        // StartHelper refuses cross-machine helper on a boundary account.
        let mut cross = start_req;
        cross.as_object_mut().unwrap().insert("device".into(), json!("book"));
        assert!(desktop_in(&engine, &Call { key: "", params: &cross, from: &From::Device }, &dir, &cfg).unwrap_err().contains("boundary"));
    }

    #[test]
    fn desktop_archive_ask_gates_on_capability_checks_boundaries_and_archives_checked_sessions() {
        let arch_req = to_value(DesktopReq::ArchiveAsk {
            archive_ask: ArchiveAsk { bot_id: "b-1".into(), ask: "ask-a".into(), keys: vec!["test:a:one".into()] },
        }).unwrap();
        assert_eq!(requires(&arch_req).unwrap().0, codealong_peer::proto::BOT_ARCHIVE);
        assert!(matches!(typed::<DesktopReq>(arch_req.clone()).unwrap(), DesktopReq::ArchiveAsk { .. }));

        let dir = crate::fixtures::scratch("linked-archive-ask");
        let mut cfg = crate::config::Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "corp".into(), harness: "claude".into(), home: "/tmp/.corp".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["corp".into()], require_commercial: false, ..Default::default() });

        let open_bot = local::save_in(&dir, local::Bot { id: "b-1".into(), name: "Watch".into(), prompt: "Watch.".into(), ..Default::default() }, None, &cfg, 1).unwrap();
        let boundary_bot = local::save_in(&dir, local::Bot { id: "b-corp".into(), name: "Corp".into(), account: "corp".into(), prompt: "Watch.".into(), ..Default::default() }, None, &cfg, 2).unwrap();

        let idle_at = 1_800_000_000_000i64;
        let idle = |key: &str, title: &str, account: &str| crate::model::Session {
            status: crate::model::Status::Idle,
            live: false,
            title: title.into(),
            account: account.into(),
            last_activity: idle_at - 10_000,
            last_prompt_at: idle_at - 10_000,
            ..crate::fixtures::session(key)
        };
        let s1 = idle("test:a:one", "Disk cleanup", "a");
        let s2 = idle("test:a:two", "Keep open", "a");
        let secret = idle("claude:corp:secret", "Corp secret", "corp");
        let bot_sess = crate::model::Session {
            status: crate::model::Status::Working,
            live: true,
            bot: Some(crate::model::SessionBot { id: open_bot.id.clone(), slug: open_bot.slug.clone(), name: open_bot.name.clone(), n: 1, current: true, ..Default::default() }),
            ..crate::fixtures::session("claude:a:bot")
        };
        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/p/app", vec![bot_sess, s1.clone(), s2.clone(), secret.clone()])],
            bots: vec![
                local::Item { bot: open_bot.clone(), session: Some("claude:a:bot".into()), ..Default::default() },
                local::Item { bot: boundary_bot.clone(), ..Default::default() },
            ],
            ..Default::default()
        };

        let question = codealong_peer::api::Question {
            question: "Archive idle sessions?".into(),
            header: None,
            options: vec![
                codealong_peer::api::Choice { label: "Archive it".into(), description: None, recommended: true, preview: None },
                codealong_peer::api::Choice { label: "Keep open".into(), description: None, recommended: false, preview: None },
            ],
            multi_select: false,
            form: None,
        };
        let archive = codealong_peer::bots::AskArchive {
            option: "Archive it".into(),
            sessions: vec![
                codealong_peer::bots::AskArchiveSession { key: s1.key.clone(), reason: "Finished".into(), ..Default::default() },
                codealong_peer::bots::AskArchiveSession { key: s2.key.clone(), reason: "Finished".into(), ..Default::default() },
            ],
        };
        let asked = match local::apply_op_in(
            &dir,
            Op::Ask { title: "Idle".into(), text: String::new(), question: String::new(), choices: vec![], questions: vec![question], about: vec![], merge: None, archive: Some(archive), helpers: vec![] },
            Some("claude:a:bot"),
            Some(&board),
            &cfg,
            idle_at,
        ).unwrap() {
            local::OpResult::Said(e) => e,
            other => panic!("{other:?}"),
        };

        let engine = Handle::over(board);
        // Non-device callers are rejected.
        assert!(desktop_in(&engine, &Call { key: "", params: &arch_req, from: &From::Here }, &dir, &cfg).is_err());

        // Boundary bot is refused.
        let bnd_bot = json!({"device": "book", "archive_ask": {"bot_id": boundary_bot.id, "ask": asked.id, "keys": [s1.key]}});
        assert!(desktop_in(&engine, &Call { key: "", params: &bnd_bot, from: &From::Device }, &dir, &cfg).unwrap_err().contains("boundary"));

        // Boundary session is refused without leaking its title.
        let bnd_sess = json!({"device": "book", "archive_ask": {"bot_id": open_bot.id, "ask": asked.id, "keys": [secret.key]}});
        let err = desktop_in(&engine, &Call { key: "", params: &bnd_sess, from: &From::Device }, &dir, &cfg).unwrap_err();
        assert!(err.contains("boundary") && !err.contains("Corp secret"), "{err}");

        // Allowed non-boundary bot archives the checked session, closes the ask, and returns Reply::Archived.
        let ok = json!({"device": "book", "archive_ask": {"bot_id": open_bot.id, "ask": asked.id, "keys": [s1.key]}});
        let reply: Reply = typed(desktop_in(&engine, &Call { key: "", params: &ok, from: &From::Device }, &dir, &cfg).unwrap()).unwrap();
        let Reply::Archived(picked) = reply else { panic!("expected Reply::Archived") };
        assert_eq!(picked.archived, vec![s1.key.clone()]);
        assert!(picked.message.contains("Disk cleanup"), "{}", picked.message);
        assert!(local::voice::open_asks(&local::voice::read_in(&dir, &open_bot.id)).is_empty());

        // Sending from a non-window caller (agent) is refused before reaching peers.
        let (peers, caller) = (crate::peers::Peers::for_tests(), crate::actions::Caller::Agent("claude:a:other".into()));
        let agent_ctx = crate::actions::Asker { engine: &engine, peers: &peers, caller: &caller };
        assert_eq!(remote_archive(&agent_ctx, "mini", "b-1".into(), "ask-1".into(), vec![s1.key]).unwrap_err(), "Write to the bot in its window.");
    }
}
