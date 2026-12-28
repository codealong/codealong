//! A bot crosses machines at a session boundary. Keep its scheduler history, including watch
//! cursors and pending messages, but never install a foreign harness process as a local session.
use super::{home::{Choice, Plan}, voice, Bot, Item};
use crate::{attachments, boundary, config::Config, model::{Board, Lane}, peerfeed::{remote_key, split_remote}, schedules::{self, Checkout, Fired, Runs, Schedule, To, When}, store, util};
use anyhow::{anyhow, bail, ensure, Result};
use data_encoding::BASE64;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Offer {
    pub bot: Bot,
    pub wakes: Vec<Schedule>,
    checkout: Option<Checkout>,
    branch: Option<String>,
    pub warnings: Vec<String>,
    pub current: Option<String>,
    #[serde(default)]
    wake_folders: BTreeMap<String, Checkout>,
}

pub(super) fn visible(dir: &Path, item: &Item, cfg: &Config) -> Result<Vec<voice::Entry>> {
    let outside = boundary::Reader { account: String::new(), qualifies: false };
    let path = voice::path_in(dir, &item.bot.id);
    ensure!(!dir.join("bots").is_symlink() && !path.parent().unwrap().is_symlink() && !path.is_symlink(), "Cannot move a linked bot folder or conversation.");
    let text = store::text(&path)?.unwrap_or_default();
    let log = text.lines().filter(|s| !s.trim().is_empty()).map(serde_json::from_str::<voice::Entry>).collect::<Result<Vec<_>, _>>()?;
    let private = |key: &str| boundary::account_of_key(key).is_some_and(|a| !boundary::may_read(cfg, Some(&outside), a));
    ensure!(!super::kept_out(cfg, &outside, item) && !log.iter().any(|e| private(&e.session)) && !item.attached.iter().any(|k| private(k)),
        "This bot has worked inside a boundary. Its data stays on its home machine.");
    ensure!(!super::cross::holds(&super::cross::read_in(dir, &item.bot.id)), "Resolve this bot’s boundary question first.");
    Ok(log)
}

/// The schedules that wake a bot that this version reads, which move with it.
pub(super) fn wakes(dir: &Path, id: &str) -> Result<Vec<Schedule>> {
    Ok(schedules::load_in(dir)?.schedules.into_iter().filter(|s| s.run.to == To::Bot && s.run.bot == id).collect())
}

/// A bot stays on this machine while a schedule this version can't read wakes it (schedules/unread.rs):
/// the move takes only the wakes it reads (`wakes`), and would leave that one waking a bot that's gone.
pub(super) fn kept_here(dir: &Path, id: &str) -> Result<()> {
    match schedules::load_in(dir)?.unread.iter().find(|u| u.bot.as_deref() == Some(id)) {
        Some(u) => bail!("Its wake {} can't be read by this version of Codealong: move it from a version that reads it.", u.called()),
        None => Ok(()),
    }
}

