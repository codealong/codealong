//! In-place `toml_edit` writers and commented TOML renderer for `config.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

use crate::util::expand;

use super::{
    check_harnesses_with, check_projects, config_path, default_decider, default_glass,
    default_listen, default_show_keys, default_talk, default_talk_orchestrator, from_text, parse_with,
    project_with_folder, rank_word, repo_key, reviews::default_own_max_rounds, update, update_at,
    AccountCfg, ArchiveTargetCfg, AsideCfg, BoundaryCfg, BrowserCfg, Config, DecisionModelCfg, DecisionsCfg, DevicesCfg, EmblemsCfg,
    ExperimentalCfg, HarnessCfg, LimitsCfg, OwnReviewsCfg, PrivacyCfg, PrivacyLevel, ProjectArchiveCfg, ProjectCfg, PullRequestsCfg, QueueCfg, AutomationsRank,
    RepoCfg, ReviewsCfg, RoutingCfg, RunIn, SearchCfg, SessionsCfg, ShortcutsCfg, SoundsCfg, Theme,
    TmuxUse, ToolDisplay, TranscriptArchiveCfg, UpdatesCfg, VoiceCfg, CLOSE_COMMAND_TABS_AFTER, DEFAULT_DEVICES_PORT,
};

/// Writes what a repo's team suggests into your table for it (`[repos."github.com/…"]`),
/// keeping everything else in config.toml as written: from then on it goes for you there, as
/// anything else you set for that repo does.
pub fn take_suggestions(slug: &str, suggests: &RepoCfg) -> Result<()> {
    update(|text| Ok((with_suggestions(text, slug, suggests)?, ())))
}

/// `text` with `suggests` written into repo `slug`'s table, as `take_suggestions` saves it.
pub fn with_suggestions(text: &str, slug: &str, suggests: &RepoCfg) -> Result<String> {
    let key = repo_key(slug);
    let mut cfg = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before taking the team's settings: {}", e.to_string().trim()))?;
    let now = cfg.repos.get(&key).cloned().unwrap_or_default();
    cfg.repos.insert(key, now.with(suggests));
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before taking the team's settings")?;
    set_repos(&mut doc, &cfg.repos);
    set_harnesses(&mut doc, &cfg.harnesses);
    Ok(doc.to_string())
}


/// Replaces the `[[accounts]]` tables in config.toml, once `check` passes them (settings.rs
/// `check_accounts_with`, which asks each account's harness), and keeps everything else as
/// written.
pub fn save_accounts_with(accounts: &[AccountCfg], check: impl Fn(&[AccountCfg]) -> std::result::Result<(), String>) -> Result<()> {
    check(accounts).map_err(anyhow::Error::msg)?;
    update(|text| Ok((with_accounts(text, accounts)?, ())))
}

/// Sets or clears `[harnesses.<harness>] effort` in config.toml under the file lock, leaving
/// `[[accounts]]` and every other table and comment untouched.
pub fn save_harness_effort_with(harness: &str, effort: Option<&str>, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> Result<()> {
    update(|text| Ok((with_harness_effort(text, harness, effort, &efforts_of)?, ())))
}

/// `text` with `[harnesses.<harness>] effort` set or cleared, validated against `efforts_of`,
/// leaving `[[accounts]]` and the rest of the file untouched.
pub fn with_harness_effort(text: &str, harness: &str, effort: Option<&str>, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> Result<String> {
    let mut cfg = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before saving default effort: {}", e.to_string().trim()))?;
    let key = harness.trim().to_string();
    let val = effort.map(str::trim).filter(|e| !e.is_empty()).map(str::to_string);
    match val {
        Some(e) => {
            cfg.harnesses.entry(key).or_default().effort = Some(e);
        }
        None => {
            if let Some(h) = cfg.harnesses.get_mut(&key) {
                h.effort = None;
                if h.is_empty() {
                    cfg.harnesses.remove(&key);
                }
            }
        }
    }
    check_harnesses_with(&cfg.harnesses, efforts_of).map_err(anyhow::Error::msg)?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving default effort")?;
    set_harnesses(&mut doc, &cfg.harnesses);
    Ok(doc.to_string())
}

/// Sets `[privacy] level` in config.toml under the file lock, leaving every other table and
/// comment untouched.
pub fn save_privacy_level(level: PrivacyLevel) -> Result<()> {
    update(|text| Ok((with_privacy_level(text, level)?, ())))
}

/// `text` with `[privacy] level` set to `level`, leaving the rest of the file untouched.
pub fn with_privacy_level(text: &str, level: PrivacyLevel) -> Result<String> {
    let _ = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before saving privacy level: {}", e.to_string().trim()))?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving privacy level")?;
    set_privacy(&mut doc, &PrivacyCfg { level });
    Ok(doc.to_string())
}

/// Sets `start` on the named accounts in config.toml and keeps everything else as written: a
/// start from the quick panel keeps its place there (`start::keep_place`).
pub fn save_start(names: &[String], place: &str) -> Result<()> {
    update(|text| Ok((with_start(text, names, place)?, ())))
}

/// `text` with `start` set on the named `[[accounts]]` tables; a comment after the value stays.
pub fn with_start(text: &str, names: &[String], place: &str) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving where sessions start")?;
    if let Some(tables) = doc.get_mut("accounts").and_then(toml_edit::Item::as_array_of_tables_mut) {
        for t in tables.iter_mut().filter(|t| t.get("name").and_then(toml_edit::Item::as_str).is_some_and(|n| names.iter().any(|x| x == n))) {
            set_value(&mut t["start"], toml_edit::Value::from(place));
        }
    }
    Ok(doc.to_string())
}

/// Puts the named `[[accounts]]` tables in config.toml in the order given, each as written: the
/// usage bar's chips dragged into another order. The usage bar and Settings list the accounts in
/// that order, and a tie between accounts goes to the one listed first (`start::auto_pick`).
pub fn save_account_order(names: &[String]) -> Result<()> {
    update(|text| Ok((with_account_order(text, names)?, ())))
}

/// The same accounts, set the same way, whatever their order.
pub fn same_accounts(a: &[AccountCfg], b: &[AccountCfg]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// `text` with the named `[[accounts]]` tables in the order given, in the places they held among
/// themselves; the ones not named (an account turned off, which the usage bar leaves out) stay
/// where they are. Each table keeps what it has as written, and a comment right above it goes with
/// it; one with a blank line under it, as the one above the first table has, stays in its place.
pub fn with_account_order(text: &str, names: &[String]) -> Result<String> {
    use toml_edit::{ArrayOfTables, Item, Table};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before moving accounts")?;
    let Some(tables) = doc.get_mut("accounts").and_then(Item::as_array_of_tables_mut) else { return Ok(text.to_string()) };
    let old: Vec<Table> = tables.iter().cloned().collect();
    let listed: Vec<Option<&str>> = old.iter().map(|t| t.get("name").and_then(Item::as_str)).collect();
    let order = moved_order(&listed, names);
    if order.iter().enumerate().all(|(i, &from)| i == from) {
        return Ok(text.to_string());
    }
    fn prefix(t: &Table) -> &str {
        t.decor().prefix().and_then(|p| p.as_str()).unwrap_or("")
    }
    let mut next = ArrayOfTables::new();
    for (slot, &from) in order.iter().enumerate() {
        let mut t = old[from].clone();
        // The file draws its tables by position, not by their place in the array.
        if let Some(at) = old[slot].position() {
            t.set_position(Some(at));
        }
        let (lead, _) = split_comment(prefix(&old[slot]));
        let (_, own) = split_comment(prefix(&old[from]));
        t.decor_mut().set_prefix(format!("{lead}{own}"));
        next.push(t);
    }
    *tables = next;
    Ok(doc.to_string())
}

/// Which table goes in each place: those `names` names take the places they held among
/// themselves, in its order, and the rest keep theirs. A name twice, or one no table has, is
/// passed over.
pub(super) fn moved_order(listed: &[Option<&str>], names: &[String]) -> Vec<usize> {
    let mut picked: Vec<usize> = Vec::new();
    for n in names {
        if let Some(i) = listed.iter().position(|l| *l == Some(n.as_str())) {
            if !picked.contains(&i) {
                picked.push(i);
            }
        }
    }
    let mut places = picked.clone();
    places.sort_unstable();
    let mut order: Vec<usize> = (0..listed.len()).collect();
    for (place, from) in places.into_iter().zip(picked) {
        order[place] = from;
    }
    order
}

/// What's above a table split where its last blank line ends: before it, what heads the place in
/// the file; after it, the comment that belongs to the table.
pub(super) fn split_comment(prefix: &str) -> (&str, &str) {
    let mut at = 0;
    let mut start = 0;
    for line in prefix.split_inclusive('\n') {
        start += line.len();
        if line.trim().is_empty() {
            at = start;
        }
    }
    prefix.split_at(at)
}

/// `text` with its `[[accounts]]` tables replaced. The comment above the first one stays.
pub fn with_accounts(text: &str, accounts: &[AccountCfg]) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving accounts")?;
    set_accounts(&mut doc, accounts);
    Ok(doc.to_string())
}

fn set_accounts(doc: &mut toml_edit::DocumentMut, accounts: &[AccountCfg]) {
    use toml_edit::{value, Table};
    let rows = accounts
        .iter()
        .map(|a| {
            let mut t = Table::new();
            t["name"] = value(a.name.trim());
            t["harness"] = value(a.harness.trim());
            t["home"] = value(a.home.trim());
            if let Some(c) = a.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["command"] = value(c);
            }
            if let Some(p) = a.start.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                t["start"] = value(p);
            }
            if let Some(c) = a.acp.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["acp"] = value(c);
            }
            if let Some(m) = a.monthly.filter(|m| m.is_finite() && *m >= 0.0) {
                t["monthly"] = value(m);
            }
            if a.per_token {
                t["per_token"] = value(true);
            }
            if a.disabled {
                t["disabled"] = value(true);
            }
            if let Some(cap) = a.usage_cap {
                t["usage_cap"] = value(i64::from(cap));
            }
            if let Some(c) = a.chrome_profile.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["chrome_profile"] = value(c);
            }
            if let Some(e) = a.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                t["effort"] = value(e);
            }
            t
        })
        .collect();
    set_tables(doc, "accounts", rows);
}

