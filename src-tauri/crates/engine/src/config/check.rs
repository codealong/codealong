//! Validation of `config.toml` sections before saving or running `codealong config check`.

use crate::util::expand;

use super::{
    valid_reviewer, AccountCfg, Config, HarnessCfg, ProjectCfg, QueueCfg, SoundsCfg,
    ALWAYS_WAITS, DEFAULT_DEVICES_PORT, DUE_WITHIN_MAX, MAX_SEARCH_DAYS, MEETING_COUNTDOWN_MAX,
    MEETING_LEAD_MAX, QUEUE_KINDS, TELL_EVERY_MIN,
};

pub const HARNESSES: [&str; 6] = ["claude", "codex", "opencode", "antigravity", "cursor", "aside"];

/// Why a list of accounts can't be saved, in words. Callers that validate per-account effort
/// against each harness's own levels pass `efforts_of` via `check_accounts_with`.
pub fn check_accounts(accounts: &[AccountCfg]) -> std::result::Result<(), String> {
    check_accounts_with(accounts, |_| &[])
        .or_else(|_| check_accounts_basic(accounts))
}

fn check_accounts_basic(accounts: &[AccountCfg]) -> std::result::Result<(), String> {
    let all = crate::start::effort_levels();
    for a in accounts {
        if let Some(raw) = a.effort.as_deref() {
            let e = raw.trim();
            if e.is_empty() {
                return Err(format!("{}'s effort is empty; take the line out to inherit the harness default.", a.name));
            }
            if !all.contains(&e) {
                return Err(format!("{}'s effort is {e:?}; use one of {}.", a.name, all.join(", ")));
            }
        }
    }
    let stripped: Vec<AccountCfg> = accounts.iter().map(|a| AccountCfg { effort: None, ..a.clone() }).collect();
    check_accounts_with(&stripped, |_| &[])
}

/// Validates an effort value against a harness's allowed effort levels.
fn check_effort_level(owner: &str, subject: &str, effort: &str, levels: &[(&str, &str)]) -> std::result::Result<(), String> {
    if levels.iter().any(|(id, _)| *id == effort) {
        return Ok(());
    }
    let takes = levels.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ");
    Err(if takes.is_empty() {
        format!("{owner} effort is {effort:?}, but {subject} takes no effort level.")
    } else {
        format!("{owner} effort is {effort:?}; {subject} takes {takes}.")
    })
}

/// Why a list of accounts can't be saved, in words, using `efforts_of` for each account's allowed
/// effort levels.
pub fn check_accounts_with(accounts: &[AccountCfg], efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    let mut homes = std::collections::HashSet::new();
    for a in accounts {
        if a.name.is_empty() || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be an account name. Use letters, numbers, dots, dashes or underscores.", a.name));
        }
        if !HARNESSES.contains(&a.harness.as_str()) {
            return Err(format!("{} needs a harness: claude, codex, opencode, antigravity, cursor or aside.", a.name));
        }
        if a.home.trim().is_empty() {
            return Err(format!("{} needs a config folder.", a.name));
        }
        if !names.insert(a.name.as_str()) {
            return Err(format!("Two accounts are named {}.", a.name));
        }
        if !homes.insert(expand(a.home.trim())) {
            return Err(format!("{} uses a config folder another account already uses.", a.name));
        }
        if let Some(place) = a.start.as_deref() {
            crate::start::check_start(a, place, &crate::util::home())?;
        }
        if let Some(cap) = a.usage_cap {
            if !(1..=100).contains(&cap) {
                return Err(format!("{}'s usage_cap is {cap}; it goes from 1 to 100 (percent).", a.name));
            }
        }
        if a.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{}'s chrome_profile is empty; take the line out to open its pages in the default browser.", a.name));
        }
        if let Some(raw) = a.effort.as_deref() {
            let e = raw.trim();
            if e.is_empty() {
                return Err(format!("{}'s effort is empty; take the line out to inherit the harness default.", a.name));
            }
            check_effort_level(&format!("{}'s", a.name), &a.name, e, efforts_of(a))?;
        }
    }
    Ok(())
}