pub(super) fn safe_id(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix) && s.len() > prefix.len() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Offer {
    pub fn ids(&self) -> BTreeSet<String> {
        self.wakes.iter().map(|s| s.id.clone()).chain([self.bot.id.clone()]).collect()
    }

    pub fn source(dir: &Path, board: &Board, item: &Item, cfg: &Config) -> Result<Self> {
        let bot = super::load_in(dir)?.bots.into_iter().find(|b| b.id == item.bot.id).ok_or_else(|| anyhow!("This bot has moved or been deleted."))?;
        ensure!(bot == item.bot && !board.loading, "Bot settings are still updating. Try again.");
        ensure!(safe_id(&bot.id, "b-"), "Invalid bot id.");
        visible(dir, item, cfg)?;
        kept_here(dir, &bot.id)?;
        // Each is between two bots of one machine, whose sessions tell each other of it there.
        let open = super::handover::open_with(dir, &bot.id)?;
        ensure!(open.is_empty(), "Work is still handed over to or from this bot ({}), which stays on this machine. Wait for it to come back, or take it back with `codealong bot hand-over --withdraw <id>`.", open.join(", "));
        let wakes = wakes(dir, &bot.id)?;
        let lane = schedules::worktree(board, &bot.folder);
        let current = item.session.as_deref().and_then(|k| board.session(k)).map(|(_, s)| s.account.clone());
        let mut warnings = Vec::new();
        if let Some(l) = lane {
            if let Some(git) = l.git.as_ref().filter(|g| g.dirty > 0 || g.unpushed.unwrap_or(0) > 0) {
                warnings.push(format!("{} has {} uncommitted files and {} unpushed commits. The checkout stays here.", l.path, git.dirty, git.unpushed.unwrap_or(0)));
            }
        }
        let scripts = wakes.iter().filter(|s| !s.only_if.is_empty() || matches!(s.when, When::Watch { .. })).count();
        if scripts > 0 {
            warnings.push(format!("{scripts} schedules run shell checks. Verify their tools and local paths on the new machine."));
        }
        // This machine's data folder is under its user's home, which another machine's may not be.
        let here = dir.display().to_string();
        let names_here = |text: &str| !here.is_empty() && text.contains(&here);
        for s in wakes.iter().filter(|s| names_here(&s.only_if) || names_here(&s.run.prompt) || matches!(&s.when, When::Watch { command, .. } if names_here(command))) {
            warnings.push(format!("“{}” names {here}, which is elsewhere on another machine. Its shell checks find the bot’s folder as $CODEALONG_BOT_DIR and their own as $CODEALONG_STATE_DIR; its message can say “your folder”.", s.name));
        }
        if names_here(&bot.prompt) {
            warnings.push(format!("The standing prompt names {here}, which is elsewhere on another machine. Say “your folder” instead: each session is told where its folder is."));
        }
        if !item.dashboards.is_empty() {
            warnings.push("Dashboards stay on this machine. Reassign their keepers here.".into());
        }
        let wake_folders = wakes.iter().filter(|s| !s.run.folder.is_empty() && s.run.folder != bot.folder)
            .filter_map(|s| Some((s.id.clone(), schedules::worktree(board, &s.run.folder).and_then(Checkout::of).or_else(|| s.checkout.clone())?))).collect();
        Ok(Self { bot, wakes, wake_folders, checkout: lane.and_then(Checkout::of), branch: lane.and_then(|l| l.branch.clone()), warnings, current })
    }

    fn matches(&self, l: &Lane) -> bool {
        match &self.checkout {
            Some(c) => Checkout::of_repo(l, &c.repo),
            None => l.path == self.bot.folder || util::tilde(Path::new(&l.path)) == self.bot.folder,
        }
    }

    pub fn plan(&self, dir: &Path, board: &Board, cfg: &Config, choice: &Choice) -> Plan {
        let mut plan = Plan {
            name: self.bot.name.clone(), count: self.wakes.len(), warnings: self.warnings.clone(),
            current: self.current.clone(), account: choice.account.clone().unwrap_or_else(|| self.bot.account.clone()),
            ..Plan::default()
        };
        plan.accounts.push("auto".into());
        plan.accounts.extend(cfg.accounts.iter().filter(|a| !a.disabled && boundary::group_of(cfg, &a.name).is_none()).map(|a| a.name.clone()));
        plan.accounts.extend(cfg.routing.groups.iter().map(|g| g.name.clone()));
        if plan.account.is_empty() { plan.account = "auto".into(); }
        if !self.bot.folder.is_empty() {
            let mut lanes: Vec<_> = board.lanes.iter().filter(|l| !l.starts_chats && !l.path.is_empty()).collect();
            lanes.sort_by_key(|l| (!self.matches(l), l.path.clone()));
            plan.folders = lanes.iter().map(|l| (l.path.clone(), l.branch.clone().unwrap_or_default())).collect();
            let default = lanes.iter().filter(|l| self.matches(l) && self.branch == l.branch)
                .max_by_key(|l| (self.checkout.as_ref().is_some_and(|c| c.is(l)), l.last_activity));
            plan.folder = choice.folder.clone().or_else(|| default.map(|l| l.path.clone())).unwrap_or_default();
            if let Some(l) = lanes.iter().find(|l| l.path == plan.folder) {
                plan.checkout = Checkout::of(l);
                if l.branch != self.branch || !self.matches(l) {
                    plan.warnings.push(format!("Switching from {} to {}.", self.branch.as_deref().unwrap_or(&self.bot.folder), l.branch.as_deref().unwrap_or(&l.path)));
                }
            }
        }
        if self.current.as_ref().is_some_and(|a| !plan.accounts.contains(a)) {
            plan.warnings.push(format!("The current session’s account ({}) isn’t available here.", self.current.as_deref().unwrap_or_default()));
        }
        for (id, c) in &self.wake_folders {
            if let Some(lane) = board.lanes.iter().filter(|l| c.is(l)).max_by_key(|l| l.last_activity) {
                plan.wake_folders.insert(id.clone(), lane.path.clone());
            }
        }
        if let Err(e) = self.validate(dir, board, cfg, &mut plan) { plan.problem = Some(e.to_string()); }
        plan
    }

    pub fn mapped(&self, plan: &Plan) -> Self {
        let mut copy = self.clone();
        let account = if plan.account == "auto" { "" } else { &plan.account };
        if account != self.bot.account {
            copy.bot.model = None;
            copy.bot.effort = None;
        }
        copy.bot.account = account.into();
        copy.bot.folder = plan.folder.clone();
        copy.checkout = plan.checkout.clone();
        copy.branch = plan.folders.iter().find(|(p,_)| *p == plan.folder).map(|(_,b)| b.clone()).filter(|b| !b.is_empty());
        for s in &mut copy.wakes {
            if s.run.folder.is_empty() { continue }
            if s.run.folder == self.bot.folder {
                s.run.folder = plan.folder.clone();
                s.checkout = None;
                s.folder_only = false;
            } else if let Some(path) = plan.wake_folders.get(&s.id) {
                s.run.folder = path.clone();
            }
        }
        copy
    }

    fn validate(&self, dir: &Path, board: &Board, cfg: &Config, plan: &mut Plan) -> Result<()> {
        ensure!(!board.loading, "Wait for the destination to finish loading.");
        ensure!(plan.accounts.contains(&plan.account), "Choose an available account or group.");
        if !self.bot.folder.is_empty() {
            ensure!(plan.folders.iter().any(|(p, _)| *p == plan.folder), "Choose a checkout on the destination. No matching branch was found.");
        }
        let mapped = self.mapped(plan);
        mapped.check(dir, board, cfg)?;
        plan.picked = mapped.picked(board, cfg)?;
        Ok(())
    }

    fn picked(&self, board: &Board, cfg: &Config) -> Result<String> {
        ensure!(!board.loading, "The destination is still loading.");
        if !self.bot.folder.is_empty() {
            let lane = schedules::worktree(board, &self.bot.folder).ok_or_else(|| anyhow!("The destination checkout has gone."))?;
            ensure!(lane.branch == self.branch && Checkout::of(lane) == self.checkout, "The selected checkout changed. Preview the move again.");
        }
        let s = super::schedule(&self.bot);
        match schedules::runner::start_step(board, cfg, &s, "", &[], util::now_ms(), &util::home()) {
            schedules::runner::Step::Start { spec } => {
                ensure!(boundary::group_of(cfg, &spec.account).is_none(), "Pick an account outside a boundary.");
                Ok(spec.account)
            }
            schedules::runner::Step::Fail { why } => bail!("{why}"),
            _ => bail!("This bot can’t start here."),
        }
    }

    pub fn check(&self, dir: &Path, board: &Board, cfg: &Config) -> Result<()> {
        let bot = &self.bot;
        ensure!(safe_id(&bot.id, "b-") && self.wakes.iter().all(|s| safe_id(&s.id, "s-")) && self.ids().len() == self.wakes.len() + 1, "Invalid or repeated bot or schedule id.");
        super::check(bot, cfg).map_err(anyhow::Error::msg)?;
        let bots = super::load_in(dir)?;
        ensure!(!bots.bots.iter().any(|b| b.id == bot.id), "A bot with this id already lives here.");
        if let Some(why) = super::named_alike(&bots, bot) { bail!("{why}"); }
        let file = schedules::load_in(dir)?;
        let runs = schedules::load_runs_in(dir)?;
        let ids = self.ids();
        for id in &ids {
            let target = dir.join(root(id));
            ensure!(!target.parent().unwrap().is_symlink() && !target.is_symlink() && !target.try_exists()?, "There’s already a folder for {id} here. No files were replaced.");
        }
        ensure!(!ids.iter().any(|id| runs.of.contains_key(id)) && !runs.fired.iter().any(|f| ids.contains(&f.schedule)), "There is already run history for this bot or a schedule here.");
        for s in &self.wakes {
            ensure!(s.run.to == To::Bot && s.run.bot == bot.id && !s.runs_on.shared(), "Invalid wake schedule.");
            ensure!(!file.schedules.iter().any(|a| a.id == s.id || a.name.eq_ignore_ascii_case(&s.name)), "A schedule named “{}” or with its id already exists here.", s.name);
            if let Some(why) = schedules::orchestrate::clash(&file, s) { bail!("{why}"); }
            schedules::checked(s, cfg, None, &schedules::rule::Local).map_err(anyhow::Error::msg)?;
            let folder = schedules::worktree(board, &s.run.folder);
            if let Some(c) = self.wake_folders.get(&s.id) {
                ensure!(folder.is_some_and(|l| c.is(l)), "“{}” needs a checkout of {} here.", s.name, c.repo);
            }
            ensure!(s.run.folder.is_empty() || folder.is_some(), "“{}” needs the folder {} here.", s.name, s.run.folder);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct Bundle {
    pub offer: Offer,
    pub runs: Runs,
    entries: Vec<voice::Entry>,
    status: Option<voice::StatusLine>,
    files: BTreeMap<String, String>,
    /// The files of `files` their owner may run (a script in `bots/<id>/bin/`), which are written
    /// so again. None from a machine before it was carried: every file then comes as 0600. Left
    /// out when empty, so a bundle without one is the bytes (and the digest, home.rs `accept`) it was.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    executable: BTreeSet<String>,
    face: Option<(String, String)>,
    pub helpers: BTreeMap<String, i64>,
}

pub(crate) fn relative(key: &str, from: &str, to: &str) -> String {
    match split_remote(key) {
        Some((device, own)) if device == to => own.to_string(),
        Some(_) => key.to_string(),
        None if key.is_empty() => String::new(),
        None => remote_key(from, key),
    }
}

fn history(runs: &mut Runs, bot: &str, paused: bool, from: &str, to: &str, now: i64) {
    let t = runs.of.entry(bot.to_string()).or_default();
    if let Some(key) = t.thread.take() {
        t.was.push(schedules::PastSession { key, n: t.n.max(1), from: t.thread_since.take().unwrap_or(now), to: now,
            ended: schedules::Ended::Fresh, watched: t.watched.clone(), ..Default::default() });
    }
    let extra = t.was.len().saturating_sub(super::KEEP_PAST);
    t.was.drain(..extra);
    t.confirmed_start = None;
    t.started = None;
    for (of, t) in runs.of.iter_mut() {
        // A wake runs in its bot's session. One it kept going itself before it was its bot's
        // stays with this machine: the new home would take it for a session still running and
        // refuse the bot (`check`, 2026-12-18).
        if of != bot {
            (t.thread, t.thread_since) = (None, None);
        }
        for p in &mut t.was { p.key = relative(&p.key, from, to); }
        for r in &mut t.runs {
            r.session = r.session.as_deref().map(|k| relative(k, from, to));
            r.name = None;
        }
    }
    // A quiet attachment is a message on the next wake. Its local SeenState doesn't travel.
    let t = runs.of.get_mut(bot).unwrap();
    for notice in &mut t.next_wake { notice.key = relative(&notice.key, from, to); }
    if paused { return }
    for notice in t.next_wake.drain(..) {
        runs.fired.push(Fired { id: schedules::fired_id(), schedule: bot.into(), text: notice.text, at: now, by_hand: true, codealong: true, ..Default::default() });
    }
    runs.fired.push(Fired { id: schedules::fired_id(), schedule: bot.into(), at: now, by_hand: true, fresh: true, codealong: true, ..Default::default() });
}

// Only ordinary files below this bot and its schedules travel. Never follow a link to another
// folder on either machine. The peer frame also has to leave room for JSON and the envelope.
const MAX: usize = 24 * 1024 * 1024;
/// What the files in those folders may come to: base64 makes four bytes of every three.
const FILES_MAX: u64 = (MAX / 4 * 3) as u64;

fn segment(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':', '\0']) && !s.ends_with([' ', '.'])
}

/// The files of a bot's folder that are Codealong's, which the bundle carries in its own fields
/// (`entries`, `status`) or which stay behind. Its notes, `notes.md`, are the bot's to write and
/// travel as its other files do.
pub(crate) const RESERVED: [&str; 6] = ["conversation.jsonl", "status.json", "queued.json", "crossing.json", super::merge::FILE, super::prompt::TEAM_MEMORY];

fn reserved(key: &str) -> bool {
    key.starts_with("bots/") && key.matches('/').count() == 2 && RESERVED.contains(&key.rsplit('/').next().unwrap().to_ascii_lowercase().as_str())
}

/// Left where they are: a lock, a file half-written (store.rs writes `<file>.<pid>.<n>.tmp` and
/// renames it), and the Finder's `.DS_Store`, which says only how a window on the folder looked.
fn left_out(name: &str) -> bool {
    name.ends_with(".lock") || name.ends_with(".tmp") || name == ".DS_Store"
}

/// Each ordinary file below `name` in `root` that a move carries, by its key (`bots/<id>/…`),
/// handed to `visit` with its metadata. A link, a special file or a name the other machine
/// couldn't write stops the move, named, so it can be put right.
fn walk(root: &Path, name: &str, visit: &mut impl FnMut(String, &fs::Metadata) -> Result<()>) -> Result<()> {
    let path = root.join(name);
    ensure!(!path.is_symlink() && !path.parent().unwrap().is_symlink(), "{} is a link, which a move doesn’t follow.", util::tilde(&path));
    if !path.try_exists()? { return Ok(()) }
    ensure!(fs::symlink_metadata(&path)?.is_dir(), "{} isn’t a regular folder.", util::tilde(&path));
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        let part = entry.file_name().into_string().map_err(|_| anyhow!("A file in {} has a name that isn’t text. Rename it to move the bot.", util::tilde(&path)))?;
        let key = format!("{name}/{part}");
        ensure!(segment(&part), "{} has a name another machine can’t take. Rename it to move the bot.", util::tilde(&root.join(&key)));
        if left_out(&part) { continue }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(root, &key, visit)?;
            continue;
        }
        ensure!(kind.is_file(), "{} is a link or a special file, which a move doesn’t carry. Replace it with the file itself, or remove it, to move the bot.", util::tilde(&root.join(&key)));
        if reserved(&key) { continue }
        visit(key, &entry.metadata()?)?;
    }
    Ok(())
}