pub(super) const APPS_COMMENT: &str = "# Where Codealong opens things. terminal: \"ghostty\", \"iterm2\", \"terminal\" or \"rex\". editor: \"vscode\", \"cursor\", \"zed\", \"xcode\" and the others\n# Settings lists, or any app's name. Picking another editor from an Open in menu sets it here.\n# browser: \"\" (system default), \"aside\", or \"chrome\"; links without a picked profile open there, and its profiles list first in link menus.\n# new_terminal: \"window\", \"tab\" (in the front window), or \"project\" (a tab beside the same repo or project).\n# move_pointer: move the pointer to a terminal Codealong brings forward on another screen.\n# close_command_tabs_after: minutes after a command Codealong runs in your terminal ends that its tab\n# closes, unless you pressed Return for a shell there; 0 keeps it open.\n# tmux: when the sessions Codealong starts run in tmux, shown in your terminal: \"always\", \"when-locked\"\n# (only while the screen is locked, when Ghostty can't start a terminal) or \"never\".\n# run_in: where a session's new terminals (⌃`) and the commands you run from it open: \"codealong\", in a\n# terminal of Codealong's own under the session, or \"terminal\", in a tab of your terminal app.\n";
pub const APPEARANCE_COMMENT: &str = "# Light or dark. \"system\" follows macOS. The buttons at the foot of the sidebar set this too.\n# zoom: how big the windows draw, in percent, 50 to 200. View › Zoom in and Zoom out (⌘= and ⌘-) set it.\n# glass: the main and the project windows show what's behind them through macOS's glass; on by default.\n# show_keys: keyboard shortcuts show beside what they do; on by default. Off, they show while you hold ⌘ or ⌃.\n# tools: how tool calls appear in conversations: \"folded\" (default), \"compact\", \"detailed\", or \"zen\".\n";
pub const DECISIONS_COMMENT: &str = "# What Codealong asks a decision model (TypeSafe's Jev unless you add others), feature by feature;\n# Settings › Decisions says what each one sends. default: the model a project or boundary that\n# names none goes to (`decisions = \"<name>\"` or \"none\" on [[projects]]). Each provider's API key is\n# kept in the login keychain; set it in Settings.\n";
pub const EMBLEMS_COMMENT: &str = "# Something to know each session by beside its title (Settings › Appearance): an emoji Jev picks\n# (`kind = \"emoji\"`), or a picture an account draws (`\"drawn\"`), as `prompt` says.\n";
pub const SEARCH_COMMENT: &str = "# The quick panel, the main window's filter and `codealong sessions find` search what was said in\n# sessions active in the last `days` days, not just their titles. 0 turns it off; 14, the board's\n# reach, is the most.\n";
pub const DEVICES_COMMENT: &str = "# Your other devices: Codealong on each shows the others' sessions and can read and search them.\n# tailscale finds them on your tailnet; iroh reaches devices you link with a code, anywhere.\n# remote_control lets your linked devices send prompts, answer approvals and start sessions here.\n# sync_todos merges private personal todos with other opted-in linked computers.\n# sync_dashboards shares read-only copies between opted-in computers.\n# in_bar shows their sessions in the bar, the notch and Waiting on you too, while they're connected.\n# automations: \"first\", \"backup\" or \"never\", where this machine stands for what your machines share, so one of them\n# runs it (reviewing a PR that asks for yours, or one of yours, and shared schedules): a backup does when no first\n# choice can or when a first choice is strained; \"never\" never runs them locally while still letting other machines\n# review the PRs its sessions open.\n";
pub(super) const UPDATES_COMMENT: &str = "# check: look for a newer Codealong now and then, and put it in place for the next launch.\n# The app menu's Check for updates… works either way.\n# hold: Codealong Dev only: while it's open, a relaunch leaves the new build aside until you switch to it.\n";
pub(super) const LIMITS_COMMENT: &str = "# When a session stops at its account's usage limit. when_hit: \"suggest\" offers to move it to an account\n# of its harness that has room; \"move\" moves it there by itself, and it carries on where it stopped.\n# continue_when_lifted: when the limit lifts and it's still stopped there, tell it to carry on.\n# use_expiring_resets: use a limit reset an account holds an hour before it expires, unless you say to let it go.\n";
pub(super) const PRIVACY_COMMENT: &str = "# Account privacy checks. level: \"off\", \"no-training\", \"private\" (default: no training, error reports,\n# feedback/surveys, sharing, or zero-side-effect telemetry; keeps Claude Remote Control and feature flags),\n# \"no-telemetry\" (also disables Claude telemetry, which turns off Remote Control and live feature flags),\n# or \"strict\" (all non-essential traffic and startup update checks). A boundary's `privacy` overrides this.\n";
pub const BOUNDARIES_COMMENT: &str = "# Trust boundaries ([[boundaries]]): disjoint sets of accounts whose sessions keep what they say\n# among themselves. require_commercial (default true) requires a verified commercial plan. decisions:\n# which decision model may read its sessions (\"jev\", a [[decisions.models]] name, or \"none\").\n# emblems: an account in this boundary that draws, \"emoji\", \"none\", or omit to pick inside the boundary.\n# privacy: override [privacy] level for this boundary (\"off\", \"no-training\", \"private\", \"no-telemetry\", \"strict\").\n# session_link: with [paging] session_link on, let an alert link to its session, which sends the session's key to the paging service (default false).\n# chrome_profiles: Chrome profiles that are this boundary's: through `codealong browser mcp` its sessions reach only these, and no others do.\n# other_chrome_profiles: let its sessions reach every other profile too, but for another boundary's (default false).\n# share_teams: project names whose teams may receive this boundary's sessions (as Team settings > Sharing shares them), shared dashboard sections, agent PR questions and shared bot memory.\n# send_to_machines: hold its sessions' messages to sessions on your other machines for you to read and send, rather than turn them down (default false).\n";
pub(super) const ROUTING_COMMENT: &str = "# Model groups ([[routing.groups]]) that starts and reviews can pick, which group Auto uses (`auto`),\n# and what Jev is told when suggesting an account and model in the quick panel (`prompt`).\n# strategy: \"usage\" (most room under usage_cap), \"pace\" (balance burn rate toward each reset),\n# \"alternate-harness\" (rotate harnesses), \"round-robin\", or \"fallback\" (the members in order, each until it's within `buffer` of its usage_cap).\n# buffer: the percent below each account's usage_cap left for the sessions already running on it (default 5).\n";
pub const SESSIONS_COMMENT: &str = "# block_flagged_sessions: keep provider-flagged sessions out of automatic messages, resumes and\n# account moves. On by default; manual replies and resumes remain available.\n# continue_after_network_error: when a session's turn ends because its agent couldn't reach its API\n# (the machine slept, or the network dropped), tell it to carry on once the API can be reached again.\n# continue_after_sign_in: when a session's turn ends because its account's sign-in was turned down,\n# tell it to carry on once the account is signed in again. On unless set to false.\n# continue_after_restart: when Codealong quitting cuts off a turn of a session it runs itself, tell it to\n# carry on once Codealong is back.\n# resume_for_sessions_it_started: when a session that isn't running is sent a message by a session it\n# started, or by the one that started it, or has news from a reporting helper (--report), resume it\n# out of sight with that message.\n# resume_for_any_session: the same for a message from any session, which tells it it had stopped;\n# while it's on, resume_for_sessions_it_started is part of it.\n# resume_for_pr_news: when a pull request's nudge has news that asks for work (comments, changes asked\n# for, failing checks, a conflict), or any news of one that's watched, and its primary session isn't\n# running, resume it out of sight with\n# it, unless another of the pull request's sessions is running.\n# live_replies: Claude Code sessions hand Codealong a reply as their terminal shows it, so Codealong\n# shows it as it's written; their terminals then show a reply a paragraph at a time. New sessions only.\n# hibernate_after: minutes a session in a terminal, or a background job, sits idle, wanting nothing from you,\n# before its tab closes or its job stops to free what its agent holds; a click on it or a reply resumes it.\n# 0 (the default) is off.\n# keep_done_worktrees: days the worktree made for a session stays after you mark the session done, so it\n# comes back as it was, before Codealong removes it where nothing in it would be lost (3 by default); 0 removes\n# it as the session is done. A Claude Code background job's record and scratch files stay as long once it has\n# finished and its session is done, or no longer listed; its conversation stays.\n# keep_conversations: days a session's conversation is kept on this machine after it was last active, before\n# it's deleted for good (14 or more); 0, the default, leaves it to each agent (Claude Code deletes after 30\n# days, Codex never does). Days shorter than you've agreed to in Settings > Automation delete nothing until\n# you do there. keep_conversations_for: an account's own days, by its name, as { claude-work = 14 }.\n# show_started: a session the quick panel starts in the background or in Codealong comes up in the main\n# window as it starts; off by default. The caret beside the quick panel's Start picks it too.\n# agent_move: what Codealong does when an agent asks to move its own session to another account\n# (`codealong session handoff me --to <account>` or `--mcp <service>`): \"ask\" (default) asks you to\n# confirm in the session before moving; \"move\" moves it once its turn ends, except when the target\n# account skips permission prompts where this session doesn't, which always asks you first.\n# when_bot_signed_out: what a bot does whose session stopped because its account is signed out, when another\n# account of its routing group has room: \"move\" (default) moves it there by itself, and it carries on;\n# \"ask\" asks you first, as at a usage limit. A move to another agent, or to an account that skips\n# permission prompts its session doesn't, always asks.\n# env: environment variables for every session Codealong starts or resumes in a terminal, tmux or\n# Claude Code's background service, such as { GOMAXPROCS = \"2\" }; a project's env goes over them.\n";
pub const PULL_REQUESTS_COMMENT: &str = "# nudge_by_default: every open PR of yours tells its primary session (the one picked in its menu, else the one\n# that pushed to it most) what happens on it (reviews, comments, an approval, a merge, failing checks,\n# conflicts), in a message from Codealong. A PR's own switch wins either way.\n# nudge_about: what a nudge tells of: \"everything\"; \"feedback\", only comments and reviews that ask for changes\n# or say something, never an approval, a merge or a close; \"feedback-and-checks\", that, failing checks and\n# conflicts; or \"feedback-and-merges\" or \"feedback-checks-and-merges\", one of those and a merge.\n# rerequest_after_fixes: on a PR of yours whose reviewer asked for changes, once commits came after their last\n# word and nobody said so on it, ask them to review it again, as you. GitHub tells a reviewer of that, not of a push.\n# reviews_first: PRs waiting on your review come first in what waits on you, ahead of [queue] order.\n";
pub const REVIEWS_COMMENT: &str = "# auto: an agent reviews each open pull request that waits on your review, and again when new commits come
# in while it still waits. account, model and effort: what it runs on; \"\" for the account Auto would start, on its
# own model and effort. prompt: what it's told to do (what to look for, whether to start subagents of its own); \"\" for
# Codealong's own. start: where its session starts, for your own pull requests too: \"no-terminal\", Claude Code's
# background service, else in Codealong through the account's Agent Client Protocol adapter (an account that can
# do neither doesn't review); \"codealong\", in Codealong, Claude Code too; \"background\", as the account's
# Background goes, a terminal behind your windows for a harness with neither; \"terminal\", your terminal, in front.
# post: where each review goes: \"draft\", a draft review on your GitHub account with its
# comments on their lines, for you to finish; \"comment\", a comment on the PR from your account; \"none\",
# it stays in the review's session. submit: which of the agent's verdicts goes as your review once it's posted,
# your draft review submitted with it: \"never\"; \"approve\", when it would approve (nothing that needs fixing
# before it merges); \"approve-or-request-changes\", and a request for changes when it would ask for them;
# \"approve-or-comment\", that request sent as a comment instead; or \"request-changes\" or \"comment\", only that
# request, never an approval, which stays yours to give. When it can't tell, it's left for you.
# drafts: review someone else's draft too when it asks for your review (being assigned to one doesn't).
";
pub const OWN_REVIEWS_COMMENT: &str = "# [reviews.own] auto: an agent reviews each open pull request a session of yours opened here, and again when new
# commits come in. account, model and effort: what it runs on; \"\" for the account Auto would start among those of
# another harness than the PR's primary session. prompt: what it's told to do; \"\" for Codealong's own. send: hand each
# review to the PR's primary session, once it runs and doesn't wait on you. drafts: review your draft PRs too.
# Nothing goes on GitHub.
";
pub const QUEUE_COMMENT: &str = "# What waits on you, in the order the notch, the waiting window and the main window's panels go through it:\n# \"needs\", sessions that need you; \"reviews\", PRs waiting on your review; \"merges\", PRs of yours ready to\n# merge that nothing else brings to you; \"due\", unassigned todos due; \"unread\", sessions whose turn ended;\n# \"ready\", unassigned todos ready to start, which come last. One left out doesn't wait on you, but sessions\n# always do.\n# due_within: how many days before its due date an unassigned todo comes due: 0 on the day.\n# newest_first: within a kind, the latest to wait on you goes first, not the one that has waited longest.\n";
pub const EXPERIMENTAL_COMMENT: &str = "# Features still being tried out, each off until it's turned on. boards: the main window's Board view, as\n# Kanban and as Canvas, Add to board in the menus, and `codealong board`. voice: a key held to talk to the\n# session you're looking at or to your orchestrator, and sessions that listen to a meeting ([voice]).\n# analytics: who began each session and turn, what your prompts did with what the agent had said, and how\n# the sessions you marked done stood, in the Analytics window and `codealong analytics`.\n";
pub const VOICE_COMMENT: &str = "# Voice, once [experimental] voice is on. locale: the language spoken, such as \"en-US\"; \"\" for this Mac's own.\n# send_on_release: what you say to your orchestrator is sent as you let go of the key, not put in its box\n# first. tell_every: how often, in seconds, a session that listens is told what's new, at most.\n# meetings: as a meeting in your calendar is about to start, offer to take its notes, in a folder of its own\n# under meetings_folder (\"\" for meetings beside this file), by a session on meeting_account (an account, a\n# routing group, or \"\" for Auto) and meeting_model, meeting_lead minutes before it starts, but for the\n# calendars in meeting_calendars_off (by id; Settings lists them). meeting_countdown: from how many minutes\n# before, the notch, the floating bar and the Meetings button count down to it (0 for none).\n";
pub const REPOS_COMMENT: &str = "# Your settings for one repo's pull requests, over [reviews] and [pull_requests] and over what the repo's\n# .codealong/config.toml sets for its team. Settings › Automation sets them with the repo picked.\n";
pub(super) const ASIDE_COMMENT: &str = "# Aside Browser integration: tracks Aside agent sessions from ~/.aside/accounts.json outside [[accounts]],\n# links `aside` CLI/MCP tool calls as helpers, and records Aside token usage. `exclude` lists account IDs\n# (`u/0`, `u/1`, ...) to skip; `command` overrides the `aside` CLI path.\n";
pub(super) const BROWSER_COMMENT: &str = "# devtools_mcp: every account's agents get Chrome DevTools' MCP server (`chrome-devtools`, run by\n# `codealong browser mcp`), in the Codealong plugin for Claude Code and in each other agent's own MCP\n# settings; a `chrome-devtools` server of your own stays as it is. Turned off, Codealong's goes again.\n# allow_own_connections: when Chrome asks \"Allow remote debugging?\" for a session's chrome-devtools-mcp, Codealong\n# presses Allow, if every connection Chrome has open came from one Codealong started. macOS only, and it needs\n# Accessibility for Codealong (System Settings › Privacy & Security › Accessibility).\n# chrome_profiles: the only Chrome profiles sessions reach that way (a boundary's `chrome_profiles` are its own\n# sessions'); left out, every profile no boundary has.\n";
/// What config.toml says above `[sounds]`: where the OS keeps the sounds it can name.
pub fn sounds_comment() -> String {
    format!("# A sound when something starts to wait on you. needs_you: a session asks you something, waits on a call\n# to allow, or stops with an error. your_turn: a session's turn ended. review_requested: a pull request asks\n# for your review. meeting: a meeting in your calendar is about to start, with [voice] meetings on. {}\n", crate::os::sound::names_said())
}

/// What config.toml says above `[debug]`: where the timings go.
pub fn debug_comment() -> String {
    format!("# Timings for finding what makes the app slow, in {}.\n", crate::util::tilde(&crate::perf::log_path()))
}

/// What config.toml says above `[shortcuts]`, with examples in the OS's keys.
pub(super) fn shortcuts_comment() -> String {
    let (a, b) = match crate::os::current() {
        crate::os::Os::MacOs => ("Option+Cmd+/", "Cmd+Ctrl+K"),
        crate::os::Os::Linux | crate::os::Os::Windows => ("Ctrl+Alt+/", "Ctrl+Shift+K"),
    };
    format!("# Shortcuts that work in any app, such as \"{a}\" or \"{b}\". \"\" turns one off.\n# quick_panel opens the quick panel: find a session, or start one.\n# chat opens the quick panel set to start a chat of its own, in no project.\n# waiting opens the first session that waits on you, to answer one after another: in the notch\n# when the bar is docked there, else in the waiting window.\n# improve opens the quick panel to improve Codealong itself, with pictures of its windows.\n# main_window brings Codealong's window forward, or hides Codealong when it's the window you're in.\n# talk and talk_orchestrator, with [experimental] voice on, are held while you talk: to the session\n# you're looking at, and to your orchestrator. listen, with voice on, opens the quick panel set to\n# listen: Codealong hears a meeting from then on.\n")
}

/// Sets `[apps] editor` in config.toml and keeps everything else as written: an editor picked
/// from an Open in menu is the one Open in <editor> uses from then on.
pub fn save_editor(id: &str) -> Result<()> {
    update(|text| Ok((with_editor(text, id)?, ())))
}

pub fn with_editor(text: &str, id: &str) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before changing the editor")?;
    ensure_table(&mut doc, "apps", APPS_COMMENT);
    set_value(&mut doc["apps"]["editor"], toml_edit::Value::from(id));
    Ok(doc.to_string())
}

/// Sets `[appearance] theme` in config.toml and keeps everything else as written.
pub fn save_theme(theme: Theme) -> Result<()> {
    update(|text| Ok((with_theme(text, theme)?, ())))
}

/// `text` with its theme set. A file from before there was a theme gets an `[appearance]`
/// table after `[apps]`, commented as a new file would be; a comment after the value stays.
pub fn with_theme(text: &str, theme: Theme) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before changing the theme")?;
    set_theme(&mut doc, theme);
    Ok(doc.to_string())
}

