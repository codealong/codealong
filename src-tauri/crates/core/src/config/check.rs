//! Validation of `config.toml` sections before saving or running `codealong config check`, the
//! checks that need only the settings: the rest of a save's check asks the harnesses or the Mac
//! (settings.rs `check_with`), and the saves that validate are handed it (`parse_with`).

use crate::util::expand;

use super::{
    AccountCfg, ArchiveAuth, ArchiveProvider, Config, HarnessCfg, ProjectCfg, QueueCfg,
    ALWAYS_WAITS, DUE_WITHIN_MAX, MAX_KEEP_CONVERSATIONS, MIN_KEEP_CONVERSATIONS, QUEUE_KINDS,
};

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

/// Why `[[boundaries]]` can't be saved, in words: names valid and unique, accounts non-empty,
/// known and disjoint across boundaries, and any same-named routing group kept strictly inside.
pub fn check_boundaries(cfg: &Config) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    let mut owners: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    let mut profiles: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
    for b in &cfg.boundaries {
        let name = b.name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be a boundary name. Use letters, numbers, dots, dashes or underscores.", b.name));
        }
        if name.eq_ignore_ascii_case("auto") {
            return Err(format!("A boundary can't be named {name:?}."));
        }
        if cfg.accounts.iter().any(|a| a.name == name) {
            return Err(format!("Boundary {name:?} has the same name as an account in [[accounts]]."));
        }
        if !names.insert(name) {
            return Err(format!("Two boundaries are named {name}."));
        }
        if b.accounts.is_empty() {
            return Err(format!("Boundary {name} lists no accounts: name the accounts it keeps."));
        }
        let mut seen = std::collections::HashSet::new();
        for raw in &b.accounts {
            let acc = raw.trim();
            if acc.is_empty() || !cfg.accounts.iter().any(|a| a.name == acc) {
                return Err(format!("Boundary {name} lists account {acc:?}, which isn't one of the [[accounts]]."));
            }
            if !seen.insert(acc) {
                return Err(format!("Boundary {name} lists {acc} twice."));
            }
            if let Some(other) = owners.insert(acc, name) {
                return Err(format!("{acc} is in two boundaries, {other} and {name}: each account can belong to at most one boundary."));
            }
        }
        check_boundary_emblems(name, b)?;
        for raw in &b.chrome_profiles {
            let p = chrome_profile_named(raw).map_err(|why| format!("Boundary {name}'s chrome_profiles {why}"))?;
            if let Some(other) = profiles.insert(p.to_lowercase(), name) {
                return Err(if other == name { format!("Boundary {name} lists Chrome's {p} profile twice.") } else { format!("Chrome's {p} profile is in two boundaries, {other} and {name}: each profile can belong to at most one.") });
            }
        }
        check_boundary_share_teams(name, &b.share_teams, &cfg.projects)?;
        // A routing group that shares a boundary's name can only start on that boundary's accounts,
        // so `--account <name>` and `account check --group <name>` can never escape it.
        if let Some(g) = cfg.routing.groups.iter().find(|g| g.name.trim() == name) {
            if g.members.is_empty() || !g.members.iter().all(|m| crate::boundary::lists(b, m.account.trim())) {
                return Err(format!("Routing group {name} shares the name of boundary {name}, so its members must all belong to that boundary."));
            }
        }
    }
    Ok(())
}

fn check_boundary_emblems(name: &str, b: &super::BoundaryCfg) -> std::result::Result<(), String> {
    let Some(raw) = b.emblems.as_deref() else { return Ok(()) };
    let e = raw.trim();
    if e.is_empty() {
        return Err(format!("Boundary {name}'s emblems is empty; take the line out to pick automatically."));
    }
    if e != "none" && e != "emoji" && !b.accounts.iter().any(|a| a.trim() == e) {
        return Err(format!("Boundary {name}'s emblems is {e:?}; use \"emoji\", \"none\", or one of its own accounts."));
    }
    Ok(())
}

