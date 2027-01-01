//! PR detail/review/merge, image transfer, worktree preview/reusable/removal, voice/meeting controls, and signing an account in for you at another device.

use super::*;

/// Only this machine's own records. Never relay a request to the rest of its linked devices.
pub(super) fn ledger_report(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::LedgerReport = c.read()?;
    if !matches!(c.from, From::Device) || !(1..=365).contains(&p.days) {
        return Err("A linked computer can read up to a year of Analytics.".into());
    }
    let cost = crate::ledger::report(p.days, p.account.as_deref()).map_err(|_| "Couldn't read the token ledger.")?;
    let analytics = if p.analytics {
        Some(crate::analytics::report(Some(&engine.board()), p.days, p.account.as_deref()).map_err(|_| "Couldn't read session analytics.")?)
    } else {
        None
    };
    to_value(crate::analytics::DeviceReport::for_device(cost, analytics))
}

/// How long another machine's heartbeat is waited for.
pub(super) const PULSE_WAIT: Duration = Duration::from_secs(4);

pub(super) fn pulse_is_the_windows(_: &Value) -> Result<(), String> {
    Err("Another machine's heartbeat is on its card in Codealong.".into())
}

pub(super) fn pulse_known(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::MACHINE_PULSE, "to see its model calls here."))
}

/// This machine's heartbeat, for its card on another of yours (calls.rs `device_pulse`). Being asked
/// keeps its ledger reading calls as they're written, as a window of its own does.
pub(super) fn machine_pulse(_engine: &Handle, c: &Call) -> Result<Value, String> {
    for_a_machine(c)?;
    to_value(crate::pulse::read(now_ms()).map_err(|_| "Couldn't read the token ledger.")?)
}

/// What the same card says of its last hour and day.
pub(super) fn machine_pulse_card(engine: &Handle, c: &Call) -> Result<Value, String> {
    for_a_machine(c)?;
    let card = crate::pulse::card(now_ms(), &engine.board().usage).map_err(|_| "Couldn't read the token ledger.")?;
    to_value(card.for_device())
}

fn for_a_machine(c: &Call) -> Result<(), String> {
    matches!(c.from, From::Device).then_some(()).ok_or_else(|| "A linked machine asks for this one's heartbeat.".into())
}

/// A PR's description, reviews, comments and changed files, as this device's `gh` reads them.
/// With it, your draft review of it, which a review would submit: the device shows it first.
pub(super) fn pr_detail(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pr = c.read()?;
    let (detail, yours) = std::thread::scope(|scope| {
        let detail = scope.spawn(|| crate::github::detail(&p.repo, p.number));
        let yours = scope.spawn(|| crate::github::your_review(&p.repo, p.number));
        (detail.join(), yours.join())
    });
    let mut detail = detail.map_err(|_| "GitHub request failed".to_string())?.map_err(words)?.for_devices();
    detail.draft = yours.ok().and_then(Result::ok).and_then(|y| y.draft).map(|d| d.for_devices());
    serde_json::to_value(detail).map_err(words)
}

/// What a PR's merge box offers you: the engine's own box, in the shape codealong-peer's
/// `pr::MergeBox` reads.
pub(super) fn pr_merge_box(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pr = c.read()?;
    serde_json::to_value(crate::prmerge::merge_box(&p.repo, p.number).map_err(words)?).map_err(words)
}

/// Reviews a PR as you, as the PR card's box does (calls.rs `review_pr`).
pub(super) fn pr_review(engine: &Handle, c: &Call) -> Result<Value, String> {
    use codealong_peer::pr::Verdict;
    let p: params::PrReview = c.read()?;
    let verdict = match p.verdict {
        Verdict::Approve => crate::github::Verdict::Approve,
        Verdict::Comment => crate::github::Verdict::Comment,
        Verdict::RequestChanges => crate::github::Verdict::RequestChanges,
    };
    // It submits your draft review, comments and all: only the one the asking device showed, as
    // it was read here.
    let found = crate::github::your_review(&p.repo, p.number).map_err(|e| format!("Couldn't look for a draft review of yours on #{}, which a review would submit: {}", p.number, words(e)))?.draft;
    draft_shown(found.as_ref().map(|d| (d.stamp(), d.count as u64, d.comments.len() as u64)), p.draft.as_deref(), p.number)?;
    let reviewed = crate::github::review_with(&p.repo, p.number, verdict, &p.body, found.as_ref()).map_err(words)?;
    engine.approved(&p.repo, p.number, verdict, reviewed.commit.clone());
    // A window says which answers went with it (calls.rs `settle_pr_questions`); a phone doesn't.
    if matches!(c.from, From::Phone) && !p.body.trim().is_empty() {
        crate::pranswers::reviewed_with_words(engine, &format!("{}#{}", p.repo, p.number));
    }
    serde_json::to_value(codealong_peer::pr::Reviewed { draft: reviewed.draft.map(|n| n as u64) }).map_err(words)
}