/// Whether its owner may run a file. Windows keeps no such bit, so none is there.
fn runs(meta: &fs::Metadata) -> bool {
    crate::os::files::mode_of(meta) & 0o100 != 0
}

fn collect(root: &Path, name: &str, files: &mut BTreeMap<String, String>, executable: &mut BTreeSet<String>, left: &mut usize) -> Result<()> {
    walk(root, name, &mut |key, meta| {
        let over = || anyhow!("The bot’s files grew past the {} a move carries while it was packed. Preview the move again.", size_words(FILES_MAX));
        if meta.len() > *left as u64 { return Err(over()) }
        let data = BASE64.encode(&fs::read(root.join(&key))?);
        *left = left.checked_sub(data.len()).ok_or_else(over)?;
        if runs(meta) { executable.insert(key.clone()); }
        files.insert(key, data);
        Ok(())
    })
}

/// What a move would carry of the files in a bot's folder and its wake schedules' folders: how
/// many, how much, and the largest, which a preview names when they're near the limit or past it.
#[derive(Debug, Default)]
pub(super) struct Survey {
    pub files: usize,
    pub bytes: u64,
    encoded: u64,
    largest: Vec<(String, u64)>,
}

impl Survey {
    pub fn of(dir: &Path, ids: &BTreeSet<String>) -> Result<Self> {
        let mut survey = Self::default();
        for id in ids {
            ensure!(safe_id(id, "b-") || safe_id(id, "s-"), "Invalid id.");
            walk(dir, &root(id), &mut |key, meta| {
                survey.files += 1;
                survey.bytes += meta.len();
                survey.encoded += meta.len().div_ceil(3) * 4;
                survey.largest.push((key, meta.len()));
                Ok(())
            })?;
        }
        survey.largest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        survey.largest.truncate(3);
        Ok(survey)
    }