fn set_theme(doc: &mut toml_edit::DocumentMut, theme: Theme) {
    ensure_appearance(doc);
    set_value(&mut doc["appearance"]["theme"], toml_edit::Value::from(theme.as_str()));
}

/// Steps `[appearance] zoom` in config.toml from what it says now (zoom.rs `stepped`), keeping
/// everything else as written, and answers the zoom it's at. It reads the file each time, not
/// the settings the app runs on, which catch up a moment later: so presses quicker than that
/// each step from the one before, one at a time under the file's lock (`update`).
pub fn step_zoom(step: crate::zoom_scale::Step) -> Result<u32> {
    update(|text| with_zoom_step(text, step))
}

/// `text` with its zoom stepped, and the zoom it's at. Only a file that zooms, or has the key
/// already, gets it; a comment after the value stays.
pub fn with_zoom_step(text: &str, step: crate::zoom_scale::Step) -> Result<(String, u32)> {
    use crate::zoom_scale::{stepped, ACTUAL};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before zooming")?;
    let said = doc.get("appearance").and_then(|a| a.get("zoom"));
    let now = said.and_then(toml_edit::Item::as_integer).map_or(ACTUAL, |z| u32::try_from(z.max(0)).unwrap_or(u32::MAX));
    let zoom = stepped(now, step);
    if zoom != ACTUAL || said.is_some() {
        ensure_appearance(&mut doc);
        set_value(&mut doc["appearance"]["zoom"], toml_edit::Value::from(i64::from(zoom)));
    }
    Ok((doc.to_string(), zoom))
}

/// Gives a file from before there was an `[appearance]` table one after `[apps]`, commented as a
/// new file would be.
fn ensure_appearance(doc: &mut toml_edit::DocumentMut) {
    use toml_edit::{Item, Table};
    if !doc.get("appearance").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{APPEARANCE_COMMENT}"));
        // Tables made here have no place in the file, so they'd land at the end; this one goes
        // with [apps], the other setting you'd look for at the top.
        if let Some(at) = doc.get("apps").and_then(Item::as_table).and_then(|a| a.position()) {
            t.set_position(Some(at));
        }
        doc.insert("appearance", Item::Table(t));
        place_after(doc, "appearance", "apps");
    }
}

/// Sets `[shortcuts]`. A file from before there were shortcuts gets the table after
/// `[appearance]`, commented as a new file would be.
fn set_shortcuts(doc: &mut toml_edit::DocumentMut, shortcuts: &ShortcutsCfg, voice: bool) {
    use toml_edit::{Item, Table, Value};
    if !doc.get("shortcuts").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{}", shortcuts_comment()));
        // Like [appearance], it goes with the settings at the top rather than at the end.
        let after = ["appearance", "apps"].into_iter().find_map(|name| Some((name, doc.get(name).and_then(Item::as_table).and_then(|t| t.position())?)));
        if let Some((_, at)) = after {
            t.set_position(Some(at));
        }
        doc.insert("shortcuts", Item::Table(t));
        if let Some((name, _)) = after {
            place_after(doc, "shortcuts", name);
        }
    }
    set_value(&mut doc["shortcuts"]["quick_panel"], Value::from(shortcuts.quick_panel.trim()));
    set_value(&mut doc["shortcuts"]["chat"], Value::from(shortcuts.chat.trim()));
    set_value(&mut doc["shortcuts"]["waiting"], Value::from(shortcuts.waiting.trim()));
    set_value(&mut doc["shortcuts"]["improve"], Value::from(shortcuts.improve.trim()));
    set_value(&mut doc["shortcuts"]["main_window"], Value::from(shortcuts.main_window.trim()));
    // A file from before voice gets these only once they're not the defaults, or voice is on.
    if shortcuts.talk != default_talk() || shortcuts.talk_orchestrator != default_talk_orchestrator() || shortcuts.listen != default_listen() || voice || doc["shortcuts"].get("talk").is_some() {
        set_value(&mut doc["shortcuts"]["talk"], Value::from(shortcuts.talk.trim()));
        set_value(&mut doc["shortcuts"]["talk_orchestrator"], Value::from(shortcuts.talk_orchestrator.trim()));
        set_value(&mut doc["shortcuts"]["listen"], Value::from(shortcuts.listen.trim()));
    }
}

/// Moves a table just added to right before `before` in the file's map, as `place_after` does.
fn place_before(doc: &mut toml_edit::DocumentMut, name: &str, before: &str) {
    let order: Vec<String> = doc.as_table().iter().map(|(k, _)| k.to_string()).collect();
    let Some(anchor) = order.iter().position(|k| k == before) else { return };
    let rank = |k: &str| if k == name { (anchor, 0) } else { (order.iter().position(|x| x == k).unwrap_or(usize::MAX), 1) };
    doc.as_table_mut().sort_values_by(|a, _, b, _| rank(a.get()).cmp(&rank(b.get())));
}

/// Moves a table just added (it goes at the end of the file's map) to right after `after`, so
/// it's written there. The tables Settings rewrites whole, accounts and projects, have no place
/// in the file of their own and follow whatever comes before them in the map.
fn place_after(doc: &mut toml_edit::DocumentMut, name: &str, after: &str) {
    let order: Vec<String> = doc.as_table().iter().map(|(k, _)| k.to_string()).collect();
    let Some(anchor) = order.iter().position(|k| k == after) else { return };
    let rank = |k: &str| if k == name { (anchor, 1) } else { (order.iter().position(|x| x == k).unwrap_or(usize::MAX), 0) };
    doc.as_table_mut().sort_values_by(|a, _, b, _| rank(a.get()).cmp(&rank(b.get())));
}


/// Saves every setting in config.toml, in place, once `check` passes them (`harness::check_config`).
/// The watcher sees the change and reloads.
pub fn save_with(cfg: &Config, check: impl Fn(&Config) -> std::result::Result<(), String>) -> Result<()> {
    check(cfg).map_err(anyhow::Error::msg)?;
    update(|text| Ok((with_config(text, cfg)?, ())))
}

/// Adds `"merges"` after `"reviews"` in an existing `[queue] order` written before `"merges"`
/// became its own kind, once (`done`, kept in `state.rs` `queue_merges_split`). Leaves files
/// without `[queue]`, without `"reviews"`, or with `"merges"` already untouched, and leaves `done`
/// false on an error so a file with a syntax mistake migrates once fixed.
pub fn migrate_queue_merges(done: &mut bool) -> Result<bool> {
    migrate_queue_merges_at(&config_path(), done)
}

pub fn migrate_queue_merges_at(path: &Path, done: &mut bool) -> Result<bool> {
    if *done {
        return Ok(false);
    }
    let Some(text) = crate::store::text(path)? else { return Ok(false) };
    if with_queue_merges(&text)?.is_none() {
        *done = true;
        return Ok(false);
    }
    let changed = update_at(path, |t| match with_queue_merges(t)? {
        Some(next) => Ok((next, true)),
        None => Ok((t.to_string(), false)),
    })?;
    *done = true;
    Ok(changed)
}

/// `text` with `"merges"` inserted right after `"reviews"` in `[queue] order`, when the file has
/// an explicit `[queue] order` that names `"reviews"` and not `"merges"`. None when nothing needs
/// to change.
pub fn with_queue_merges(text: &str) -> Result<Option<String>> {
    use toml_edit::{Array, Item, Value};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error")?;
    let Some(table) = doc.get_mut("queue").and_then(Item::as_table_mut) else { return Ok(None) };
    let Some(order) = table.get("order").and_then(Item::as_array) else { return Ok(None) };
    let mut items: Vec<String> = order.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).collect();
    if items.len() != order.len() || items.iter().any(|k| k == "merges") {
        return Ok(None);
    }
    let Some(at) = items.iter().position(|k| k == "reviews") else { return Ok(None) };
    items.insert(at + 1, "merges".into());
    set_value(&mut table["order"], Value::Array(Array::from_iter(items.iter().map(String::as_str))));
    if let Some(prefix) = table.decor().prefix().and_then(|p| p.as_str()).map(str::to_string) {
        const TAIL: &str = "comes due: 0 on the day.\n";
        if let Some(start) = prefix.find("# What waits on you, in the order ") {
            if let Some(end) = prefix[start..].find(TAIL) {
                let mut updated = String::with_capacity(prefix.len() + 64);
                updated.push_str(&prefix[..start]);
                updated.push_str(QUEUE_COMMENT);
                updated.push_str(&prefix[start + end + TAIL.len()..]);
                table.decor_mut().set_prefix(updated);
            }
        }
    }
    Ok(Some(doc.to_string()))
}

/// Saves config.toml as typed, once it parses as settings: the whole of it, as you see it in
/// Settings, but after any other change Codealong is making to it (`update`).
pub fn save_text_with(text: &str, check: impl Fn(&Config) -> std::result::Result<(), String>) -> Result<()> {
    parse_with(text, check)?;
    update(|_| Ok((text.to_string(), ())))
}


fn set_paging(doc: &mut toml_edit::DocumentMut, paging: Option<&super::PagingCfg>) {
    use toml_edit::{Array, Value};
    let Some(p) = paging else { return };
    ensure_table(doc, "paging", "# Allow session keys, project:<name>, bot:<slug> or schedule:<id> to page you through Pushover or Bark.\n");
    let t = &mut doc["paging"];
    if p.provider != super::PagingProvider::default() || t.get("provider").is_some() {
        set_value(&mut t["provider"], Value::from(p.provider.as_str()));
    }
    set_value(&mut t["enabled"], Value::from(p.enabled));
    set_value(&mut t["allow"], Value::Array(Array::from_iter(p.allow.iter().map(String::as_str))));
    set_value(&mut t["include_note"], Value::from(p.include_note));
    set_value(&mut t["session_link"], Value::from(p.session_link));
}

fn set_notifications(doc: &mut toml_edit::DocumentMut, cfg: &super::NotificationsCfg) {
    // Like [updates]: only a file that has the table or turns one on gets it.
    if *cfg == super::NotificationsCfg::default() && doc.get("notifications").is_none() {
        return;
    }
    ensure_table(doc, "notifications", "# Notifications on your phone. asks_you: a session asks you something, or a Loud one stops. through: \"paging\", the service [paging] names, or \"codealong\", Codealong for iPhone.\n");
    let t = &mut doc["notifications"];
    set_value(&mut t["asks_you"], toml_edit::Value::from(cfg.asks_you));
    if cfg.through != super::NotifyThrough::default() || t.get("through").is_some() {
        set_value(&mut t["through"], toml_edit::Value::from(cfg.through.as_str()));
    }
}

