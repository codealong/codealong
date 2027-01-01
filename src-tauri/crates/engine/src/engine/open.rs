//! Opening things where they live, as a click in a window does: a lane's target (a session in
//! its terminal or its app, a folder in your editor or a new terminal, a PR on GitHub), a web
//! link in the browser profile it belongs in, config.toml and a repo's team file in your editor.
//! Free functions over a board read once, with nothing of the engine's thread in them: the app's
//! commands call them on its copy of the board (lib.rs), `Handle::open` on the engine's, and
//! `--snapshot --open` and `--link` on a board read once.

use super::*;

/// Your editor (`[apps] editor`), as the board names it: Cursor, `config.rs`'s default, until
/// the board has one.
pub fn your_editor(b: &Board) -> config::Profile {
    if b.apps.editor_id.is_empty() {
        return config::Profile { id: "cursor".into(), name: editors::name("cursor") };
    }
    config::Profile { id: b.apps.editor_id.clone(), name: b.apps.editor.clone() }
}

/// Your terminal (`[apps] terminal`), as the board names it: the OS default until the board has
/// one.
pub fn your_terminal(b: &Board) -> config::Profile {
    if b.apps.terminal_id.is_empty() {
        let id = launch::default_terminal();
        return config::Profile { id: id.into(), name: launch::terminal_name(id) };
    }
    config::Profile { id: b.apps.terminal_id.clone(), name: b.apps.terminal.clone() }
}

/// Opens a new terminal in your terminal app at `path`, or at its parent folder when `path` is a
/// file, placed beside the same repo or project as `[apps] new_terminal` says.
pub fn terminal_at_file(b: &Board, path: &Path) -> Result<()> {
    let folder = launch::folder_of_file(path)?;
    let near = board::terminal_neighbours(&b.lanes, &folder);
    let place = launch::Placement { new_terminal: b.apps.new_terminal, near: &near, behind: false, label: None };
    launch::terminal_open(&your_terminal(b).id, place, &folder, None)
}

/// Opens config.toml in your editor.
pub fn open_config(b: &Board) -> Result<()> {
    editors::open(&your_editor(b).id, &config::config_path())
}

/// Opens an account's harness settings file (or its config folder when the file hasn't been
/// created yet) in your editor.
pub fn open_account_settings(b: &Board, account: &str) -> Result<()> {
    let cfg = config::current()?;
    let acct = cfg.accounts.iter().find(|a| a.name == account).ok_or_else(|| anyhow!("There's no account named {account}."))?;
    let target = crate::harness::of(acct)
        .and_then(|h| h.settings_path(acct))
        .ok_or_else(|| anyhow!("{account} has no settings file Codealong knows."))?;
    let open_path = if target.exists() {
        target
    } else if let Some(parent) = target.parent().filter(|p| p.is_dir()) {
        parent.to_path_buf()
    } else {
        bail!("{} isn't there yet.", tilde(&target));
    };
    editors::open(&your_editor(b).id, &open_path)
}

/// Opens repo `slug`'s team file as its main checkout here has it, in your editor.
pub fn open_team_file(b: &Board, slug: &str) -> Result<()> {
    let lanes = b.lanes.iter().filter(|l| l.device.is_none() && l.repo_slug.as_deref() == Some(slug));
    let root = lanes.clone().find(|l| l.origin == Origin::Main).or_else(|| lanes.clone().next()).map(|l| PathBuf::from(&l.path));
    let root = root.ok_or_else(|| anyhow!("There's no checkout of {slug} on this machine."))?;
    let file = root.join(teamfile::FILE);
    if !file.is_file() {
        bail!("{} has no {}.", tilde(&root), teamfile::FILE);
    }
    editors::open(&your_editor(b).id, &file)
}

/// Opens `url` in the configured `[apps] browser` when set, else the OS default browser.
fn open_in_configured_browser(url: &str, browser: &str) -> Result<()> {
    match chrome::Browser::from_id(browser) {
        Some(browser) => chrome::open_page_in(url, browser).or_else(|e| {
            eprintln!("Opening {url} in the default browser: {e:#}");
            launch::open_url(url)
        }),
        None => launch::open_url(url),
    }
}

/// Opens a web link where `link_opens` says. A profile the browser no longer has opens the link in
/// the default browser rather than not at all: a link's click has nowhere to say why, and the
/// preview's own Open and `codealong config check` say it.
pub fn open_link(b: &Board, url: &str) -> Result<()> {
    let cfg = config::current().unwrap_or_default();
    let opened = match link_opens(b, &cfg.accounts, url) {
        LinkOpens::Preview(lane) => open_as_preview(url, &lane, &cfg.apps.browser),
        LinkOpens::Account { account, profile } => account_profile(&account, &profile).and_then(|p| chrome::open(url, &p)),
        LinkOpens::Default => return open_in_configured_browser(url, &cfg.apps.browser),
    };
    opened.or_else(|e| {
        eprintln!("Opening {url} in the default browser: {e:#}");
        open_in_configured_browser(url, &cfg.apps.browser)
    })
}