    /// `14 files, 3.4 MB`.
    pub fn words(&self) -> String {
        match self.files {
            0 => "no files".into(),
            1 => format!("1 file, {}", size_words(self.bytes)),
            n => format!("{n} files, {}", size_words(self.bytes)),
        }
    }

    fn largest(&self, dir: &Path) -> String {
        self.largest.iter().map(|(key, n)| format!("{} ({})", util::tilde(&dir.join(key)), size_words(*n))).collect::<Vec<_>>().join(", ")
    }

    /// Why the files can't move: they come to more than a move carries.
    pub fn too_big(&self, dir: &Path) -> Option<String> {
        (self.encoded > MAX as u64).then(|| format!("The bot’s files come to {}, more than the {} a move carries. Make room in its folder first; the largest: {}.",
            size_words(self.bytes), size_words(FILES_MAX), self.largest(dir)))
    }

    /// What to know of files that come to most of what a move carries, with the conversation too.
    pub fn near(&self, dir: &Path) -> Option<String> {
        (self.encoded > MAX as u64 / 4 * 3 && self.encoded <= MAX as u64).then(|| format!("The bot’s files come to {} of the {} a move carries, with its conversation besides. The largest: {}.",
            size_words(self.bytes), size_words(FILES_MAX), self.largest(dir)))
    }
}

