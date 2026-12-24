//! Boundary groups: a routing group (`[[routing.groups]]` with `boundary = true`) whose members'
//! sessions keep what they say among themselves. It's for a team that lets agents on accounts
//! under a commercial agreement (a Claude Team or Enterprise seat, a ChatGPT Business workspace)
//! read what personal subscriptions may not, such as production data: the repository's own guard
//! hook asks `codealong account check --group <name>` whether the session running a command is in
//! the group, and Codealong keeps what those sessions say from reaching sessions outside it.
//!
//! - Who's in it: the accounts it lists, each only while its provider says its sign-in is on a
//!   commercial plan (signin.rs `SignIn::qualifies`). A member whose sign-in doesn't qualify is
//!   outside: it may not read the group's sessions, and the hook check says no. Its own sessions
//!   are still the group's to keep, since it may have read what they hold while it qualified.
//! - One inside another: a boundary group whose members are all in another one is inside it, as
//!   when a start should land only on some of the outer one's accounts. The outer one keeps what
//!   its members' sessions say, inner members' too (`group_of`), and its decision model reads
//!   them, so the inner one names no other (config check). A start on the inner one lands only on its
//!   own members that qualify. Two that only partly overlap are refused; two with the same
//!   members are one boundary, the first listed the outer.
//! - What's kept in: a session's text (its prompts, replies, tool calls, excerpts, what a search
//!   found in it, Jev's notes on it, suggested replies), from a session on an account outside the
//!   group and from an orchestrator that runs outside it. They get its metadata: title, status,
//!   worktree, branch, PR and todos (`veil`). What a member's bot drafted for you to post is its
//!   words too, on the PR it's about (`veil_drafts`). A member's message to a session outside isn't sent
//!   (send.rs `leaves_boundary`) but held for you to let out, and an outside session that asks to
//!   read one of them is asked of you, and reads that one once you allow it (letout.rs). The
//!   windows show everything: they're the person's, another of your Macs' too when they open a
//!   conversation (actions.rs `BY_WINDOW`), though the board that Mac is sent has only the metadata.
//! - Which decision model may read its sessions (`decisions`, decisions.rs): the one it names
//!   from `[[decisions.models]]`, or `none`. An absent `decisions` is Jev, whatever `[decisions]
//!   default` says, so a change of the default never sends a boundary's sessions to another
//!   provider; and a fallback never takes them to a model the group didn't name.
//!
//! It holds Codealong's own ways between sessions, not the operating system's: an agent that can
//! read another account's folder on disk reads its transcripts there. A guard hook that stops an
//! outside agent from reading the members' folders closes that.

use crate::config::{Config, RoutingGroupCfg};
use crate::model::{PrItem, Session};

/// What a session outside a boundary group is told when it asks for what one of its sessions said.
pub const REFUSED: &str = "That session is in a boundary group the session asking isn't in (or whose sign-in doesn't qualify), so what it said stays there: its title, status, worktree, PR and todos are there to see (`codealong sessions`).";

/// The account a session's key names (`<harness>:<account>:<id>`), for a session the board
/// doesn't list yet.
pub fn account_of_key(key: &str) -> Option<&str> {
    let mut parts = key.splitn(3, ':');
    let (_, account, _) = (parts.next()?, parts.next()?, parts.next()?);
    Some(account).filter(|a| !a.is_empty())
}

/// The boundary group that keeps an account's sessions: of those that list it, the outermost,
/// which has every other one's members (config check lets one boundary group sit inside another,
/// not partly overlap it), whatever order they're written in; of two with the same members, the
/// first listed. Reads, messages, moves, hand-offs, a bot's next session and the decision model
/// all go by this one, so a group inside it never lets out what it keeps in.
pub fn group_of<'a>(cfg: &'a Config, account: &str) -> Option<&'a RoutingGroupCfg> {
    let listing = || cfg.routing.groups.iter().filter(|g| g.boundary && lists(g, account));
    // Two that partly overlap, which config check refuses but the engine runs on: the first.
    listing().find(|g| listing().all(|o| has_all(g, o))).or_else(|| listing().next())
}