/// Opens a web link a session on `account` asks you to open (an MCP server's sign-in,
/// `Pending::link`) in the browser profile signed in to that account (`chrome_profile`), where
/// signing in is signing that account in; with none, or one the browser no longer has, where any
/// other link opens (`open_link`).
pub fn open_link_for(b: &Board, url: &str, account: &str) -> Result<()> {
    let cfg = config::current().unwrap_or_default();
    let named = cfg.accounts.iter().find(|a| a.name == account).and_then(|a| a.chrome_profile.as_deref()).map(str::trim).filter(|p| !p.is_empty());
    let Some(name) = named else { return open_link(b, url) };
    account_profile(account, name).and_then(|p| chrome::open(url, &p)).or_else(|e| {
        eprintln!("Opening {url} where links open: {e:#}");
        open_link(b, url)
    })
}

/// Where a click on a web link opens it (`open_link`), by what it's a link to.
pub enum LinkOpens {
    /// Into a worktree's app whose preview opens in a Chrome profile: there, so the app has that
    /// profile's sign-in (`board::app_of_link`).
    Preview(Lane),
    /// A page a session made, whose account names a Chrome profile (`AccountCfg::chrome_profile`):
    /// there, where you're signed in to that account and can see it (`board::sessions_with_page`).
    Account { account: String, profile: String },
    /// Anything else: the default browser.
    Default,
}

/// Where a click on `url` opens it. When sessions on more than one account made the page, the
/// one that last did something with it and has a profile decides.
pub fn link_opens(board: &Board, accounts: &[config::AccountCfg], url: &str) -> LinkOpens {
    if let Some(lane) = board::app_of_link(&board.lanes, url) {
        return LinkOpens::Preview(lane.clone());
    }
    let profile_of = |name: &str| accounts.iter().find(|a| a.name == name)?.chrome_profile.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string);
    crate::harness::sessions_with_page(&board.lanes, url).into_iter().find_map(|s| Some(LinkOpens::Account { account: s.account.clone(), profile: profile_of(&s.account)? })).unwrap_or(LinkOpens::Default)
}

/// The Chrome profile an account names, or why Chrome has none by that name.
pub fn account_profile(account: &str, name: &str) -> Result<chrome::Profile> {
    chrome::resolve(name).map_err(|e| anyhow!("{e} It's set for {account} in config.toml."))
}

/// Opens a lane's target where it lives (`open_on`), and keeps an editor picked from an Open in
/// menu as yours. The session it opened, when it opened one that's now seen: where it lives shows
/// nothing of what a side conversation answered, which goes on waiting for a window of
/// Codealong's to show it. See *Surfaces*, Open where it lives.
pub fn open_here(board: &Board, lane_id: &str, target_id: &str) -> Result<Option<String>> {
    open_here_with(board, None, lane_id, target_id)
}

/// Like `open_here`, also resolving archived sessions from `archived` when a session target isn't
/// in `board.lanes`.
pub fn open_here_with(board: &Board, archived: Option<&crate::archived::ArchivedIndex>, lane_id: &str, target_id: &str) -> Result<Option<String>> {
    open_here_with_restore(board, archived, lane_id, target_id, |account, s| {
        harness::adapter(s.harness).archive(account, &s.id, false).map(|_| ())
    })
}

/// Like `open_here_with`, using `restore` to unarchive a resumed archived session (so server and
/// desktop callers run Codealong's full unarchive path — clearing the archive marker, refreshing
/// readers, and canceling any pending ACP close — after account and CLI checks pass).
pub fn open_here_with_restore(
    board: &Board,
    archived: Option<&crate::archived::ArchivedIndex>,
    lane_id: &str,
    target_id: &str,
    restore: impl FnOnce(&config::AccountCfg, &crate::model::Session) -> Result<()>,
) -> Result<Option<String>> {
    let opened = open_with_home_and_restore(board, archived, &*config::current()?, lane_id, target_id, &crate::util::home(), restore)?;
    // Another editor picked from an Open in menu is the one Open in <editor> uses from then on, as
    // Codex's Open button remembers its last. The watcher publishes the change.
    if let Some(id) = target_id.strip_prefix("l|editor|").filter(|id| *id != board.apps.editor_id) {
        if let Err(e) = config::save_editor(id) {
            eprintln!("Couldn't save the editor: {e:#}");
        }
    }
    Ok(opened.filter(|key| {
        let side = board
            .session(key)
            .or_else(|| archived.and_then(|a| a.get(key)))
            .is_some_and(|(_, s)| s.side_answer.is_some());
        !side
    }))
}

/// Opens a lane's target on `board`. Returns the key of the session it opened, if any.
pub fn open_on(board: &Board, lane_id: &str, target_id: &str) -> Result<Option<String>> {
    open_on_with(board, None, lane_id, target_id)
}

/// Like `open_on`, also resolving archived sessions from `archived`.
pub fn open_on_with(board: &Board, archived: Option<&crate::archived::ArchivedIndex>, lane_id: &str, target_id: &str) -> Result<Option<String>> {
    open_with(board, archived, &*config::current()?, lane_id, target_id)
}

fn open_with(board: &Board, archived: Option<&crate::archived::ArchivedIndex>, cfg: &config::Config, lane_id: &str, target_id: &str) -> Result<Option<String>> {
    open_with_home(board, archived, cfg, lane_id, target_id, &crate::util::home())
}

fn open_with_home(board: &Board, archived: Option<&crate::archived::ArchivedIndex>, cfg: &config::Config, lane_id: &str, target_id: &str, home: &Path) -> Result<Option<String>> {
    open_with_home_and_restore(board, archived, cfg, lane_id, target_id, home, |account, s| {
        harness::adapter(s.harness).archive(account, &s.id, false).map(|_| ())
    })
}