/// What a PR asks you is yours to answer or put away, in your own words: at a window here or on your
/// phone, which runs no agents. Not another machine, where an agent may have asked, nor the command.
fn yours_to_answer(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone => Ok(()),
        From::Device => Err("What a pull request asks you is answered in Codealong's own window or on your phone, not from another machine.".into()),
        From::Command(_) => answers_are_yours(&Value::Null),
    }
}

/// The command never answers what a PR asks you, nor puts it away.
pub(super) fn answers_are_yours(_: &Value) -> Result<(), String> {
    Err("Only your click in Codealong's own window or your tap on your phone answers what a pull request asks you.".into())
}

/// Posts your answers to what a PR asks you, as its card in a window does (calls.rs `answer_pr`).
pub(super) fn pr_answer(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_answer(c.from)?;
    let p: params::PrAnswer = c.read()?;
    crate::pranswers::answer(engine, &p.pr, &p.questions, &Default::default(), &p.text).map_err(words)?;
    Ok(Value::Null)
}

/// Puts what a PR asks you away, as Dismiss on that card does (calls.rs `settle_pr_questions`).
pub(super) fn pr_questions_away(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_answer(c.from)?;
    let p: params::PrQuestionsAway = c.read()?;
    crate::pranswers::put_away(engine, &p.pr, &p.questions, None).map_err(words)?;
    Ok(Value::Null)
}

/// Whether a review may go: it submits your draft review of the PR (`found`: its stamp, how many
/// comments it has and how many of them were read), so only when that's the one the asking device
/// showed (`shown`, its stamp), unchanged, and it was shown whole: the stamp can't see comments
/// past the ones read. A draft gone since is no matter: the review goes alone.
pub(super) fn draft_shown(found: Option<(String, u64, u64)>, shown: Option<&str>, number: u64) -> Result<(), String> {
    match (found, shown) {
        (Some((_, n, _)), None) => Err(format!("You have a draft review of #{number} on GitHub with {n} {}, which this would submit. Open the PR again to read it first.", if n == 1 { "comment" } else { "comments" })),
        (Some((stamp, _, _)), Some(shown)) if stamp != shown => Err(format!("Your draft review of #{number} has changed since it was shown. Open the PR again to read it first.")),
        (Some((_, n, read)), Some(_)) if n > read => Err(format!("Your draft review of #{number} has {n} comments, more than another device is shown: finish it on GitHub.")),
        _ => Ok(()),
    }
}

/// Does what the merge box does, as you (calls.rs `merge_pr`). The op crosses in codealong-peer's
/// shape, which is the engine's own (`prmerge::Op`), as its tests check.
pub(super) fn pr_merge(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::PrMerge = c.read()?;
    let op: crate::prmerge::Op = serde_json::from_value(serde_json::to_value(&p.op).map_err(words)?).map_err(|e| format!("The merge box's act doesn't read: {e}"))?;
    let acted = crate::prmerge::act(p.number, &p.id, &op).map_err(words)?;
    if acted.merged {
        engine.merged(&p.repo, p.number);
    } else {
        engine.pr_changed();
    }
    serde_json::to_value(codealong_peer::pr::Merged { note: acted.note, merged: acted.merged }).map_err(words)
}

/// Sets sessions that need you (`keys`) aside until their side conversations answer
/// (`board::apply_aside`).
pub(super) fn aside(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(shown_at(c, engine.aside(keys)))
}

/// Snoozes your review of PRs (`keys`, `owner/name#number`) until `until`, or wakes it.
pub(super) fn pr_snooze(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Snooze = c.read()?;
    let wake = p.wake_on();
    Ok(shown_at(c, engine.snooze_reviews(p.keys, p.until, wake)))
}

/// Keeps an image another device will send a session or start one with, as a paste into the
/// reply box does (lib.rs `save_attachment`): only an image, which the prompt refers to and
/// every harness's send turns into its way to the file (`attachments::expand`).
pub(super) fn image_keep(_engine: &Handle, c: &Call) -> Result<Value, String> {
    use crate::attachments;
    let p: params::Keep = c.read()?;
    let bytes = data_encoding::BASE64.decode(p.data.as_bytes()).map_err(|_| "The image didn't arrive whole.".to_string())?;
    if attachments::image_kind(&bytes).is_none() {
        return Err("That isn't an image an agent can be sent: PNG, JPEG, GIF or WebP.".into());
    }
    if bytes.len() > api::IMAGE_MAX_BYTES.min(attachments::MAX_IMAGE_BYTES) {
        return Err(format!("That image is over {} MB.", api::IMAGE_MAX_BYTES / (1024 * 1024)));
    }
    kept(attachments::keep(&bytes, &p.name))
}

