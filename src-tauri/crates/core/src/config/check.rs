//! Validation of `config.toml` sections before saving or running `codealong config check`, the
//! checks that need only the settings: the rest of a save's check asks the harnesses or the Mac
//! (settings.rs `check_with`), and the saves that validate are handed it (`parse_with`).

use crate::util::expand;

use super::{AccountCfg, Config, HarnessCfg, ProjectCfg, QueueCfg, ALWAYS_WAITS, DUE_WITHIN_MAX, QUEUE_KINDS};

pub const HARNESSES: [&str; 6] = ["claude", "codex", "opencode", "antigravity", "cursor", "aside"];

/// The harness config.toml names `name` (`claude`, `codex`…); None for a name Codealong doesn't
/// know, which `check_accounts` keeps out of a saved file.
pub fn harness_named(name: &str) -> Option<crate::model::Harness> {
    HARNESSES.contains(&name).then(|| crate::model::Harness::from_config(name))
}

/// A model name safe to type into the shell inside single quotes: letters, digits and `-._:[]`.
/// The quotes matter: zsh would read `fable[1m]` as a file pattern.
pub fn valid_model(m: &str) -> bool {
    !m.is_empty() && m.len() <= 80 && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c))
}

/// Validates an effort value against a harness's allowed effort levels.
pub fn check_effort_level(owner: &str, subject: &str, effort: &str, levels: &[(&str, &str)]) -> std::result::Result<(), String> {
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
            if !model.is_empty() && !valid_model(model) {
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
        if p.icon.as_ref().is_some_and(|icon| !icon.files().all(crate::attachments::valid_image)) {
            return Err(format!("{name}’s icon needs a kept picture. Pick one in Settings › Projects."));
        }
        if p.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{name}'s chrome_profile is empty; take the line out to open its previews in the default browser."));
        }
    }
    Ok(())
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