fn open_with_home_and_restore(
    board: &Board,
    archived: Option<&crate::archived::ArchivedIndex>,
    cfg: &config::Config,
    lane_id: &str,
    target_id: &str,
    home: &Path,
    restore: impl FnOnce(&config::AccountCfg, &crate::model::Session) -> Result<()>,
) -> Result<Option<String>> {
    let parts: Vec<&str> = target_id.splitn(3, '|').collect();
    let apps = board.apps.clone();
    match parts.as_slice() {
        ["s", key, action] => {
            // Keep the resolved lane and session together: check `lane_id` on the live board first,
            // and when falling back to `archived`, resolve the session's own lane (preferring the
            // matching live lane if present) before computing `path`, `near`, `place`, `cwd`, and `label`.
            let (lane, s) = board
                .lanes
                .iter()
                .find(|l| l.id == lane_id)
                .and_then(|l| l.sessions.iter().find(|s| s.key == *key).map(|s| (l, s)))
                .or_else(|| {
                    archived.and_then(|a| a.get(key)).map(|(arch_lane, s)| {
                        let resolved = board.lanes.iter().find(|l| l.id == arch_lane.id).unwrap_or(arch_lane);
                        (resolved, s)
                    })
                })
                .ok_or_else(|| anyhow!("That session is gone."))?;
            let path = PathBuf::from(&lane.path);
            let near = board::terminal_neighbours(&board.lanes, &path);
            let place = launch::Placement { new_terminal: apps.new_terminal, near: &near, behind: false, label: None };
            let cwd = if Path::new(&s.cwd).is_dir() { PathBuf::from(&s.cwd) } else { path.clone() };
            // The session's own tab says which worktree it's in; a plain terminal keeps its shell's titles.
            let label = board::tab_label(&board.lanes, &path, &s.title);
            let named = launch::Placement { label: label.as_deref(), ..place };
            match *action {
                "focus" => {
                    let pid = s.pid.ok_or_else(|| anyhow!("That session isn't running any more."))?;
                    // No tab shows it (a tmux session nothing is attached to): a new one does.
                    if let Some(cmd) = launch::attach_command(pid) {
                        launch::terminal_open(&apps.terminal_id, named, &cwd, Some(&format!("{cmd}\n")))?;
                    } else if !launch::terminal_focus_session(&apps.terminal_id, pid, &s.title, &cwd)? {
                        // It's looked for in the app it runs under, whatever config.toml names.
                        let app = launch::terminal_kind(pid).filter(|k| k.bundle().is_some()).map_or(apps.terminal.as_str(), |k| k.name());
                        bail!("Couldn't find {}'s terminal in {app}. It's running as pid {pid}.", s.account);
                    }
                }
                "attach" => {
                    let cmd = s.attach_command.clone().ok_or_else(|| anyhow!("This session isn't a background job."))?;
                    launch::terminal_open(&apps.terminal_id, named, &cwd, Some(&format!("{cmd}\n")))?;
                }
                "resume" => {
                    if let Some(app) = &s.host_app {
                        bail!("“{}” runs in {}; open it there instead of resuming it in a terminal.", s.title, app.name);
                    }
                    let account = match archived {
                        Some(a) => crate::archived::find_with(board, a, cfg, key)?.1,
                        None => harness::find(board, cfg, key)?.1,
                    };
                    let cmd = harness::adapter(s.harness).resume_typed(&account, s).ok_or_else(|| anyhow!("This session can't be resumed in a terminal."))?;
                    // Going on starts it again, which nothing does on an account turned off or
                    // whose command line is unavailable (e.g. cursor-agent switched to agent-host).
                    account.ensure_on()?;
                    crate::start::asks_where_told(harness::adapter(s.harness), &account, crate::start::Place::Terminal, crate::bots::tools::BotTools::of(s).as_ref())?;
                    if let Some(why) = harness::adapter(s.harness).cli_unavailable(&account, home) {
                        bail!("{why}");
                    }
                    // Restore a harness-archived session (e.g. Codex rollout under archived_sessions/)
                    // before launching its terminal resume command so resume succeeds cleanly.
                    if s.archived {
                        restore(&account, s)?;
                    }
                    // Its worktree is made again where it's gone (`worktree::goes_on_in`). Nothing is
                    // said of it here: the tab it opens in shows where it went on.
                    let cwd = crate::worktree::goes_on_in(cfg, s, &path).cwd;
                    // A click opens it in front, so the one thing to say is a tab that didn't open.
                    // With the environment the settings give a session in its project (session_env.rs).
                    let env = crate::session_env::under(crate::session_env::of(cfg, Some(&lane.project)), &harness::adapter(s.harness).resume_env(&account, s));
                    if let ran @ launch::Ran::InTmux(launch::Shown::Not(_)) = launch::session_run(&apps.terminal_id, cfg.apps.tmux, named, &cwd, &format!("{cmd}\n"), &env)? {
                        bail!(ran.note(&apps.terminal).unwrap_or_default());
                    }
                }
                // A new terminal in the folder it works in: split from its own tab where the
                // terminal can (Rex), else beside the terminals already there (`place`).
                "terminal" => {
                    let folder = PathBuf::from(board::session_folder(&lane.path, &s.cwd));
                    launch::terminal_open_beside(&apps.terminal_id, place, s.pid, if folder.is_dir() { &folder } else { &path })?;
                    return Ok(None);
                }
                "chrome" => chrometabs::show(s.chrome.as_ref().ok_or_else(|| anyhow!("That session hasn't used Chrome."))?)?,
                // A linked browser tab chip in the session's header: targets use `tab:id:<tabId>`
                // or `tab:url:<encoded>` (3 `|` parts total so `app_commands` parses `<key>`
                // consistently, and stable across tab reorderings), without marking seen.
                a if a.starts_with("tab:") => {
                    let tab = if let Some(id) = a.strip_prefix("tab:id:") {
                        s.browser_tabs.iter().find(|t| t.tab_id.as_deref() == Some(id))
                    } else if let Some(raw) = a.strip_prefix("tab:url:") {
                        let url = urlencoding::decode(raw).map_err(|_| anyhow!("Unknown browser tab."))?;
                        s.browser_tabs.iter().find(|t| t.url == url.as_ref())
                    } else {
                        None
                    }
                    .ok_or_else(|| anyhow!("That browser tab is gone."))?;
                    chrometabs::show_browser_tab(tab)?;
                    return Ok(None);
                }
                // A window shows it in its own panel; nothing opens elsewhere.
                "hosted" => {}
                // Owned by a configured `[apps.session_target]` app: ask the app to open it.
                "target" => crate::session_target::open_hosted(cfg, s).map_err(|e| anyhow!("{e}"))?,
                // A way of its harness's own: its app.
                other => harness::adapter(s.harness).open(s, other)?,
            }
            return Ok(Some(s.key.clone()));
        }
        _ => {}
    }
    let lane = board.lanes.iter().find(|l| l.id == lane_id).cloned().ok_or_else(|| anyhow!("That lane just changed. Try again."))?;
    let path = PathBuf::from(&lane.path);
    let near = board::terminal_neighbours(&board.lanes, &path);
    let place = launch::Placement { new_terminal: apps.new_terminal, near: &near, behind: false, label: None };
    match parts.as_slice() {
        // A start whose session isn't here yet: the tab its harness waits in, found by its
        // process as its screen was read (starting.rs), to answer what it shows there.
        ["start", at, "focus"] => {
            let s = at.parse().ok().and_then(|at| crate::starting::find(board, at)).ok_or_else(|| anyhow!("It has made its session, or was stopped."))?;
            let pid = s.pid.ok_or_else(|| anyhow!("Codealong hasn't found its terminal yet."))?;
            if let Some(cmd) = launch::attach_command(pid) {
                launch::terminal_open(&apps.terminal_id, place, &path, Some(&format!("{cmd}\n")))?;
            } else if !launch::terminal_focus_session(&apps.terminal_id, pid, s.opens.as_deref().unwrap_or_default(), &path)? {
                let app = launch::terminal_kind(pid).filter(|k| k.bundle().is_some()).map_or(apps.terminal.as_str(), |k| k.name());
                bail!("Couldn't find {}'s terminal in {app}. It's running as pid {pid}.", s.harness);
            }
        }
        ["l", "terminal"] => launch::terminal_open(&apps.terminal_id, place, &path, None)?,
        ["l", "editor"] => editors::open(&apps.editor_id, &path)?,
        ["l", "editor", id] if opens_in(&apps, id) => editors::open(id, &path)?,
        ["l", "finder"] => launch::reveal(&path)?,
        ["l", "preview"] => {
            let preview = lane.preview.as_ref().ok_or_else(|| anyhow!("This worktree has no preview URL."))?;
            // Only a web page: the URL was checked when it was set, and a found one is localhost.
            if !preview.url.starts_with("http://") && !preview.url.starts_with("https://") {
                bail!("{} isn't a web address.", preview.url);
            }
            open_as_preview(&preview.url, &lane, &cfg.apps.browser)?
        }
        ["p", which] => {
            let pr = lane.pr.as_ref().ok_or_else(|| anyhow!("This lane has no PR."))?;
            match *which {
                "github" => open_in_configured_browser(&pr.url, &cfg.apps.browser)?,
                "codex-review" => launch::open_codex(&launch::codex_review_url(&pr.url))?,
                other => bail!("Unknown PR action {other:?}"),
            }
        }
        _ => bail!("Unknown target {target_id:?}"),
    }
    Ok(None)
}