/// Why the `[harnesses.<harness>]` tables can't be saved, in words.
pub fn check_harnesses_with(harnesses: &std::collections::BTreeMap<String, HarnessCfg>, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    for (key, h) in harnesses {
        let name = key.trim();
        if !HARNESSES.contains(&name) {
            return Err(format!("[harnesses.{key}] isn't a harness; use claude, codex, opencode, antigravity, cursor or aside."));
        }
        if let Some(raw) = h.effort.as_deref() {
            let e = raw.trim();
            if e.is_empty() {
                return Err(format!("[harnesses.{name}] effort is empty; take the line out to use the harness's own."));
            }
            let probe = AccountCfg { name: name.into(), harness: name.into(), home: String::new(), command: None, start: None, acp: None, monthly: None, per_token: false, disabled: false, usage_cap: None, chrome_profile: None, effort: None };
            check_effort_level(&format!("[harnesses.{name}]"), name, e, efforts_of(&probe))?;
        }
    }
    Ok(())
}

/// Why `[routing]` can't be saved, in words. Callers pass `efforts_of` so `config` has no
/// direct `crate::harness` dependency; most callers use `harness::check_routing`.
pub fn check_routing_with(cfg: &Config, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    let mut group_names = std::collections::HashSet::new();
    for g in &cfg.routing.groups {
        let name = g.name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be a routing group name. Use letters, numbers, dots, dashes or underscores.", g.name));
        }
        if name.eq_ignore_ascii_case("auto") {
            return Err(format!("A routing group can't be named {name:?}; set [routing] auto to the group Auto should use."));
        }
        if cfg.accounts.iter().any(|a| a.name == name) {
            return Err(format!("Routing group {name:?} has the same name as an account in [[accounts]]."));
        }
        if !group_names.insert(name) {
            return Err(format!("Two routing groups are named {name}."));
        }
        if g.boundary && g.members.is_empty() {
            return Err(format!("Routing group {name} is a boundary, so it lists its members: an empty list would let every account in."));
        }
        // What it names is decisions.rs `check_config`'s to say.
        if g.decisions.is_some() && !g.boundary {
            return Err(format!("Routing group {name} names a decision model, which only a boundary group (boundary = true) does."));
        }
        if g.boundary {
            // One may sit inside another, whose rules then keep its members (boundary.rs `group_of`).
            for o in cfg.routing.groups.iter().filter(|o| o.boundary && o.name.trim() != name) {
                let shared = g.members.iter().map(|m| m.account.trim()).find(|a| o.members.iter().any(|x| x.account.trim() == *a));
                if let Some(acc) = shared.filter(|_| !crate::boundary::has_all(g, o) && !crate::boundary::has_all(o, g)) {
                    return Err(format!("{acc} is in two boundary groups, {name} and {}, and neither has all of the other's members: one boundary group can sit inside another, every one of its members in it, but not partly overlap it.", o.name.trim()));
                }
            }
            // The outer one's model reads an inner one's sessions, so one of its own would say
            // what doesn't happen, and nothing it names may reach a model the outer didn't choose.
            // Its line may repeat the outer one's, so the outer one can be set to the model an
            // inner one already names (`none`, say) without lifting it in between.
            let says = |g: &crate::config::RoutingGroupCfg| g.decisions.as_deref().map(str::trim).unwrap_or("jev").to_string();
            if let Some(o) = crate::boundary::outer_of(cfg, g).filter(|o| g.decisions.is_some() && says(g) != says(o)) {
                return Err(format!("Routing group {name} is inside the boundary group {}, whose decision model reads its members' sessions, so it names no other: take out its decisions line.", o.name.trim()));
            }
        }
        for m in &g.members {
            let acc = m.account.trim();
            if acc.is_empty() || !cfg.accounts.iter().any(|a| a.name == acc) {
                return Err(format!("Routing group {name}'s member account is {acc:?}, which isn't one of the [[accounts]]."));
            }
            let model = m.model.trim();
            if !model.is_empty() && !crate::start::valid_model(model) {
                return Err(format!("Routing group {name}'s model is {model:?}, which isn't a model name Codealong can start a session on."));
            }
            let effort = m.effort.trim();
            let levels = cfg.accounts.iter().find(|a| a.name == acc).map(&efforts_of).unwrap_or(&[]);
            if !effort.is_empty() && !levels.iter().any(|(id, _)| *id == effort) {
                let takes = levels.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ");
                return Err(if takes.is_empty() {
                    format!("Routing group {name}'s effort for {acc} is {effort:?}, but {acc} takes no effort level.")
                } else {
                    format!("Routing group {name}'s effort for {acc} is {effort:?}; {acc} takes {takes}.")
                });
            }
        }
    }
    if let Some(b) = cfg.routing.buffer {
        if b > 50 {
            return Err(format!("[routing] buffer is {b}; it goes from 0 to 50 (percent below each account's usage_cap)."));
        }
    }
    let auto = cfg.routing.auto.trim();
    if !auto.is_empty() && !group_names.contains(auto) {
        return Err(format!("[routing] auto is {auto:?}, which isn't one of the [[routing.groups]]; use one of them, or \"\" for the default."));
    }
    for p in &cfg.projects {
        let Some(d) = p.default.as_deref().map(str::trim) else { continue };
        if !group_names.contains(d) {
            return Err(format!("Project {}'s default is {d:?}, which isn't one of the [[routing.groups]]; use one of them, or take the line out for [routing] auto's.", p.name.trim()));
        }
    }
    Ok(())
}