/// Whether every member of `inner` is one of `outer`'s.
pub fn has_all(outer: &RoutingGroupCfg, inner: &RoutingGroupCfg) -> bool {
    inner.members.iter().all(|m| lists(outer, m.account.trim()))
}

/// The boundary group a boundary group sits inside, which keeps its members' sessions
/// (`group_of`): none for one inside no other, or that isn't a boundary. A start on the inner one
/// still lands only on its own members (start.rs `resolve_group`).
pub fn outer_of<'a>(cfg: &'a Config, g: &RoutingGroupCfg) -> Option<&'a RoutingGroupCfg> {
    let first = g.members.first().filter(|_| g.boundary)?;
    group_of(cfg, first.account.trim()).filter(|o| o.name.trim() != g.name.trim() && has_all(o, g))
}

fn lists(g: &RoutingGroupCfg, account: &str) -> bool {
    g.members.iter().any(|m| m.account.trim() == account)
}

/// Whether an account is in a group: one of its members, or for a group with none listed, any
/// enabled account. For a boundary, only while its sign-in `qualifies`.
pub fn in_group(cfg: &Config, g: &RoutingGroupCfg, account: &str, qualifies: bool) -> bool {
    // A boundary that lists nobody lets nobody in, though config check turns one down.
    let member = if g.members.is_empty() { !g.boundary && cfg.accounts.iter().any(|a| a.name == account && !a.disabled) } else { lists(g, account) };
    member && (!g.boundary || qualifies)
}

/// The names of the groups an account is in, in config order: a boundary only while its sign-in
/// `qualifies`.
pub fn groups_of(cfg: &Config, account: &str, qualifies: bool) -> Vec<String> {
    cfg.routing.groups.iter().filter(|g| in_group(cfg, g, account, qualifies)).map(|g| g.name.trim().to_string()).collect()
}


/// Who asks for a session's text: the account of the session that asked, and whether its
/// sign-in qualifies for a boundary. None is a person (a terminal no session runs, the windows).
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub account: String,
    pub qualifies: bool,
}

/// Whether `reader` may have what a session on `account` says.
pub fn may_read(cfg: &Config, reader: Option<&Reader>, account: &str) -> bool {
    let Some(g) = group_of(cfg, account) else { return true };
    let Some(r) = reader else { return true };
    r.qualifies && lists(g, &r.account)
}

/// Whether a session on `from` may send to one on `to` without the person: text from inside a
/// boundary may go only to a session inside it.
pub fn may_send(cfg: &Config, from: &str, to: &str, to_qualifies: bool) -> bool {
    group_of(cfg, from).is_none_or(|g| lists(g, to) && to_qualifies)
}

/// Whether a session on `to` is on the same side of the boundary groups as one on `from`: in the
/// boundary group `from` is listed in, its sign-in qualifying (`may_send`), or, `from` being in none,
/// in none either. A bot's next session keeps to its last one's side while an account there has
/// room (start.rs `pick_except`), so it seldom has to ask you to cross (bots/cross.rs).
pub fn same_side(cfg: &Config, from: &str, to: &str, to_qualifies: bool) -> bool {
    match group_of(cfg, from) {
        Some(_) => may_send(cfg, from, to, to_qualifies),
        None => group_of(cfg, to).is_none(),
    }
}

/// What `config check` says of the boundary groups' members, given how each one's sign-in
/// stands: a member whose sign-in doesn't qualify is outside its group until it does.
pub fn warnings(cfg: &Config, sign_in: impl Fn(&crate::config::AccountCfg) -> codealong_model::signin::SignIn) -> Vec<String> {
    let mut out = Vec::new();
    for g in cfg.routing.groups.iter().filter(|g| g.boundary) {
        for m in &g.members {
            let Some(a) = cfg.accounts.iter().find(|a| a.name == m.account.trim()) else { continue };
            let s = sign_in(a);
            let (name, group) = (&a.name, g.name.trim());
            let plan = s.plan.as_deref().map_or("a plan Codealong can't read".to_string(), |p| format!("a {p} plan"));
            if a.disabled {
                out.push(format!("{name} is in boundary group {group} but turned off."));
            } else if !s.commercial {
                out.push(format!("{name} is in boundary group {group} but signed in on {plan}, which isn't under its provider's commercial terms: it's outside the group until it is."));
            } else if !s.verified {
                out.push(format!("{name} is in boundary group {group}, and its files say {plan}, but its provider didn't confirm it ({}): it's outside the group until it does.", s.note.as_deref().unwrap_or("not asked").trim_end_matches('.')));
            }
        }
    }
    out
}