fn check_boundary_share_teams(name: &str, share_teams: &[String], projects: &[super::ProjectCfg]) -> std::result::Result<(), String> {
    let mut shared_projects = std::collections::HashSet::new();
    for raw in share_teams {
        let proj = raw.trim();
        if proj.is_empty() || !projects.iter().any(|p| p.name.trim() == proj) {
            return Err(format!("Boundary {name}'s share_teams lists {proj:?}, which isn't one of the [[projects]]."));
        }
        if !shared_projects.insert(proj) {
            return Err(format!("Boundary {name}'s share_teams lists {proj} twice."));
        }
    }
    Ok(())
}

/// One of a `chrome_profiles` list, trimmed, or why it can't be one, to go on from the list's name.
/// Aside's profiles aren't: `codealong browser mcp` connects to Chrome alone.
fn chrome_profile_named(raw: &str) -> std::result::Result<&str, String> {
    let p = raw.trim();
    if p.is_empty() {
        return Err("has an empty name; take it out.".into());
    }
    if p.to_lowercase().starts_with("aside:") {
        return Err(format!("names {p:?}, one of Aside's; only Chrome's can be kept."));
    }
    Ok(p)
}

/// Why `[browser]` can't be saved, in words: a Chrome profile it lets sessions reach is named
/// wrong, or is one a boundary has.
pub fn check_browser(cfg: &Config) -> std::result::Result<(), String> {
    for raw in &cfg.browser.chrome_profiles {
        let p = chrome_profile_named(raw).map_err(|why| format!("[browser] chrome_profiles {why}"))?;
        if let Some(b) = cfg.boundaries.iter().find(|b| b.chrome_profiles.iter().any(|c| c.trim().eq_ignore_ascii_case(p))) {
            return Err(format!("[browser] chrome_profiles names {p}, which is boundary {}'s: take it out of one of them.", b.name.trim()));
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

/// Why `[sessions] keep_conversations` can't be saved, in words. A name in `keep_conversations_for`
/// that's no account is let be: it deletes nothing, and an account taken out may be back.
pub fn check_keep_conversations(cfg: &Config) -> std::result::Result<(), String> {
    let everyones = std::iter::once((None, cfg.sessions.keep_conversations));
    let own = cfg.sessions.keep_conversations_for.iter().map(|(a, d)| (Some(a), *d));
    for (account, days) in everyones.chain(own) {
        if days != 0 && !(MIN_KEEP_CONVERSATIONS..=MAX_KEEP_CONVERSATIONS).contains(&days) {
            let of = account.map(|a| format!("_for has {a} = {days}")).unwrap_or_else(|| format!(" is {days}"));
            return Err(format!("[sessions] keep_conversations{of}; it goes from {MIN_KEEP_CONVERSATIONS} (the board goes back that far) to {MAX_KEEP_CONVERSATIONS} days, or 0 to leave it to each agent."));
        }
    }
    Ok(())
}

/// Validates `[transcript_archive]` targets and every project's `[projects.archive]` reference.
pub fn check_transcript_archive(cfg: &Config) -> std::result::Result<(), String> {
    let ta = &cfg.transcript_archive;
    let mut target_names = std::collections::HashSet::new();
    for t in &ta.targets {
        let name = t.name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("Transcript archive target {:?} needs a name with letters, numbers, dots, dashes or underscores.", t.name));
        }
        if !target_names.insert(name) {
            return Err(format!("Two transcript archive targets are named {name}."));
        }
        if t.bucket.trim().is_empty() {
            return Err(format!("Transcript archive target {name} needs a bucket (or directory path for provider = \"local\")."));
        }
        if t.prefix.trim().starts_with('/') || t.prefix.contains("..") {
            return Err(format!("Transcript archive target {name}'s prefix {:?} can't start with '/' or contain '..'.", t.prefix));
        }
        check_target_auth(name, t.provider, t.effective_auth(), t.credentials_file.as_deref())?;
        if let Some(ep) = t.endpoint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !ep.starts_with("https://") && !ep.starts_with("http://") {
                return Err(format!("Transcript archive target {name}'s endpoint {ep:?} must start with https:// or http://."));
            }
        }
    }
    for p in &cfg.projects {
        let Some(arch) = &p.archive else { continue };
        let pname = p.name.trim();
        let tname = arch.target.trim();
        if tname.is_empty() || !target_names.contains(tname) {
            return Err(format!("Project {pname}'s archive target is {tname:?}, which isn't one of [[transcript_archive.targets]]."));
        }
        if let Some(pfx) = arch.prefix.as_deref() {
            if pfx.trim().starts_with('/') || pfx.contains("..") {
                return Err(format!("Project {pname}'s archive prefix {pfx:?} can't start with '/' or contain '..'."));
            }
        }
        for acc in arch.include_accounts.iter().chain(&arch.exclude_accounts) {
            let acc = acc.trim();
            if acc.is_empty() || !cfg.accounts.iter().any(|a| a.name == acc) {
                return Err(format!("Project {pname}'s archive names account {acc:?}, which isn't one of [[accounts]]."));
            }
        }
        for pat in &arch.custom_redact_patterns {
            if let Err(e) = regex::Regex::new(pat) {
                return Err(format!("Project {pname}'s archive custom_redact_patterns contains invalid regex {pat:?}: {e}"));
            }
        }
    }
    Ok(())
}