/// Why the `[repos]` tables can't be saved, in words: an account that isn't one of yours, a model
/// that can't be started on, or a key that isn't a repo's.
pub fn check_repos(cfg: &Config) -> std::result::Result<(), String> {
    for (key, r) in &cfg.repos {
        let Some(slug) = key.strip_prefix("github.com/").filter(|s| s.split('/').count() == 2 && !s.split('/').any(str::is_empty)) else {
            return Err(format!("[repos.\"{key}\"] isn't a repo; name it as github.com/owner/name."));
        };
        let accounts = [("[reviews]", &r.reviews.account, &r.reviews.model, &r.reviews.effort), ("[reviews.own]", &r.reviews.own.account, &r.reviews.own.model, &r.reviews.own.effort)];
        for (table, account, model, effort) in accounts {
            if let Some(a) = account.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                if !valid_reviewer(cfg, a) {
                    return Err(format!("{slug}'s {table} account is {a:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
                }
            }
            if let Some(m) = model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                if !crate::start::valid_model(m) {
                    return Err(format!("{slug}'s {table} model is {m:?}, which isn't a model name Codealong can start a session on."));
                }
            }
            if let Some(e) = effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                if !crate::start::effort_levels().contains(&e) {
                    return Err(format!("{slug}'s {table} effort is {e:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
                }
            }
        }
    }
    Ok(())
}


/// Why a list of projects can't be saved, in words.
pub fn check_projects(projects: &[ProjectCfg]) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for p in projects {
        let name = p.name.trim();
        if name.is_empty() {
            return Err("Every project needs a name.".into());
        }
        if !names.insert(name) {
            return Err(format!("Two projects are named {name}."));
        }
        if p.repos.iter().chain(&p.folders).any(|s| s.trim().is_empty()) {
            return Err(format!("{name} has an empty repo or folder entry."));
        }
        if p.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{name}'s chrome_profile is empty; take the line out to open its previews in the default browser."));
        }
    }
    Ok(())
}

