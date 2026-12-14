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
        "This bot has worked inside a boundary group. Its data stays on its home machine.");
    ensure!(!super::cross::holds(&super::cross::read_in(dir, &item.bot.id)), "Resolve this bot’s boundary question first.");
    Ok(log)
}

pub(super) fn wakes(dir: &Path, id: &str) -> Result<Vec<Schedule>> {
    Ok(schedules::load_in(dir)?.schedules.into_iter().filter(|s| s.run.to == To::Bot && s.run.bot == id).collect())
}

fn safe_id(s: &str, prefix: &str) -> bool {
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
                ensure!(boundary::group_of(cfg, &spec.account).is_none(), "Pick an account outside a boundary group.");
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
    for t in runs.of.values_mut() {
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

fn segment(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':', '\0']) && !s.ends_with([' ', '.'])
}

fn reserved(key: &str) -> bool {
    key.starts_with("bots/") && key.matches('/').count() == 2 && matches!(key.rsplit('/').next().unwrap().to_ascii_lowercase().as_str(), "conversation.jsonl" | "status.json" | "queued.json" | "crossing.json")
}

fn collect(root: &Path, name: &str, files: &mut BTreeMap<String, String>, left: &mut usize) -> Result<()> {
    let path = root.join(name);
    ensure!(!path.is_symlink() && !path.parent().unwrap().is_symlink(), "Cannot transfer a linked state folder.");
    if !path.try_exists()? { return Ok(()) }
    ensure!(fs::symlink_metadata(&path)?.is_dir(), "{} isn’t a regular folder.", path.display());
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let part = entry.file_name().into_string().map_err(|_| anyhow!("A state file has an unreadable name."))?;
        ensure!(segment(&part), "Invalid state file name.");
        if part.ends_with(".lock") || part.ends_with(".tmp") { continue }
        let key = format!("{name}/{part}");
        if entry.file_type()?.is_dir() {
            collect(root, &key, files, left)?;
            continue;
        }
        ensure!(entry.file_type()?.is_file(), "Cannot move a link or special file: {key}");
        if reserved(&key) { continue }
        ensure!(entry.metadata()?.len() <= *left as u64, "Bot files exceed the transfer limit.");
        let data = BASE64.encode(&fs::read(entry.path())?);
        *left = left.checked_sub(data.len()).ok_or_else(|| anyhow!("Bot files exceed the transfer limit."))?;
        files.insert(key, data);
    }
    Ok(())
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
        }
        ensure!(!super::folder_in(dir, id).join("status.json").is_symlink(), "Cannot transfer a linked status file.");
        let mut status: Option<voice::StatusLine> = store::read(&super::folder_in(dir, id).join("status.json"), "a bot’s status")?;
        if let Some(s) = status.as_mut() { s.session = relative(&s.session, from, to); }
        let mut files = BTreeMap::new();
        let mut left = MAX;
        for key in &ids {
            ensure!(safe_id(key, "b-") || safe_id(key, "s-"), "Invalid id.");
            collect(dir, &root(key), &mut files, &mut left)?;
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
        let bundle = Self { offer, entries, status, files, runs, face, helpers };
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