/// `text` with every setting set to `cfg`'s, each in its place; tables the file doesn't have
/// yet are added, commented as a new file would be.
pub fn with_config(text: &str, cfg: &Config) -> Result<String> {
    use toml_edit::{Array, DocumentMut, Item, Table, Value};
    let mut doc: DocumentMut = text.parse().context("config.toml has an error; fix it before saving settings")?;
    let strings = |items: &[String]| Value::Array(Array::from_iter(items.iter().map(|s| s.trim())));

    set_value(&mut doc["scan"], strings(&cfg.scan));

    ensure_table(&mut doc, "apps", APPS_COMMENT);
    set_value(&mut doc["apps"]["terminal"], Value::from(cfg.apps.terminal.trim()));
    set_value(&mut doc["apps"]["editor"], Value::from(cfg.apps.editor.trim()));
    let browser = cfg.apps.browser.trim();
    if !browser.is_empty() {
        set_value(&mut doc["apps"]["browser"], Value::from(browser));
    } else if let Some(t) = doc["apps"].as_table_like_mut() {
        t.remove("browser");
    }
    set_value(&mut doc["apps"]["new_terminal"], Value::from(cfg.apps.new_terminal.as_str()));
    // Opt-in: only a file that turns it on, or has it already, gets the key.
    if cfg.apps.move_pointer || doc["apps"].get("move_pointer").is_some() {
        set_value(&mut doc["apps"]["move_pointer"], Value::from(cfg.apps.move_pointer));
    }
    if cfg.apps.close_command_tabs_after != CLOSE_COMMAND_TABS_AFTER || doc["apps"].get("close_command_tabs_after").is_some() {
        set_value(&mut doc["apps"]["close_command_tabs_after"], Value::from(i64::from(cfg.apps.close_command_tabs_after)));
    }
    if cfg.apps.tmux != TmuxUse::default() || doc["apps"].get("tmux").is_some() {
        set_value(&mut doc["apps"]["tmux"], Value::from(cfg.apps.tmux.as_str()));
    }
    if cfg.apps.run_in != RunIn::default() || doc["apps"].get("run_in").is_some() {
        set_value(&mut doc["apps"]["run_in"], Value::from(cfg.apps.run_in.as_str()));
    }

    set_theme(&mut doc, cfg.appearance.theme);
    // Only a file that has it or sets it other than the default gets the line.
    if cfg.appearance.glass != default_glass() || doc["appearance"].get("glass").is_some() {
        set_value(&mut doc["appearance"]["glass"], Value::from(cfg.appearance.glass));
    }
    if cfg.appearance.show_keys != default_show_keys() || doc["appearance"].get("show_keys").is_some() {
        set_value(&mut doc["appearance"]["show_keys"], Value::from(cfg.appearance.show_keys));
    }
    if cfg.appearance.tools != ToolDisplay::default() || doc["appearance"].get("tools").is_some() {
        set_value(&mut doc["appearance"]["tools"], Value::from(cfg.appearance.tools.as_str()));
    }
    set_shortcuts(&mut doc, &cfg.shortcuts, cfg.experimental.voice);

    // Only a file that has the table, or turns something on, gets it: it's opt-in. An old `[jev]`
    // or `[router]` gives way to it, in its place.
    if cfg.decisions != DecisionsCfg::default() || ["decisions", "jev", "router"].iter().any(|t| doc.get(t).is_some()) {
        place_decisions(&mut doc);
        doc.remove("router");
        doc.remove("jev");
        let d = &cfg.decisions;
        if d.default.trim() != default_decider() || doc["decisions"].get("default").is_some() {
            set_value(&mut doc["decisions"]["default"], Value::from(d.default.trim()));
        }
        set_value(&mut doc["decisions"]["quick_panel"], Value::from(d.quick_panel));
        set_value(&mut doc["decisions"]["sessions"], Value::from(d.sessions));
        set_value(&mut doc["decisions"]["todos"], Value::from(d.todos));
        set_value(&mut doc["decisions"]["pull_requests"], Value::from(d.pull_requests));
        // Its experiment's: only a file that has it or turns it on gets the line.
        if d.prompts || doc["decisions"].get("prompts").is_some() {
            set_value(&mut doc["decisions"]["prompts"], Value::from(d.prompts));
        }
        set_decision_models(&mut doc, &d.models);
    }

    // Like [search], only a file that has the table or turns emblems on gets it.
    if cfg.emblems != EmblemsCfg::default() || doc.get("emblems").is_some() {
        if !doc.get("emblems").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{EMBLEMS_COMMENT}"));
            doc.insert("emblems", Item::Table(t));
            let after = if doc.get("decisions").is_some() { "decisions" } else { "shortcuts" };
            place_after(&mut doc, "emblems", after);
        }
        let e = &cfg.emblems;
        set_value(&mut doc["emblems"]["kind"], Value::from(e.kind.as_str()));
        if !e.account.trim().is_empty() || doc["emblems"].get("account").is_some() {
            set_value(&mut doc["emblems"]["account"], Value::from(e.account.trim()));
        }
        if !e.prompt.trim().is_empty() || doc["emblems"].get("prompt").is_some() {
            set_value(&mut doc["emblems"]["prompt"], Value::from(e.prompt.trim()));
        }
    }

    // Like [jev], only a file that has the table or changes the default gets it.
    if cfg.search != SearchCfg::default() || doc.get("search").is_some() {
        if !doc.get("search").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{SEARCH_COMMENT}"));
            doc.insert("search", Item::Table(t));
            let after = if doc.get("decisions").is_some() { "decisions" } else { "shortcuts" };
            place_after(&mut doc, "search", after);
        }
        set_value(&mut doc["search"]["days"], Value::from(cfg.search.days as i64));
    }

    // Opt-in like [search]: only a file that has the table or changes a default gets it.
    if cfg.devices != DevicesCfg::default() || doc.get("devices").is_some() {
        if !doc.get("devices").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{DEVICES_COMMENT}"));
            doc.insert("devices", Item::Table(t));
            let after = ["search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "devices", after);
        }
        let d = &cfg.devices;
        set_value(&mut doc["devices"]["enabled"], Value::from(d.enabled));
        if !d.name.trim().is_empty() || doc["devices"].get("name").is_some() {
            set_value(&mut doc["devices"]["name"], Value::from(d.name.trim()));
        }
        set_value(&mut doc["devices"]["tailscale"], Value::from(d.tailscale));
        set_value(&mut doc["devices"]["iroh"], Value::from(d.iroh));
        set_value(&mut doc["devices"]["remote_control"], Value::from(d.remote_control));
        device_options(&mut doc, d);
    }

    // Like [search]: only a file that has the table or turns checking off gets it.
    if cfg.updates != UpdatesCfg::default() || doc.get("updates").is_some() {
        if !doc.get("updates").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{UPDATES_COMMENT}"));
            doc.insert("updates", Item::Table(t));
            let after = ["devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "updates", after);
        }
        set_value(&mut doc["updates"]["check"], Value::from(cfg.updates.check));
        if cfg.updates.hold || doc["updates"].get("hold").is_some() {
            set_value(&mut doc["updates"]["hold"], Value::from(cfg.updates.hold));
        }
    }

    // Like [updates]: only a file that has the table or moves by itself gets it.
    if cfg.limits != LimitsCfg::default() || doc.get("limits").is_some() {
        if !doc.get("limits").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{LIMITS_COMMENT}"));
            doc.insert("limits", Item::Table(t));
            let after = ["updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "limits", after);
        }
        set_value(&mut doc["limits"]["when_hit"], Value::from(cfg.limits.when_hit.as_str()));
        set_value(&mut doc["limits"]["continue_when_lifted"], Value::from(cfg.limits.continue_when_lifted));
        // On unless the file says otherwise: a table from before the setting keeps the keys it had.
        if !cfg.limits.use_expiring_resets || doc["limits"].get("use_expiring_resets").is_some() {
            set_value(&mut doc["limits"]["use_expiring_resets"], Value::from(cfg.limits.use_expiring_resets));
        }
    }

    set_privacy(&mut doc, &cfg.privacy);
    set_boundaries(&mut doc, &cfg.boundaries);
    set_routing(&mut doc, &cfg.routing);
    set_paging(&mut doc, cfg.paging.as_ref());
    set_notifications(&mut doc, &cfg.notifications);

    // Like [updates]: only a file that has the table or turns one of these off gets it.
    if cfg.sessions != SessionsCfg::default() || doc.get("sessions").is_some() {
        if !doc.get("sessions").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{SESSIONS_COMMENT}"));
            doc.insert("sessions", Item::Table(t));
            let after = ["routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "sessions", after);
        }
        set_value(&mut doc["sessions"]["block_flagged_sessions"], Value::from(cfg.sessions.block_flagged_sessions));
        set_value(&mut doc["sessions"]["continue_after_network_error"], Value::from(cfg.sessions.continue_after_network_error));
        set_value(&mut doc["sessions"]["continue_after_restart"], Value::from(cfg.sessions.continue_after_restart));
        set_value(&mut doc["sessions"]["resume_for_sessions_it_started"], Value::from(cfg.sessions.resume_for_sessions_it_started));
        set_value(&mut doc["sessions"]["resume_for_any_session"], Value::from(cfg.sessions.resume_for_any_session));
        set_value(&mut doc["sessions"]["resume_for_pr_news"], Value::from(cfg.sessions.resume_for_pr_news));
        set_value(&mut doc["sessions"]["live_replies"], Value::from(cfg.sessions.live_replies));
        // On by default: only a file that turns it off, or has it already, gets the key.
        if !cfg.sessions.continue_after_sign_in || doc["sessions"].get("continue_after_sign_in").is_some() {
            set_value(&mut doc["sessions"]["continue_after_sign_in"], Value::from(cfg.sessions.continue_after_sign_in));
        }
        // Off by default: only a file that turns it on, or has it already, gets the key.
        if cfg.sessions.hibernate_after != 0 || doc["sessions"].get("hibernate_after").is_some() {
            set_value(&mut doc["sessions"]["hibernate_after"], Value::from(i64::from(cfg.sessions.hibernate_after)));
        }
        // Three days unless the file says otherwise: only a file that changes it, or has it, gets the key.
        if cfg.sessions.keep_done_worktrees != SessionsCfg::default().keep_done_worktrees || doc["sessions"].get("keep_done_worktrees").is_some() {
            set_value(&mut doc["sessions"]["keep_done_worktrees"], Value::from(i64::from(cfg.sessions.keep_done_worktrees)));
        }
        set_keep_conversations(&mut doc, &cfg.sessions);
        set_value(&mut doc["sessions"]["show_started"], Value::from(cfg.sessions.show_started));
        super::sessions::set_moves(&mut doc, &cfg.sessions);
        // None unless the file sets some: only a file with variables gets the key.
        if !cfg.sessions.env.is_empty() {
            set_value(&mut doc["sessions"]["env"], env_value(&cfg.sessions.env));
        } else if let Some(t) = doc["sessions"].as_table_like_mut() {
            t.remove("env");
        }
    }

    // The same: only a file that has the table or turns reviews on gets it.
    if cfg.reviews != ReviewsCfg::default() || doc.get("reviews").is_some() {
        if !doc.get("reviews").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{REVIEWS_COMMENT}"));
            doc.insert("reviews", Item::Table(t));
            let after = ["sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "reviews", after);
        }
        set_value(&mut doc["reviews"]["auto"], Value::from(cfg.reviews.auto));
        set_value(&mut doc["reviews"]["account"], Value::from(cfg.reviews.account.trim()));
        set_value(&mut doc["reviews"]["model"], Value::from(cfg.reviews.model.trim()));
        if !cfg.reviews.effort.trim().is_empty() || doc["reviews"].get("effort").is_some() {
            set_value(&mut doc["reviews"]["effort"], Value::from(cfg.reviews.effort.trim()));
        }
        set_value(&mut doc["reviews"]["prompt"], Value::from(cfg.reviews.prompt.trim()));
        set_value(&mut doc["reviews"]["start"], Value::from(cfg.reviews.start.as_str()));
        set_value(&mut doc["reviews"]["post"], Value::from(cfg.reviews.post.as_str()));
        set_value(&mut doc["reviews"]["submit"], Value::from(cfg.reviews.submit.as_str()));
        if !cfg.reviews.other_harness || doc["reviews"].get("other_harness").is_some() {
            set_value(&mut doc["reviews"]["other_harness"], Value::from(cfg.reviews.other_harness));
        }
        if !cfg.reviews.drafts || doc["reviews"].get("drafts").is_some() {
            set_value(&mut doc["reviews"]["drafts"], Value::from(cfg.reviews.drafts));
        }
        if !cfg.reviews.verify || doc["reviews"].get("verify").is_some() {
            set_value(&mut doc["reviews"]["verify"], Value::from(cfg.reviews.verify));
        }
        if !cfg.reviews.verify_account.trim().is_empty() || doc["reviews"].get("verify_account").is_some() {
            set_value(&mut doc["reviews"]["verify_account"], Value::from(cfg.reviews.verify_account.trim()));
        }
        if !cfg.reviews.verify_model.trim().is_empty() || doc["reviews"].get("verify_model").is_some() {
            set_value(&mut doc["reviews"]["verify_model"], Value::from(cfg.reviews.verify_model.trim()));
        }
        // What said who reviewed and where it went for a day (2026-10-09): `comment`, then
        // `reviewers` (folded into `account` and `model` as it's read) and `combine`; and
        // `auto_approve`, folded into `submit` (2026-10-11).
        if let Some(t) = doc.get_mut("reviews").and_then(Item::as_table_like_mut) {
            for old in ["comment", "reviewers", "combine", "auto_approve"] {
                t.remove(old);
            }
        }
        // [reviews.own] the same way: only once it's turned on or the file has it. A table left
        // without a place of its own is written right after [reviews].
        let own = &cfg.reviews.own;
        if *own != OwnReviewsCfg::default() || doc["reviews"].get("own").is_some() {
            if !doc["reviews"].get("own").is_some_and(toml_edit::Item::is_table_like) {
                let mut t = Table::new();
                t.decor_mut().set_prefix(format!("\n{OWN_REVIEWS_COMMENT}"));
                if let Some(r) = doc["reviews"].as_table_like_mut() {
                    r.insert("own", Item::Table(t));
                }
            }
            set_value(&mut doc["reviews"]["own"]["auto"], Value::from(own.auto));
            set_value(&mut doc["reviews"]["own"]["account"], Value::from(own.account.trim()));
            set_value(&mut doc["reviews"]["own"]["model"], Value::from(own.model.trim()));
            if !own.effort.trim().is_empty() || doc["reviews"]["own"].get("effort").is_some() {
                set_value(&mut doc["reviews"]["own"]["effort"], Value::from(own.effort.trim()));
            }
            set_value(&mut doc["reviews"]["own"]["prompt"], Value::from(own.prompt.trim()));
            set_value(&mut doc["reviews"]["own"]["send"], Value::from(own.send));
            if own.send_comments || doc["reviews"]["own"].get("send_comments").is_some() {
                set_value(&mut doc["reviews"]["own"]["send_comments"], Value::from(own.send_comments));
            }
            if own.max_rounds != default_own_max_rounds() || doc["reviews"]["own"].get("max_rounds").is_some() {
                set_value(&mut doc["reviews"]["own"]["max_rounds"], Value::from(i64::from(own.max_rounds)));
            }
            set_value(&mut doc["reviews"]["own"]["drafts"], Value::from(own.drafts));
            if !own.other_harness || doc["reviews"]["own"].get("other_harness").is_some() {
                set_value(&mut doc["reviews"]["own"]["other_harness"], Value::from(own.other_harness));
            }
        }
    }

    // `[pull_requests] when_approved` was a setting for a day (2026-10-05), then nudges were
    // turned on PR by PR (nudges.rs), so a file that still has it loses it, and the table with
    // it unless the table has something else.
    if let Some(t) = doc.get_mut("pull_requests").and_then(Item::as_table_like_mut) {
        t.remove("when_approved");
        if t.is_empty() && cfg.pull_requests == PullRequestsCfg::default() {
            doc.remove("pull_requests");
        }
    }
    // Then as [reviews]: only a file that has the table or nudges by default gets it.
    if cfg.pull_requests != PullRequestsCfg::default() || doc.get("pull_requests").is_some() {
        if !doc.get("pull_requests").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{PULL_REQUESTS_COMMENT}"));
            doc.insert("pull_requests", Item::Table(t));
            let after = ["reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "pull_requests", after);
        }
        set_value(&mut doc["pull_requests"]["nudge_by_default"], Value::from(cfg.pull_requests.nudge_by_default));
        set_value(&mut doc["pull_requests"]["nudge_about"], Value::from(cfg.pull_requests.nudge_about.as_str()));
        if !cfg.pull_requests.triage_nudges || doc["pull_requests"].get("triage_nudges").is_some() {
            set_value(&mut doc["pull_requests"]["triage_nudges"], Value::from(cfg.pull_requests.triage_nudges));
        }
        if !cfg.pull_requests.nudge_bots.is_empty() || doc["pull_requests"].get("nudge_bots").is_some() {
            set_value(&mut doc["pull_requests"]["nudge_bots"], Value::Array(Array::from_iter(cfg.pull_requests.nudge_bots.iter().map(|b| b.trim()))));
        }
        set_value(&mut doc["pull_requests"]["rerequest_after_fixes"], Value::from(cfg.pull_requests.rerequest_after_fixes));
        set_value(&mut doc["pull_requests"]["reviews_first"], Value::from(cfg.pull_requests.reviews_first));
    }

    // Only a file that has the table, or changes what waits on you, gets it.
    if cfg.queue != QueueCfg::default() || doc.get("queue").is_some() {
        if !doc.get("queue").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{QUEUE_COMMENT}"));
            doc.insert("queue", Item::Table(t));
            let after = ["pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "queue", after);
        }
        set_value(&mut doc["queue"]["order"], Value::Array(Array::from_iter(cfg.queue.order.iter().map(|k| k.trim()))));
        set_value(&mut doc["queue"]["due_within"], Value::from(cfg.queue.due_within as i64));
        set_value(&mut doc["queue"]["newest_first"], Value::from(cfg.queue.newest_first));
    }

    // A new file has it (`render`); an older one gets it once a sound changes.
    if cfg.sounds != SoundsCfg::default() || doc.get("sounds").is_some() {
        if !doc.get("sounds").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{}", sounds_comment()));
            doc.insert("sounds", Item::Table(t));
            let after = ["queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "sounds", after);
        }
        let sounds = &cfg.sounds;
        set_value(&mut doc["sounds"]["needs_you"], Value::from(sounds.needs_you.trim()));
        set_value(&mut doc["sounds"]["your_turn"], Value::from(sounds.your_turn.trim()));
        set_value(&mut doc["sounds"]["review_requested"], Value::from(sounds.review_requested.trim()));
        set_value(&mut doc["sounds"]["meeting"], Value::from(sounds.meeting.trim()));
        set_value(&mut doc["sounds"]["volume"], Value::from(sounds.volume as i64));
    }

    // Like [updates]: only a file that has the table or turns an experiment on gets it.
    if cfg.experimental != ExperimentalCfg::default() || doc.get("experimental").is_some() {
        if !doc.get("experimental").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{EXPERIMENTAL_COMMENT}"));
            doc.insert("experimental", Item::Table(t));
            let after = ["sounds", "queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "experimental", after);
        }
        set_value(&mut doc["experimental"]["boards"], Value::from(cfg.experimental.boards));
        for (k, v) in [("voice", cfg.experimental.voice), ("analytics", cfg.experimental.analytics), ("experiments", cfg.experimental.experiments), ("dashboards", cfg.experimental.dashboards)] {
            if v || doc["experimental"].get(k).is_some() {
                set_value(&mut doc["experimental"][k], Value::from(v));
            }
        }
        if let Some(experimental) = doc["experimental"].as_table_like_mut() {
            experimental.remove("glass"); // Folded into [appearance] as it was read.
            experimental.remove("queue"); // Queue is always in the sidebar.
            experimental.remove("heartbeat"); // The status bar always shows it.
        }
    }
    // Only a file that has the table, or changes one of its settings, gets it.
    if cfg.voice != VoiceCfg::default() || doc.get("voice").is_some() {
        if !doc.get("voice").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{VOICE_COMMENT}"));
            doc.insert("voice", Item::Table(t));
            let after = ["experimental", "sounds", "queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "voice", after);
        }
        set_value(&mut doc["voice"]["locale"], Value::from(cfg.voice.locale.trim()));
        set_value(&mut doc["voice"]["send_on_release"], Value::from(cfg.voice.send_on_release));
        set_value(&mut doc["voice"]["tell_every"], Value::from(cfg.voice.tell_every as i64));
        set_value(&mut doc["voice"]["meetings"], Value::from(cfg.voice.meetings));
        set_value(&mut doc["voice"]["meetings_folder"], Value::from(cfg.voice.meetings_folder.trim()));
        set_value(&mut doc["voice"]["meeting_account"], Value::from(cfg.voice.meeting_account.trim()));
        set_value(&mut doc["voice"]["meeting_model"], Value::from(cfg.voice.meeting_model.trim()));
        set_value(&mut doc["voice"]["meeting_lead"], Value::from(cfg.voice.meeting_lead as i64));
        set_value(&mut doc["voice"]["meeting_countdown"], Value::from(cfg.voice.meeting_countdown as i64));
        set_value(&mut doc["voice"]["meeting_calendars_off"], Value::Array(Array::from_iter(cfg.voice.meeting_calendars_off.iter().map(|s| s.trim()))));
        // `on_speakers` had the microphone's voice processing on in every meeting for three days
        // (2026-11-10), until it was found to silence the Mac's audio and turn the call down
        // (main.swift `Mic`): a file that still has it loses it.
        if let Some(t) = doc["voice"].as_table_like_mut() {
            t.remove("on_speakers");
        }
    }

    set_repos(&mut doc, &cfg.repos);
    set_harnesses(&mut doc, &cfg.harnesses);

    if cfg.aside != AsideCfg::default() || doc.get("aside").is_some() {
        ensure_table(&mut doc, "aside", ASIDE_COMMENT);
        set_value(&mut doc["aside"]["enabled"], Value::from(cfg.aside.enabled));
        if cfg.aside.exclude.is_empty() {
            if let Some(t) = doc["aside"].as_table_like_mut() {
                t.remove("exclude");
            }
        } else {
            let ids: Vec<i64> = cfg.aside.exclude.iter().map(|&id| id as i64).collect();
            set_value(&mut doc["aside"]["exclude"], Value::Array(Array::from_iter(ids)));
        }
        match cfg.aside.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            Some(c) => set_value(&mut doc["aside"]["command"], Value::from(c)),
            None => {
                if let Some(t) = doc["aside"].as_table_like_mut() {
                    t.remove("command");
                }
            }
        }
    }

    // Only a file that has the table, or turns it on, gets it.
    if cfg.browser != BrowserCfg::default() || doc.get("browser").is_some() {
        ensure_table(&mut doc, "browser", BROWSER_COMMENT);
        set_value(&mut doc["browser"]["devtools_mcp"], Value::from(cfg.browser.devtools_mcp));
        // Written once it's on, and kept as a value from then on.
        if cfg.browser.allow_own_connections || doc["browser"].get("allow_own_connections").is_some() {
            set_value(&mut doc["browser"]["allow_own_connections"], Value::from(cfg.browser.allow_own_connections));
        }
        if !cfg.browser.chrome_profiles.is_empty() {
            set_value(&mut doc["browser"]["chrome_profiles"], Value::Array(Array::from_iter(cfg.browser.chrome_profiles.iter().map(|p| p.trim()))));
        } else if let Some(t) = doc["browser"].as_table_like_mut() {
            t.remove("chrome_profiles");
        }
    }

    set_transcript_archive(&mut doc, &cfg.transcript_archive);

    ensure_table(&mut doc, "debug", &debug_comment());
    set_value(&mut doc["debug"]["perf_log"], Value::from(cfg.debug.perf_log));

    set_accounts(&mut doc, &cfg.accounts);
    set_projects(&mut doc, &cfg.projects);
    Ok(doc.to_string())
}