fn check_target_auth(name: &str, provider: ArchiveProvider, auth: ArchiveAuth, creds_file: Option<&str>) -> std::result::Result<(), String> {
    let valid = match provider {
        ArchiveProvider::Gcs => matches!(auth, ArchiveAuth::Adc | ArchiveAuth::Gcloud | ArchiveAuth::ServiceAccount | ArchiveAuth::Env),
        ArchiveProvider::S3 => matches!(auth, ArchiveAuth::Keychain | ArchiveAuth::AwsCli | ArchiveAuth::Env),
        ArchiveProvider::Local => matches!(auth, ArchiveAuth::None),
    };
    if !valid {
        return Err(format!("Transcript archive target {name} has provider {:?} with unsupported auth {:?}.", provider.as_str(), auth.as_str()));
    }
    if auth == ArchiveAuth::ServiceAccount && creds_file.map(str::trim).unwrap_or("").is_empty() {
        return Err(format!("Transcript archive target {name} uses auth = \"service_account\", so it needs credentials_file."));
    }
    Ok(())
}

/// A warning for each name in config.toml's text that no setting has, which reading it passes over:
/// one misspelt or in the wrong table does nothing, and nothing else says so. Never an error: the
/// file is shared by builds of Codealong of different ages, and one's new setting is another's
/// unknown name. None for a text that doesn't read, whose error says why.
pub fn unknown_name_warnings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (Ok(de), Ok(raw)) = (toml::Deserializer::parse(text), text.parse::<toml::Table>()) else { return out };
    let mut warn = |names: &[&str], nth: Option<(String, usize)>| {
        let name = names.iter().map(|n| toml_edit::Key::new(*n).to_string()).collect::<Vec<_>>().join(".");
        let place = nth.map(|(table, n)| format!(", in [[{table}]] number {n},")).unwrap_or_default();
        out.push(format!("{name}{place} isn't a setting this Codealong knows, so it does nothing: it's misspelt, in the wrong table, or no longer a setting."));
    };
    // A routing group that says it's a boundary is an old one, whose decision model is read with it
    // (`fold_legacy_boundaries`).
    let boundary = |n: usize| raw.get("routing").and_then(|r| r.get("groups")?.get(n - 1)?.get("boundary")?.as_bool()) == Some(true);
    let read: Result<Config, _> = serde_ignored::deserialize(de, |path| {
        let (names, nth) = written(&path);
        match (&names[..], &nth) {
            (["routing", "groups", "boundary"], _) => {}
            (["routing", "groups", "decisions"], Some((_, n))) if boundary(*n) => {}
            _ => warn(&names, nth),
        }
    });
    let Ok(cfg) = read else { return Vec::new() };
    // A price's rates are flattened into its table, which hides the names it passes over: they're
    // the ones it doesn't have once it's written again.
    for (model, price) in &cfg.prices {
        let (Some(said), Ok(has)) = (raw.get("prices").and_then(|p| p.get(model)), toml::Table::try_from(price)) else { continue };
        for above in [None, Some("above")] {
            let (said, has) = match above {
                None => (said.as_table(), Some(&has)),
                Some(t) => (said.get(t).and_then(toml::Value::as_table), has.get(t).and_then(toml::Value::as_table)),
            };
            let (Some(said), Some(has)) = (said, has) else { continue };
            for key in said.keys().filter(|k| !has.contains_key(*k)) {
                let names: Vec<&str> = ["prices", model.as_str()].into_iter().chain(above).chain([key.as_str()]).collect();
                warn(&names, None);
            }
        }
    }
    out
}