/// Keeps any other file the same way (`api::FILE_KEEP`), under a name made safe for a path.
pub(super) fn file_keep(_engine: &Handle, c: &Call) -> Result<Value, String> {
    file_keep_in(c, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

pub(super) fn file_keep_in(c: &Call, images: &std::path::Path, files: &std::path::Path) -> Result<Value, String> {
    let p: params::Keep = c.read()?;
    let bytes = data_encoding::BASE64.decode(p.data.as_bytes()).map_err(|_| "The file didn't arrive whole.".to_string())?;
    if bytes.len() > api::FILE_MAX_BYTES {
        return Err(format!("That file is over {} MB.", api::FILE_MAX_BYTES / (1024 * 1024)));
    }
    kept(crate::attachments::keep_in(images, files, &bytes, &p.name))
}

fn kept(attachment: anyhow::Result<crate::attachments::Attachment>) -> Result<Value, String> {
    let kept = attachment.map_err(words)?;
    to_value(api::Kept { reference: kept.reference(), path: kept.path })
}

/// A file goes to another machine with what it's attached to, whose send is checked first.
pub(super) fn files_go_attached(_: &Value) -> Result<(), String> {
    Err("A file goes to another machine attached to a message or a start: write its `files/…` reference in the text.".into())
}

/// An image a prompt refers to, for another device to show in the conversation: only one
/// Codealong kept (`attachments::locate`), so nothing else on this Mac can be read.
pub(super) fn image_read(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::ImageRead = c.read()?;
    serde_json::to_value(kept_picture(&p.path, api::IMAGE_MAX_BYTES)?).map_err(words)
}

/// A kept image (`images/<hash>.<ext>`) as another machine is sent it: one of yours (`image_read`)
/// or a teammate's (sharing/network.rs `picture`).
pub fn kept_picture(path: &str, most: usize) -> Result<api::Image, String> {
    use crate::attachments;
    let file = path.starts_with(attachments::IMAGES).then(|| attachments::locate(path)).flatten().ok_or("That isn't one of Codealong's images.")?;
    let bytes = kept_bytes(&file, "That image", most)?;
    Ok(api::Image { data: data_encoding::BASE64.encode(&bytes), mime: attachments::mime(path).into() })
}

/// A picture a session on another machine, yours or a teammate's, shows in a reply or sent you
/// (`path`, as the item at `(cursor, n)` writes it), for a window here to show: asked of that machine a
/// part at a time (`files::part_from`) and kept here by its bytes (`attachments::keep_image_in`), as a picture in
/// a prompt from there is (`image_from`). Answers its name in the images folder, `<hash>.<ext>`.
/// Asked once while the server runs, unless the copy has gone since (`collect_garbage`).
pub fn picture_from(engine: &Handle, peers: &Peers, key: &str, (cursor, n): (u64, u32), path: &str) -> Result<String, String> {
    use crate::attachments;
    type Asked = (String, u64, u32, String);
    static KEPT: std::sync::Mutex<BTreeMap<Asked, String>> = std::sync::Mutex::new(BTreeMap::new());
    let asked: Asked = (key.to_string(), cursor, n, path.to_string());
    let kept = || {
        let name = KEPT.lock().unwrap_or_else(|e| e.into_inner()).get(&asked).cloned()?;
        attachments::locate(&format!("{}{name}", attachments::IMAGES)).is_some_and(|f| f.is_file()).then_some(name)
    };
    if let Some(name) = kept() {
        return Ok(name);
    }
    let turn = one_at_a_time(&whose(key).unwrap_or_default());
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    // A window may have had it come while this one waited.
    if let Some(name) = kept() {
        return Ok(name);
    }
    let at = api::FileAt { cursor, n, path: path.into(), ..Default::default() };
    let bytes = whole_picture(path, |from| part_from(engine, peers, key, &at, from, false))?;
    let name = attachments::keep_image_in(&attachments::images_dir(), &bytes).ok_or_else(|| format!("{} isn't a picture a window can show.", crate::util::file_name(std::path::Path::new(path))))?;
    let name = name.trim_start_matches(attachments::IMAGES).to_string();
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).insert(asked, name.clone());
    Ok(name)
}

/// A picture's bytes, a part at a time from where `part` reads it (the byte it starts at), all of
/// one version of the file: a part of another (`FilePart::changed` or `size` not the first's)
/// means it changed while it came, so it's read again from the start, a few times at most. None
/// bigger than a window shows, and none cut short.
pub(super) fn whole_picture(path: &str, mut part: impl FnMut(u64) -> Result<api::FilePart, String>) -> Result<Vec<u8>, String> {
    const TRIES: usize = 3;
    let name = crate::util::file_name(std::path::Path::new(path));
    let most = api::IMAGE_MAX_BYTES.min(crate::attachments::MAX_IMAGE_BYTES);
    'tries: for _ in 0..TRIES {
        let mut bytes = Vec::new();
        let mut version = None;
        loop {
            let got = part(bytes.len() as u64)?;
            if got.size > most as u64 {
                return Err(format!("{name} is over {} MB, too big to show here.", most / (1024 * 1024)));
            }
            if *version.get_or_insert((got.size, got.changed)) != (got.size, got.changed) {
                continue 'tries;
            }
            let data = data_encoding::BASE64.decode(got.data.as_bytes()).map_err(|_| format!("{name} didn't arrive whole."))?;
            bytes.extend(data);
            if bytes.len() as u64 >= got.size || got.data.is_empty() {
                break;
            }
        }
        return if version.is_some_and(|(size, _)| bytes.len() as u64 == size) { Ok(bytes) } else { Err(format!("{name} didn't arrive whole.")) };
    }
    Err(format!("{name} kept changing while it came: try again once it's done."))
}