/// Whether a group that names `account` (or is one) keeps every session it may start inside
/// the boundary of `inside`: a start on it can't land on an account outside.
pub fn stays_inside(cfg: &Config, inside: &RoutingGroupCfg, account_or_group: &str) -> bool {
    match cfg.routing.groups.iter().find(|g| g.name.trim() == account_or_group) {
        Some(g) => !g.members.is_empty() && g.members.iter().all(|m| lists(inside, m.account.trim())),
        None => lists(inside, account_or_group),
    }
}

/// Whether `reader` (an account: the one that draws, say) may read what's written for starts on
/// `account_or_group` (a bot's standing prompt), as each account a start may land on would have
/// it: the boundary group of each keeps `reader` inside it, its sign-in qualifying. A group of
/// every account may land on any; Auto (empty) is what any start may be given already, no
/// boundary's.
pub fn reads_for(cfg: &Config, account_or_group: &str, reader: &str, reader_qualifies: bool) -> bool {
    let on = account_or_group.trim();
    let members: Vec<&str> = match cfg.routing.groups.iter().find(|g| g.name.trim() == on) {
        Some(g) if g.members.is_empty() => cfg.accounts.iter().filter(|a| !a.disabled).map(|a| a.name.as_str()).collect(),
        Some(g) => g.members.iter().map(|m| m.account.trim()).collect(),
        None if on.is_empty() => return true,
        None => vec![on],
    };
    members.iter().filter_map(|m| group_of(cfg, m)).all(|g| reader_qualifies && lists(g, reader))
}

/// Whether a session started on `account_or_group` (an orchestrator's, a schedule's) may read
/// what a session on `account` says, wherever among the group's members it lands: each must be in
/// the boundary and qualify. Auto (empty) and a group of every account may land outside.
pub fn start_may_read(cfg: &Config, account_or_group: &str, account: &str, qualifies: impl Fn(&str) -> bool) -> bool {
    let Some(g) = group_of(cfg, account) else { return true };
    let on = account_or_group.trim();
    let members: Vec<&str> = match cfg.routing.groups.iter().find(|x| x.name.trim() == on) {
        Some(x) if x.members.is_empty() => return false,
        Some(x) => x.members.iter().map(|m| m.account.trim()).collect(),
        None if on.is_empty() => return false,
        None => vec![on],
    };
    members.iter().all(|m| lists(g, m) && qualifies(m))
}

/// The decision model the boundary group of `account` lets read its sessions' text: its
/// `decisions` (a model's name, or `none`), Jev's `jev` when it names none. None for an account in
/// no boundary group, whose sessions go by their project (decisions.rs `for_session`). A group
/// inside it names no other (config check), but the engine runs on a config written by hand without
/// that check: where one does and says otherwise, the text goes to no model, rather than to one
/// that group kept it from.
pub fn decisions<'a>(cfg: &'a Config, account: &str) -> Option<&'a str> {
    let model = group_of(cfg, account)?.decisions.as_deref().map(str::trim).unwrap_or("jev");
    let mut named = cfg.routing.groups.iter().filter(|g| g.boundary && lists(g, account)).filter_map(|g| g.decisions.as_deref().map(str::trim));
    Some(if named.all(|d| d == model) { model } else { "none" })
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
    if let Some(r) = s.raised.as_mut() {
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
}

/// Veils, on a board a reader reads, every session it may not read, and says which.
pub fn veil_lanes(cfg: &Config, reader: Option<&Reader>, lanes: &mut [crate::model::Lane]) -> Vec<String> {
    veil_sessions(cfg, reader, lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()))
}

