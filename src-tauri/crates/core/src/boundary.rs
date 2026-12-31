//! Boundaries (`[[boundaries]]`): disjoint sets of accounts whose sessions keep what they say
//! among themselves, and where their words may leave to (decision model, emblem drawing).
//!
//! Often used by a team that lets agents on personal subscriptions work on code while keeping
//! production or customer data for accounts under a commercial agreement (a Claude Team or
//! Enterprise seat, a ChatGPT Business workspace), with `require_commercial = true` (the default):
//! the repository's own guard hook asks `codealong account check --boundary <name>` (or `--group
//! <name>`) whether the session running a command is in the boundary, and Codealong keeps what
//! those sessions say from reaching sessions outside it. Turning `require_commercial = false`
//! lets non-commercial accounts or harnesses whose plans Codealong can't verify form a boundary
//! too (for isolating personal health/finances or separating clients).
//!
//! - Who's in it: the accounts it lists (disjoint across boundaries: each account belongs to at
//!   most one). When `require_commercial` is true, each member counts as inside only while its
//!   provider confirms a commercial plan (`SignIn::qualifies`); a member whose sign-in doesn't
//!   qualify is outside (it can't read the boundary's sessions and `account check` says no), while
//!   its own sessions stay kept by the boundary.
//! - What's kept in: a session's text (its prompts, replies, tool calls, excerpts, what a search
//!   found in it, Jev's notes on it, suggested replies), from a session on an account outside the
//!   boundary and from an orchestrator that runs outside it. They get its metadata: title, status,
//!   worktree, branch, PR and todos (`veil`). What a member's bot drafted for you to post is its
//!   words too, on the PR it's about (`veil_drafts`). A member's message to a session outside isn't sent
//!   (send.rs `leaves_boundary`) but held for you to let out, and an outside session that asks to
//!   read one of them is asked of you, and reads that one once you allow it (letout.rs). The
//!   windows show everything: they're the person's, another of your Macs' too when they open a
//!   conversation (actions.rs `BY_WINDOW`), though the board that Mac is sent has only the metadata.
//! - Which decision model may read its sessions (`decisions`, decisions.rs): the one it names
//!   from `[[decisions.models]]`, or `none`. An absent `decisions` is Jev, whatever `[decisions]
//!   default` says, so a change of the default never sends a boundary's sessions to another
//!   provider; and a fallback never takes them to a model the boundary didn't name.
//! - Which account draws emblems for its sessions (`emblems`): unset picks `[emblems] account`
//!   when it's a qualifying member of the boundary else the first enabled qualifying drawing
//!   account inside the boundary; an account name pins that member; `"emoji"` picks emoji via the
//!   boundary's decision model; `"none"` disables automatic emblems inside the boundary.
//! - Whether an alert on your phone may link to one of its sessions (`session_link`), which gives
//!   the paging service that session's key: off unless it says so (`may_link`).
//! - Which of Chrome's profiles are its own (`chrome_profiles`): through `codealong browser mcp`,
//!   its sessions reach those alone, or every one no other boundary has with
//!   `other_chrome_profiles`, and no session outside it does (`chrome_rule`, which
//!   devtools/gate.rs holds a connection to).
//!
//! It holds Codealong's own ways between sessions, not the operating system's: an agent that can
//! read another account's folder on disk reads its transcripts there. A guard hook that stops an
//! outside agent from reading the members' folders closes that.

use crate::config::{AccountCfg, BoundaryCfg, Config, EmblemKind, PrivacyLevel, RoutingGroupCfg};
use crate::model::{PrItem, Session};

/// What a session outside a boundary is told when it asks for what one of its sessions said.
pub const REFUSED: &str = "That session is in a boundary the session asking isn't in (or whose sign-in doesn't qualify), so what it said stays there: its title, status, worktree, PR and todos are there to see (`codealong sessions`).";

/// The account a session's key names (`<harness>:<account>:<id>`), for a session the board
/// doesn't list yet.
pub fn account_of_key(key: &str) -> Option<&str> {
    let mut parts = key.splitn(3, ':');
    let (_, account, _) = (parts.next()?, parts.next()?, parts.next()?);
    Some(account).filter(|a| !a.is_empty())
}

/// Whether `cfg` configures any boundaries.
pub fn any(cfg: &Config) -> bool {
    !cfg.boundaries.is_empty()
}

/// The boundary named `name`, trimmed.
pub fn named<'a>(cfg: &'a Config, name: &str) -> Option<&'a BoundaryCfg> {
    let want = name.trim();
    cfg.boundaries.iter().find(|b| b.name.trim() == want)
}

/// Whether `b` lists `account`.
pub fn lists(b: &BoundaryCfg, account: &str) -> bool {
    let account = account.trim();
    b.accounts.iter().any(|a| a.trim() == account)
}

/// The boundary that keeps `account`'s sessions: boundaries are disjoint, so an account belongs
/// to at most one. If a hand-edited config lists `account` in several, a `require_commercial`
/// boundary wins so checks fail closed.
pub fn group_of<'a>(cfg: &'a Config, account: &str) -> Option<&'a BoundaryCfg> {
    let mut matches = cfg.boundaries.iter().filter(|b| lists(b, account));
    let first = matches.next()?;
    if first.require_commercial {
        return Some(first);
    }
    Some(matches.find(|b| b.require_commercial).unwrap_or(first))
}

/// Effective privacy check level for `account`: its boundary's `privacy` override if set,
/// else the global `[privacy] level`.
pub fn privacy_of(cfg: &Config, account: &str) -> PrivacyLevel {
    group_of(cfg, account).and_then(|b| b.privacy).unwrap_or(cfg.privacy.level)
}

/// Name of the boundary overriding `account`'s privacy level, if any.
pub fn privacy_from(cfg: &Config, account: &str) -> Option<String> {
    group_of(cfg, account).filter(|b| b.privacy.is_some()).map(|b| b.name.trim().to_string())
}

/// The single boundary every member of routing group `g` belongs to, if `g` lists at least one
/// member and all of them are inside the same boundary (with no member straddling another).
pub fn of_group<'a>(cfg: &'a Config, g: &RoutingGroupCfg) -> Option<&'a BoundaryCfg> {
    let first = group_of(cfg, g.members.first()?.account.trim())?;
    g.members
        .iter()
        .all(|m| {
            let a = m.account.trim();
            lists(first, a) && cfg.boundaries.iter().filter(|b| lists(b, a)).count() == 1
        })
        .then_some(first)
}