/// An image a session on another device refers to (`images/<hash>.<ext>`), for a window here to
/// show (lib.rs `serve_image`): asked of that device (`api::IMAGE_READ`) and kept here by the
/// bytes that came, so it's asked for once (`fetched_image`).
pub fn image_from(engine: &Handle, peers: &Peers, device: &str, path: &str) -> Result<(), String> {
    fetched_image(device, path, || typed(run_on(engine, peers, api::IMAGE_READ, Some(device), params::ImageRead { path: path.into() })?))
}

/// Keeps the image `path` names here (`attachments::keep_image_in`), asking the machine that has it
/// (`whose`: one of yours, or a teammate's) unless it's here already. One at a time from each
/// (`one_at_a_time`): a conversation's images, or a list's emblems, all load at once, and a machine
/// cuts off one that asks it for too much at once (peers.rs `REQUESTS_MAX`).
pub fn fetched_image(whose: &str, path: &str, ask: impl FnOnce() -> Result<api::Image, String>) -> Result<(), String> {
    fetched_into(&crate::attachments::images_dir(), whose, path, ask)
}

pub(super) fn fetched_into(images: &std::path::Path, whose: &str, path: &str, ask: impl FnOnce() -> Result<api::Image, String>) -> Result<(), String> {
    use crate::attachments;
    let turn = one_at_a_time(whose);
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    // A window may have had it come while this one waited.
    if attachments::locate_in(images, std::path::Path::new(""), path).is_some_and(|f| f.is_file()) {
        return Ok(());
    }
    let bytes = data_encoding::BASE64.decode(ask()?.data.as_bytes()).map_err(|_| "The image didn't arrive whole.".to_string())?;
    attachments::keep_image_in(images, &bytes).ok_or("That isn't an image a window can show.")?;
    Ok(())
}

/// What a device's images are asked for under, one at a time: a device of its own each, so one
/// slow to answer holds up none of the others'.
pub(super) fn one_at_a_time(device: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    static TURNS: std::sync::Mutex<BTreeMap<String, std::sync::Arc<std::sync::Mutex<()>>>> = std::sync::Mutex::new(BTreeMap::new());
    TURNS.lock().unwrap_or_else(|e| e.into_inner()).entry(device.to_string()).or_default().clone()
}

/// The bytes of a kept image as they'd go to another device (`carry_attachments`).
pub(crate) fn image_to_send(file: &std::path::Path) -> Result<Vec<u8>, String> {
    kept_bytes(file, "That image", api::IMAGE_MAX_BYTES)
}

/// A kept image's or file's bytes, when it's a file of its own (not a link, which could lead
/// anywhere) and no bigger than `most`. `what` is what it's called where it can't be read.
pub(super) fn kept_bytes(file: &std::path::Path, what: &str, most: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let gone = || format!("{what} is gone from this machine.");
    let f = crate::os::files::open_no_follow(file).map_err(|_| gone())?;
    let meta = f.metadata().map_err(|_| gone())?;
    if !meta.is_file() {
        return Err(gone());
    }
    if meta.len() > most as u64 {
        return Err(format!("{what} is over {} MB, too big to send.", most / (1024 * 1024)));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|_| gone())?;
    if bytes.len() > most {
        return Err(format!("{what} is over {} MB, too big to send.", most / (1024 * 1024)));
    }
    Ok(bytes)
}


/// Changes the worktree's preview: its URL, port and the Chrome profile it opens in
/// (`previews::set`). Says whether that changed anything and what it's set to now, and, for a
/// window here, the time of the board that shows it (`at`).
pub(super) fn set_preview(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (set, at) = engine.set_preview(c.key, &c.read::<params::Preview>()?).map_err(words)?;
    Ok(json!({ "at": shown_at(c, at), "changed": set.changed, "preview": set.preview }))
}