/// A size in a few words: `120 bytes`, `56 KB`, `3.4 MB`, counted in 1024s.
pub(super) fn size_words(bytes: u64) -> String {
    match bytes {
        n if n < 1024 => format!("{n} bytes"),
        n if n < 1024 * 1024 => format!("{} KB", n.div_ceil(1024)),
        n => format!("{} MB", format!("{:.1}", n as f64 / (1024.0 * 1024.0)).trim_end_matches(".0")),
    }
}

fn root(id: &str) -> String {
    if id.starts_with("b-") { format!("bots/{id}") } else { format!("schedules/{id}") }
}

/// The old computer keeps a recovery copy outside the live folders. A later move back therefore
/// cannot merge two versions of the notes or revive an old watch file.
pub(super) fn archive(dir: &Path, ids: &BTreeSet<String>, ticket: &str) -> Result<()> {
    for id in ids {
        let path = dir.join(root(id));
        if path.try_exists()? {
            let dest = dir.join("moved-bots").join(ticket).join(root(id));
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::rename(path, dest)?;
        }
    }
    Ok(())
}

impl Bundle {
    pub fn pack(dir: &Path, mut offer: Offer, item: &Item, cfg: &Config, from: &str, to: &str, helpers: BTreeMap<String, i64>) -> Result<Self> {
        let ids = offer.ids();
        for by in std::iter::once(&mut offer.bot.created_by).chain(offer.wakes.iter_mut().map(|s| &mut s.created_by)).flatten() {
            *by = relative(by, from, to);
        }
        let id = &offer.bot.id;
        let mut entries = visible(dir, item, cfg)?;
        for entry in &mut entries {
            entry.session = relative(&entry.session, from, to);
            for about in &mut entry.about {
                let k = about.strip_prefix("codealong://session/").unwrap_or(about);
                if boundary::account_of_key(k).is_some() || split_remote(k).is_some() { *about = relative(k, from, to); }
            }
            if let Some(archive) = entry.archive.as_mut() {
                for s in &mut archive.sessions {
                    s.key = relative(&s.key, from, to);
                }
            }
        }
        ensure!(!super::folder_in(dir, id).join("status.json").is_symlink(), "Cannot transfer a linked status file.");
        let mut status: Option<voice::StatusLine> = store::read(&super::folder_in(dir, id).join("status.json"), "a bot’s status")?;
        if let Some(s) = status.as_mut() { s.session = relative(&s.session, from, to); }
        if let Some(why) = Survey::of(dir, &ids)?.too_big(dir) { bail!("{why}"); }
        let (mut files, mut executable) = (BTreeMap::new(), BTreeSet::new());
        let mut left = MAX;
        for key in &ids {
            ensure!(safe_id(key, "b-") || safe_id(key, "s-"), "Invalid id.");
            collect(dir, &root(key), &mut files, &mut executable, &mut left)?;
        }
        let face = match item.face.as_ref().and_then(|f| f.picture.as_ref().map(|p| (p, &f.name))) {
            Some((picture, name)) => {
                ensure!(attachments::valid_image(picture) && !dir.join("images").is_symlink() && !dir.join("images").join(picture).is_symlink(), "Invalid bot picture.");
                Some((BASE64.encode(&fs::read(dir.join("images").join(picture))?), name.clone()))
            }
            None => None,
        };
        let r = schedules::load_runs_in(dir)?;
        let mut runs = Runs {
            of: r.of.iter().filter(|(k, _)| ids.contains(*k)).map(|(k,t)| (k.clone(), t.clone())).collect(),
            fired: r.fired.iter().filter(|f| ids.contains(&f.schedule)).cloned().collect(),
            ..Runs::default()
        };
        ensure!(!runs.of.values().any(|t| t.runs.iter().any(|r| r.pending.is_some())), "A session is still starting. Try again when it appears.");
        history(&mut runs, id, offer.bot.paused, from, to, util::now_ms());
        let working: Vec<_> = helpers.iter().filter(|(_, last)| **last == 0).map(|(key, _)| key.as_str()).collect();
        if !working.is_empty() && !offer.bot.paused {
            runs.fired.push(Fired { id: schedules::fired_id(), schedule: id.clone(), at: util::now_ms(), title: "Its helpers".into(),
                text: format!("These helpers were still working on the previous machine and will report here: {}", working.join(", ")),
                by_hand: true, codealong: true, ..Default::default() });
        }
        let bundle = Self { offer, entries, status, files, executable, runs, face, helpers };
        ensure!(serde_json::to_vec(&bundle)?.len() <= MAX, "The bot and its state exceed the 24 MiB transfer limit.");
        Ok(bundle)
    }