const TRANSCRIPT_ARCHIVE_COMMENT: &str = "# Per-project transcript archiving to GCS, S3/R2 or a local folder. Each project opts in via\n# `archive = { target = \"<name>\" }` on [[projects]]; credentials live in the OS secret store\n# or cloud CLI/ADC, never here.\n";

fn set_transcript_archive(doc: &mut toml_edit::DocumentMut, ta: &TranscriptArchiveCfg) {
    use toml_edit::{ArrayOfTables, Item, Value};
    if *ta == TranscriptArchiveCfg::default() && doc.get("transcript_archive").is_none() {
        return;
    }
    ensure_table(doc, "transcript_archive", TRANSCRIPT_ARCHIVE_COMMENT);
    set_value(&mut doc["transcript_archive"]["idle_minutes"], Value::from(ta.idle_minutes as i64));
    set_value(&mut doc["transcript_archive"]["redact"], Value::from(ta.redact.as_str()));
    set_value(&mut doc["transcript_archive"]["include_images"], Value::from(ta.include_images));
    set_value(&mut doc["transcript_archive"]["normalize_paths"], Value::from(ta.normalize_paths));
    set_value(&mut doc["transcript_archive"]["include_git_diff"], Value::from(ta.include_git_diff));
    set_value(&mut doc["transcript_archive"]["max_patch_bytes"], Value::from(ta.max_patch_bytes as i64));
    if ta.targets.is_empty() {
        if let Some(t) = doc["transcript_archive"].as_table_like_mut() {
            t.remove("targets");
        }
        return;
    }
    let mut tables = ArrayOfTables::new();
    for t in &ta.targets {
        tables.push(archive_target_table(t));
    }
    doc["transcript_archive"]["targets"] = Item::ArrayOfTables(tables);
}

fn archive_target_table(t: &ArchiveTargetCfg) -> toml_edit::Table {
    use toml_edit::{Item, Table, Value};
    let mut row = Table::new();
    row.decor_mut().set_prefix("\n");
    row["name"] = Item::Value(Value::from(t.name.trim()));
    row["provider"] = Item::Value(Value::from(t.provider.as_str()));
    row["bucket"] = Item::Value(Value::from(t.bucket.trim()));
    row["prefix"] = Item::Value(Value::from(t.prefix.trim()));
    if let Some(v) = t.endpoint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["endpoint"] = Item::Value(Value::from(v));
    }
    if let Some(v) = t.region.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["region"] = Item::Value(Value::from(v));
    }
    if t.path_style {
        row["path_style"] = Item::Value(Value::from(true));
    }
    if let Some(a) = t.auth {
        row["auth"] = Item::Value(Value::from(a.as_str()));
    }
    if let Some(v) = t.impersonate_service_account.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["impersonate_service_account"] = Item::Value(Value::from(v));
    }
    if let Some(v) = t.gcloud_account.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["gcloud_account"] = Item::Value(Value::from(v));
    }
    if let Some(v) = t.aws_profile.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["aws_profile"] = Item::Value(Value::from(v));
    }
    if let Some(v) = t.credentials_file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["credentials_file"] = Item::Value(Value::from(v));
    }
    if let Some(v) = t.project_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        row["project_id"] = Item::Value(Value::from(v));
    }
    row
}

fn transcript_archive_section(ta: &TranscriptArchiveCfg) -> String {
    if *ta == TranscriptArchiveCfg::default() {
        return String::new();
    }
    let mut doc = toml_edit::DocumentMut::new();
    set_transcript_archive(&mut doc, ta);
    doc.to_string()
}

fn project_archive_value(a: &ProjectArchiveCfg) -> toml_edit::Value {
    use toml_edit::{Array, InlineTable, Value};
    let strings = |items: &[String]| Value::Array(Array::from_iter(items.iter().map(|s| s.trim())));
    let mut t = InlineTable::new();
    t.insert("target", Value::from(a.target.trim()));
    if let Some(p) = a.prefix.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        t.insert("prefix", Value::from(p));
    }
    if a.include_boundary {
        t.insert("include_boundary", Value::from(true));
    }
    if !a.only_repos.is_empty() {
        t.insert("only_repos", strings(&a.only_repos));
    }
    if !a.exclude_repos.is_empty() {
        t.insert("exclude_repos", strings(&a.exclude_repos));
    }
    if !a.include_accounts.is_empty() {
        t.insert("include_accounts", strings(&a.include_accounts));
    }
    if !a.exclude_accounts.is_empty() {
        t.insert("exclude_accounts", strings(&a.exclude_accounts));
    }
    if let Some(v) = a.include_git_diff {
        t.insert("include_git_diff", Value::from(v));
    }
    if let Some(v) = a.include_images {
        t.insert("include_images", Value::from(v));
    }
    if let Some(v) = a.redact {
        t.insert("redact", Value::from(v.as_str()));
    }
    if let Some(files) = &a.env_redact_files {
        t.insert("env_redact_files", strings(files));
    }
    if !a.custom_redact_patterns.is_empty() {
        // Preserve regex patterns verbatim: leading/trailing whitespace can be meaningful in regexes.
        t.insert("custom_redact_patterns", Value::Array(Array::from_iter(a.custom_redact_patterns.iter().map(String::as_str))));
    }
    Value::InlineTable(t)
}

/// `{ NAME = "value", … }`: the environment `[sessions]` or a project gives its sessions, as
/// config.toml writes it.
fn env_value(env: &BTreeMap<String, String>) -> toml_edit::Value {
    let mut t = toml_edit::InlineTable::new();
    for (name, value) in env {
        t.insert(name, toml_edit::Value::from(value.as_str()));
    }
    toml_edit::Value::InlineTable(t)
}

/// Writes how long conversations are kept. Off by default: only a file that turns it on, or has it
/// already, gets the key, and one with accounts' own days theirs.
fn set_keep_conversations(doc: &mut toml_edit::DocumentMut, sessions: &SessionsCfg) {
    use toml_edit::Value;
    if sessions.keep_conversations != 0 || doc["sessions"].get("keep_conversations").is_some() {
        set_value(&mut doc["sessions"]["keep_conversations"], Value::from(i64::from(sessions.keep_conversations)));
    }
    if !sessions.keep_conversations_for.is_empty() {
        set_value(&mut doc["sessions"]["keep_conversations_for"], days_value(&sessions.keep_conversations_for));
    } else if let Some(t) = doc["sessions"].as_table_like_mut() {
        t.remove("keep_conversations_for");
    }
}

/// Days by account name (`[sessions] keep_conversations_for`), as an inline table.
fn days_value(days: &BTreeMap<String, u32>) -> toml_edit::Value {
    let mut t = toml_edit::InlineTable::new();
    for (account, days) in days {
        t.insert(account, toml_edit::Value::from(i64::from(*days)));
    }
    toml_edit::Value::InlineTable(t)
}

/// `env = {…}` as a line of a table, or nothing for an environment with no variables.
fn env_line(env: &BTreeMap<String, String>) -> String {
    if env.is_empty() { String::new() } else { format!("env = {}\n", env_value(env)) }
}

fn icon_value(icon: &super::ProjectPicture) -> toml_edit::Value {
    let mut t = toml_edit::InlineTable::new();
    t.insert("picture", toml_edit::Value::from(icon.picture.as_str()));
    if let Some(dark) = &icon.dark_picture {
        t.insert("dark_picture", toml_edit::Value::from(dark.as_str()));
    }
    if icon.monochrome {
        t.insert("monochrome", toml_edit::Value::from(true));
    }
    toml_edit::Value::InlineTable(t)
}

/// Change just one project's picture. A drawing takes a while, so keep any choice made meanwhile.
pub fn save_project_icon(project: &ProjectCfg, icon: Option<&super::ProjectPicture>) -> Result<()> {
    update(|text| Ok((with_project_icon(text, project, icon)?, ())))
}