/// Why the whole config can't be saved, in words. Callers pass `efforts_of` so `config` has no
/// direct `crate::harness` dependency; most callers use `harness::check_config`.
pub fn check_with(cfg: &Config, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> std::result::Result<(), String> {
    check_accounts_with(&cfg.accounts, &efforts_of)?;
    check_harnesses_with(&cfg.harnesses, &efforts_of)?;
    check_routing_with(cfg, &efforts_of)?;
    check_projects(&cfg.projects)?;
    check_repos(cfg)?;
    if cfg.scan.iter().any(|s| s.trim().is_empty()) {
        return Err("A scan folder is empty.".into());
    }
    if let Some(target) = &cfg.apps.session_target {
        target.check(&cfg.accounts)?;
    }
    let browser = cfg.apps.browser.trim();
    if !browser.is_empty() && crate::chrome::Browser::from_id(browser).is_none() {
        return Err(format!("[apps] browser is {browser:?}; use \"aside\", \"chrome\", or \"\" for the system default."));
    }
    if cfg.search.days > MAX_SEARCH_DAYS {
        return Err(format!("[search] days is {}; the board goes back {MAX_SEARCH_DAYS} days, so that's the most.", cfg.search.days));
    }
    crate::decisions::check_config(cfg)?;
    let reviewer = cfg.reviews.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.model.trim();
    if !model.is_empty() && !crate::start::valid_model(model) {
        return Err(format!("[reviews] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    let reviewer = cfg.reviews.own.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews.own] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.own.model.trim();
    if !model.is_empty() && !crate::start::valid_model(model) {
        return Err(format!("[reviews.own] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.own.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews.own] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    if cfg.devices.port < 1024 {
        return Err(format!("[devices] port is {}; use one from 1024 up ({DEFAULT_DEVICES_PORT} is the default).", cfg.devices.port));
    }
    if cfg.devices.name.chars().count() > 64 || cfg.devices.name.chars().any(char::is_control) {
        return Err("[devices] name is too long or has control characters.".into());
    }
    if !(crate::zoom_scale::MIN..=crate::zoom_scale::MAX).contains(&cfg.appearance.zoom) {
        return Err(format!("[appearance] zoom is {}; it goes from {} to {} (percent).", cfg.appearance.zoom, crate::zoom_scale::MIN, crate::zoom_scale::MAX));
    }
    if cfg.apps.terminal.trim().is_empty() || cfg.apps.editor.trim().is_empty() {
        return Err("The terminal and editor need a profile name.".into());
    }
    if crate::launch::terminal_app(&cfg.apps.terminal).is_none() {
        return Err(format!("[apps] terminal is {:?}; use {}.", cfg.apps.terminal, crate::launch::profile_names()));
    }
    // The ones in use: an experiment's that's off take no keys, so they clash with nothing.
    let shortcuts = &cfg.shortcuts_in_use();
    let mut taken: Vec<(&str, crate::shortcut::Shortcut)> = Vec::new();
    for (key, text) in [("quick_panel", &shortcuts.quick_panel), ("chat", &shortcuts.chat), ("waiting", &shortcuts.waiting), ("improve", &shortcuts.improve), ("main_window", &shortcuts.main_window), ("talk", &shortcuts.talk), ("talk_orchestrator", &shortcuts.talk_orchestrator), ("listen", &shortcuts.listen)] {
        let Some(shortcut) = crate::shortcut::parse(text).map_err(|e| format!("[shortcuts] {key}: {e}"))? else { continue };
        if let Some((other, _)) = taken.iter().find(|(_, s)| *s == shortcut) {
            return Err(format!("[shortcuts] {key} is the same keys as {other}; one press can only do one of them."));
        }
        taken.push((key, shortcut));
    }
    if cfg.voice.tell_every < TELL_EVERY_MIN {
        return Err(format!("[voice] tell_every is {}; it's in seconds, {TELL_EVERY_MIN} at the least.", cfg.voice.tell_every));
    }
    if cfg.voice.meeting_lead > MEETING_LEAD_MAX {
        return Err(format!("[voice] meeting_lead is {}; it's in minutes, {MEETING_LEAD_MAX} at the most.", cfg.voice.meeting_lead));
    }
    if cfg.voice.meeting_countdown > MEETING_COUNTDOWN_MAX {
        return Err(format!("[voice] meeting_countdown is {}; it's in minutes, {MEETING_COUNTDOWN_MAX} at the most.", cfg.voice.meeting_countdown));
    }
    let on = cfg.voice.meeting_account.trim();
    if !on.is_empty() && on != "auto" && !cfg.accounts.iter().any(|a| a.name == on) && !cfg.routing.groups.iter().any(|g| g.name == on) {
        return Err(format!("[voice] meeting_account is {on}, which is no account or routing group here."));
    }
    check_sounds(&cfg.sounds)?;
    check_queue(&cfg.queue)?;
    crate::experiments::check_presets(cfg)
}

/// Why `[queue]` can't be gone by as it says: a name in `order` that isn't a kind, one named
/// twice, a kind left out that always waits (`ALWAYS_WAITS`), or `due_within` past
/// `DUE_WITHIN_MAX`. The engine reads it all the same (`QueueCfg::settled`), and says so when
/// config.toml is edited by hand.
pub fn check_queue(queue: &QueueCfg) -> std::result::Result<(), String> {
    let kinds = QUEUE_KINDS.map(|k| format!("\"{k}\"")).join(", ");
    for (i, k) in queue.order.iter().enumerate() {
        if !QUEUE_KINDS.contains(&k.trim()) {
            return Err(format!("[queue] order has {k:?}, which is none of {kinds}."));
        }
        if queue.order[..i].iter().any(|o| o.trim() == k.trim()) {
            return Err(format!("[queue] order has {k:?} twice."));
        }
    }
    if queue.order.last().is_some_and(|k| k.trim() != "ready") && queue.order.iter().any(|k| k.trim() == "ready") {
        return Err("[queue] order has \"ready\" before another: todos ready to start come once nothing else waits on you, so it goes last.".into());
    }
    if let Some(k) = ALWAYS_WAITS.iter().find(|k| !queue.order.iter().any(|o| o.trim() == **k)) {
        return Err(format!("[queue] order leaves out \"{k}\": sessions always wait on you, so it goes where the default order has it."));
    }
    if queue.due_within > DUE_WITHIN_MAX {
        return Err(format!("[queue] due_within is {}; it's in days, {DUE_WITHIN_MAX} at the most.", queue.due_within));
    }
    Ok(())
}

/// Why `[sounds]` can't be played as it is: a sound this Mac doesn't have, or a volume past the
/// Mac's own. The engine says so when config.toml is edited by hand, since it reads the file
/// without these checks.
pub fn check_sounds(sounds: &SoundsCfg) -> std::result::Result<(), String> {
    for (key, name) in [("needs_you", &sounds.needs_you), ("your_turn", &sounds.your_turn), ("review_requested", &sounds.review_requested), ("meeting", &sounds.meeting)] {
        crate::sounds::check(key, name)?;
    }
    if sounds.volume > 100 {
        return Err(format!("[sounds] volume is {}; it goes from 0 to 100 (percent).", sounds.volume));
    }
    Ok(())
}


impl super::SessionTargetCfg {
    /// A hand-edited file can be loaded without a Settings save or a config check.
    pub fn check(&self, accounts: &[AccountCfg]) -> Result<(), String> {
        if self.name.trim().is_empty() || !expand(&self.socket).is_absolute() || self.accounts.is_empty() {
            return Err("[apps.session_target] needs a name, an absolute socket path and at least one account.".into());
        }
        for name in &self.accounts {
            if !accounts.iter().any(|a| a.name == *name) {
                return Err(format!("[apps.session_target] has no matching account for {name:?}."));
            }
        }
        Ok(())
    }
}