/// Whether a member of boundary `b` qualifies to be inside it now: always when
/// `!b.require_commercial`, else only while its provider confirms a commercial plan.
pub fn qualifies(b: &BoundaryCfg, commercial_verified: bool) -> bool {
    !b.require_commercial || commercial_verified
}

/// Whether `account` qualifies for every boundary it belongs to; always true outside any boundary.
pub fn account_qualifies(cfg: &Config, account: &str, commercial_verified: bool) -> bool {
    cfg.boundaries.iter().filter(|b| lists(b, account)).all(|b| qualifies(b, commercial_verified))
}

/// Whether `account` is currently inside boundary `b`.
pub fn in_boundary(b: &BoundaryCfg, account: &str, commercial_verified: bool) -> bool {
    lists(b, account) && qualifies(b, commercial_verified)
}

/// The name of the boundary `account` currently qualifies for, if any.
pub fn boundary_of(cfg: &Config, account: &str, commercial_verified: bool) -> Option<String> {
    group_of(cfg, account).filter(|b| qualifies(b, commercial_verified)).map(|b| b.name.trim().to_string())
}

/// Whether an account is in routing group `g`: one of its members (or for a group with none
/// listed, any enabled account), and if the account belongs to a boundary, qualifying for it.
pub fn in_group(cfg: &Config, g: &RoutingGroupCfg, account: &str, commercial_verified: bool) -> bool {
    let member = if g.members.is_empty() {
        cfg.accounts.iter().any(|a| a.name == account && !a.disabled)
    } else {
        g.members.iter().any(|m| m.account.trim() == account)
    };
    member && account_qualifies(cfg, account, commercial_verified)
}

/// The names of the routing groups `account` is in, in config order, respecting boundary
/// qualification for members of a boundary.
pub fn groups_of(cfg: &Config, account: &str, commercial_verified: bool) -> Vec<String> {
    cfg.routing.groups.iter().filter(|g| in_group(cfg, g, account, commercial_verified)).map(|g| g.name.trim().to_string()).collect()
}

/// Who asks for a session's text: the account of the session that asked, and whether its
/// sign-in qualifies on a commercial plan. None is a person (a terminal no session runs, the
/// windows).
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub account: String,
    pub qualifies: bool,
}

/// Whether `reader` may have what a session on `account` says: every boundary listing `account`
/// must include `reader` and qualify it.
pub fn may_read(cfg: &Config, reader: Option<&Reader>, account: &str) -> bool {
    let Some(r) = reader else { return true };
    cfg.boundaries.iter().filter(|b| lists(b, account)).all(|b| lists(b, &r.account) && qualifies(b, r.qualifies))
}

/// Whether a session on `from` may send to one on `to` without the person: text from inside a
/// boundary may go only to a qualifying member of every boundary keeping `from`.
pub fn may_send(cfg: &Config, from: &str, to: &str, to_qualifies: bool) -> bool {
    cfg.boundaries.iter().filter(|b| lists(b, from)).all(|b| lists(b, to) && qualifies(b, to_qualifies))
}

/// Whether `account` belongs to no boundary, or every boundary listing `account` names `project`
/// in `share_teams`, allowing its sessions, dashboard sections, PR questions and shared bot memory
/// to be shared with that project's team.
pub fn allows_team(cfg: &Config, account: &str, project: &str) -> bool {
    let project = project.trim();
    cfg.boundaries
        .iter()
        .filter(|b| lists(b, account))
        .all(|b| !project.is_empty() && b.share_teams.iter().any(|p| p.trim() == project))
}

/// Whether every configured boundary allows sharing with `project`'s team (trivially true when no
/// boundaries are configured). Used when a writer's account can't be determined.
pub fn all_allow_team(cfg: &Config, project: &str) -> bool {
    let project = project.trim();
    cfg.boundaries
        .iter()
        .all(|b| !project.is_empty() && b.share_teams.iter().any(|p| p.trim() == project))
}

/// Whether a session on `to` is on the same side of the boundaries as one on `from`: in the
/// boundary `from` is listed in and qualifying (`may_send`), or, `from` being in none, in none
/// either. A bot's next session keeps to its last one's side while an account there has room
/// (start.rs `pick_except`), so it seldom has to ask you to cross (bots/cross.rs).
pub fn same_side(cfg: &Config, from: &str, to: &str, to_qualifies: bool) -> bool {
    match group_of(cfg, from) {
        Some(_) => may_send(cfg, from, to, to_qualifies),
        None => group_of(cfg, to).is_none(),
    }
}

/// What `config check` says of commercial boundaries' members, given how each one's sign-in
/// stands: a member whose sign-in doesn't qualify is outside its boundary until it does.
pub fn warnings(cfg: &Config, sign_in: impl Fn(&AccountCfg) -> codealong_model::signin::SignIn) -> Vec<String> {
    let mut out = Vec::new();
    for b in cfg.boundaries.iter().filter(|b| b.require_commercial) {
        for name in &b.accounts {
            let Some(a) = cfg.accounts.iter().find(|a| a.name == name.trim()) else { continue };
            let s = sign_in(a);
            let (name, group) = (&a.name, b.name.trim());
            let plan = s.plan.as_deref().map_or("a plan Codealong can't read".to_string(), |p| format!("a {p} plan"));
            if a.disabled {
                out.push(format!("{name} is in boundary {group} but turned off."));
            } else if !s.commercial {
                out.push(format!("{name} is in boundary {group} but signed in on {plan}, which isn't under its provider's commercial terms: it's outside the boundary until it is."));
            } else if !s.verified {
                out.push(format!("{name} is in boundary {group}, and its files say {plan}, but its provider didn't confirm it ({}): it's outside the boundary until it does.", s.note.as_deref().unwrap_or("not asked").trim_end_matches('.')));
            }
        }
    }
    out
}

/// Whether an account, routing group, or boundary name keeps every session it may start inside
/// `inside`: a start on it can't land on an account outside.
pub fn stays_inside(cfg: &Config, inside: &BoundaryCfg, account_or_group: &str) -> bool {
    let on = account_or_group.trim();
    if let Some(g) = cfg.routing.groups.iter().find(|g| g.name.trim() == on) {
        return !g.members.is_empty() && g.members.iter().all(|m| lists(inside, m.account.trim()));
    }
    if let Some(b) = named(cfg, on) {
        return !b.accounts.is_empty() && b.accounts.iter().all(|a| lists(inside, a.trim()));
    }
    lists(inside, on)
}