fn with_project_icon(text: &str, project: &ProjectCfg, icon: Option<&super::ProjectPicture>) -> Result<String> {
    let cfg = from_text(text)?;
    let current = cfg.projects.iter().find(|p| p.name == project.name).ok_or_else(|| anyhow!("There's no project named {}.", project.name))?;
    if current.icon != project.icon {
        return Err(anyhow!("{}’s icon changed in the meantime. Kept that one.", project.name));
    }
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    let t = doc.get_mut("projects").and_then(toml_edit::Item::as_array_of_tables_mut)
        .and_then(|tables| tables.iter_mut().find(|t| t.get("name").and_then(toml_edit::Item::as_str) == Some(project.name.as_str())))
        .ok_or_else(|| anyhow!("Couldn't find {} in a [[projects]] table.", project.name))?;
    if let Some(icon) = icon {
        set_value(&mut t["icon"], icon_value(icon));
    } else {
        t.remove("icon");
    }
    let saved = doc.to_string();
    check_projects(&from_text(&saved)?.projects).map_err(anyhow::Error::msg)?;
    Ok(saved)
}

/// Sets the `[[projects]]` tables to `projects`.
fn set_projects(doc: &mut toml_edit::DocumentMut, projects: &[ProjectCfg]) {
    use toml_edit::{Array, Item, Table, Value};
    let strings = |items: &[String]| Value::Array(Array::from_iter(items.iter().map(|s| s.trim())));
    let tables: Vec<Table> = projects
        .iter()
        .map(|p| {
            let mut t = Table::new();
            t["name"] = Item::Value(Value::from(p.name.trim()));
            t["repos"] = Item::Value(strings(&p.repos));
            t["folders"] = Item::Value(strings(&p.folders));
            if let Some(icon) = &p.icon {
                t["icon"] = Item::Value(icon_value(icon));
            }
            if let Some(c) = p.chrome_profile.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["chrome_profile"] = Item::Value(Value::from(c));
            }
            if let Some(d) = p.default.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                t["default"] = Item::Value(Value::from(d));
            }
            if let Some(b) = p.default_bot.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
                t["default_bot"] = Item::Value(Value::from(b));
            }
            if let Some(d) = p.decisions.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                t["decisions"] = Item::Value(Value::from(d));
            }
            if let Some(rp) = p.routing_prompt.as_deref().map(str::trim).filter(|rp| !rp.is_empty()) {
                t["routing_prompt"] = Item::Value(Value::from(rp));
            }
            if !p.env.is_empty() {
                t["env"] = Item::Value(env_value(&p.env));
            }
            if let Some(arch) = &p.archive {
                t["archive"] = Item::Value(project_archive_value(arch));
            }
            t
        })
        .collect();
    set_tables(doc, "projects", tables);
}

/// The project whose `folders` list `path`: a repo there is in that project, whatever its

/// project lists already stays where it is. Answers the project it's in.
pub fn add_folder(folder: &str, project: Option<&str>) -> Result<String> {
    update(|text| with_folder(text, folder, project))
}

/// `text` with `folder` in a project, as `add_folder` saves it, and the project it's in.
pub fn with_folder(text: &str, folder: &str, project: Option<&str>) -> Result<(String, String)> {
    let mut cfg = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before adding a folder: {}", e.to_string().trim()))?;
    if let Some(p) = project_with_folder(&cfg.projects, &expand(folder)) {
        return Ok((text.to_string(), p.name.clone()));
    }
    let name = match project {
        Some(p) => p.trim().to_string(),
        None => Path::new(folder).file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| anyhow!("{folder} has no name to give a project."))?,
    };
    match cfg.projects.iter_mut().find(|p| p.name.trim() == name) {
        Some(p) => p.folders.push(folder.to_string()),
        None if project.is_some() => return Err(anyhow!("There's no project named {name} any more.")),
        None => cfg.projects.push(ProjectCfg { name: name.clone(), folders: vec![folder.to_string()], ..Default::default() }),
    }
    check_projects(&cfg.projects).map_err(anyhow::Error::msg)?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before adding a folder")?;
    set_projects(&mut doc, &cfg.projects);
    Ok((doc.to_string(), name))
}

fn set_privacy(doc: &mut toml_edit::DocumentMut, privacy: &PrivacyCfg) {
    use toml_edit::{Item, Table, Value};
    if *privacy == PrivacyCfg::default() && doc.get("privacy").is_none() {
        return;
    }
    if !doc.get("privacy").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{PRIVACY_COMMENT}"));
        doc.insert("privacy", Item::Table(t));
        let after = ["limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
        place_after(doc, "privacy", after);
    }
    set_value(&mut doc["privacy"]["level"], Value::from(privacy.level.as_str()));
}

fn set_boundaries(doc: &mut toml_edit::DocumentMut, boundaries: &[BoundaryCfg]) {
    use toml_edit::{Array, Item, Table, Value};
    if boundaries.is_empty() {
        doc.remove("boundaries");
        return;
    }
    let had = doc.get("boundaries").is_some();
    let rows: Vec<Table> = boundaries
        .iter()
        .map(|b| {
            let mut t = Table::new();
            t["name"] = Item::Value(Value::from(b.name.trim()));
            t["accounts"] = Item::Value(Value::Array(Array::from_iter(b.accounts.iter().map(|a| a.trim()))));
            if !b.require_commercial {
                t["require_commercial"] = Item::Value(Value::from(false));
            }
            if let Some(d) = b.decisions.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                t["decisions"] = Item::Value(Value::from(d));
            }
            if let Some(e) = b.emblems.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                t["emblems"] = Item::Value(Value::from(e));
            }
            if let Some(p) = b.privacy {
                t["privacy"] = Item::Value(Value::from(p.as_str()));
            }
            if b.session_link {
                t["session_link"] = Item::Value(Value::from(true));
            }
            if !b.chrome_profiles.is_empty() {
                t["chrome_profiles"] = Item::Value(Value::Array(Array::from_iter(b.chrome_profiles.iter().map(|p| p.trim()))));
            }
            if b.other_chrome_profiles {
                t["other_chrome_profiles"] = Item::Value(Value::from(true));
            }
            if b.send_to_machines {
                t["send_to_machines"] = Item::Value(Value::from(true));
            }
            if !b.share_teams.is_empty() {
                t["share_teams"] = Item::Value(Value::Array(Array::from_iter(b.share_teams.iter().map(|p| p.trim()))));
            }
            t
        })
        .collect();
    set_tables(doc, "boundaries", rows);
    if !had {
        if let Some(first) = doc.get_mut("boundaries").and_then(Item::as_array_of_tables_mut).and_then(|a| a.get_mut(0)) {
            first.decor_mut().set_prefix(format!("\n{BOUNDARIES_COMMENT}"));
        }
        if doc.get("routing").is_some() {
            place_before(doc, "boundaries", "routing");
        } else {
            let after = ["privacy", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(doc, "boundaries", after);
        }
    }
}

fn set_routing(doc: &mut toml_edit::DocumentMut, routing: &RoutingCfg) {
    use toml_edit::{Array, ArrayOfTables, InlineTable, Item, Table, Value};
    if *routing == RoutingCfg::default() && doc.get("routing").is_none() {
        return;
    }
    if !doc.get("routing").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{ROUTING_COMMENT}"));
        doc.insert("routing", Item::Table(t));
        let after = ["boundaries", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
        place_after(doc, "routing", after);
    }
    set_value(&mut doc["routing"]["auto"], Value::from(routing.auto.trim()));
    if !routing.prompt.trim().is_empty() || doc["routing"].get("prompt").is_some() {
        set_value(&mut doc["routing"]["prompt"], Value::from(routing.prompt.trim()));
    }
    match routing.buffer {
        Some(b) => set_value(&mut doc["routing"]["buffer"], Value::from(i64::from(b))),
        None => {
            if let Some(t) = doc["routing"].as_table_like_mut() {
                t.remove("buffer");
            }
        }
    }
    if routing.groups.is_empty() {
        if let Some(t) = doc["routing"].as_table_like_mut() {
            t.remove("groups");
        }
    } else {
        let mut tables = ArrayOfTables::new();
        for g in &routing.groups {
            let mut t = Table::new();
            t.decor_mut().set_prefix("\n");
            t["name"] = Item::Value(Value::from(g.name.trim()));
            t["strategy"] = Item::Value(Value::from(g.strategy.as_str()));
            if !g.members.is_empty() {
                let mut members = Array::new();
                for m in &g.members {
                    let mut entry = InlineTable::new();
                    entry.insert("account", Value::from(m.account.trim()));
                    if !m.model.trim().is_empty() {
                        entry.insert("model", Value::from(m.model.trim()));
                    }
                    if !m.effort.trim().is_empty() {
                        entry.insert("effort", Value::from(m.effort.trim()));
                    }
                    members.push(Value::InlineTable(entry));
                }
                t["members"] = Item::Value(Value::Array(members));
            }
            tables.push(t);
        }
        doc["routing"]["groups"] = Item::ArrayOfTables(tables);
    }
}

/// Adds `[decisions]` with its comment when the file has none: where an old `[jev]` or
/// `[router]` is, which it takes the place of, else after `[shortcuts]`.
fn place_decisions(doc: &mut toml_edit::DocumentMut) {
    use toml_edit::{Item, Table};
    if doc.get("decisions").is_some_and(Item::is_table_like) {
        return;
    }
    let mut t = Table::new();
    t.decor_mut().set_prefix(format!("\n{DECISIONS_COMMENT}"));
    doc.insert("decisions", Item::Table(t));
    let after = ["jev", "router"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
    place_after(doc, "decisions", after);
}

/// Sets `[[decisions.models]]` to `models`, or takes them out for none.
fn set_decision_models(doc: &mut toml_edit::DocumentMut, models: &[DecisionModelCfg]) {
    use toml_edit::{ArrayOfTables, Item, Table, Value};
    if models.is_empty() {
        if let Some(t) = doc["decisions"].as_table_like_mut() {
            t.remove("models");
        }
        return;
    }
    let mut tables = ArrayOfTables::new();
    for m in models {
        let mut t = Table::new();
        t.decor_mut().set_prefix("\n");
        t["name"] = Item::Value(Value::from(m.name.trim()));
        t["provider"] = Item::Value(Value::from(m.provider.trim()));
        t["model"] = Item::Value(Value::from(m.model.trim()));
        if let Some(f) = m.fallback.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            t["fallback"] = Item::Value(Value::from(f));
        }
        tables.push(t);
    }
    doc["decisions"]["models"] = Item::ArrayOfTables(tables);
}

/// Sets a value and keeps the comments and spacing around the old one.
pub(super) fn set_value(slot: &mut toml_edit::Item, new: toml_edit::Value) {
    match slot.as_value_mut() {
        Some(v) => {
            let decor = v.decor().clone();
            *v = new;
            *v.decor_mut() = decor;
        }
        None => *slot = toml_edit::Item::Value(new),
    }
}

/// Adds an empty `[name]` table with its comment when the file has none. It lands at the end,
/// which is where a new file puts `[debug]` too.
fn ensure_table(doc: &mut toml_edit::DocumentMut, name: &str, comment: &str) {
    use toml_edit::{Item, Table};
    if doc.get(name).is_some_and(Item::is_table_like) {
        return;
    }
    let mut t = Table::new();
    t.decor_mut().set_prefix(format!("\n{comment}"));
    doc.insert(name, Item::Table(t));
}

/// Replaces the `[[name]]` tables. The comment above the first one stays.
fn set_tables(doc: &mut toml_edit::DocumentMut, name: &str, rows: Vec<toml_edit::Table>) {
    use toml_edit::{ArrayOfTables, Item};
    let lead = doc
        .get(name)
        .and_then(Item::as_array_of_tables)
        .and_then(|a| a.get(0))
        .and_then(|t| t.decor().prefix().and_then(|p| p.as_str().map(str::to_string)));
    let mut tables = ArrayOfTables::new();
    for (i, mut t) in rows.into_iter().enumerate() {
        let prefix = if i == 0 { lead.clone().unwrap_or_else(|| "\n".to_string()) } else { "\n".to_string() };
        t.decor_mut().set_prefix(prefix);
        tables.push(t);
    }
    doc[name] = Item::ArrayOfTables(tables);
}

/// Optional device settings retain the values the user wrote, including explicit defaults.
fn device_options(doc: &mut toml_edit::DocumentMut, d: &DevicesCfg) {
    use toml_edit::Value;
    if !d.in_bar || doc["devices"].get("in_bar").is_some() {
        set_value(&mut doc["devices"]["in_bar"], Value::from(d.in_bar));
    }
    if d.sync_todos || doc["devices"].get("sync_todos").is_some() {
        set_value(&mut doc["devices"]["sync_todos"], Value::from(d.sync_todos));
    }
    if d.sync_dashboards || doc["devices"].get("sync_dashboards").is_some() {
        set_value(&mut doc["devices"]["sync_dashboards"], Value::from(d.sync_dashboards));
    }
    if d.port != DEFAULT_DEVICES_PORT || doc["devices"].get("port").is_some() {
        set_value(&mut doc["devices"]["port"], Value::from(d.port as i64));
    }
    if d.automations != AutomationsRank::First || doc["devices"].get("automations").is_some() {
        set_value(&mut doc["devices"]["automations"], Value::from(rank_word(d.automations)));
    }
}

const HARNESSES_COMMENT: &str = "# Per-harness defaults (`[harnesses.claude]`, `[harnesses.codex]`), inherited by each\n# account of that harness unless the account sets its own override.\n";

/// Sets the `[harnesses.<harness>]` tables to `harnesses`, value by value, so a comment beside
/// one stays: what a table no longer sets is taken out, and a table left empty with it.
/// Handles both standard tables (`[harnesses.codex]`) and inline tables (`codex = { effort = … }`).
fn set_harnesses(doc: &mut toml_edit::DocumentMut, harnesses: &BTreeMap<String, HarnessCfg>) {
    use toml_edit::{InlineTable, Item, Table, Value};
    let had = doc.get("harnesses").is_some_and(Item::is_table_like);
    if let Some(t) = doc.get_mut("harnesses").and_then(Item::as_table_like_mut) {
        let gone: Vec<String> = t.iter().map(|(k, _)| k.to_string()).filter(|k| !harnesses.get(k).is_some_and(|h| !h.is_empty())).collect();
        for k in gone {
            t.remove(&k);
        }
    }
    let entries: Vec<(&String, &HarnessCfg)> = harnesses.iter().filter(|(_, h)| !h.is_empty()).collect();
    if entries.is_empty() {
        doc.remove("harnesses");
        return;
    }
    if !had {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("harnesses", Item::Table(t));
        place_before(doc, "harnesses", "debug");
    }
    let mut comment = (!had).then_some(HARNESSES_COMMENT);
    for (key, h) in entries {
        let is_inline_root = doc["harnesses"].is_inline_table();
        let Some(root) = doc["harnesses"].as_table_like_mut() else { return };
        if !root.get(key).is_some_and(Item::is_table_like) {
            if is_inline_root {
                root.insert(key, Item::Value(Value::InlineTable(InlineTable::new())));
            } else {
                let mut t = Table::new();
                let prefix = comment.take().map_or_else(|| "\n".into(), |c| format!("\n{c}"));
                t.decor_mut().set_prefix(prefix);
                root.insert(key, Item::Table(t));
            }
        }
        let Some(table) = root.get_mut(key).and_then(Item::as_table_like_mut) else { continue };
        match h.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            Some(e) => match table.get_mut("effort") {
                Some(slot) => set_value(slot, Value::from(e)),
                None => {
                    table.insert("effort", Item::Value(Value::from(e)));
                }
            },
            None => {
                table.remove("effort");
            }
        }
    }
}