    pub fn check(&self, dir: &Path, board: &Board, cfg: &Config) -> Result<()> {
        self.offer.check(dir, board, cfg)?;
        self.offer.picked(board, cfg)?;
        ensure!(serde_json::to_vec(self)?.len() <= MAX, "The transfer exceeds 24 MiB.");
        for key in self.helpers.keys() {
            let own = split_remote(key).map_or(key.as_str(), |(_, k)| k);
            ensure!(crate::actions::linked::safe_key(own) && key.len() <= 1024 && split_remote(key).is_none_or(|(d,_)| !d.is_empty() && d.bytes().all(|b| b.is_ascii_alphanumeric())), "Invalid helper key.");
        }
        let ids = self.offer.ids();
        ensure!(self.runs.of.keys().all(|id| ids.contains(id)) && self.runs.fired.iter().all(|f| ids.contains(&f.schedule)), "Unexpected schedule history.");
        ensure!(!self.runs.of.values().any(|t| t.thread.is_some() || t.runs.iter().any(|r| r.pending.is_some())), "Cannot import an active session.");
        for (path, data) in &self.files {
            ensure!(path.split('/').all(segment) && ids.iter().any(|id| path.starts_with(&(root(id) + "/"))), "Invalid state path.");
            ensure!(path.split('/').count() >= 3 && !reserved(path), "Reserved state file.");
            BASE64.decode(data.as_bytes())?;
        }
        ensure!(self.executable.iter().all(|path| self.files.contains_key(path)), "Invalid state path.");
        if let Some((data, _)) = &self.face { ensure!(attachments::image_kind(&BASE64.decode(data.as_bytes())?).is_some(), "Invalid bot picture."); }
        Ok(())
    }