/// The accounts a start on `account_or_group` may land on, or `None` for Auto (empty), which
/// carries no boundary of its own.
pub fn target_members<'a>(cfg: &'a Config, account_or_group: &'a str) -> Option<Vec<&'a str>> {
    let on = account_or_group.trim();
    if on.is_empty() {
        return None;
    }
    if let Some(g) = cfg.routing.groups.iter().find(|g| g.name.trim() == on) {
        return Some(if g.members.is_empty() {
            cfg.accounts.iter().filter(|a| !a.disabled).map(|a| a.name.as_str()).collect()
        } else {
            g.members.iter().map(|m| m.account.trim()).collect()
        });
    }
    if let Some(b) = named(cfg, on) {
        return Some(b.accounts.iter().map(|a| a.trim()).collect());
    }
    Some(vec![on])
}

/// Whether `reader` (an account: the one that draws, say) may read what's written for starts on
/// `account_or_group` (a bot's standing prompt), as each account a start may land on would have
/// it: the boundary of each keeps `reader` inside it and qualifying. A group of every account may
/// land on any; Auto (empty) is what any start may be given already, no boundary's.
pub fn reads_for(cfg: &Config, account_or_group: &str, reader: &str, reader_qualifies: bool) -> bool {
    let Some(members) = target_members(cfg, account_or_group) else { return true };
    members
        .iter()
        .flat_map(|m| cfg.boundaries.iter().filter(move |b| lists(b, m)))
        .all(|b| lists(b, reader) && qualifies(b, reader_qualifies))
}

/// Whether a session started on `account_or_group` (an orchestrator's, a schedule's) may read
/// what a session on `account` says, wherever among the group's members it lands: each must be in
/// the boundary and qualify. Auto (empty) and a group of every account may land outside.
pub fn start_may_read(cfg: &Config, account_or_group: &str, account: &str, commercial_verified: impl Fn(&str) -> bool) -> bool {
    let bs: Vec<&BoundaryCfg> = cfg.boundaries.iter().filter(|b| lists(b, account)).collect();
    if bs.is_empty() {
        return true;
    }
    let on = account_or_group.trim();
    let members: Vec<&str> = if let Some(g) = cfg.routing.groups.iter().find(|x| x.name.trim() == on) {
        if g.members.is_empty() {
            return false;
        }
        g.members.iter().map(|m| m.account.trim()).collect()
    } else if let Some(b2) = named(cfg, on) {
        b2.accounts.iter().map(|a| a.trim()).collect()
    } else if on.is_empty() {
        return false;
    } else {
        vec![on]
    };
    !members.is_empty() && members.iter().all(|m| bs.iter().all(|b| lists(b, m) && qualifies(b, commercial_verified(m))))
}

/// The decision model the boundary of `account` lets read its sessions' text: its `decisions` (a
/// model's name, or `none`), Jev's `jev` when it names none. If a hand-edited config lists
/// `account` in multiple boundaries whose decision models disagree, returns `Some("none")` so no
/// model reads it. None for an account in no boundary, whose sessions go by their project
/// (decisions.rs `for_session`).
pub fn decisions<'a>(cfg: &'a Config, account: &str) -> Option<&'a str> {
    let mut models = cfg
        .boundaries
        .iter()
        .filter(|b| lists(b, account))
        .map(|b| b.decisions.as_deref().map(str::trim).filter(|d| !d.is_empty()).unwrap_or("jev"));
    let first = models.next()?;
    Some(if models.all(|m| m == first) { first } else { "none" })
}

/// Whether a page or a notification may link to a session on `account`, and so give the paging
/// service its key: every boundary that lists it says so (`session_link`). An account in none may.
pub fn may_link(cfg: &Config, account: &str) -> bool {
    cfg.boundaries.iter().filter(|b| lists(b, account)).all(|b| b.session_link)
}

/// Which of Chrome's profiles a session may reach through `codealong browser mcp`, by the names
/// config.toml has for them (`chrome_rule`).
#[derive(Clone, Debug, PartialEq)]
pub enum ChromeRule<'a> {
    /// Nothing names a profile: all of them.
    Any,
    /// These alone, which are boundary `of`'s, or `[browser] chrome_profiles`' with none.
    Only { names: &'a [String], of: Option<&'a BoundaryCfg> },
    /// These, which are boundary `of`'s, and every one no other boundary has.
    OwnAndRest { names: &'a [String], of: &'a BoundaryCfg },
    /// All but the ones boundaries have.
    Rest,
}

/// Whether config.toml says anything of which profiles sessions reach: with nothing, `chrome_rule`
/// is `Any` whoever asks.
pub fn chrome_ruled(cfg: &Config) -> bool {
    !cfg.browser.chrome_profiles.is_empty() || cfg.boundaries.iter().any(|b| !b.chrome_profiles.is_empty())
}

/// The profiles `reader` may reach: its boundary's own, where it has some and `reader` qualifies
/// for it, with the rest where it says so (`other_chrome_profiles`); else `[browser] chrome_profiles`; else every one no boundary has. One nobody could be
/// found for (`None`) is a session outside every boundary, unlike in `may_read`: an agent asks.
pub fn chrome_rule<'a>(cfg: &'a Config, reader: Option<&Reader>) -> ChromeRule<'a> {
    if !chrome_ruled(cfg) {
        return ChromeRule::Any;
    }
    let own = reader.and_then(|r| group_of(cfg, &r.account).filter(|b| in_boundary(b, &r.account, r.qualifies)));
    match own.filter(|b| b.other_chrome_profiles || !b.chrome_profiles.is_empty()) {
        Some(b) if b.other_chrome_profiles => ChromeRule::OwnAndRest { names: &b.chrome_profiles, of: b },
        Some(b) => ChromeRule::Only { names: &b.chrome_profiles, of: Some(b) },
        None if !cfg.browser.chrome_profiles.is_empty() => ChromeRule::Only { names: &cfg.browser.chrome_profiles, of: None },
        None => ChromeRule::Rest,
    }
}

/// The profiles boundaries have, each with the name of the boundary that has it, but for `but`'s,
/// one of `cfg`'s: told by which it is, as a config edited by hand can have two of one name.
pub fn chrome_kept<'a>(cfg: &'a Config, but: Option<&BoundaryCfg>) -> Vec<(&'a str, &'a str)> {
    let others = cfg.boundaries.iter().filter(|b| !but.is_some_and(|but| std::ptr::eq(*b, but)));
    others.flat_map(|b| b.chrome_profiles.iter().map(|p| (p.trim(), b.name.trim()))).collect()
}