/// Where a value is, as config.toml has it: the names down to it, and which one of the innermost
/// list of tables it's in, if any, counted from 1.
fn written<'a>(path: &'a serde_ignored::Path<'a>) -> (Vec<&'a str>, Option<(String, usize)>) {
    use serde_ignored::Path;
    match path {
        Path::Root => (Vec::new(), None),
        Path::Seq { parent, index } => {
            let (names, _) = written(parent);
            let table = names.join(".");
            (names, Some((table, index + 1)))
        }
        Path::Map { parent, key } => {
            let (mut names, nth) = written(parent);
            names.push(key);
            (names, nth)
        }
        Path::Some { parent } | Path::NewtypeStruct { parent } | Path::NewtypeVariant { parent } => written(parent),
    }
}

/// Non-fatal warnings surfaced by `codealong config check` for transcript archiving.
pub fn transcript_archive_warnings(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    let has_boundary = crate::boundary::any(cfg);
    for p in &cfg.projects {
        let Some(arch) = &p.archive else { continue };
        if arch.include_boundary && has_boundary {
            out.push(format!("Project {} sets archive.include_boundary = true: sessions on accounts in a boundary will be archived to target {}.", p.name.trim(), arch.target.trim()));
        }
        if arch.redact == Some(super::RedactMode::Off) || (arch.redact.is_none() && cfg.transcript_archive.redact == super::RedactMode::Off) {
            out.push(format!("Project {} archives to {} with secret redaction turned off.", p.name.trim(), arch.target.trim()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_no_setting_has_is_warned_of_where_it_is() {
        let of = |text: &str| unknown_name_warnings(text).into_iter().map(|w| w.split(" isn't a setting").next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(of("[apearance]\ntheme = \"dark\"\n"), ["apearance"]);
        assert_eq!(of("[appearance]\nthemee = \"dark\"\n"), ["appearance.themee"]);
        // A setting's name in a table that hasn't got it.
        assert_eq!(of("[appearance]\nperf_log = true\n[debug]\nperf_log = true\n"), ["appearance.perf_log"]);
        assert_eq!(of("[[projects]]\nname = \"Northwind\"\n[[projects]]\nname = \"Atlas\"\nrepo = \"github.com/atlas/api\"\n"), ["projects.repo, in [[projects]] number 2,"]);
        // A price's, whose rates and the rest are one table; what's right in it is no name of its.
        let price = "[prices.\"kestrel-2.1\"]\ninput = 3\ncahce_read = 0.3\ncontexts = 1000000\nabove = { tokens = 200000, input = 6, ouput = 9 }\npriority = { inptu = 5 }\n";
        let mut names = of(price);
        names.sort();
        assert_eq!(names, ["prices.\"kestrel-2.1\".above.ouput", "prices.\"kestrel-2.1\".cahce_read", "prices.\"kestrel-2.1\".contexts", "prices.\"kestrel-2.1\".priority.inptu"]);
        // Which model reads a session is its boundary's to say, no plain routing group's.
        assert_eq!(of("[[routing.groups]]\nname = \"pool\"\ndecisions = \"none\"\nmembers = [{ account = \"work\" }]\n"), ["routing.groups.decisions, in [[routing.groups]] number 1,"]);
        // One that doesn't read says why elsewhere.
        assert!(of("[appearance\n").is_empty() && of("scan = 3\nscann = 3\n").is_empty());
    }

    /// What an older config.toml says, which is still read, is no unknown name.
    #[test]
    fn an_old_name_that_is_still_read_is_known() {
        let old = "[router]\nenabled = true\n[jev]\nquick_panel = true\nemblems = true\n[experimental]\nglass = false\n[[reviews.reviewers]]\naccount = \"work\"\n[[routing.groups]]\nname = \"inside\"\nboundary = true\ndecisions = \"jev\"\nmembers = [{ account = \"work\" }]\n";
        assert_eq!(unknown_name_warnings(old), Vec::<String>::new());
    }

    /// Everything the README's annotated config.toml shows is a setting, and names only accounts
    /// and routing groups that it has, so a copy of the whole of it passes `config check`.
    #[test]
    fn every_setting_the_readme_shows_is_known() {
        let readme = std::fs::read_to_string(crate::fixtures::manifest_dir().join("../../../README.md")).unwrap();
        let shown = readme.split("<summary>An annotated <code>config.toml</code></summary>").nth(1).unwrap();
        let toml = shown.split("```toml\n").nth(1).unwrap().split("```").next().unwrap();
        let cfg = crate::config::from_text(toml).unwrap();
        assert_eq!(unknown_name_warnings(toml), Vec::<String>::new());
        assert_eq!((check_boundaries(&cfg), check_projects(&cfg.projects), check_browser(&cfg)), (Ok(()), Ok(()), Ok(())));
        for p in &cfg.projects {
            assert!(p.default.as_deref().is_none_or(|d| cfg.routing.groups.iter().any(|g| g.name == d)), "{}'s default is {:?}", p.name, p.default);
        }
    }

    /// A profile is one boundary's, and one everyone else reaches is none's.
    #[test]
    fn a_chrome_profile_belongs_to_one_boundary() {
        let boundary = |name: &str, account: &str, profiles: &[&str]| crate::config::BoundaryCfg { name: name.into(), accounts: vec![account.into()], chrome_profiles: profiles.iter().map(|p| p.to_string()).collect(), ..Default::default() };
        let mut cfg = Config::default();
        let account = |name: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        cfg.accounts = vec![account("kestrel"), account("atlas")];
        cfg.boundaries = vec![boundary("one", "kestrel", &["Northwind"]), boundary("two", "atlas", &["Atlas"])];
        cfg.browser.chrome_profiles = vec!["Personal".into()];
        assert_eq!((check_boundaries(&cfg), check_browser(&cfg)), (Ok(()), Ok(())));
        cfg.browser.chrome_profiles = vec!["northwind".into()];
        assert!(check_browser(&cfg).unwrap_err().contains("boundary one's"));
        cfg.boundaries[1].chrome_profiles = vec![" northwind ".into()];
        assert!(check_boundaries(&cfg).unwrap_err().contains("in two boundaries, one and two"));
        for (wrong, why) in [("", "empty name"), ("aside:Work", "one of Aside's")] {
            cfg.boundaries[1].chrome_profiles = vec![wrong.into()];
            assert!(check_boundaries(&cfg).unwrap_err().contains(why), "{wrong:?}");
        }
    }
}