/// Marks the worktree reusable or not (`reusable::mark`). Says whether that changed it, and the
/// time of the board that shows it, as `set_preview` does.
/// What this Mac can hear with, and the apps that record or play now (listen.rs `hearing`).
pub(super) fn hearing(_: &Handle, _: &Call) -> Result<Value, String> {
    let cfg = crate::config::current().map_err(words)?;
    crate::listen::turned_on(&cfg).map_err(words)?;
    to_value(crate::listen::hearing(&cfg))
}

/// Takes the meeting on offer or passes on it (meetings.rs): the listening it started, or nothing.
pub(super) fn meeting(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Meeting = c.read()?;
    if !p.take {
        crate::meetings::pass(engine, &p.id);
        return Ok(Value::Null);
    }
    let listening = crate::meetings::take(engine, &p.id, p.role).map_err(words)?;
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

/// Has macOS ask for your calendar, when it hasn't yet: where the calendar stands after.
pub(super) fn calendar(engine: &Handle, _: &Call) -> Result<Value, String> {
    let status = crate::meetings::ask(engine).map_err(words)?;
    serde_json::to_value(status).map_err(|e| e.to_string())
}

/// Listen now (meetings.rs `now`): the listening it started, once its session has it.
pub(super) fn listen_now(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::ListenNow = c.read()?;
    let listening = crate::meetings::now(engine, p.meeting.as_deref(), &p.lane, &p.ask).map_err(words)?;
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

/// The device whose ear the listening `p` asks for hears with, by who asked: this Mac's own for
/// none. `hears` says whether a phone does.
fn ear_of<'a>(from: &From, p: &'a params::Listen, hears: impl Fn(&str) -> bool) -> Result<Option<&'a str>, String> {
    match from {
        _ if !p.on => Ok(None),
        From::Device if p.device.is_empty() => Err("The Mac that asked didn't say which it is: update Codealong there.".into()),
        From::Phone if !hears(&p.device) => Err("Update Codealong on your phone to have a session listen from it.".into()),
        // It has no way to hear a call or what another app plays.
        From::Phone if p.ask.system || !p.ask.apps.is_empty() => Err("A phone hears only with its microphone.".into()),
        From::Phone if p.ask.file.is_some() => Err("A recording is heard on the Mac it's on: have the session listen to it there.".into()),
        From::Device | From::Phone => Ok(Some(&p.device)),
        _ => Ok(None),
    }
}

/// Takes an archived session out of the archive before `listen::start`, when asked by a user
/// (`unarchives`: never the `codealong` command), refusing moved-away stubs, archived bot
/// sessions, and sessions waiting on you — and validating voice / sources first so invalid asks
/// never unarchive anything.
fn unarchive_to_listen_with(
    engine: &Handle,
    cfg: &config::Config,
    from: &From,
    key: &str,
    ask: &crate::listen::Ask,
    ear: Option<&str>,
    unarchive: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    if !unarchives(from, true) {
        return Ok(());
    }
    match ear {
        Some(_) if !cfg.experimental.voice => return Err("Voice is turned off on the Mac this session runs on: turn it on there, in Settings › Experimental.".into()),
        Some(_) if ask.file.is_some() => return Err("A recording is heard on the Mac whose session listens: have it listen there.".into()),
        Some(_) => {}
        None => crate::listen::turned_on(cfg).map_err(words)?,
    }
    ask.sources().map_err(words)?;
    let (board, archived) = engine.snapshot();
    if board.session(key).is_some_and(|(_, s)| !s.archived) {
        return Ok(());
    }
    let Some((_, session)) = board.session(key).or_else(|| archived.get(key)) else {
        return Ok(());
    };
    if session.moved_to.is_some() {
        return Err(format!("{} moved to another session: have that one listen instead.", send::quoted(&session.title)));
    }
    if session.bot.is_some() || crate::bots::gone_on_from_in(&board, &archived, key).is_some() {
        return Err(format!("{} is an archived session of a bot: have its current session listen instead.", send::quoted(&session.title)));
    }
    if send::waits_on_you(session) {
        return Err(format!("{} waits on you to answer something. Answer it first, then have it listen.", send::quoted(&session.title)));
    }
    unarchive(key)
}

/// Starts or ends a session's listening: the listening as it is now. A meeting's that you end
/// moments after it began, with nothing heard, was started by mistake, and is put away with its
/// session (meetings.rs `put_away`). An archived session (other than a moved-away stub or a bot's
/// archived session) is unarchived first when asked by a user, not the `codealong` command.
///
/// Asked by another Mac, or a phone that hears, the session hears with that one's ear (farear.rs):
/// it's where you are.
pub(super) fn listen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Listen = c.read()?;
    let key = c.session()?;
    // Its session is what's checked against a boundary group: another's listening isn't named.
    if !p.listening.is_empty() && super::is_restricted(c.from) {
        return Err("Only a phone ends a listening by its name.".into());
    }
    let ear = ear_of(c.from, &p, crate::farear::is_phone)?;
    let listening = if p.on {
        let cfg = cfg()?;
        unarchive_to_listen_with(engine, &cfg, c.from, key, &p.ask, ear, |k| {
            engine.archive(k, false).map_err(words)?;
            crate::dismissed::undone(k);
            Ok(())
        })?;
        crate::listen::start(engine, key, &p.ask, ear)
    } else {
        crate::listen::stop(key, &p.listening)
    }
    .map_err(words)?;
    // Done with as it ended (`listen::stop`), so its session was never told to finish up.
    if !p.on && listening.done && crate::meetings::stray(&listening) {
        crate::meetings::put_away(engine, &listening);
    }
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