/// A boundary presented as an ad-hoc `Usage` routing group when started directly by boundary name.
pub fn as_group(cfg: &Config, name: &str) -> Option<crate::config::RoutingGroupCfg> {
    let b = named(cfg, name)?;
    Some(crate::config::RoutingGroupCfg {
        name: b.name.trim().to_string(),
        strategy: crate::config::RoutingStrategy::Usage,
        members: b.accounts.iter().map(|a| crate::config::GroupMemberCfg { account: a.trim().to_string(), ..Default::default() }).collect(),
    })
}

/// The emblem kind a session on `account` uses: global `[emblems] kind` is the master switch;
/// inside a boundary `emblems = "none"` turns automatic emblems off, `"emoji"` picks emoji via the
/// boundary's decision model, and a named drawing account draws with that account.
pub fn effective_emblem_kind(cfg: &Config, account: &str) -> EmblemKind {
    if cfg.emblems.kind == EmblemKind::Off {
        return EmblemKind::Off;
    }
    let mut kinds = cfg.boundaries.iter().filter(|b| lists(b, account)).map(|b| {
        match b.emblems.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some("none") => EmblemKind::Off,
            Some("emoji") => EmblemKind::Emoji,
            Some(_) => EmblemKind::Drawn,
            None => cfg.emblems.kind,
        }
    });
    let Some(mut out) = kinds.next() else { return cfg.emblems.kind };
    for k in kinds {
        if k == EmblemKind::Off || out == EmblemKind::Off {
            return EmblemKind::Off;
        }
        if k == EmblemKind::Emoji {
            out = EmblemKind::Emoji;
        }
    }
    out
}

/// `effective_emblem_kind` for a start target (`account`, routing group, boundary, or Auto):
/// if any account it may land on is in a boundary with `emblems = "none"`, returns `Off`; else if
/// any uses `Emoji`, returns `Emoji`; else if all use `Drawn`, returns `Drawn`.
pub fn effective_emblem_kind_for_target(cfg: &Config, account_or_group: &str) -> EmblemKind {
    if cfg.emblems.kind == EmblemKind::Off {
        return EmblemKind::Off;
    }
    let Some(members) = target_members(cfg, account_or_group) else { return cfg.emblems.kind };
    let mut kinds = members.into_iter().map(|m| effective_emblem_kind(cfg, m));
    let Some(mut out) = kinds.next() else { return cfg.emblems.kind };
    for k in kinds {
        if k == EmblemKind::Off || out == EmblemKind::Off {
            return EmblemKind::Off;
        }
        if k == EmblemKind::Emoji {
            out = EmblemKind::Emoji;
        }
    }
    out
}

/// The account that draws emblems, bot faces, or icons for `account_or_group` (a session's
/// account, a bot's/schedule's target account or routing group, or Auto):
/// - Outside any boundary: the global drawing account (`drawing_account_with`).
/// - Touching one boundary `b`: if `b.emblems` names an account, uses that account (while enabled,
///   drawable, and qualifying); otherwise uses `[emblems] account` if it's a qualifying member of
///   `b`, else the first enabled qualifying drawing account in `b.accounts`.
/// - Touching multiple distinct boundaries: `None` (no single account belongs to two boundaries).
/// Automatic emblem drawing checks `effective_emblem_kind` first (`"none"`/`"emoji"` skip auto
/// drawing while manual bot faces / `session emblem --draw` still draw inside the boundary).
pub fn drawing_account_for_target_with<'a>(
    cfg: &'a Config,
    account_or_group: &str,
    can_draw: impl Fn(&AccountCfg) -> bool,
    commercial_verified: impl Fn(&AccountCfg) -> bool,
) -> Option<&'a AccountCfg> {
    let global = || crate::config::drawing_account_with(cfg, &can_draw);
    let Some(members) = target_members(cfg, account_or_group) else { return global() };
    let mut touched: Vec<&BoundaryCfg> = Vec::new();
    for m in members {
        for b in cfg.boundaries.iter().filter(|b| lists(b, m)) {
            if !touched.iter().any(|x| x.name.trim() == b.name.trim()) {
                touched.push(b);
            }
        }
    }
    match touched.as_slice() {
        [] => global(),
        [b] => drawing_account_in_boundary(cfg, b, can_draw, commercial_verified),
        _ => None,
    }
}

/// Resolves the drawing account for a session key (`Some(key)`) or a person (`None`), returning a
/// user-facing error when none is allowed.
pub fn drawing_account_for_session_with<'a>(
    cfg: &'a Config,
    key: Option<&str>,
    can_draw: impl Fn(&AccountCfg) -> bool,
    commercial_verified: impl Fn(&AccountCfg) -> bool,
) -> Result<&'a AccountCfg, String> {
    match key {
        Some(k) => {
            let on = account_of_key(k).ok_or("Couldn't identify the account asking for a drawing.")?;
            drawing_account_for_target_with(cfg, on, can_draw, commercial_verified).ok_or_else(|| match group_of(cfg, on) {
                Some(b) => format!("No qualifying drawing account is allowed in the boundary {} for this session.", b.name.trim()),
                None => "No account can draw. Add one in Settings › Accounts.".into(),
            })
        }
        None => crate::config::drawing_account_with(cfg, can_draw).ok_or_else(|| "No account can draw. Add one in Settings › Accounts.".into()),
    }
}

fn drawing_account_in_boundary<'a>(
    cfg: &'a Config,
    b: &BoundaryCfg,
    can_draw: impl Fn(&AccountCfg) -> bool,
    commercial_verified: impl Fn(&AccountCfg) -> bool,
) -> Option<&'a AccountCfg> {
    let ok = |a: &AccountCfg| !a.disabled && lists(b, &a.name) && can_draw(a) && (!b.require_commercial || commercial_verified(a));
    match b.emblems.as_deref().map(str::trim) {
        Some(named) if !named.is_empty() && named != "none" && named != "emoji" => cfg.accounts.iter().find(|a| a.name == named && ok(a)),
        _ => {
            let global = crate::config::drawing_account_with(cfg, &can_draw);
            if let Some(a) = global.filter(|a| ok(a)) {
                return Some(a);
            }
            let tried = global.map(|a| a.name.as_str());
            b.accounts
                .iter()
                .filter(|name| Some(name.trim()) != tried)
                .filter_map(|name| cfg.accounts.iter().find(|a| a.name == name.trim()))
                .find(|a| ok(a))
        }
    }
}