/// Sets the `[repos."github.com/…"]` tables to `repos`, value by value, so a comment beside one
/// stays: what a table no longer sets is taken out, and a table left empty with it. A file
/// without `[repos]` gets its comment over the first one.
fn set_repos(doc: &mut toml_edit::DocumentMut, repos: &BTreeMap<String, RepoCfg>) {
    use toml_edit::{Item, Table, Value};
    let had = doc.get("repos").is_some_and(Item::is_table_like);
    if let Some(t) = doc.get_mut("repos").and_then(Item::as_table_like_mut) {
        let gone: Vec<String> = t.iter().map(|(k, _)| k.to_string()).filter(|k| !repos.get(k).is_some_and(|r| !r.is_empty())).collect();
        for k in gone {
            t.remove(&k);
        }
    }
    let repos: Vec<(&String, &RepoCfg)> = repos.iter().filter(|(_, r)| !r.is_empty()).collect();
    if repos.is_empty() {
        doc.remove("repos");
        return;
    }
    if !had {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("repos", Item::Table(t));
        // Tables made here have no place in the file and follow the table before them in the
        // map: the projects, with [debug] still last.
        place_before(doc, "repos", "debug");
    }
    let text = |s: &Option<String>| s.as_deref().map(|s| Value::from(s.trim()));
    let mut comment = (!had).then_some(REPOS_COMMENT);
    for (key, r) in repos {
        let Some(root) = doc["repos"].as_table_mut() else { return };
        if !root.get(key).is_some_and(Item::is_table_like) {
            let mut t = Table::new();
            t.set_implicit(true);
            root.insert(key, Item::Table(t));
        }
        let Some(repo) = root[key.as_str()].as_table_mut() else { continue };
        let (rv, own) = (&r.reviews, &r.reviews.own);
        let reviews = [
            ("auto", rv.auto.map(Value::from)),
            ("account", text(&rv.account)),
            ("model", text(&rv.model)),
            ("effort", text(&rv.effort)),
            ("other_harness", rv.other_harness.map(Value::from)),
            ("drafts", rv.drafts.map(Value::from)),
            ("prompt", text(&rv.prompt)),
            ("post", rv.post.map(|v| Value::from(v.as_str()))),
            ("submit", rv.submit.map(|v| Value::from(v.as_str()))),
            ("verify", rv.verify.map(Value::from)),
            ("verify_account", text(&rv.verify_account)),
            ("verify_model", text(&rv.verify_model)),
        ];
        let own_values = [
            ("auto", own.auto.map(Value::from)),
            ("account", text(&own.account)),
            ("model", text(&own.model)),
            ("effort", text(&own.effort)),
            ("other_harness", own.other_harness.map(Value::from)),
            ("prompt", text(&own.prompt)),
            ("send", own.send.map(Value::from)),
            ("send_comments", own.send_comments.map(Value::from)),
            ("max_rounds", own.max_rounds.map(|v| Value::from(i64::from(v)))),
            ("drafts", own.drafts.map(Value::from)),
        ];
        let prs = [
            ("nudge_by_default", r.pull_requests.nudge_by_default.map(Value::from)),
            ("nudge_about", r.pull_requests.nudge_about.map(|v| Value::from(v.as_str()))),
            ("triage_nudges", r.pull_requests.triage_nudges.map(Value::from)),
            ("nudge_bots", r.pull_requests.nudge_bots.as_ref().map(|v| Value::Array(toml_edit::Array::from_iter(v.iter().map(|b| b.trim()))))),
            ("rerequest_after_fixes", r.pull_requests.rerequest_after_fixes.map(Value::from)),
            ("reviews_first", r.pull_requests.reviews_first.map(Value::from)),
        ];
        // `reviews` holds `own`, so it's made for an `own` value alone; with no value of its own
        // it has no header of its own either.
        let own_any = own_values.iter().any(|(_, v)| v.is_some());
        if let Some(t) = sync_table(repo, "reviews", &reviews, &mut comment, own_any) {
            sync_table(t, "own", &own_values, &mut comment, false);
            if t.get("own").and_then(Item::as_table).is_some_and(Table::is_empty) {
                t.remove("own");
            }
            let values = t.iter().any(|(_, item)| !item.is_table());
            t.set_implicit(!values);
            if t.is_empty() {
                repo.remove("reviews");
            }
        }
        sync_table(repo, "pull_requests", &prs, &mut comment, false);
        if repo.get("pull_requests").and_then(Item::as_table).is_some_and(Table::is_empty) {
            repo.remove("pull_requests");
        }
    }
}

/// `parent`'s table `name` with each of `values` set, or taken out where it's none: added when
/// something's set, or `inner` (a table inside it has something), with `comment` over the first
/// header written; left alone when it isn't there and nothing is. The table, unless it's not there.
fn sync_table<'a>(parent: &'a mut toml_edit::Table, name: &str, values: &[(&str, Option<toml_edit::Value>)], comment: &mut Option<&str>, inner: bool) -> Option<&'a mut toml_edit::Table> {
    use toml_edit::{Item, Table};
    let any = values.iter().any(|(_, v)| v.is_some());
    if !parent.get(name).is_some_and(Item::is_table) {
        if !any && !inner {
            return None;
        }
        let mut t = Table::new();
        // A table with no value of its own has no header: the comment goes over the next one.
        if any {
            t.decor_mut().set_prefix(format!("\n{}", comment.take().unwrap_or_default()));
        }
        parent.insert(name, Item::Table(t));
    }
    let t = parent[name].as_table_mut()?;
    for (key, v) in values {
        match v {
            Some(v) => set_value(&mut t[*key], v.clone()),
            None => {
                t.remove(key);
            }
        }
    }
    Some(t)
}


fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| q(s)).collect::<Vec<_>>().join(", "))
}