/// Hears for a listening of the Mac that asks, with this Mac's ear as the windows here lent it
/// (farear.rs `on_start`).
pub(super) fn ear_start(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::EarStart = c.read()?;
    if !matches!(c.from, From::Device) || p.device.is_empty() {
        return Err("Only another Mac whose session listens asks for this Mac's ear.".into());
    }
    crate::farear::on_start(&p.device, &p).map(|()| Value::Null)
}

/// Stops hearing for a listening of the Mac that asks (farear.rs `on_stop`).
pub(super) fn ear_stop(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::EarStop = c.read()?;
    if !matches!(c.from, From::Device) || p.device.is_empty() {
        return Err("Only another Mac whose session listens has this Mac's ear stop.".into());
    }
    crate::farear::on_stop(&p.device, &p);
    Ok(Value::Null)
}

/// Where a session's listening stands (listen.rs `tail`), for a window at another Mac.
pub(super) fn listening_tail(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::listen::tail(c.session()?))
}

pub(super) fn set_reusable(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (changed, at) = engine.set_reusable(c.key, c.read::<params::Reusable>()?.on).map_err(words)?;
    Ok(json!({ "at": shown_at(c, at), "changed": changed }))
}

/// Removes the worktree when nothing in it would be lost, or with `dry_run` only says whether it
/// can go and what would run (cleanup.rs). One that stays answers why, not an error: it's the
/// answer to the question the menu and the command ask.
pub(super) fn remove_worktree(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Remove = c.read()?;
    if p.discard {
        return discard_worktree(engine, c.key, p.dry_run, &p.seen);
    }
    if p.dry_run {
        let (board, archived) = engine.snapshot();
        let plan = crate::cleanup::plan(&board, &archived, &*cfg()?, c.key, None)?;
        // What would run only for one that can go: listed for one that stays, the commands read
        // as something to run by hand.
        let steps = if plan.kept.is_none() { plan.steps() } else { Vec::new() };
        let message = match (&plan.kept, &plan.skipped) {
            (Some(why), _) => format!("{} stays: {why}.", plan.name),
            (None, Some(why)) => format!("{} can go: nothing in it would be lost. The repo's WorktreeRemove hook won't run ({why}), so git removes it.", plan.name),
            (None, None) => format!("{} can go: nothing in it would be lost.", plan.name),
        };
        // What keeps it, by name, where that's what only it has.
        let lost = plan.lost.filter(|l| plan.kept.is_some() && l.file_count + l.commit_count > 0);
        return to_value(api::Removal { removed: plan.kept.is_none(), message, steps, noted: false, lost, used: Some(plan.used) });
    }
    // What failed partway, as what stays, is said, not an error: the worktree is still there.
    let done = crate::cleanup::remove(&|| engine.snapshot(), &*cfg()?, c.key, None)?;
    to_value(match done.result {
        Ok(gone) => api::Removal { removed: true, message: gone.said, steps: done.plan.steps(), noted: gone.partly, ..Default::default() },
        Err(why) => api::Removal { removed: false, message: why, ..Default::default() },
    })
}

/// Delete worktree: the worktree goes with what only it has, once you've been shown that
/// (`seen`, its stamp), forced, with its branch (cleanup.rs `discard`).
fn discard_worktree(engine: &Handle, lane_id: &str, dry_run: bool, seen: &str) -> Result<Value, String> {
    if dry_run {
        let (board, archived) = engine.snapshot();
        let plan = crate::cleanup::plan_delete(&board, &archived, &*cfg()?, lane_id)?;
        let message = match (&plan.refused, &plan.lost) {
            (Some(why), _) => format!("{} can't be deleted: {why}.", plan.name),
            (None, None) => format!("{} can't be deleted: git couldn't read what's in it.", plan.name),
            (None, Some(_)) => match &plan.kept {
                Some(why) => format!("Clean up keeps {}: {why}.", plan.name),
                None => format!("Nothing in {} would be lost.", plan.name),
            },
        };
        let can = plan.refused.is_none() && plan.lost.is_some();
        let steps = if can { plan.discard_steps() } else { Vec::new() };
        return to_value(api::Removal { removed: can, message, steps, noted: false, lost: plan.lost, used: Some(plan.used) });
    }
    let done = crate::cleanup::discard(&|| engine.snapshot(), &*cfg()?, lane_id, seen)?;
    to_value(match done.result {
        Ok(gone) => api::Removal { removed: true, message: gone.said, steps: done.plan.discard_steps(), noted: gone.partly, lost: done.plan.lost, ..Default::default() },
        Err(why) => api::Removal { removed: false, message: why, ..Default::default() },
    })
}