/// A session as a reader outside its boundary has it: its metadata, none of what was said. The
/// headline is its title, as a headline's words come from what it said.
pub fn veil(s: &mut Session) {
    s.reply_tail = None;
    s.first_prompt = None;
    s.last_prompt = None;
    s.reply_head = None;
    s.excerpt = None;
    s.detail = None;
    s.headline = s.title.clone();
    s.background = s.background.as_ref().map(|_| String::new());
    if let Some(r) = s.running.as_mut() {
        r.command.clear();
    }
    s.agents = s.agents.iter().map(|_| String::new()).collect();
    s.tasks.clear();
    s.chrome = None;
    s.browser_tabs.clear();
    s.artifacts.clear();
    s.queued.clear();
    s.returned_queued.clear();
    s.suggestions = None;
    s.side_answer = None;
    if let Some(i) = s.insight.as_mut() {
        i.note = None;
        i.background = None;
    }
    for r in [&mut s.raised, &mut s.paged, &mut s.urgent, &mut s.loud].into_iter().flatten() {
        r.note = None;
    }
    if let Some(a) = s.agent_seen.as_mut() {
        a.note = None;
    }
    if let Some(e) = s.api_error.as_mut() {
        e.said.clear();
    }
    if let Some(so) = s.signed_out.as_mut() {
        so.said.clear();
    }
    if let Some(b) = s.blocked.as_mut() {
        b.said.clear();
    }
}

/// Veils, on a board a reader reads, every session it may not read, and says which.
pub fn veil_lanes(cfg: &Config, reader: Option<&Reader>, lanes: &mut [crate::model::Lane]) -> Vec<String> {
    veil_sessions(cfg, reader, lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()))
}

pub fn veil_sessions<'a>(cfg: &Config, reader: Option<&Reader>, sessions: impl Iterator<Item = &'a mut crate::model::Session>) -> Vec<String> {
    let mut keys = Vec::new();
    if !any(cfg) {
        return keys;
    }
    for s in sessions {
        if !may_read(cfg, reader, &s.account) {
            veil(s);
            keys.push(s.key.clone());
        }
    }
    keys
}

