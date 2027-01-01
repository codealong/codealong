//! Commented `config.toml` renderer (`render`), used on first run and whenever Codealong writes a
//! fresh config file with explanations for every section.

use super::edit::{
    days_value, debug_comment, env_line, set_boundaries, set_harnesses, set_notifications,
    set_paging, set_projects, set_repos, set_routing, shortcuts_comment, sounds_comment,
    transcript_archive_section, APPEARANCE_COMMENT, APPS_COMMENT, ASIDE_COMMENT, BROWSER_COMMENT,
    DECISIONS_COMMENT, DEVICES_COMMENT, EMBLEMS_COMMENT, EXPERIMENTAL_COMMENT, LIMITS_COMMENT,
    OWN_REVIEWS_COMMENT, PRIVACY_COMMENT, PULL_REQUESTS_COMMENT, QUEUE_COMMENT, REVIEWS_COMMENT,
    SEARCH_COMMENT, SESSIONS_COMMENT, UPDATES_COMMENT, VOICE_COMMENT,
};
use super::{
    default_decider, default_glass, default_listen, default_show_keys, default_talk,
    default_talk_orchestrator, rank_word, reviews::default_own_max_rounds, AsideCfg,
    AutomationsRank, BrowserCfg, Config, DecisionsCfg, DevicesCfg, EmblemsCfg, ExperimentalCfg,
    LimitsCfg, OwnReviewsCfg, PrivacyCfg, PullRequestsCfg, QueueCfg, ReviewsCfg, RoutingCfg, RunIn,
    SessionsCfg, TmuxUse, ToolDisplay, UpdatesCfg, VoiceCfg, CLOSE_COMMAND_TABS_AFTER,
    DEFAULT_DEVICES_PORT,
};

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