/// How long a sign-in's answer is waited for: its harness's page coming out, or its taking a code,
/// and the way there and back, through a relay at worst.
pub(super) const SIGN_IN_WAIT: Duration = Duration::from_secs(30);
/// How long of that the device asked waits on the harness, leaving the rest for the way.
const SIGN_IN_HERE: Duration = Duration::from_secs(15);

/// Starts signing one of this device's accounts in for you at another (signinrun.rs).
pub(super) fn sign_in(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AccountSignIn = c.read()?;
    let cfg = cfg()?;
    let account = cfg.accounts.iter().find(|a| a.name == p.account).ok_or_else(|| format!("There's no account named {} here.", p.account))?;
    to_value(crate::signinrun::start(account, SIGN_IN_HERE, &|| engine.refresh_usage())?)
}

/// Hands a running sign-in the code its page gave you.
pub(super) fn sign_in_code(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SignInStep = c.read()?;
    to_value(crate::signinrun::code(&p.id, &p.code, SIGN_IN_HERE, &|| engine.refresh_usage())?)
}

/// Where a running sign-in stands.
pub(super) fn sign_in_state(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SignInStep = c.read()?;
    to_value(crate::signinrun::state(&p.id, &|| engine.refresh_usage())?)
}

/// Stops a running sign-in.
pub(super) fn sign_in_cancel(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SignInStep = c.read()?;
    crate::signinrun::cancel(&p.id);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listen::Ask;

    #[test]
    fn only_a_phone_ends_a_listening_by_its_name() {
        // Its session is what a boundary group is checked by, which another's name would go past.
        let engine = Handle::for_tests();
        for from in [From::Device, From::Command(Some("claude:claude:agent".into()))] {
            let refused = listen(&engine, &Call { key: "claude:claude:one", params: &serde_json::json!({ "on": false, "listening": "l-1" }), from: &from }).unwrap_err();
            assert!(refused.contains("Only a phone"), "{from:?}: {refused}");
        }
    }

    #[test]
    fn only_you_answer_what_a_pull_request_asks_you() {
        // A phone's goes on to what's answered, which has nothing to post here.
        let engine = Handle::for_tests();
        let asked = serde_json::json!({ "pr": "northwind/web#12", "questions": ["Five retries?"], "text": " " });
        assert_eq!(answer(&engine, api::PR_ANSWER, asked.clone(), true).unwrap_err(), "There's nothing to post.");
        for name in [api::PR_ANSWER, api::PR_QUESTIONS_AWAY] {
            assert!(answer(&engine, name, asked.clone(), false).unwrap_err().contains("not from another machine"), "{name}");
            let command = local(&engine, &From::Command(Some("claude:claude:agent".into())), name, "", asked.clone());
            assert!(command.unwrap_err().contains("your tap on your phone"), "{name}");
        }
    }

    #[test]
    fn a_listening_hears_where_you_asked_for_it() {
        let asks = |ask: Ask| params::Listen { on: true, device: "phone00001".into(), ask: Ask { mic: true, ..ask }, ..Default::default() };
        let talk = asks(Ask::default());
        let of = |from: &From, p: &params::Listen| ear_of(from, p, |device| device == "phone00001").map(|ear| ear.map(str::to_string));
        assert_eq!(of(&From::Phone, &talk), Ok(Some("phone00001".into())));
        assert_eq!(of(&From::Device, &talk), Ok(Some("phone00001".into())));
        assert_eq!(of(&From::Here, &talk), Ok(None));
        // A phone from before says it knows a Mac's ear and hears nothing.
        assert!(of(&From::Phone, &params::Listen { device: "phone00002".into(), ..talk.clone() }).unwrap_err().contains("Update Codealong on your phone"));
        assert!(of(&From::Device, &params::Listen { device: String::new(), ..talk.clone() }).unwrap_err().contains("update Codealong there"));
        // Its microphone is all it has.
        for more in [Ask { system: true, ..Ask::default() }, Ask { apps: vec!["us.zoom.xos".into()], ..Ask::default() }] {
            assert!(of(&From::Phone, &asks(more.clone())).unwrap_err().contains("only with its microphone"));
            assert_eq!(of(&From::Device, &asks(more)), Ok(Some("phone00001".into())));
        }
        assert!(of(&From::Phone, &asks(Ask { file: Some("/tmp/standup.m4a".into()), ..Ask::default() })).is_err());
        // Ending one hears with nothing, whoever asks.
        assert_eq!(of(&From::Phone, &params::Listen { on: false, device: String::new(), ..talk }), Ok(None));
    }

    #[test]
    fn an_archived_session_is_unarchived_to_listen_when_asked_by_the_user() {
        use crate::fixtures::{lane, session};
        use crate::model::{Board, Session, Status};

        let active = Session { title: "Active".into(), ..session("claude:c:active") };
        let archived_here = Session { title: "Home Wireless".into(), archived: true, ..session("antigravity:antigravity:home") };
        let archived_remote = Session { title: "Remote Call".into(), archived: true, ..session("claude:c:remote") };
        let moved = Session { title: "Moved".into(), archived: true, moved_to: Some("claude:c:copy".into()), ..session("claude:c:moved") };
        let old_bot = Session {
            title: "Bot 1".into(),
            archived: true,
            bot: Some(crate::model::SessionBot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), n: 1, current: false, ..Default::default() }),
            ..session("claude:c:bot1")
        };
        let done_bot_kept = Session { title: "Bot 2".into(), archived: true, ..session("claude:c:bot2") };
        let waiting = Session { title: "Waiting".into(), archived: true, status: Status::Needs, ..session("claude:c:wait") };
        let board = Board {
            lanes: vec![lane("/r", vec![active, archived_here, archived_remote, moved, old_bot, done_bot_kept, waiting])],
            bots: vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-2".into(), slug: "ops".into(), name: "Ops".into(), ..Default::default() }, kept: Some("claude:c:bot2".into()), ..Default::default() }],
            ..Board::default()
        };
        let engine = Handle::for_tests_extracted(board);
        let mut cfg = config::Config::default();
        let mic = Ask { mic: true, ..Ask::default() };
        let unarchived = std::cell::RefCell::new(Vec::<String>::new());
        let run = |cfg: &config::Config, from: &From, key: &str, ask: &Ask, ear: Option<&str>| {
            unarchive_to_listen_with(&engine, cfg, from, key, ask, ear, |k| {
                unarchived.borrow_mut().push(k.to_string());
                engine.archive(k, false).map(|_| ()).map_err(words)
            })
        };

        // Voice off or invalid sources refuse before touching the archive.
        assert!(run(&cfg, &From::Here, "antigravity:antigravity:home", &mic, None).unwrap_err().contains("Voice is an experiment"));
        cfg.experimental.voice = true;
        assert!(run(&cfg, &From::Here, "antigravity:antigravity:home", &Ask::default(), None).unwrap_err().contains("Pick something to listen to"));
        assert!(run(&cfg, &From::Device, "antigravity:antigravity:home", &Ask { file: Some("/tmp/a.m4a".into()), ..Ask::default() }, Some("mini")).unwrap_err().contains("recording is heard on the Mac"));
        assert!(unarchived.borrow().is_empty());

        // Active sessions and command-initiated starts leave the archive alone.
        assert_eq!(run(&cfg, &From::Here, "claude:c:active", &mic, None), Ok(()));
        assert_eq!(run(&cfg, &From::Command(None), "antigravity:antigravity:home", &mic, None), Ok(()));
        assert!(unarchived.borrow().is_empty());
        assert!(engine.snapshot().1.contains("antigravity:antigravity:home"));

        // Moved-away stubs, archived bot sessions, and sessions waiting on you stay archived.
        assert!(run(&cfg, &From::Here, "claude:c:moved", &mic, None).unwrap_err().contains("moved to another session"));
        assert!(run(&cfg, &From::Here, "claude:c:bot1", &mic, None).unwrap_err().contains("archived session of a bot"));
        assert!(run(&cfg, &From::Here, "claude:c:bot2", &mic, None).unwrap_err().contains("archived session of a bot"));
        assert!(run(&cfg, &From::Here, "claude:c:wait", &mic, None).unwrap_err().contains("waits on you"));
        assert!(unarchived.borrow().is_empty());

        // User-initiated starts (local window, linked Mac, or phone) unarchive onto the live board.
        assert_eq!(run(&cfg, &From::Here, "antigravity:antigravity:home", &mic, None), Ok(()));
        assert_eq!(run(&cfg, &From::Device, "claude:c:remote", &mic, Some("mini")), Ok(()));
        assert_eq!(*unarchived.borrow(), vec!["antigravity:antigravity:home", "claude:c:remote"]);
        assert!(engine.board().session("antigravity:antigravity:home").is_some_and(|(_, s)| !s.archived));
        assert!(engine.board().session("claude:c:remote").is_some_and(|(_, s)| !s.archived));
        assert!(!engine.snapshot().1.contains("antigravity:antigravity:home"));
        assert!(!engine.snapshot().1.contains("claude:c:remote"));
    }
}