/// Cuts, from the PRs on a board a reader reads, the replies a bot drafted for you and its notes to
/// you (`TeamAsk::draft`), and the answers a PR's reviewer suggests to you (`PrAsked::questions`),
/// where it may not read the session that wrote them: they're that session's words until you post
/// one. It goes by the account the session's key names, as they outlast their session, and what
/// nothing says the writer of is cut.
pub fn veil_drafts(cfg: &Config, reader: Option<&Reader>, prs: &mut [PrItem]) {
    if reader.is_none() || !any(cfg) {
        return;
    }
    let reads = |session: Option<&str>| session.and_then(account_of_key).is_some_and(|a| may_read(cfg, reader, a));
    for p in prs.iter_mut() {
        for d in p.team_asks.iter_mut().filter_map(|a| a.draft.as_mut()) {
            if !reads(d.session.as_deref()) {
                (d.text, d.note) = (None, None);
            }
        }
        if let Some(a) = p.asked.as_mut().filter(|a| !reads(a.session.as_deref())) {
            a.questions.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EmblemKind, GroupMemberCfg};

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn cfg() -> Config {
        let mut cfg = Config::default();
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        cfg.accounts = vec![account("claude", "claude"), account("claude-work", "claude"), account("codex", "codex"), account("codex-work", "codex")];
        cfg.boundaries = vec![BoundaryCfg {
            name: "authorized".into(),
            accounts: vec!["claude-work".into(), "codex-work".into()],
            require_commercial: true,
            decisions: Some("none".into()),
            emblems: None,
            ..BoundaryCfg::default()
        }];
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "authorized".into(), members: vec![member("claude-work"), member("codex-work")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "reviewers".into(), members: vec![member("claude"), member("claude-work")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "work-only".into(), members: vec![member("codex-work")], ..RoutingGroupCfg::default() },
        ];
        cfg
    }

    fn reader(account: &str, qualifies: bool) -> Reader {
        Reader { account: account.into(), qualifies }
    }

    #[test]
    fn what_a_start_on_a_group_is_given_is_read_inside_its_boundary() {
        let mut c = cfg();
        for on in ["authorized", "work-only", "codex-work"] {
            assert!(!reads_for(&c, on, "codex", true), "{on}: an account outside");
            assert!(reads_for(&c, on, "codex-work", true), "{on}: a member");
            assert!(!reads_for(&c, on, "codex-work", false), "{on}: a member whose sign-in doesn't qualify");
        }
        assert!(!reads_for(&c, "reviewers", "codex", true));
        assert!(reads_for(&c, "reviewers", "claude-work", true));
        assert!(reads_for(&c, "claude", "codex", false));
        assert!(reads_for(&c, "", "codex", false));
        c.routing.groups.push(RoutingGroupCfg { name: "any".into(), ..RoutingGroupCfg::default() });
        assert!(!reads_for(&c, "any", "codex", true));
    }

    #[test]
    fn a_members_text_stays_with_qualifying_members() {
        let cfg = cfg();
        assert!(may_read(&cfg, Some(&reader("codex-work", true)), "claude-work"));
        assert!(!may_read(&cfg, Some(&reader("claude", true)), "claude-work"), "a personal account outside");
        assert!(!may_read(&cfg, Some(&reader("codex-work", false)), "claude-work"), "a member whose sign-in doesn't qualify");
        assert!(may_read(&cfg, None, "claude-work"), "the person");
        assert!(may_read(&cfg, Some(&reader("claude", false)), "claude"), "outside any boundary, anyone reads");
    }

    #[test]
    fn non_commercial_boundary_isolates_without_requiring_commercial_plan() {
        let mut c = cfg();
        c.boundaries.push(BoundaryCfg {
            name: "personal".into(),
            accounts: vec!["claude".into(), "codex".into()],
            require_commercial: false,
            decisions: Some("jev".into()),
            emblems: None,
            ..BoundaryCfg::default()
        });
        // Members of `personal` read/send each other even when commercial_verified is false.
        assert!(may_read(&c, Some(&reader("codex", false)), "claude"));
        assert!(may_send(&c, "claude", "codex", false));
        assert!(in_boundary(&c.boundaries[1], "claude", false));
        // But `authorized` cannot read `personal` and `personal` cannot read `authorized`.
        assert!(!may_read(&c, Some(&reader("claude-work", true)), "claude"));
        assert!(!may_read(&c, Some(&reader("claude", true)), "claude-work"));
        assert!(!same_side(&c, "claude", "claude-work", true));
        // Warnings skip non-commercial boundaries.
        let non_comm = |a: &AccountCfg| codealong_model::signin::SignIn { account: a.name.clone(), plan: Some("max".into()), commercial: false, verified: true, ..Default::default() };
        let w = warnings(&c, non_comm);
        assert!(w.iter().all(|line| !line.contains("personal")), "{w:?}");
        assert_eq!(w.len(), 2, "only authorized's two members warn: {w:?}");
    }

    #[test]
    fn a_boundary_member_is_in_only_while_it_qualifies() {
        let cfg = cfg();
        let b = &cfg.boundaries[0];
        assert!(in_boundary(b, "claude-work", true));
        assert!(!in_boundary(b, "claude-work", false));
        assert_eq!(groups_of(&cfg, "claude-work", true), ["authorized", "reviewers"]);
        assert_eq!(groups_of(&cfg, "claude-work", false), Vec::<String>::new(), "a commercial boundary member must qualify for every group");
        assert_eq!(boundary_of(&cfg, "claude-work", true).as_deref(), Some("authorized"));
        assert_eq!(boundary_of(&cfg, "claude-work", false), None);
    }

    #[test]
    fn sending_out_of_a_boundary_is_held_and_in_isnt() {
        let cfg = cfg();
        assert!(!may_send(&cfg, "claude-work", "claude", true));
        assert!(may_send(&cfg, "claude", "claude-work", true), "into a boundary");
        assert!(may_send(&cfg, "claude-work", "codex-work", true));
        assert!(!may_send(&cfg, "claude-work", "codex-work", false), "to a member that doesn't qualify");
    }

    #[test]
    fn the_same_side_of_a_boundary() {
        let mut cfg = Config::default();
        cfg.boundaries = vec![BoundaryCfg { name: "northwind".into(), accounts: vec!["kestrel-team".into(), "atlas-team".into()], ..BoundaryCfg::default() }];
        assert!(same_side(&cfg, "kestrel-team", "atlas-team", true));
        assert!(!same_side(&cfg, "kestrel-team", "atlas-team", false), "a member that doesn't qualify");
        assert!(!same_side(&cfg, "kestrel-team", "kestrel", true), "out of the boundary");
        assert!(same_side(&cfg, "kestrel", "atlas", false), "outside every boundary");
        assert!(!same_side(&cfg, "kestrel", "kestrel-team", true), "into a boundary");
    }

    #[test]
    fn routing_group_inside_a_boundary_is_recognized_by_of_group() {
        let cfg = cfg();
        assert_eq!(of_group(&cfg, &cfg.routing.groups[0]).map(|b| b.name.as_str()), Some("authorized"));
        assert_eq!(of_group(&cfg, &cfg.routing.groups[2]).map(|b| b.name.as_str()), Some("authorized"));
        assert_eq!(of_group(&cfg, &cfg.routing.groups[1]), None, "mixed group");
    }

    #[test]
    fn drawing_account_picks_inside_boundary_when_global_is_outside() {
        let mut c = cfg();
        c.emblems.kind = EmblemKind::Drawn;
        let can_draw = |a: &AccountCfg| a.harness == "codex";
        let verified = |a: &AccountCfg| a.name != "unverified";
        // Non-boundary session uses global drawer (`codex`, listed before `codex-work`).
        assert_eq!(drawing_account_for_target_with(&c, "claude", can_draw, verified).map(|a| a.name.as_str()), Some("codex"));
        // Boundary session automatically picks `codex-work` inside `authorized`!
        assert_eq!(drawing_account_for_target_with(&c, "claude-work", can_draw, verified).map(|a| a.name.as_str()), Some("codex-work"));
        assert_eq!(drawing_account_for_target_with(&c, "work-only", can_draw, verified).map(|a| a.name.as_str()), Some("codex-work"));
        // If `codex-work` doesn't qualify on commercial plan, nothing draws for `authorized`.
        assert_eq!(drawing_account_for_target_with(&c, "claude-work", can_draw, |_| false), None);
        // `emblems = "emoji"` overrides automatic emblems to emoji, while manual drawing still picks the boundary's drawer.
        c.boundaries[0].emblems = Some("emoji".into());
        assert_eq!(effective_emblem_kind(&c, "claude-work"), EmblemKind::Emoji);
        assert_eq!(drawing_account_for_target_with(&c, "claude-work", can_draw, verified).map(|a| a.name.as_str()), Some("codex-work"));
        // `emblems = "none"` turns automatic emblems off inside the boundary.
        c.boundaries[0].emblems = Some("none".into());
        assert_eq!(effective_emblem_kind(&c, "claude-work"), EmblemKind::Off);
        // Explicit drawer name inside the boundary draws even when global emblems are emoji.
        c.emblems.kind = EmblemKind::Emoji;
        c.boundaries[0].emblems = Some("codex-work".into());
        assert_eq!(effective_emblem_kind(&c, "claude-work"), EmblemKind::Drawn);
        assert_eq!(effective_emblem_kind(&c, "claude"), EmblemKind::Emoji);
        assert_eq!(drawing_account_for_target_with(&c, "claude-work", can_draw, verified).map(|a| a.name.as_str()), Some("codex-work"));
        // Global `off` remains master switch.
        c.emblems.kind = EmblemKind::Off;
        c.boundaries[0].emblems = Some("codex-work".into());
        assert_eq!(effective_emblem_kind(&c, "claude-work"), EmblemKind::Off);
    }

    #[test]
    fn drawing_account_checks_each_candidate_at_most_once_and_skips_non_commercial() {
        let mut c = cfg();
        c.emblems.kind = EmblemKind::Drawn;
        c.emblems.account = "codex-work".into();
        let can_draw = |a: &AccountCfg| a.harness == "codex";
        let asks = std::cell::Cell::new(0);
        // Global drawer is inside the boundary and fails commercial verification: do not ask twice.
        assert_eq!(
            drawing_account_for_target_with(&c, "claude-work", can_draw, |_| {
                asks.set(asks.get() + 1);
                false
            }),
            None
        );
        assert_eq!(asks.get(), 1);
        // Non-commercial boundary never asks commercial_verified at all.
        c.boundaries[0].require_commercial = false;
        asks.set(0);
        assert_eq!(
            drawing_account_for_target_with(&c, "claude-work", can_draw, |_| {
                asks.set(asks.get() + 1);
                false
            })
            .map(|a| a.name.as_str()),
            Some("codex-work")
        );
        assert_eq!(asks.get(), 0);
    }

    #[test]
    fn a_start_stays_inside_only_on_members_or_a_group_of_them() {
        let cfg = cfg();
        let b = &cfg.boundaries[0];
        assert!(stays_inside(&cfg, b, "authorized") && stays_inside(&cfg, b, "work-only") && stays_inside(&cfg, b, "codex-work"));
        assert!(!stays_inside(&cfg, b, "reviewers") && !stays_inside(&cfg, b, "claude"));
    }

    #[test]
    fn an_orchestrator_reads_a_boundarys_sessions_only_where_it_cant_land_outside() {
        let cfg = cfg();
        let yes = |_: &str| true;
        assert!(start_may_read(&cfg, "authorized", "claude-work", yes));
        assert!(start_may_read(&cfg, "codex-work", "claude-work", yes));
        assert!(!start_may_read(&cfg, "reviewers", "claude-work", yes), "it may land on claude");
        assert!(!start_may_read(&cfg, "", "claude-work", yes), "Auto may land anywhere");
        assert!(!start_may_read(&cfg, "authorized", "claude-work", |a| a != "codex-work"), "a member that doesn't qualify");
        assert!(start_may_read(&cfg, "claude", "claude", |_| false), "outside any boundary");
    }

    #[test]
    fn a_key_names_its_account() {
        assert_eq!(account_of_key("claude:claude-work:k1"), Some("claude-work"));
        assert_eq!(account_of_key("claude-work"), None);
    }

    #[test]
    fn the_decision_model_is_jev_unless_the_boundary_says_otherwise() {
        let mut cfg = cfg();
        assert_eq!((decisions(&cfg, "claude-work"), decisions(&cfg, "claude")), (Some("none"), None));
        cfg.boundaries[0].decisions = None;
        cfg.decisions.default = "luna".into();
        assert_eq!(decisions(&cfg, "claude-work"), Some("jev"), "whatever the default is");
    }

    #[test]
    fn a_boundarys_chrome_profiles_are_its_qualifying_sessions_alone() {
        let mut c = cfg();
        assert_eq!(chrome_rule(&c, None), ChromeRule::Any, "nothing names a profile");
        c.boundaries[0].chrome_profiles = vec!["Work".into()];
        assert_eq!(chrome_rule(&c, Some(&reader("claude-work", true))), ChromeRule::Only { names: &["Work".to_string()], of: Some(&c.boundaries[0]) });
        for outside in [Some(reader("claude-work", false)), Some(reader("claude", true)), None] {
            assert_eq!(chrome_rule(&c, outside.as_ref()), ChromeRule::Rest, "{outside:?}");
        }
        assert_eq!(chrome_kept(&c, None), [("Work", "authorized")]);
        assert_eq!(chrome_kept(&c, Some(&c.boundaries[0])), []);
        // Everyone else's list holds a member of a boundary with no profile of its own too.
        c.browser.chrome_profiles = vec!["Personal".into()];
        c.boundaries.push(BoundaryCfg { name: "home".into(), accounts: vec!["claude".into()], require_commercial: false, ..BoundaryCfg::default() });
        for outside in ["claude", "codex"] {
            assert_eq!(chrome_rule(&c, Some(&reader(outside, true))), ChromeRule::Only { names: &["Personal".to_string()], of: None });
        }
    }

    #[test]
    fn a_boundary_can_leave_its_sessions_the_other_chrome_profiles_too() {
        let mut c = cfg();
        c.boundaries[0].other_chrome_profiles = true;
        assert_eq!(chrome_rule(&c, Some(&reader("claude-work", true))), ChromeRule::Any, "nothing names a profile");
        c.boundaries[0].chrome_profiles = vec!["Work".into()];
        c.browser.chrome_profiles = vec!["Personal".into()];
        assert_eq!(chrome_rule(&c, Some(&reader("claude-work", true))), ChromeRule::OwnAndRest { names: &["Work".to_string()], of: &c.boundaries[0] });
        // It gives the sessions outside nothing.
        for outside in [Some(reader("claude-work", false)), Some(reader("claude", true)), None] {
            assert_eq!(chrome_rule(&c, outside.as_ref()), ChromeRule::Only { names: &["Personal".to_string()], of: None }, "{outside:?}");
        }
        // Another boundary's stay its own, though a hand edit gave it the same name.
        c.boundaries.push(BoundaryCfg { chrome_profiles: vec!["Atlas".into()], accounts: vec!["claude".into()], ..c.boundaries[0].clone() });
        assert_eq!(chrome_kept(&c, Some(&c.boundaries[0])), [("Atlas", "authorized")]);
    }

    #[test]
    fn overlapping_hand_edited_boundaries_fail_closed() {
        // Hand-edited config with a non-commercial boundary listed before a commercial one,
        // both containing `claude-work` (which Settings refuses and check_boundaries flags).
        let mut c = cfg();
        c.emblems.kind = EmblemKind::Drawn;
        c.boundaries = vec![
            BoundaryCfg {
                name: "loose".into(),
                accounts: vec!["claude-work".into(), "claude".into()],
                require_commercial: false,
                decisions: None,
                emblems: None,
                ..BoundaryCfg::default()
            },
            BoundaryCfg {
                name: "strict".into(),
                accounts: vec!["claude-work".into(), "codex-work".into()],
                require_commercial: true,
                decisions: Some("none".into()),
                emblems: Some("none".into()),
                ..BoundaryCfg::default()
            },
        ];
        // `group_of` prefers the commercial boundary; `account_qualifies` requires verification.
        assert_eq!(group_of(&c, "claude-work").map(|b| b.name.as_str()), Some("strict"));
        assert!(!account_qualifies(&c, "claude-work", false));
        assert!(account_qualifies(&c, "claude-work", true));
        // Reads and sends fail closed: an unverified member cannot read/send, and neither
        // `claude` (only in `loose`) nor `codex-work` (only in `strict`) may read or receive
        // from `claude-work`.
        assert!(!may_read(&c, Some(&reader("claude-work", false)), "claude-work"));
        assert!(may_read(&c, Some(&reader("claude-work", true)), "claude-work"));
        assert!(!may_read(&c, Some(&reader("claude", true)), "claude-work"));
        assert!(!may_read(&c, Some(&reader("codex-work", true)), "claude-work"));
        assert!(!may_send(&c, "claude-work", "claude-work", false));
        assert!(may_send(&c, "claude-work", "claude-work", true));
        assert!(!may_send(&c, "claude-work", "claude", true));
        assert!(!may_send(&c, "claude-work", "codex-work", true));
        // Disagreeing decision models fail closed to `"none"`; matching ones agree.
        assert_eq!(decisions(&c, "claude-work"), Some("none"));
        c.boundaries[0].decisions = Some("none".into());
        assert_eq!(decisions(&c, "claude-work"), Some("none"));
        c.boundaries[0].decisions = Some("jev".into());
        c.boundaries[1].decisions = None;
        assert_eq!(decisions(&c, "claude-work"), Some("jev"));
        // Emblem kind and drawing fail closed across overlapping boundaries.
        assert_eq!(effective_emblem_kind(&c, "claude-work"), EmblemKind::Off);
        assert!(drawing_account_for_target_with(&c, "claude-work", |a| a.harness == "codex", |_| true).is_none());
    }

    #[test]
    fn privacy_level_inherits_global_default_and_honors_boundary_override() {
        let mut c = cfg();
        assert_eq!(privacy_of(&c, "claude-work"), PrivacyLevel::Private);
        assert_eq!(privacy_of(&c, "claude"), PrivacyLevel::Private);
        assert_eq!(privacy_from(&c, "claude-work"), None);

        c.privacy.level = PrivacyLevel::NoTraining;
        assert_eq!(privacy_of(&c, "claude-work"), PrivacyLevel::NoTraining);
        assert_eq!(privacy_of(&c, "claude"), PrivacyLevel::NoTraining);

        c.boundaries[0].privacy = Some(PrivacyLevel::Strict);
        assert_eq!(privacy_of(&c, "claude-work"), PrivacyLevel::Strict);
        assert_eq!(privacy_from(&c, "claude-work").as_deref(), Some("authorized"));
        assert_eq!(privacy_of(&c, "claude"), PrivacyLevel::NoTraining);
        assert_eq!(privacy_from(&c, "claude"), None);
    }

    #[test]
    fn config_check_names_members_whose_sign_in_doesnt_qualify() {
        let cfg = cfg();
        let said = |a: &AccountCfg| match a.name.as_str() {
            "claude-work" => codealong_model::signin::SignIn { account: a.name.clone(), plan: Some("team".into()), commercial: true, verified: true, ..Default::default() },
            _ => codealong_model::signin::SignIn { account: a.name.clone(), plan: Some("pro".into()), commercial: false, verified: true, ..Default::default() },
        };
        let w = warnings(&cfg, said);
        assert_eq!(w.len(), 1);
        assert!(w[0].starts_with("codex-work is in boundary authorized but signed in on a pro plan"));
    }

    #[test]
    fn a_veiled_session_keeps_its_metadata_and_says_nothing() {
        let mut s = Session::new(crate::model::Harness::Claude, "claude-work", "k1");
        s.title = "Atlas billing export".into();
        s.excerpt = Some("SELECT * FROM customers".into());
        s.reply_tail = Some("the rows say".into());
        s.headline = "Asks: which customers?".into();
        s.status = crate::model::Status::Needs;
        s.chrome = Some(crate::model::ChromeTabs {
            tabs: vec![1, 2],
            open: true,
            url: "https://internal.example.com/customer?token=secret".into(),
            title: "Confidential customer".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            at: 123,
        });
        s.browser_tabs.push(crate::model::BrowserTab {
            browser: crate::model::TabBrowser::Chrome,
            tab_id: Some("1".into()),
            window_id: None,
            url: "https://internal.example.com/secret-tab".into(),
            title: "Confidential tab".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            open: true,
            at: 123,
        });
        s.artifacts.push(crate::model::Artifact {
            url: "https://internal.example.com/report/99".into(),
            title: "Confidential report".into(),
            note: Some("Revenue figures".into()),
            at: 124,
        });
        s.api_error = Some(crate::model::ApiError { at: 125, said: "Bearer sk-secret-org-key prompt leak".into() });
        s.signed_out = Some(crate::model::SignedOut { at: 126, said: "Auth failed for tenant-acme-secret".into(), continues: false, ..Default::default() });
        s.blocked = Some(crate::model::Blocked { at: 127, by: Some("Google".into()), said: "Blocked: tenant-acme-secret".into() });
        veil(&mut s);
        assert_eq!((s.excerpt.as_deref(), s.reply_tail.as_deref(), s.headline.as_str(), s.status), (None, None, "Atlas billing export", crate::model::Status::Needs));
        assert!(s.chrome.is_none());
        assert!(s.browser_tabs.is_empty());
        assert!(s.artifacts.is_empty());
        assert!(s.api_error.as_ref().is_some_and(|e| e.at == 125 && e.said.is_empty()));
        assert!(s.signed_out.as_ref().is_some_and(|e| e.at == 126 && e.said.is_empty()));
        assert!(s.blocked.as_ref().is_some_and(|e| e.at == 127 && e.said.is_empty()));
        let serialized = serde_json::to_string(&s).unwrap();
        assert!(!serialized.contains("sk-secret-org-key") && !serialized.contains("tenant-acme-secret"), "{serialized}");
    }

    #[test]
    fn share_teams_allows_only_named_project_teams_for_boundary_accounts() {
        let mut c = cfg();
        // Outside any boundary: always allowed.
        assert!(allows_team(&c, "claude", "Northwind"));
        assert!(allows_team(&c, "claude", ""));
        // Inside a boundary with empty share_teams: denied everywhere.
        assert!(!allows_team(&c, "claude-work", "Northwind"));
        assert!(!all_allow_team(&c, "Northwind"));

        c.boundaries[0].share_teams = vec!["Northwind".into()];
        assert!(allows_team(&c, "claude-work", "Northwind"));
        assert!(allows_team(&c, "codex-work", "Northwind"));
        assert!(!allows_team(&c, "claude-work", "Other"));
        assert!(!allows_team(&c, "claude-work", ""));
        assert!(all_allow_team(&c, "Northwind"));
        assert!(!all_allow_team(&c, "Other"));

        // A second boundary without Northwind denies unknown-account writers and its own accounts.
        c.boundaries.push(BoundaryCfg { name: "client".into(), accounts: vec!["claude".into()], ..Default::default() });
        assert!(!allows_team(&c, "claude", "Northwind"));
        assert!(!all_allow_team(&c, "Northwind"));
        assert!(allows_team(&c, "claude-work", "Northwind"));
    }
}