/// Whether a target may open a folder in the editor `id`: yours, or another found installed, not
/// any app a target could name.
fn opens_in(apps: &AppNames, id: &str) -> bool {
    id == apps.editor_id || apps.editors.iter().any(|e| e.id == id)
}

/// Opens `url` where `lane`'s preview opens: in its browser profile, or with none, `[apps] browser`
/// / the default browser.
fn open_as_preview(url: &str, lane: &Lane, browser: &str) -> Result<()> {
    let Some((preview, name)) = lane.preview.as_ref().and_then(|p| Some((p, p.chrome_profile.as_ref()?))) else {
        return open_in_configured_browser(url, browser);
    };
    let whose = if preview.chrome_profile_set { "this worktree".to_string() } else { format!("{} in config.toml", lane.project) };
    let profile = chrome::resolve(name).map_err(|e| anyhow!("{e} It's set for {whose}."))?;
    chrome::open(url, &profile)
}

#[cfg(test)]
mod tests {
    /// Resume in a terminal refuses a session hosted by a configured session-target app, and
    /// `|target` refuses when the conversation isn't openable.
    #[test]
    fn host_app_session_refuses_terminal_resume_and_checks_openable() {
        use super::*;
        let mut s = crate::model::Session {
            title: "Layout audit".into(),
            live: false,
            resume_command: Some("agy --conversation s1".into()),
            ..crate::fixtures::session("antigravity:antigravity:s1")
        };
        crate::board::apply_host_app(&mut s, crate::model::SessionHostApp { name: "Atlas Desktop".into(), openable: false }, false);
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![s])], ..Board::default() };
        let cfg = config::load_text(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "~/.atlas/start.sock"
            accounts = ["antigravity"]
            [[accounts]]
            name = "antigravity"
            harness = "antigravity"
            home = "~/.gemini/antigravity"
        "#).unwrap();
        let e = open_with(&board, None, &cfg, "/r", "s|antigravity:antigravity:s1|resume").unwrap_err().to_string();
        assert!(e.contains("Atlas Desktop"));
        let e = open_with(&board, None, &cfg, "/r", "s|antigravity:antigravity:s1|target").unwrap_err().to_string();
        assert_eq!(e, "Open “Layout audit” in Atlas Desktop.");
    }

    /// Resume in a terminal starts a session again, so an account turned off refuses it before
    /// any terminal opens.
    #[test]
    fn resume_from_open_refuses_an_account_turned_off() {
        use super::*;
        let stopped = crate::model::Session { live: false, resume_command: Some("claude --resume stopped".into()), ..crate::fixtures::session("stopped") };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![stopped])], ..Board::default() };
        let off = config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: true, chrome_profile: None, effort: None };
        let cfg = config::Config { accounts: vec![off], ..config::Config::default() };
        let e = open_with(&board, None, &cfg, "/r", "s|stopped|resume").unwrap_err().to_string();
        assert_eq!(e, "claude is turned off in Settings › Accounts.");
    }

    /// Nor does it start a bot that asks first where its harness can't be told to.
    #[test]
    fn resume_from_open_refuses_a_bot_that_asks_first_where_it_would_not() {
        use super::*;
        let bot = crate::model::SessionBot { id: "b-1".into(), n: 1, current: true, asks_first: true, ..Default::default() };
        let stopped = crate::model::Session { live: false, resume_command: Some("codex resume t1".into()), bot: Some(bot), cwd: "/r".into(), ..crate::model::Session::new(crate::model::Harness::Codex, "codex", "t1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![stopped])], ..Board::default() };
        let codex = config::AccountCfg { name: "codex".into(), harness: "codex".into(), home: "/nonexistent/codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = config::Config { accounts: vec![codex], ..config::Config::default() };
        let e = open_with(&board, None, &cfg, "/r", "s|codex:codex:t1|resume").unwrap_err().to_string();
        assert!(e.contains("only where Codealong runs it"), "{e}");
    }

    #[test]
    fn open_with_resolves_extracted_archived_sessions() {
        use super::*;
        let archived_session = crate::model::Session {
            live: false,
            archived: true,
            resume_command: Some("claude --resume arch-1".into()),
            ..crate::fixtures::session("claude:claude:arch-1")
        };
        let mut board = Board { lanes: vec![crate::fixtures::lane("/r", vec![archived_session])], ..Board::default() };
        let archived = crate::archived::ArchivedIndex::extract(&mut board);
        assert!(board.lanes[0].sessions.is_empty(), "archived session extracted off live lane");

        // Hosted open succeeds without failing "That session is gone."
        let opened = open_with(&board, Some(&archived), &config::Config::default(), "/r", "s|claude:claude:arch-1|hosted").unwrap();
        assert_eq!(opened.as_deref(), Some("claude:claude:arch-1"));

        // Resume resolves the archived session's account via `archived::find_with` (not failing "That session is gone.").
        let off = config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: true, chrome_profile: None, effort: None };
        let cfg = config::Config { accounts: vec![off], ..config::Config::default() };
        let err = open_with(&board, Some(&archived), &cfg, "/r", "s|claude:claude:arch-1|resume").unwrap_err().to_string();
        assert_eq!(err, "claude is turned off in Settings › Accounts.");
    }

    /// A page a session made opens in the Chrome profile its account names: the latest session's
    /// that names one, past a later one on an account that doesn't. Other links, and pages on
    /// accounts without one, open in the default browser.
    #[test]
    fn a_page_opens_in_its_accounts_chrome_profile() {
        use super::*;
        let made = |at: i64| crate::model::Artifact { url: "https://claude.ai/artifact/Pq7".into(), title: "Roles".into(), note: None, at };
        let on = |key: &str, account: &str, at: i64| crate::model::Session { account: account.into(), artifacts: vec![made(at)], ..crate::fixtures::session(key) };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![on("claude:claude:a", "claude", 20), on("claude:claude2:b", "claude2", 10)])], ..Board::default() };
        let account = |name: &str, profile: Option<&str>| config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: profile.map(String::from), effort: None };
        let says = |accounts: &[config::AccountCfg], url: &str| match link_opens(&board, accounts, url) {
            LinkOpens::Preview(lane) => format!("preview {}", lane.id),
            LinkOpens::Account { account, profile } => format!("{account} in {profile}"),
            LinkOpens::Default => "default".into(),
        };
        assert_eq!(says(&[account("claude", None), account("claude2", Some("Work"))], "https://claude.ai/artifact/Pq7"), "claude2 in Work");
        assert_eq!(says(&[account("claude", Some("Personal")), account("claude2", Some("Work"))], "https://claude.ai/artifact/Pq7"), "claude in Personal");
        assert_eq!(says(&[account("claude", Some(" ")), account("claude2", None)], "https://claude.ai/artifact/Pq7"), "default");
        assert_eq!(says(&[account("claude2", Some("Work"))], "https://example.com/elsewhere"), "default");
    }

    #[test]
    fn opens_folders_in_your_editor_or_one_installed() {
        use super::*;
        let apps = AppNames { editor_id: "cursor".into(), editors: vec![config::Profile { id: "zed".into(), name: "Zed".into() }], ..Default::default() };
        assert!(opens_in(&apps, "cursor"));
        assert!(opens_in(&apps, "zed"));
        assert!(!opens_in(&apps, "Terminal"));
    }

    #[test]
    fn pr_github_target_respects_configured_browser() {
        use super::*;
        let mut lane = crate::fixtures::lane("/r", vec![]);
        lane.pr = Some(crate::model::Pr {
            number: 42,
            title: "Test PR".into(),
            url: "https://github.com/acme/app/pull/42".into(),
            state: crate::model::PrState::Open,
            checks: crate::model::Checks::default(),
            merge: crate::model::Merge::Clean,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            stale_approval: None,
        });
        let board = Board { lanes: vec![lane], ..Board::default() };
        let mut cfg = config::Config::default();
        cfg.apps.browser = "aside".into();
        let ok = |_: &crate::launch::stage::Sent| Ok(String::new());
        let played = crate::launch::stage::play(Default::default(), ok, || {
            crate::os::as_if(crate::os::Os::MacOs, || open_with(&board, None, &cfg, "/r", "p|github"))
        });
        played.got.unwrap();
        assert_eq!(played.log, [r#"/usr/bin/open ["-b", "at.studio.AsideBrowser", "https://github.com/acme/app/pull/42"] (10s)"#]);

        // On Linux, Aside is refused cleanly and open_in_configured_browser falls back to xdg-open.
        let played_linux = crate::launch::stage::play(Default::default(), ok, || {
            crate::os::as_if(crate::os::Os::Linux, || open_with(&board, None, &cfg, "/r", "p|github"))
        });
        played_linux.got.unwrap();
        assert_eq!(played_linux.log, [r#"xdg-open ["https://github.com/acme/app/pull/42"] (10s)"#]);
    }

    #[test]
    fn terminal_at_file_opens_folder_or_files_parent_in_your_terminal() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("codealong-open-term-{}", std::process::id()));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("notes.md");
        std::fs::write(&file, "# notes").unwrap();

        let mut board = Board::default();
        board.apps.terminal_id = "ghostty".into();
        board.apps.terminal = "Ghostty".into();
        assert_eq!(your_terminal(&board).id, "ghostty");
        assert_eq!(your_terminal(&board).name, "Ghostty");

        let ok = |_: &crate::launch::stage::Sent| Ok("ok\n".into());
        let for_file = crate::launch::stage::play(Default::default(), ok, || {
            crate::os::as_if(crate::os::Os::MacOs, || terminal_at_file(&board, &file))
        });
        for_file.got.unwrap();
        assert!(for_file.log.iter().any(|l| l.contains(&sub.to_string_lossy().to_string())), "{:?}", for_file.log);

        let for_dir = crate::launch::stage::play(Default::default(), ok, || {
            crate::os::as_if(crate::os::Os::MacOs, || terminal_at_file(&board, &sub))
        });
        for_dir.got.unwrap();
        assert!(for_dir.log.iter().any(|l| l.contains(&sub.to_string_lossy().to_string())), "{:?}", for_dir.log);

        let missing = terminal_at_file(&board, &sub.join("gone.md")).unwrap_err().to_string();
        assert_eq!(missing, "gone.md isn't on this machine any more.");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resume_in_terminal_refuses_switched_cursor_cli_without_opening_terminal() {
        use super::*;
        let home = std::env::temp_dir().join(format!("codealong-open-cursor-switched-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin_dir = home.join(".local/bin");
        let grok_bin = home.join(".grok/bin");
        let work = home.join("repo");
        for d in [&bin_dir, &grok_bin, &work] {
            std::fs::create_dir_all(d).unwrap();
        }
        let host = grok_bin.join(if crate::os::is_windows() { "agent-host.exe" } else { "agent-host" });
        let cli = bin_dir.join(if crate::os::is_windows() { "cursor-agent.cmd" } else { "cursor-agent" });
        std::fs::write(&host, "#!/bin/sh\n").unwrap();
        crate::os::files::set_mode(&host, 0o755).unwrap();
        crate::os::files::symlink(&host, &cli).unwrap();

        let s = crate::model::Session {
            surface: crate::model::Surface::Cli,
            cwd: work.to_string_lossy().into_owned(),
            resume_command: Some("cursor-agent --resume chat-1".into()),
            ..crate::model::Session::new(crate::model::Harness::Cursor, "cursor", "chat-1")
        };
        let mut lane = crate::model::Lane::new(&work.to_string_lossy(), "Demo", "repo");
        lane.sessions.push(s);
        let mut board = Board { lanes: vec![lane], ..Board::default() };
        board.apps.terminal_id = "ghostty".into();
        board.apps.terminal = "Ghostty".into();
        let mut cfg = config::Config::default();
        cfg.accounts.push(config::AccountCfg {
            name: "cursor".into(),
            harness: "cursor".into(),
            home: "~/.cursor".into(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });

        let ok = |_: &crate::launch::stage::Sent| Ok(String::new());
        let played = crate::launch::stage::play(Default::default(), ok, || {
            open_with_home(&board, None, &cfg, &work.to_string_lossy(), "s|cursor:cursor:chat-1|resume", &home)
        });
        let err = played.got.unwrap_err().to_string();
        assert!(err.contains("agent-host"), "got: {err}");
        assert!(played.log.is_empty(), "must not open a terminal when CLI is switched: {:?}", played.log);

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn open_with_uses_archived_sessions_own_lane_and_restores_before_resuming() {
        use super::*;
        use crate::fixtures::{lane, session};
        use std::sync::{Arc, Mutex};

        let dir = std::env::temp_dir().join(format!("codealong-open-arch-{}", std::process::id()));
        let lane_a = dir.join("lane-a");
        let lane_b = dir.join("lane-b");
        std::fs::create_dir_all(&lane_a).unwrap();
        std::fs::create_dir_all(&lane_b).unwrap();
        let lane_a_s = lane_a.to_string_lossy().into_owned();
        let lane_b_s = lane_b.to_string_lossy().into_owned();

        let arch_sess = Session {
            harness: crate::model::Harness::Codex,
            account: "codex".into(),
            id: "sess-1".into(),
            archived: true,
            cwd: String::new(),
            resume_command: Some("codex resume sess-1".into()),
            ..session("codex:codex:sess-1")
        };
        let mut board = Board {
            lanes: vec![lane(&lane_a_s, vec![]), lane(&lane_b_s, vec![arch_sess])],
            ..Board::default()
        };
        board.apps.terminal_id = "ghostty".into();
        board.apps.terminal = "Ghostty".into();
        let archived = crate::archived::ArchivedIndex::extract(&mut board);
        assert!(board.lanes[1].sessions.is_empty());

        let mut cfg = config::Config::default();
        cfg.accounts.push(config::AccountCfg {
            name: "codex".into(),
            harness: "codex".into(),
            home: dir.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });

        // 1. Passing stale `lane_a` for an archived session owned by `lane_b` opens in `lane_b`
        //    and invokes restore before launching the terminal resume command.
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let ev_restore = Arc::clone(&events);
        let ev_launch = Arc::clone(&events);
        let played = crate::launch::stage::play(
            Default::default(),
            move |sent: &crate::launch::stage::Sent| {
                ev_launch.lock().unwrap().push(format!("launch:{}", sent.args.join(" ")));
                Ok("ok\n".into())
            },
            || {
                crate::os::as_if(crate::os::Os::MacOs, || {
                    open_with_home_and_restore(&board, Some(&archived), &cfg, &lane_a_s, "s|codex:codex:sess-1|resume", &dir, |_acct, s| {
                        ev_restore.lock().unwrap().push(format!("restore:{}", s.id));
                        Ok(())
                    })
                })
            },
        );
        assert_eq!(played.got.unwrap().as_deref(), Some("codex:codex:sess-1"));
        let log = events.lock().unwrap().clone();
        assert_eq!(log.first().map(String::as_str), Some("restore:sess-1"), "restore must run before launch: {log:?}");
        assert!(played.log.iter().any(|l| l.contains(&lane_b_s)) && !played.log.iter().any(|l| l.contains(&lane_a_s)), "must open archived session's own lane_b, not lane_a: {:?}", played.log);

        // 2. If harness restore fails, resume aborts without launching any terminal command.
        let played_fail = crate::launch::stage::play(
            Default::default(),
            |_: &crate::launch::stage::Sent| Ok("ok\n".into()),
            || {
                crate::os::as_if(crate::os::Os::MacOs, || {
                    open_with_home_and_restore(&board, Some(&archived), &cfg, &lane_a_s, "s|codex:codex:sess-1|resume", &dir, |_acct, _s| {
                        anyhow::bail!("rollout missing")
                    })
                })
            },
        );
        assert!(played_fail.got.unwrap_err().to_string().contains("rollout missing"));
        assert!(played_fail.log.is_empty(), "launch must not run when restore fails: {:?}", played_fail.log);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resuming_codealong_archived_session_unarchives_onto_live_board_after_account_checks() {
        use super::*;
        use crate::fixtures::{lane, session};

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-open-unarch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::open::tests::resuming_codealong_archived_session_unarchives_onto_live_board_after_account_checks", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        let dir = crate::util::home();
        assert_eq!(dir, std::path::PathBuf::from(own), "never the real home folder");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let work_s = work.to_string_lossy().into_owned();

        let claude_arch = Session {
            harness: crate::model::Harness::Claude,
            account: "claude".into(),
            id: "sess-c1".into(),
            archived: true,
            cwd: work_s.clone(),
            resume_command: Some("claude --resume sess-c1".into()),
            ..session("claude:claude:sess-c1")
        };
        let mut board = Board { lanes: vec![lane(&work_s, vec![claude_arch])], ..Board::default() };
        board.apps.terminal_id = "ghostty".into();
        board.apps.terminal = "Ghostty".into();
        let engine = crate::engine::Handle::for_tests_extracted(board);
        assert!(engine.board().session("claude:claude:sess-c1").is_none());
        assert!(engine.archived().contains("claude:claude:sess-c1"));

        let mut disabled_cfg = config::Config::default();
        disabled_cfg.accounts.push(config::AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: dir.join("claude").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: true,
            chrome_profile: None,
            effort: None,
        });
        // Write config inside `os::as_if(Os::MacOs, ...)` so `config::config_path()` resolves to
        // the same macOS path on Linux/Windows CI runners as inside `engine.open(...)`.
        crate::os::as_if(crate::os::Os::MacOs, || config::write(&disabled_cfg)).unwrap();

        // 1. Disabled account must fail through `Handle::open` BEFORE unarchiving.
        let played_disabled = crate::launch::stage::play(
            Default::default(),
            |_: &crate::launch::stage::Sent| Ok("ok\n".into()),
            || crate::os::as_if(crate::os::Os::MacOs, || engine.open(&work_s, "s|claude:claude:sess-c1|resume")),
        );
        assert!(played_disabled.got.as_ref().unwrap_err().to_string().contains("turned off"), "{:?}", played_disabled.got);
        assert!(engine.board().session("claude:claude:sess-c1").is_none());
        assert!(engine.archived().contains("claude:claude:sess-c1"));

        // 2. Enabled account runs `Handle::open`'s unarchive callback before launching so the
        //    session moves immediately from `engine.archived()` onto `engine.board()`.
        let mut enabled_cfg = disabled_cfg;
        enabled_cfg.accounts[0].disabled = false;
        crate::os::as_if(crate::os::Os::MacOs, || {
            let _ = std::fs::remove_file(config::config_path());
            config::write(&enabled_cfg)
        })
        .unwrap();
        let played = crate::launch::stage::play(
            Default::default(),
            |_: &crate::launch::stage::Sent| Ok("ok\n".into()),
            || crate::os::as_if(crate::os::Os::MacOs, || engine.open(&work_s, "s|claude:claude:sess-c1|resume")),
        );
        assert!(played.got.is_ok(), "Handle::open failed: {:?}", played.got);
        assert!(engine.board().session("claude:claude:sess-c1").is_some(), "resumed session must move onto live board");
        assert!(!engine.archived().contains("claude:claude:sess-c1"), "resumed session must leave archive index");

        std::fs::write(dir.join("ran"), "").unwrap();
    }

    #[test]
    fn opening_a_browser_tab_target_resolves_stable_id_and_url_across_reorders_without_marking_seen() {
        let tab_a = crate::model::BrowserTab {
            browser: crate::model::TabBrowser::Chrome,
            tab_id: Some("412".into()),
            window_id: None,
            url: "http://localhost:5173/welcome".into(),
            title: "Welcome".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            open: true,
            at: 100,
        };
        let tab_b = crate::model::BrowserTab {
            browser: crate::model::TabBrowser::Chrome,
            tab_id: Some("413".into()),
            window_id: None,
            url: "https://admin.example.com/users".into(),
            title: "Users".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            open: true,
            at: 100,
        };
        let tab_closed = crate::model::BrowserTab {
            browser: crate::model::TabBrowser::Chrome,
            tab_id: None,
            window_id: None,
            url: "https://status.example.com/live?x=1#top".into(),
            title: "Status".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            open: false,
            at: 100,
        };
        // Even after `set_tabs` reorders `tab_b` to index 0, clicking `tab:id:413` still targets 413.
        let mut s = crate::fixtures::session("claude:claude:tab-1");
        s.browser_tabs = vec![tab_b, tab_a, tab_closed];
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![s])], ..Default::default() };
        let cfg = crate::config::Config::default();
        let played = crate::os::as_if(crate::os::Os::MacOs, || {
            crate::launch::stage::play(
                Default::default(),
                |sent: &crate::launch::stage::Sent| if sent.what.starts_with("script#") { Ok("413\n".into()) } else { Ok(String::new()) },
                || super::open_with(&board, None, &cfg, "/r/app", "s|claude:claude:tab-1|tab:id:413"),
            )
        });
        assert_eq!(played.got.unwrap(), None, "clicking a browser tab chip must not mark the session seen");
        assert_eq!(played.log.len(), 1);
        assert!(played.log[0].contains("413"));

        // Closed tab without tab_id resolves by encoded URL and reopens cleanly.
        let closed_target = format!("s|claude:claude:tab-1|tab:url:{}", urlencoding::encode("https://status.example.com/live?x=1#top"));
        let reopened = crate::os::as_if(crate::os::Os::MacOs, || {
            crate::launch::stage::play(
                Default::default(),
                |_: &crate::launch::stage::Sent| Ok(String::new()),
                || super::open_with(&board, None, &cfg, "/r/app", &closed_target),
            )
        });
        assert_eq!(reopened.got.unwrap(), None);
        assert!(reopened.log.iter().any(|l| l.contains("https://status.example.com/live?x=1#top")));

        let missing = super::open_with(&board, None, &cfg, "/r/app", "s|claude:claude:tab-1|tab:id:999");
        assert!(missing.unwrap_err().to_string().contains("gone"));
    }
}