/// Renders the config with comments, so the file explains itself.
pub fn render(cfg: &Config) -> String {
    let mut s = String::new();
    s.push_str("# Codealong settings. Codealong watches this file and applies changes when you save it.\n\n");
    s.push_str("# Folders searched for repos, three levels deep.\n");
    s.push_str(&format!("scan = {}\n\n", list(&cfg.scan)));
    s.push_str(APPS_COMMENT);
    s.push_str("[apps]\n");
    s.push_str(&format!("terminal = {}\n", q(&cfg.apps.terminal)));
    s.push_str(&format!("editor = {}\n", q(&cfg.apps.editor)));
    if !cfg.apps.browser.trim().is_empty() {
        s.push_str(&format!("browser = {}\n", q(cfg.apps.browser.trim())));
    }
    s.push_str(&format!("new_terminal = {}\n", q(cfg.apps.new_terminal.as_str())));
    if cfg.apps.move_pointer {
        s.push_str("move_pointer = true\n");
    }
    if cfg.apps.close_command_tabs_after != CLOSE_COMMAND_TABS_AFTER {
        s.push_str(&format!("close_command_tabs_after = {}\n", cfg.apps.close_command_tabs_after));
    }
    if cfg.apps.tmux != TmuxUse::default() {
        s.push_str(&format!("tmux = {}\n", q(cfg.apps.tmux.as_str())));
    }
    if cfg.apps.run_in != RunIn::default() {
        s.push_str(&format!("run_in = {}\n", q(cfg.apps.run_in.as_str())));
    }
    s.push('\n');
    s.push_str(APPEARANCE_COMMENT);
    s.push_str("[appearance]\n");
    s.push_str(&format!("theme = {}\n", q(cfg.appearance.theme.as_str())));
    if cfg.appearance.zoom != crate::zoom_scale::ACTUAL {
        s.push_str(&format!("zoom = {}\n", cfg.appearance.zoom));
    }
    if cfg.appearance.glass != default_glass() {
        s.push_str(&format!("glass = {}\n", cfg.appearance.glass));
    }
    if cfg.appearance.show_keys != default_show_keys() {
        s.push_str(&format!("show_keys = {}\n", cfg.appearance.show_keys));
    }
    if cfg.appearance.tools != ToolDisplay::default() {
        s.push_str(&format!("tools = {}\n", q(cfg.appearance.tools.as_str())));
    }
    s.push('\n');
    s.push_str(&shortcuts_comment());
    s.push_str("[shortcuts]\n");
    s.push_str(&format!("quick_panel = {}\n", q(&cfg.shortcuts.quick_panel)));
    s.push_str(&format!("chat = {}\n", q(&cfg.shortcuts.chat)));
    s.push_str(&format!("waiting = {}\n", q(&cfg.shortcuts.waiting)));
    s.push_str(&format!("improve = {}\n", q(&cfg.shortcuts.improve)));
    s.push_str(&format!("main_window = {}\n", q(&cfg.shortcuts.main_window)));
    if cfg.experimental.voice || cfg.shortcuts.talk != default_talk() || cfg.shortcuts.talk_orchestrator != default_talk_orchestrator() || cfg.shortcuts.listen != default_listen() {
        s.push_str(&format!("talk = {}\n", q(&cfg.shortcuts.talk)));
        s.push_str(&format!("talk_orchestrator = {}\n", q(&cfg.shortcuts.talk_orchestrator)));
        s.push_str(&format!("listen = {}\n", q(&cfg.shortcuts.listen)));
    }
    if cfg.decisions != DecisionsCfg::default() {
        let d = &cfg.decisions;
        s.push('\n');
        s.push_str(DECISIONS_COMMENT);
        s.push_str("[decisions]\n");
        if d.default.trim() != default_decider() {
            s.push_str(&format!("default = {}\n", q(d.default.trim())));
        }
        s.push_str(&format!("quick_panel = {}\n", d.quick_panel));
        s.push_str(&format!("sessions = {}\n", d.sessions));
        s.push_str(&format!("todos = {}\n", d.todos));
        s.push_str(&format!("pull_requests = {}\n", d.pull_requests));
        if d.prompts {
            s.push_str("prompts = true\n");
        }
        for m in &d.models {
            s.push_str(&format!("\n[[decisions.models]]\nname = {}\nprovider = {}\nmodel = {}\n", q(m.name.trim()), q(m.provider.trim()), q(m.model.trim())));
            if let Some(f) = m.fallback.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
                s.push_str(&format!("fallback = {}\n", q(f)));
            }
        }
    }
    if cfg.emblems != EmblemsCfg::default() {
        let e = &cfg.emblems;
        s.push('\n');
        s.push_str(EMBLEMS_COMMENT);
        s.push_str("[emblems]\n");
        s.push_str(&format!("kind = {}\n", q(e.kind.as_str())));
        if !e.account.trim().is_empty() {
            s.push_str(&format!("account = {}\n", q(e.account.trim())));
        }
        if !e.prompt.trim().is_empty() {
            s.push_str(&format!("prompt = {}\n", q(e.prompt.trim())));
        }
    }
    s.push('\n');
    s.push_str(SEARCH_COMMENT);
    s.push_str("[search]\n");
    s.push_str(&format!("days = {}\n", cfg.search.days));
    if cfg.devices != DevicesCfg::default() {
        let d = &cfg.devices;
        s.push('\n');
        s.push_str(DEVICES_COMMENT);
        s.push_str("[devices]\n");
        s.push_str(&format!("enabled = {}\n", d.enabled));
        if !d.name.is_empty() {
            s.push_str(&format!("name = {}\n", q(&d.name)));
        }
        s.push_str(&format!("tailscale = {}\n", d.tailscale));
        s.push_str(&format!("iroh = {}\n", d.iroh));
        s.push_str(&format!("remote_control = {}\n", d.remote_control));
        if !d.in_bar {
            s.push_str("in_bar = false\n");
        }
        let sync = [("sync_todos", d.sync_todos), ("sync_dashboards", d.sync_dashboards)];
        for (name, _) in sync.into_iter().filter(|(_, on)| *on) {
            s.push_str(&format!("{name} = true\n"));
        }
        if d.port != DEFAULT_DEVICES_PORT {
            s.push_str(&format!("port = {}\n", d.port));
        }
        if d.automations != AutomationsRank::First {
            s.push_str(&format!("automations = {}\n", q(rank_word(d.automations))));
        }
    }
    if cfg.updates != UpdatesCfg::default() {
        s.push('\n');
        s.push_str(UPDATES_COMMENT);
        s.push_str("[updates]\n");
        s.push_str(&format!("check = {}\n", cfg.updates.check));
        if cfg.updates.hold {
            s.push_str("hold = true\n");
        }
    }
    if cfg.limits != LimitsCfg::default() {
        s.push('\n');
        s.push_str(LIMITS_COMMENT);
        s.push_str("[limits]\n");
        s.push_str(&format!("when_hit = {}\n", q(cfg.limits.when_hit.as_str())));
        s.push_str(&format!("continue_when_lifted = {}\n", cfg.limits.continue_when_lifted));
        if !cfg.limits.use_expiring_resets {
            s.push_str("use_expiring_resets = false\n");
        }
    }
    if cfg.privacy != PrivacyCfg::default() {
        s.push('\n');
        s.push_str(PRIVACY_COMMENT);
        s.push_str("[privacy]\n");
        s.push_str(&format!("level = {}\n", q(cfg.privacy.level.as_str())));
    }
    if !cfg.boundaries.is_empty() {
        let mut boundaries = toml_edit::DocumentMut::new();
        set_boundaries(&mut boundaries, &cfg.boundaries);
        s.push_str(&boundaries.to_string());
    }
    if cfg.routing != RoutingCfg::default() {
        let mut routing = toml_edit::DocumentMut::new();
        set_routing(&mut routing, &cfg.routing);
        s.push_str(&routing.to_string());
    }
    let mut paging = toml_edit::DocumentMut::new();
    set_paging(&mut paging, cfg.paging.as_ref());
    set_notifications(&mut paging, &cfg.notifications);
    s.push_str(&paging.to_string());
    if cfg.sessions != SessionsCfg::default() {
        s.push('\n');
        s.push_str(SESSIONS_COMMENT);
        s.push_str("[sessions]\n");
        s.push_str(&format!("block_flagged_sessions = {}\n", cfg.sessions.block_flagged_sessions));
        s.push_str(&format!("continue_after_network_error = {}\n", cfg.sessions.continue_after_network_error));
        s.push_str(&format!("continue_after_restart = {}\n", cfg.sessions.continue_after_restart));
        s.push_str(&format!("resume_for_sessions_it_started = {}\n", cfg.sessions.resume_for_sessions_it_started));
        s.push_str(&format!("resume_for_any_session = {}\n", cfg.sessions.resume_for_any_session));
        s.push_str(&format!("resume_for_pr_news = {}\n", cfg.sessions.resume_for_pr_news));
        s.push_str(&format!("live_replies = {}\n", cfg.sessions.live_replies));
        if !cfg.sessions.continue_after_sign_in {
            s.push_str("continue_after_sign_in = false\n");
        }
        if cfg.sessions.hibernate_after != 0 {
            s.push_str(&format!("hibernate_after = {}\n", cfg.sessions.hibernate_after));
        }
        if cfg.sessions.keep_done_worktrees != SessionsCfg::default().keep_done_worktrees {
            s.push_str(&format!("keep_done_worktrees = {}\n", cfg.sessions.keep_done_worktrees));
        }
        if cfg.sessions.keep_conversations != 0 {
            s.push_str(&format!("keep_conversations = {}\n", cfg.sessions.keep_conversations));
        }
        if !cfg.sessions.keep_conversations_for.is_empty() {
            s.push_str(&format!("keep_conversations_for = {}\n", days_value(&cfg.sessions.keep_conversations_for)));
        }
        s.push_str(&format!("show_started = {}\n", cfg.sessions.show_started));
        for (key, word, _) in super::sessions::moves(&cfg.sessions).into_iter().filter(|(_, word, default)| word != default) {
            s.push_str(&format!("{key} = {}\n", q(word)));
        }
        s.push_str(&env_line(&cfg.sessions.env));
    }
    if cfg.reviews != ReviewsCfg::default() {
        s.push('\n');
        s.push_str(REVIEWS_COMMENT);
        s.push_str("[reviews]\n");
        s.push_str(&format!("auto = {}\n", cfg.reviews.auto));
        s.push_str(&format!("account = {}\n", q(cfg.reviews.account.trim())));
        s.push_str(&format!("model = {}\n", q(cfg.reviews.model.trim())));
        if !cfg.reviews.effort.trim().is_empty() {
            s.push_str(&format!("effort = {}\n", q(cfg.reviews.effort.trim())));
        }
        s.push_str(&format!("prompt = {}\n", toml_edit::Value::from(cfg.reviews.prompt.trim())));
        s.push_str(&format!("start = {}\n", q(cfg.reviews.start.as_str())));
        s.push_str(&format!("post = {}\n", q(cfg.reviews.post.as_str())));
        s.push_str(&format!("submit = {}\n", q(cfg.reviews.submit.as_str())));
        if !cfg.reviews.other_harness {
            s.push_str("other_harness = false\n");
        }
        if !cfg.reviews.drafts {
            s.push_str("drafts = false\n");
        }
        if !cfg.reviews.verify {
            s.push_str("verify = false\n");
        }
        if !cfg.reviews.verify_account.trim().is_empty() {
            s.push_str(&format!("verify_account = {}\n", q(cfg.reviews.verify_account.trim())));
        }
        if !cfg.reviews.verify_model.trim().is_empty() {
            s.push_str(&format!("verify_model = {}\n", q(cfg.reviews.verify_model.trim())));
        }
        let own = &cfg.reviews.own;
        if *own != OwnReviewsCfg::default() {
            s.push('\n');
            s.push_str(OWN_REVIEWS_COMMENT);
            s.push_str("[reviews.own]\n");
            s.push_str(&format!("auto = {}\n", own.auto));
            s.push_str(&format!("account = {}\n", q(own.account.trim())));
            s.push_str(&format!("model = {}\n", q(own.model.trim())));
            if !own.effort.trim().is_empty() {
                s.push_str(&format!("effort = {}\n", q(own.effort.trim())));
            }
            s.push_str(&format!("prompt = {}\n", toml_edit::Value::from(own.prompt.trim())));
            s.push_str(&format!("send = {}\n", own.send));
            if own.send_comments {
                s.push_str("send_comments = true\n");
            }
            if own.max_rounds != default_own_max_rounds() {
                s.push_str(&format!("max_rounds = {}\n", own.max_rounds));
            }
            s.push_str(&format!("drafts = {}\n", own.drafts));
            if !own.other_harness {
                s.push_str("other_harness = false\n");
            }
        }
    }
    if cfg.pull_requests != PullRequestsCfg::default() {
        s.push('\n');
        s.push_str(PULL_REQUESTS_COMMENT);
        s.push_str("[pull_requests]\n");
        s.push_str(&format!("nudge_by_default = {}\n", cfg.pull_requests.nudge_by_default));
        s.push_str(&format!("nudge_about = {}\n", q(cfg.pull_requests.nudge_about.as_str())));
        if !cfg.pull_requests.triage_nudges {
            s.push_str("triage_nudges = false\n");
        }
        if !cfg.pull_requests.nudge_bots.is_empty() {
            s.push_str(&format!("nudge_bots = [{}]\n", cfg.pull_requests.nudge_bots.iter().map(|b| q(b.trim())).collect::<Vec<_>>().join(", ")));
        }
        s.push_str(&format!("rerequest_after_fixes = {}\n", cfg.pull_requests.rerequest_after_fixes));
        s.push_str(&format!("reviews_first = {}\n", cfg.pull_requests.reviews_first));
    }
    if cfg.queue != QueueCfg::default() {
        s.push('\n');
        s.push_str(QUEUE_COMMENT);
        s.push_str("[queue]\n");
        s.push_str(&format!("order = [{}]\n", cfg.queue.order.iter().map(|k| q(k)).collect::<Vec<_>>().join(", ")));
        s.push_str(&format!("due_within = {}\n", cfg.queue.due_within));
        s.push_str(&format!("newest_first = {}\n", cfg.queue.newest_first));
    }
    s.push('\n');
    s.push_str(&sounds_comment());
    s.push_str("[sounds]\n");
    s.push_str(&format!("needs_you = {}\n", q(&cfg.sounds.needs_you)));
    s.push_str(&format!("your_turn = {}\n", q(&cfg.sounds.your_turn)));
    s.push_str(&format!("review_requested = {}\n", q(&cfg.sounds.review_requested)));
    s.push_str(&format!("meeting = {}\n", q(&cfg.sounds.meeting)));
    s.push_str(&format!("volume = {}\n", cfg.sounds.volume));
    if cfg.experimental != ExperimentalCfg::default() {
        s.push('\n');
        s.push_str(EXPERIMENTAL_COMMENT);
        s.push_str("[experimental]\n");
        s.push_str(&format!("boards = {}\n", cfg.experimental.boards));
        for (k, v) in [("voice", cfg.experimental.voice), ("analytics", cfg.experimental.analytics), ("experiments", cfg.experimental.experiments), ("dashboards", cfg.experimental.dashboards)] {
            if v {
                s.push_str(&format!("{k} = true\n"));
            }
        }
    }
    if cfg.voice != VoiceCfg::default() {
        s.push('\n');
        s.push_str(VOICE_COMMENT);
        s.push_str("[voice]\n");
        s.push_str(&format!("locale = {}\n", q(&cfg.voice.locale)));
        s.push_str(&format!("send_on_release = {}\n", cfg.voice.send_on_release));
        s.push_str(&format!("tell_every = {}\n", cfg.voice.tell_every));
        s.push_str(&format!("meetings = {}\n", cfg.voice.meetings));
        s.push_str(&format!("meetings_folder = {}\n", q(&cfg.voice.meetings_folder)));
        s.push_str(&format!("meeting_account = {}\n", q(&cfg.voice.meeting_account)));
        s.push_str(&format!("meeting_model = {}\n", q(&cfg.voice.meeting_model)));
        s.push_str(&format!("meeting_lead = {}\n", cfg.voice.meeting_lead));
        s.push_str(&format!("meeting_countdown = {}\n", cfg.voice.meeting_countdown));
        s.push_str(&format!("meeting_calendars_off = {}\n", list(&cfg.voice.meeting_calendars_off)));
    }
    s.push_str("\n# Harness accounts. `name` is what you type and what the board shows.\n# `start` is where new sessions start: \"terminal\", \"background\", \"claude-app\", \"codex-app\" or \"codealong\". Make default in the quick panel sets it.\n# `acp`: the command that runs the account's Agent Client Protocol adapter, for sessions Codealong runs itself.\n# `usage_cap`: where Auto and routing groups pass over this account for one with more room (1 to 100 percent; default 90).\n# `monthly`: what its plan costs you a month, in dollars; `per_token = true`: it pays for each token\n# at API prices. The Analytics window counts both as paid.\n# `disabled = true`: Codealong starts nothing on it and leaves it out of the usage bar; its sessions still show.\n# `chrome_profile`: the Chrome profile signed in to it, where the pages its sessions make (Claude's artifacts) open.\n");
    for a in &cfg.accounts {
        s.push_str("\n[[accounts]]\n");
        s.push_str(&format!("name = {}\n", q(&a.name)));
        s.push_str(&format!("harness = {}\n", q(&a.harness)));
        s.push_str(&format!("home = {}\n", q(&a.home)));
        if let Some(c) = &a.command {
            s.push_str(&format!("command = {}\n", q(c)));
        }
        if let Some(p) = &a.start {
            s.push_str(&format!("start = {}\n", q(p)));
        }
        if let Some(c) = &a.acp {
            s.push_str(&format!("acp = {}\n", q(c)));
        }
        if let Some(m) = a.monthly {
            s.push_str(&format!("monthly = {m:?}\n"));
        }
        if a.per_token {
            s.push_str("per_token = true\n");
        }
        if a.disabled {
            s.push_str("disabled = true\n");
        }
        if let Some(cap) = a.usage_cap {
            s.push_str(&format!("usage_cap = {cap}\n"));
        }
        if let Some(c) = &a.chrome_profile {
            s.push_str(&format!("chrome_profile = {}\n", q(c)));
        }
        if let Some(e) = a.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            s.push_str(&format!("effort = {}\n", q(e)));
        }
    }
    if cfg.harnesses.values().any(|h| !h.is_empty()) {
        let mut harnesses = toml_edit::DocumentMut::new();
        set_harnesses(&mut harnesses, &cfg.harnesses);
        s.push_str(&harnesses.to_string());
    }
    s.push_str("\n# Projects group repos (by pattern) and plain folders.\n");
    let mut projects = toml_edit::DocumentMut::new();
    set_projects(&mut projects, &cfg.projects);
    s.push_str(&projects.to_string());
    s.push_str(&transcript_archive_section(&cfg.transcript_archive));
    if !cfg.repos.is_empty() {
        let mut repos = toml_edit::DocumentMut::new();
        set_repos(&mut repos, &cfg.repos);
        s.push_str(&repos.to_string());
    }
    if cfg.aside != AsideCfg::default() {
        s.push('\n');
        s.push_str(ASIDE_COMMENT);
        s.push_str("[aside]\n");
        s.push_str(&format!("enabled = {}\n", cfg.aside.enabled));
        if !cfg.aside.exclude.is_empty() {
            let ids = cfg.aside.exclude.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(", ");
            s.push_str(&format!("exclude = [{ids}]\n"));
        }
        if let Some(c) = cfg.aside.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            s.push_str(&format!("command = {}\n", q(c)));
        }
    }
    if cfg.browser != BrowserCfg::default() {
        s.push('\n');
        s.push_str(BROWSER_COMMENT);
        s.push_str("[browser]\n");
        s.push_str(&format!("devtools_mcp = {}\n", cfg.browser.devtools_mcp));
        if cfg.browser.allow_own_connections {
            s.push_str("allow_own_connections = true\n");
        }
        if !cfg.browser.chrome_profiles.is_empty() {
            s.push_str(&format!("chrome_profiles = [{}]\n", cfg.browser.chrome_profiles.iter().map(|p| q(p)).collect::<Vec<_>>().join(", ")));
        }
    }
    s.push('\n');
    s.push_str(&debug_comment());
    s.push_str("[debug]\n");
    s.push_str(&format!("perf_log = {}\n", cfg.debug.perf_log));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProjectPicture;

    #[test]
    fn project_icon_edits_keep_other_settings_and_refuse_a_stale_drawing() {
        let text = "[[projects]]\nname = 'Atlas' # keep\nfolders = ['~/atlas']\n\n[[projects]]\nname = 'Northwind'\n";
        let project = &from_text(text).unwrap().projects[0];
        let icon = ProjectPicture { picture: "0123456789abcdef.png".into(), dark_picture: Some("fedcba9876543210.png".into()), monochrome: true };
        assert_eq!(icon.files().collect::<Vec<_>>(), ["0123456789abcdef.png", "fedcba9876543210.png"]);
        let chosen = with_project_icon(text, project, Some(&icon)).unwrap();
        let cfg = from_text(&chosen).unwrap();
        assert_eq!(cfg.projects[0].icon.as_ref(), Some(&icon));
        assert_eq!(cfg.projects[1].icon, None);
        assert_eq!(from_text(&render(&cfg)).unwrap().projects, cfg.projects);
        assert_eq!(from_text(&with_config(text, &cfg).unwrap()).unwrap().projects, cfg.projects);
        assert!(with_project_icon(&chosen, project, None).is_err());
        assert_eq!(with_project_icon(&chosen, &cfg.projects[0], None).unwrap(), text);
        let invalid = ProjectPicture { dark_picture: Some("../other.png".into()), ..icon.clone() };
        assert!(with_project_icon(text, project, Some(&invalid)).is_err());
        let invalid = ProjectPicture { picture: "../other.png".into(), dark_picture: None, monochrome: false };
        assert!(with_project_icon(text, project, Some(&invalid)).is_err());
        assert!(with_project_icon("", project, Some(&icon)).is_err());
    }
}