pub fn veil_sessions<'a>(cfg: &Config, reader: Option<&Reader>, sessions: impl Iterator<Item = &'a mut crate::model::Session>) -> Vec<String> {
    let mut keys = Vec::new();
    if !cfg.routing.groups.iter().any(|g| g.boundary) {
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
/// you (`TeamAsk::draft`) where it may not read the session that wrote them: they're that session's
/// words until you post one. It goes by the account the session's key names, as a draft outlasts
/// its session, and what nothing says the writer of is cut.
pub fn veil_drafts(cfg: &Config, reader: Option<&Reader>, prs: &mut [PrItem]) {
    if reader.is_none() || !cfg.routing.groups.iter().any(|g| g.boundary) {
        return;
    }
    for d in prs.iter_mut().flat_map(|p| p.team_asks.iter_mut()).filter_map(|a| a.draft.as_mut()) {
        if !d.session.as_deref().and_then(account_of_key).is_some_and(|a| may_read(cfg, reader, a)) {
            (d.text, d.note) = (None, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GroupMemberCfg;

    fn cfg() -> Config {
        let mut cfg = Config::default();
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "authorized".into(), members: vec![member("claude-work"), member("codex-work")], boundary: true, decisions: Some("none".into()), ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "reviewers".into(), members: vec![member("claude"), member("claude-work")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "work-only".into(), members: vec![member("codex-work")], ..RoutingGroupCfg::default() },
        ];
        cfg
    }

    /// What's written for a bot on a group goes to the drawing account only where every account it
    /// may start on would let it: its boundary group's own name, or a group of its members, keeps
    /// it inside.
    #[test]
    fn what_a_start_on_a_group_is_given_is_read_inside_its_boundary() {
        let mut c = cfg();
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        c.accounts = ["claude", "claude-work", "codex", "codex-work"].into_iter().map(account).collect();
        // A bot on the boundary group's own name, or on a group of its members.
        for on in ["authorized", "work-only", "codex-work"] {
            assert!(!reads_for(&c, on, "codex", true), "{on}: an account outside");
            assert!(reads_for(&c, on, "codex-work", true), "{on}: a member");
            assert!(!reads_for(&c, on, "codex-work", false), "{on}: a member whose sign-in doesn't qualify");
        }
        // A group with a member in the boundary is kept as that member is.
        assert!(!reads_for(&c, "reviewers", "codex", true));
        assert!(reads_for(&c, "reviewers", "claude-work", true));
        // Accounts in no boundary, and Auto, keep nothing in.
        assert!(reads_for(&c, "claude", "codex", false));
        assert!(reads_for(&c, "", "codex", false));
        // A group of every account may land inside the boundary.
        c.routing.groups.push(RoutingGroupCfg { name: "any".into(), ..RoutingGroupCfg::default() });
        assert!(!reads_for(&c, "any", "codex", true));
    }

    fn reader(account: &str, qualifies: bool) -> Reader {
        Reader { account: account.into(), qualifies }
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
    fn a_boundary_member_is_in_only_while_it_qualifies() {
        let cfg = cfg();
        let g = &cfg.routing.groups[0];
        assert!(in_group(&cfg, g, "claude-work", true));
        assert!(!in_group(&cfg, g, "claude-work", false));
        assert!(in_group(&cfg, &cfg.routing.groups[1], "claude-work", false), "not a boundary: membership alone");
        assert_eq!(groups_of(&cfg, "claude-work", true), ["authorized", "reviewers"]);
        assert_eq!(groups_of(&cfg, "claude-work", false), ["reviewers"], "a boundary only while it qualifies");
        let mut empty = cfg.clone();
        empty.routing.groups[0].members.clear();
        assert!(!in_group(&empty, &empty.routing.groups[0], "claude-work", true), "a boundary that lists nobody lets nobody in");
    }

    #[test]
    fn sending_out_of_a_boundary_is_held_and_in_isnt() {
        let cfg = cfg();
        assert!(!may_send(&cfg, "claude-work", "claude", true));
        assert!(may_send(&cfg, "claude", "claude-work", true), "into a boundary");
        assert!(may_send(&cfg, "claude-work", "codex-work", true));
        assert!(!may_send(&cfg, "claude-work", "codex-work", false), "to a member that doesn't qualify");
    }

    /// Inside a boundary, the same side is its members that qualify; outside every one, the
    /// accounts no boundary lists, so a bot that ran outside doesn't drift in either.
    #[test]
    fn the_same_side_of_a_boundary() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config::default();
        cfg.routing.groups = vec![RoutingGroupCfg { name: "northwind".into(), members: vec![member("kestrel-team"), member("atlas-team")], boundary: true, ..RoutingGroupCfg::default() }];
        assert!(same_side(&cfg, "kestrel-team", "atlas-team", true));
        assert!(!same_side(&cfg, "kestrel-team", "atlas-team", false), "a member that doesn't qualify");
        assert!(!same_side(&cfg, "kestrel-team", "kestrel", true), "out of the boundary");
        assert!(same_side(&cfg, "kestrel", "atlas", false), "outside every boundary");
        assert!(!same_side(&cfg, "kestrel", "kestrel-team", true), "into a boundary");
    }

    /// Of a boundary group and one inside it, the outer one keeps what every member's sessions
    /// say, whichever is written first: what may leave doesn't loosen for an account in both, and
    /// the outer one's decision model reads them. Of two with the same members, the first listed.
    #[test]
    fn the_outer_of_two_boundary_groups_keeps_their_sessions() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let outer = RoutingGroupCfg { name: "northwind".into(), members: vec![member("atlas-team"), member("kestrel-team"), member("orbit-team")], boundary: true, decisions: Some("none".into()), ..RoutingGroupCfg::default() };
        let inner = RoutingGroupCfg { name: "northwind-claude".into(), members: vec![member("kestrel-team"), member("atlas-team")], boundary: true, ..RoutingGroupCfg::default() };
        let name = |g: Option<&RoutingGroupCfg>| g.map(|g| g.name.clone());
        for groups in [vec![outer.clone(), inner.clone()], vec![inner.clone(), outer.clone()]] {
            let mut cfg = Config::default();
            cfg.routing.groups = groups;
            for account in ["atlas-team", "kestrel-team", "orbit-team"] {
                assert_eq!(name(group_of(&cfg, account)), Some("northwind".into()), "{account}");
            }
            assert_eq!(name(outer_of(&cfg, &inner)), Some("northwind".into()));
            assert_eq!(name(outer_of(&cfg, &outer)), None);
            // What an inner member's sessions say reaches the outer one's members and nobody else.
            assert!(may_read(&cfg, Some(&reader("orbit-team", true)), "atlas-team"));
            assert!(!may_read(&cfg, Some(&reader("solo", true)), "atlas-team"));
            assert!(!may_read(&cfg, Some(&reader("orbit-team", false)), "atlas-team"));
            assert!(may_send(&cfg, "atlas-team", "orbit-team", true) && !may_send(&cfg, "atlas-team", "solo", true));
            assert!(same_side(&cfg, "kestrel-team", "orbit-team", true) && !same_side(&cfg, "solo", "kestrel-team", true));
            assert_eq!(decisions(&cfg, "atlas-team"), Some("none"));
            // What a start on the inner one may read and be given, as its members would.
            assert!(reads_for(&cfg, "northwind-claude", "orbit-team", true) && !reads_for(&cfg, "northwind-claude", "solo", true));
            assert!(start_may_read(&cfg, "northwind-claude", "orbit-team", |_| true) && !start_may_read(&cfg, "northwind", "atlas-team", |a| a != "orbit-team"));
            assert!(stays_inside(&cfg, &outer, "northwind-claude"));
        }
        let mut cfg = Config::default();
        let again = RoutingGroupCfg { name: "northwind-too".into(), decisions: None, ..outer.clone() };
        cfg.routing.groups = vec![again.clone(), outer.clone()];
        assert_eq!((name(group_of(&cfg, "atlas-team")), name(outer_of(&cfg, &outer)), name(outer_of(&cfg, &again))), (Some("northwind-too".into()), Some("northwind-too".into()), None), "the same members");
    }

    #[test]
    fn a_start_stays_inside_only_on_members_or_a_group_of_them() {
        let cfg = cfg();
        let g = &cfg.routing.groups[0];
        assert!(stays_inside(&cfg, g, "authorized") && stays_inside(&cfg, g, "work-only") && stays_inside(&cfg, g, "codex-work"));
        assert!(!stays_inside(&cfg, g, "reviewers") && !stays_inside(&cfg, g, "claude"));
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
        cfg.routing.groups[0].decisions = None;
        cfg.decisions.default = "luna".into();
        assert_eq!(decisions(&cfg, "claude-work"), Some("jev"), "whatever the default is");
    }

    /// The outer group's model reads an inner group's members' sessions; one the inner group
    /// names otherwise, which config check turns down but a config written by hand may have,
    /// keeps their text from every model, wherever it's written.
    #[test]
    fn an_inner_group_that_names_another_decision_model_keeps_the_text_from_every_model() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let outer = RoutingGroupCfg { name: "northwind".into(), members: vec![member("atlas-team"), member("orbit-team")], boundary: true, ..RoutingGroupCfg::default() };
        let inner = RoutingGroupCfg { name: "northwind-atlas".into(), members: vec![member("atlas-team")], boundary: true, decisions: Some("none".into()), ..RoutingGroupCfg::default() };
        let text = "[[accounts]]\nname = \"atlas-team\"\nharness = \"claude\"\nhome = \"~/.atlas-team\"\n\n[[accounts]]\nname = \"orbit-team\"\nharness = \"claude\"\nhome = \"~/.orbit-team\"\n\n[[routing.groups]]\nname = \"northwind-atlas\"\nboundary = true\ndecisions = \"none\"\nmembers = [{ account = \"atlas-team\" }]\n\n[[routing.groups]]\nname = \"northwind\"\nboundary = true\nmembers = [{ account = \"atlas-team\" }, { account = \"orbit-team\" }]\n";
        let loaded = crate::config::load_text(text).unwrap();
        assert!(crate::config::check_routing_with(&loaded, |_| &[]).unwrap_err().starts_with("Routing group northwind-atlas is inside the boundary group northwind"), "check turns it down");
        assert_eq!((decisions(&loaded, "atlas-team"), decisions(&loaded, "orbit-team")), (Some("none"), Some("jev")), "the engine runs on it");
        for groups in [vec![outer.clone(), inner.clone()], vec![inner.clone(), outer.clone()]] {
            let mut cfg = Config::default();
            cfg.routing.groups = groups;
            assert_eq!(decisions(&cfg, "atlas-team"), Some("none"));
            cfg.routing.groups.iter_mut().for_each(|g| g.decisions = Some("luna".into()));
            assert_eq!(decisions(&cfg, "atlas-team"), Some("luna"), "the same model");
            cfg.routing.groups.iter_mut().filter(|g| g.name == "northwind").for_each(|g| g.decisions = None);
            assert_eq!(decisions(&cfg, "atlas-team"), Some("none"), "another than the outer one's Jev");
        }
    }

    #[test]
    fn config_check_names_members_whose_sign_in_doesnt_qualify() {
        let mut cfg = cfg();
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        cfg.accounts = vec![account("claude-work"), account("codex-work")];
        let said = |a: &crate::config::AccountCfg| match a.name.as_str() {
            "claude-work" => codealong_model::signin::SignIn { account: a.name.clone(), plan: Some("team".into()), commercial: true, verified: true, ..Default::default() },
            _ => codealong_model::signin::SignIn { account: a.name.clone(), plan: Some("pro".into()), commercial: false, verified: true, ..Default::default() },
        };
        let w = warnings(&cfg, said);
        assert_eq!(w.len(), 1);
        assert!(w[0].starts_with("codex-work is in boundary group authorized but signed in on a pro plan"));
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
        s.signed_out = Some(crate::model::SignedOut { at: 126, said: "Auth failed for tenant-acme-secret".into(), continues: false });
        veil(&mut s);
        assert_eq!((s.excerpt.as_deref(), s.reply_tail.as_deref(), s.headline.as_str(), s.status), (None, None, "Atlas billing export", crate::model::Status::Needs));
        assert!(s.chrome.is_none());
        assert!(s.browser_tabs.is_empty());
        assert!(s.artifacts.is_empty());
        assert!(s.api_error.as_ref().is_some_and(|e| e.at == 125 && e.said.is_empty()));
        assert!(s.signed_out.as_ref().is_some_and(|e| e.at == 126 && e.said.is_empty()));
        let serialized = serde_json::to_string(&s).unwrap();
        assert!(!serialized.contains("sk-secret-org-key") && !serialized.contains("tenant-acme-secret"), "{serialized}");
    }
}