    /// Called with the journal locked, only before the receipt is recorded. Repeating any
    /// prefix of these writes before enabling the scheduler produces the same state.
    pub fn install(&self, dir: &Path) -> Result<Option<crate::emblems::DrawnFace>> {
        let bot = &self.offer.bot;
        let ids = self.offer.ids();
        for id in &ids {
            let root = dir.join(root(id));
            ensure!(!root.is_symlink() && !root.parent().unwrap().is_symlink(), "The state folder is a link.");
        }
        for (name, data) in &self.files {
            let mut path = dir.to_path_buf();
            for part in name.split('/') {
                path.push(part);
                ensure!(!path.is_symlink(), "State path is a link: {name}");
            }
            store::write_private(&path, BASE64.decode(data.as_bytes())?)?;
            if self.executable.contains(name) { crate::os::files::set_mode(&path, 0o700)?; }
        }
        let mut log = Vec::new();
        for e in &self.entries { serde_json::to_writer(&mut log, e)?; log.push(b'\n'); }
        store::write_private(&voice::path_in(dir, &bot.id), log)?;
        if let Some(line) = &self.status { voice::set_status_in(dir, &bot.id, line)?; }
        let face = match &self.face {
            Some((data, name)) => {
                let picture = attachments::keep_image_in(&dir.join("images"), &BASE64.decode(data.as_bytes())?).ok_or_else(|| anyhow!("Couldn’t keep the bot’s picture."))?;
                Some(crate::emblems::DrawnFace { picture: picture.trim_start_matches(attachments::IMAGES).into(), name: name.clone(), asked: bot.drawn_as.clone() })
            }
            None => None,
        };
        schedules::change_runs_in(dir, |r| {
            r.of.extend(self.runs.of.clone());
            r.fired.retain(|f| !ids.contains(&f.schedule));
            r.fired.extend(self.runs.fired.clone());
        })?;
        schedules::change_in(dir, |f| {
            f.schedules.retain(|s| !ids.contains(&s.id));
            f.schedules.extend(self.offer.wakes.clone());
            Ok(())
        })?;
        super::change_in(dir, |f| {
            f.bots.retain(|b| b.id != bot.id);
            f.bots.push(bot.clone());
            Ok(())
        })?;
        Ok(face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;

    fn keys(dir: &Path, id: &str) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        walk(dir, &root(id), &mut |key, _| { keys.push(key); Ok(()) })?;
        keys.sort();
        Ok(keys)
    }

    #[test]
    fn a_walk_takes_every_folder_down_but_codealongs_own_files_and_the_finders() {
        let dir = scratch("transfer-walk");
        for name in ["notes.md", "runbook.md", "duties/ci/state.json", "bin/check.sh", "scratch/dump.txt", "conversation.jsonl", "status.json", "queued.json", "crossing.json",
            ".DS_Store", "duties/.DS_Store", "notes.md.lock", "duties/ci/.state.json.12.0.tmp", "duties/conversation.jsonl"] {
            store::write_private(&dir.join("bots/b-1").join(name), b"x").unwrap();
        }
        assert_eq!(keys(&dir, "b-1").unwrap(), ["bots/b-1/bin/check.sh", "bots/b-1/duties/ci/state.json", "bots/b-1/duties/conversation.jsonl", "bots/b-1/notes.md", "bots/b-1/runbook.md", "bots/b-1/scratch/dump.txt"],
            "only the top folder's conversation.jsonl is Codealong's");
        assert!(keys(&dir, "s-none").unwrap().is_empty(), "a folder that isn't there moves nothing");
    }

    #[test]
    fn a_link_or_a_name_another_machine_cant_take_stops_a_move_and_is_named() {
        let dir = scratch("transfer-link");
        let home = dir.join("bots/b-1");
        store::write_private(&home.join("notes.md"), b"x").unwrap();
        crate::os::files::symlink(dir.join("elsewhere"), home.join("checkout")).unwrap();
        let why = keys(&dir, "b-1").unwrap_err().to_string();
        assert!(why.contains(&util::tilde(&home.join("checkout"))) && why.contains("a link or a special file"), "{why}");
        assert!(Survey::of(&dir, &BTreeSet::from(["b-1".to_string()])).unwrap_err().to_string().contains("checkout"));
        std::fs::remove_file(home.join("checkout")).unwrap();
        store::write_private(&home.join("odd."), b"x").unwrap();
        let why = keys(&dir, "b-1").unwrap_err().to_string();
        assert!(why.contains(&util::tilde(&home.join("odd."))) && why.contains("Rename it"), "{why}");
    }

    #[test]
    fn a_survey_counts_the_files_and_names_the_largest_near_and_past_the_limit() {
        let dir = scratch("transfer-survey");
        let sized = |name: &str, len: u64| {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            // Only its length is read, so a sparse file stands in for a big one.
            std::fs::File::create(&path).unwrap().set_len(len).unwrap();
        };
        sized("bots/b-1/notes.md", 1000);
        sized("schedules/s-1/state", 48);
        let ids = BTreeSet::from(["b-1".to_string(), "s-1".to_string()]);
        let small = Survey::of(&dir, &ids).unwrap();
        assert_eq!((small.files, small.bytes, small.words().as_str()), (2, 1048, "2 files, 2 KB"));
        assert_eq!((small.too_big(&dir), small.near(&dir)), (None, None));
        sized("bots/b-1/scratch/dump.json", 14 * 1024 * 1024);
        let near = Survey::of(&dir, &ids).unwrap();
        assert_eq!(near.too_big(&dir), None);
        let said = near.near(&dir).unwrap();
        assert!(said.starts_with("The bot’s files come to 14 MB of the 18 MB a move carries") && said.contains(&format!("{} (14 MB)", util::tilde(&dir.join("bots/b-1/scratch/dump.json")))), "{said}");
        sized("bots/b-1/scratch/dump.json", 19 * 1024 * 1024);
        let past = Survey::of(&dir, &ids).unwrap();
        let said = past.too_big(&dir).unwrap();
        assert!(said.starts_with("The bot’s files come to 19 MB, more than the 18 MB a move carries. Make room in its folder first; the largest: "), "{said}");
        assert!(said.contains("dump.json (19 MB), ") && said.contains("notes.md (1000 bytes), ") && said.ends_with("state (48 bytes)."), "{said}");
        assert_eq!(past.near(&dir), None);
    }

    #[test]
    fn sizes_are_said_in_bytes_kilobytes_or_megabytes() {
        assert_eq!(size_words(0), "0 bytes");
        assert_eq!(size_words(1023), "1023 bytes");
        assert_eq!(size_words(1025), "2 KB");
        assert_eq!(size_words(3_565_158), "3.4 MB");
        assert_eq!(size_words(FILES_MAX), "18 MB");
        assert_eq!(Survey::default().words(), "no files");
        assert_eq!(Survey { files: 1, bytes: 12, ..Survey::default() }.words(), "1 file, 12 bytes");
    }
}
