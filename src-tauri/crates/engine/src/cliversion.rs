//! Whether each account's command line (`claude`, `codex`…) is the newest there is, and bringing
//! one up to date. Which program a harness's is, who says what its newest version is and how it
//! updates itself are the harness's own (`Accounts::cli`, harness/command_line.rs); how a copy was
//! installed, by where its file is, is read here (`Install`), since Homebrew's and npm's go by
//! their own lists, and Homebrew's is Homebrew's to upgrade. The newest version is asked of
//! whatever would install it, so one Homebrew hasn't got yet isn't said to be waiting. Nothing of
//! yours goes with the question: it's a public page's address.
//!
//! The engine reads every account's as accountpoll.rs says (`CliPoll`), one that's behind again
//! as soon as its file is replaced (`moved`: Claude Code and Antigravity update themselves as
//! they run), and all of a harness's right after Codealong updates it. `[updates] check = false`
//! turns the reads off. The usage bar marks an account whose command line is behind, and its card
//! has Update (src/ui/StatusBar.tsx).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::{self, CommandLine};
use crate::util::{home, mtime_ms, truncate};
use crate::version::{self, Version};
use crate::{detect, http, procs};
pub use codealong_model::cliversion::CliVersion;

/// How long a program may take to say its version, and a page to answer.
const ASK_WAIT: Duration = Duration::from_secs(15);

/// How long an update may take: a download of a few hundred megabytes. Under how long a window
/// waits on the server (view.rs `CALL_WAIT`), so it hears how it went.
const UPDATE_WAIT: Duration = Duration::from_secs(9 * 60);

/// How a copy of a program got on this machine, by where its file really is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// Homebrew's, by its cask's name.
    Cask(String),
    /// Homebrew's, by its formula's name.
    Formula(String),
    /// An npm package, whichever of npm, pnpm, bun and the like put it there.
    Npm(String),
    /// The harness's own installer's (`CommandLine::own_folders`).
    Own,
}

impl Install {
    /// How the program at `file`, its links followed, was installed, where its harness goes by
    /// `packages` in Homebrew and npm and its own installer's files are in `own`; none for a copy
    /// from anywhere else (one you built, another package manager's), which Codealong neither
    /// asks about nor updates.
    fn of(file: &Path, packages: &[&str], own: &[PathBuf]) -> Option<Install> {
        let parts: Vec<&str> = file.components().filter_map(|c| c.as_os_str().to_str()).collect();
        let under = |folder: &str| parts.iter().rposition(|p| *p == folder).map(|at| &parts[at + 1..]);
        let known = |name: String| packages.contains(&name.as_str()).then_some(name);
        if let Some(rest) = under("node_modules") {
            let scoped = rest.first().is_some_and(|p| p.starts_with('@'));
            return known(rest.iter().take(if scoped { 2 } else { 1 }).copied().collect::<Vec<_>>().join("/")).map(Install::Npm);
        }
        for (folder, install) in [("Caskroom", Install::Cask as fn(String) -> Install), ("Cellar", Install::Formula)] {
            if let Some(rest) = under(folder) {
                return rest.first().and_then(|name| known(name.to_string())).map(install);
            }
        }
        own.iter().any(|folder| file.starts_with(dunce::canonicalize(folder).as_ref().unwrap_or(folder))).then_some(Install::Own)
    }

    /// Where Homebrew or npm says its newest version is, npm's by `tag` (`latest`); none for the
    /// harness's own installer, which the harness knows of.
    pub fn listed(&self, tag: &str) -> Option<Newest> {
        match self {
            Install::Cask(name) => Some(Newest::Json(format!("https://formulae.brew.sh/api/cask/{name}.json"), "/version")),
            Install::Formula(name) => Some(Newest::Json(format!("https://formulae.brew.sh/api/formula/{name}.json"), "/versions/stable")),
            Install::Npm(name) => Some(Newest::Json(format!("https://registry.npmjs.org/{name}/{tag}"), "/version")),
            Install::Own => None,
        }
    }
}

/// Who says what a program's newest version is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Newest {
    /// A page of JSON, with the version at this pointer.
    Json(String, &'static str),
    /// A page that's the version and nothing else.
    Text(String),
    /// The program itself, run with these arguments: it prints JSON with the version at this
    /// pointer.
    Program(&'static [&'static str], &'static str),
}

/// An account's command line, found on this machine.
struct Found {
    cli: &'static dyn CommandLine,
    /// The file a terminal would run.
    program: PathBuf,
    /// That, its links followed.
    file: PathBuf,
    /// How it got here; none when that isn't known.
    install: Option<Install>,
}

/// The file `account`'s sessions run `cli` from, in `home`: the one its `command` names by its
/// path, else the one your PATH finds (`on_path`), which a wrapper or an alias of yours runs too,
/// else where its installer puts it. None when it isn't found, or its `command` gives the program
/// a PATH of its own, which isn't looked into (`harness::missing_program`).
fn located(command: Option<&str>, cli: &dyn CommandLine, home: &Path, on_path: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let name = cli.program();
    let command = command.unwrap_or(name);
    if let Some(path) = detect::program_of(command).map(Path::new).filter(|p| p.components().count() > 1 && p.file_stem().is_some_and(|stem| stem == name)) {
        return Some(crate::util::expand_in(&path.to_string_lossy(), home)).filter(|p| detect::is_executable(p));
    }
    if detect::sets_var(command, "PATH") {
        return None;
    }
    on_path(name).or_else(|| detect::find_in_dirs(cli.folders().iter().map(|dir| home.join(dir)), name))
}

/// `account`'s command line on this machine; else why there's nothing to say of it.
fn find(account: &AccountCfg) -> std::result::Result<Found, String> {
    let h = harness::of(account).ok_or("Codealong doesn't know this account's harness.")?;
    let cli = h.cli().ok_or_else(|| format!("{} has no command line.", h.harness().word()))?;
    if let Some(why) = h.cli_unavailable(account, &home()) {
        return Err(why);
    }
    let program = located(account.command.as_deref(), cli, &home(), detect::find_on_user_path).ok_or_else(|| format!("Codealong didn't find {} on your PATH.", cli.program()))?;
    let file = dunce::canonicalize(&program).unwrap_or_else(|_| program.clone());
    let install = Install::of(&file, cli.packages(), &cli.own_folders(account, &home()));
    Ok(Found { cli, program, file, install })
}

/// What the program is given to run as `account`, for one whose channel is the account's
/// (`CommandLine::channel_by_account`): the variable that names its folder, where that isn't the
/// harness's usual one. Not for any other: Codex's own installer puts the new version in the
/// folder it's told, which would move the copy every account runs into one of them.
fn folder_env(account: &AccountCfg, cli: &dyn CommandLine) -> Vec<(String, String)> {
    let Some(spec) = harness::of(account).map(|h| h.spec()).filter(|_| cli.channel_by_account()) else { return Vec::new() };
    let folder = account.home_path();
    match spec.var {
        Some((var, _)) if folder != crate::util::expand(spec.default_dir) => vec![(var.to_string(), folder.to_string_lossy().into_owned())],
        _ => Vec::new(),
    }
}

/// One look at some accounts' command lines: what they share (a program, the page that says its
/// newest version) is asked once.
#[derive(Default)]
struct Look {
    installed: HashMap<PathBuf, std::result::Result<String, String>>,
    newest: HashMap<String, std::result::Result<String, String>>,
}

impl Look {
    fn at(&mut self, account: &AccountCfg) -> CliVersion {
        let none = CliVersion { account: account.name.clone(), ..CliVersion::default() };
        let found = match find(account) {
            Ok(found) => found,
            Err(why) => return CliVersion { note: Some(why), ..none },
        };
        let seen = CliVersion { file: stamp(&found.program), ..none };
        let installed = match self.installed(&found) {
            Ok(version) => version,
            Err(why) => return CliVersion { note: Some(why), ..seen },
        };
        let seen = CliVersion { installed: Some(installed.clone()), ..seen };
        let Some(install) = &found.install else {
            return CliVersion { note: Some(format!("Codealong doesn't know what installed {}.", crate::util::tilde(&found.file))), ..seen };
        };
        let update = Some(Updater::of(&found, install).typed);
        match self.newest(account, &found, &found.cli.newest(account, install)) {
            Ok(latest) => CliVersion { outdated: newer(&latest, &installed), latest: Some(latest), update, ..seen },
            Err(why) => CliVersion { note: Some(why), update, ..seen },
        }
    }

    /// The version the program here says it is.
    fn installed(&mut self, found: &Found) -> std::result::Result<String, String> {
        self.installed
            .entry(found.program.clone())
            .or_insert_with(|| {
                let printed = procs::run(&found.program.to_string_lossy(), &["--version"], None, ASK_WAIT).map_err(|e| format!("{} didn't say its version: {}", found.cli.program(), truncate(&e.to_string(), 200)))?;
                version::said(&printed).map(str::to_string).ok_or_else(|| format!("{} didn't say its version.", found.cli.program()))
            })
            .clone()
    }

    /// The newest version there is, as `ask` says it for `account`.
    fn newest(&mut self, account: &AccountCfg, found: &Found, ask: &Newest) -> std::result::Result<String, String> {
        let env = folder_env(account, found.cli);
        let key = match ask {
            Newest::Json(url, _) | Newest::Text(url) => url.clone(),
            Newest::Program(args, _) => format!("{} {args:?} {env:?}", found.program.display()),
        };
        let name = found.cli.program();
        self.newest
            .entry(key)
            .or_insert_with(|| {
                let unread = |why: String| format!("Couldn't read {name}'s newest version: {why}.");
                let at = |json: &str, pointer: &str| serde_json::from_str::<Value>(json).ok().and_then(|v| v.pointer(pointer).and_then(Value::as_str).map(str::to_string));
                let answer = match ask {
                    Newest::Json(url, pointer) => at(&page(url).map_err(unread)?, pointer),
                    Newest::Text(url) => Some(page(url).map_err(unread)?),
                    Newest::Program(args, pointer) => {
                        let ran = procs::run_in(&found.program.to_string_lossy(), args, &home(), &env, "", ASK_WAIT).map_err(|e| unread(truncate(&e.to_string(), 200)))?;
                        at(&ran.out, pointer)
                    }
                };
                // Homebrew writes the build a cask downloads after its version: `1.6.4,4620199824064512`.
                answer.as_deref().and_then(|v| version::said(v.split(',').next()?)).filter(|v| Version::parse(v).is_some()).map(str::to_string).ok_or_else(|| unread("the answer wasn't one".into()))
            })
            .clone()
    }
}

/// What a public page says.
fn page(url: &str) -> std::result::Result<String, String> {
    let reply = http::call("GET", url, &[], None, ASK_WAIT)?;
    if reply.status == 200 { Ok(reply.body) } else { Err(format!("HTTP {}", reply.status)) }
}

/// Whether `latest` is newer than `installed`; not when either doesn't read as a version.
fn newer(latest: &str, installed: &str) -> bool {
    matches!((Version::parse(latest), Version::parse(installed)), (Some(l), Some(i)) if l > i)
}

/// The file `program` is, its links followed, and when it was last written.
fn stamp(program: &Path) -> Option<(PathBuf, i64)> {
    let file = dunce::canonicalize(program).ok()?;
    let written = mtime_ms(&file)?;
    Some((file, written))
}

/// Whether the command line of `account`, read as `v`, has been replaced since: by its own
/// updater, by you, or by another account's update. Looks at the file and no more, so the
/// engine's thread can ask.
pub fn moved(account: &AccountCfg, v: &CliVersion) -> bool {
    v.file.is_some() && find(account).ok().and_then(|f| stamp(&f.program)) != v.file
}

/// Reads one account's: what it runs here and the newest there is. It can take seconds.
pub fn read(account: &AccountCfg) -> CliVersion {
    Look::default().at(account)
}

/// Reads every account's but those turned off: for the engine's background read and the snapshot.
pub fn read_all(accounts: &[AccountCfg]) -> Vec<CliVersion> {
    let mut look = Look::default();
    accounts.iter().filter(|a| !a.disabled).map(|a| look.at(a)).collect()
}

/// What brings a program up to date.
struct Updater {
    program: String,
    args: Vec<String>,
    cli: &'static dyn CommandLine,
    /// The same as you'd type it.
    typed: String,
}

impl Updater {
    fn of(found: &Found, install: &Install) -> Updater {
        let brew = |args: &[&str]| Updater { program: "brew".into(), cli: found.cli, args: args.iter().map(|a| a.to_string()).collect(), typed: format!("brew {}", args.join(" ")) };
        match install {
            Install::Cask(name) => brew(&["upgrade", "--cask", name]),
            Install::Formula(name) => brew(&["upgrade", name]),
            Install::Npm(_) | Install::Own => {
                let args = found.cli.update(install);
                Updater { program: found.program.to_string_lossy().into_owned(), cli: found.cli, args: args.iter().map(|a| a.to_string()).collect(), typed: format!("{} {}", found.cli.program(), args.join(" ")) }
            }
        }
    }

    /// Runs it, with no terminal to ask you anything in.
    fn run(&self, account: &AccountCfg) -> Result<procs::Output> {
        let mut env = folder_env(account, self.cli);
        // Homebrew asks before it upgrades unless it's told not to.
        env.push(("HOMEBREW_NO_ASK".into(), "1".into()));
        let args: Vec<&str> = self.args.iter().map(String::as_str).collect();
        procs::run_in(&self.program, &args, &home(), &env, "", UPDATE_WAIT)
    }
}

/// Brings `account`'s command line up to date, and says how that went. `accounts` are all of
/// yours: each of the same harness's, which mostly run the same program, is read again after,
/// however the update went, and handed to `publish`. One update runs at a time, so a second one
/// asked for meanwhile finds what the first left.
pub fn update(account: &AccountCfg, accounts: &[AccountCfg], publish: impl Fn(&AccountCfg, CliVersion)) -> Result<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let found = find(account).map_err(|why| anyhow!(why))?;
    let word = harness::of(account).map_or("It", |h| h.harness().word());
    let mut look = Look::default();
    let before = look.at(account);
    let (Some(install), Some(was), Some(_)) = (&found.install, &before.installed, &before.latest) else {
        bail!("{}", before.note.unwrap_or_else(|| format!("Codealong can't tell whether {word} is up to date.")));
    };
    let updater = Updater::of(&found, install);
    let ran = before.outdated.then(|| updater.run(account));
    look.installed.clear();
    for a in accounts.iter().filter(|a| !a.disabled && a.harness == account.harness) {
        publish(a, look.at(a));
    }
    let now = look.at(account).installed;
    match ran {
        None => Ok(format!("{word} is up to date already, at {was}.")),
        Some(ran) => came_to(word, &updater.typed, was, now.as_deref(), ran),
    }
}

/// How an update went: by the version that's there after it, whatever it said of itself.
fn came_to(word: &str, typed: &str, was: &str, now: Option<&str>, ran: Result<procs::Output>) -> Result<String> {
    if let Some(now) = now.filter(|now| newer(now, was)) {
        return Ok(format!("{word} is updated to {now}."));
    }
    match ran {
        Err(e) => bail!("{word} wasn't updated: {}", truncate(&e.to_string(), 300)),
        Ok(o) if !o.ok => bail!("{word} wasn't updated. `{typed}` said: {}", last_words(&o)),
        Ok(o) => bail!("`{typed}` ran, but {word} is still {was}. It said: {}", last_words(&o)),
    }
}

/// The last line of what a program printed that says something, its errors' first: a line of
/// fewer than three words is how one ends (`Failed`), not why.
fn last_words(o: &procs::Output) -> String {
    let text = |s: &str| crate::signinrun::plain(s.as_bytes()).lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || "┌│└■◇●▲".contains(c)).to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
    let lines = [text(&o.out), text(&o.err)].concat();
    let said = lines.iter().rev().find(|l| l.split_whitespace().count() > 2).or(lines.last());
    said.map_or_else(|| "nothing.".to_string(), |l| truncate(l, 300))
}

impl crate::accountpoll::Reading for CliVersion {
    fn account(&self) -> &str {
        &self.account
    }

    /// The newest version still stands when only it couldn't be read (you're offline), beside the
    /// version that's here now.
    fn keeping(&self, prev: &CliVersion) -> Option<CliVersion> {
        let (installed, latest) = (self.installed.as_ref()?, prev.latest.as_ref()?);
        (self.latest.is_none() && self.update.is_some() && self.update == prev.update).then(|| CliVersion { outdated: newer(latest, installed), latest: Some(latest.clone()), ..self.clone() })
    }
}

/// Every account's last reading, and when to read them again: the engine's.
pub type CliPoll = crate::accountpoll::AccountPoll<CliVersion>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    /// Answers every program and page run on this thread with `answer`, given the program's name
    /// and its arguments (a page's address, for curl), until it's dropped; what was asked is kept.
    struct Answers(Rc<RefCell<Vec<String>>>);

    impl Answers {
        fn with(answer: impl Fn(&str) -> Result<String> + 'static) -> Answers {
            let asked = Rc::new(RefCell::new(Vec::new()));
            let kept = asked.clone();
            procs::stand_in::set(Some(Box::new(move |program, args, input, _| {
                let what = match input.and_then(|i| i.split_once("url = \"")) {
                    Some((_, rest)) => rest.split('"').next().unwrap_or_default().to_string(),
                    None => format!("{} {}", Path::new(program).file_stem().unwrap_or_default().to_string_lossy(), args.join(" ")),
                };
                kept.borrow_mut().push(what.clone());
                answer(&what)
            })));
            Answers(asked)
        }

        fn asked(&self, of: &str) -> usize {
            self.0.borrow().iter().filter(|a| a.contains(of)).count()
        }
    }

    impl Drop for Answers {
        fn drop(&mut self) {
            procs::stand_in::set(None);
        }
    }

    /// A made-up program in a folder of its own, for an account whose `command` names it. Windows
    /// runs a file by its extension.
    fn program_at(dir: &Path, path: &str) -> PathBuf {
        let at = dir.join(if crate::os::is_windows() { format!("{path}.cmd") } else { path.to_string() });
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "#!/bin/sh\n").unwrap();
        crate::os::files::set_mode(&at, 0o755).unwrap();
        at
    }

    #[test]
    fn how_a_copy_was_installed_is_read_from_where_it_is() {
        let own = [PathBuf::from("/Users/me/.codex/packages/standalone")];
        let of = |path: &str| Install::of(Path::new(path), &["codex", "@openai/codex", "opencode-ai"], &own);
        assert_eq!(of("/opt/homebrew/Caskroom/codex/0.177.3/bin/codex"), Some(Install::Cask("codex".into())));
        assert_eq!(of("/home/linuxbrew/.linuxbrew/Cellar/codex/0.177.3/bin/codex"), Some(Install::Formula("codex".into())));
        assert_eq!(of("/Users/me/.nvm/versions/node/v24.1.0/lib/node_modules/@openai/codex/bin/codex.js"), Some(Install::Npm("@openai/codex".into())));
        assert_eq!(of("/usr/local/lib/node_modules/opencode-ai/bin/opencode.exe"), Some(Install::Npm("opencode-ai".into())));
        assert_eq!(of("/Users/me/Library/pnpm/global/5/.pnpm/@openai+codex@0.177.3/node_modules/@openai/codex/bin/codex.js"), Some(Install::Npm("@openai/codex".into())), "pnpm's own folder first");
        assert_eq!(of("/Users/me/.codex/packages/standalone/releases/0.180.0/bin/codex"), Some(Install::Own));
        // One you built, or another package manager's, which are in your home too.
        for unknown in ["/Users/me/projects/codex/codex-rs/target/release/codex", "/Users/me/.cargo/bin/codex", "/Users/me/.local/share/mise/installs/codex/0.177.3/codex", "/Users/me/.local/bin/codex", "/usr/local/bin/codex"] {
            assert_eq!(of(unknown), None, "{unknown}");
        }
        // A build of somebody's own: its name is never sent to Homebrew or npm.
        assert_eq!(of("/usr/local/lib/node_modules/@northwind/codex/bin/codex.js"), None);
        assert_eq!(of("/opt/homebrew/Caskroom/northwind-codex/1.0.0/codex"), None);
        assert_eq!(of("/nix/store/abc-codex-0.177.3/bin/codex"), None);
    }

    #[test]
    fn the_program_is_the_one_a_terminal_would_run() {
        let dir = crate::store::test_dir("cliversion-located");
        let cli = harness::adapter(crate::model::Harness::Opencode).cli().unwrap();
        let on_path = |name: &str| Some(Path::new("/opt/bin").join(name));
        let own = program_at(&dir, "tools/opencode");
        let at = |command: Option<&str>| located(command, cli, &dir, on_path);
        assert_eq!(at(None), Some("/opt/bin/opencode".into()));
        assert_eq!(at(Some("oc-work")), Some("/opt/bin/opencode".into()), "a wrapper runs the one on the PATH");
        assert_eq!(at(Some(&own.to_string_lossy())), Some(own.clone()), "one named by its path is that one");
        assert_eq!(at(Some("/nowhere/opencode")), None);
        assert_eq!(at(Some("PATH=/opt/other:$PATH opencode")), None, "a PATH of its own isn't looked into");
        // On no PATH, it's where its installer puts it.
        let installed = program_at(&dir, ".opencode/bin/opencode");
        assert_eq!(located(None, cli, &dir, |_| None), Some(installed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accounts_that_share_a_program_ask_once_and_each_says_where_it_stands() {
        let dir = crate::store::test_dir("cliversion-shared");
        let bin = program_at(&dir, "node_modules/@openai/codex/bin/codex");
        let command = Some(bin.to_string_lossy().into_owned());
        let accounts = [AccountCfg { command: command.clone(), ..account("codex", "codex") }, AccountCfg { command: command.clone(), ..account("codex-work", "codex") }, AccountCfg { command, disabled: true, ..account("codex-old", "codex") }];
        let answers = Answers::with(|what| match what {
            "codex --version" => Ok("codex-cli 0.177.3\n".into()),
            "https://registry.npmjs.org/@openai/codex/latest" => Ok("{\"version\":\"0.180.0\"}\n200".into()),
            other => panic!("asked {other}"),
        });
        let read = read_all(&accounts);
        assert_eq!(read.iter().map(|v| v.account.as_str()).collect::<Vec<_>>(), ["codex", "codex-work"], "one turned off isn't read");
        for v in &read {
            assert_eq!((v.installed.as_deref(), v.latest.as_deref(), v.outdated, v.update.as_deref()), (Some("0.177.3"), Some("0.180.0"), true, Some("codex update")));
        }
        assert_eq!((answers.asked("--version"), answers.asked("npmjs")), (1, 1));
        drop(answers);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn homebrews_copy_goes_by_homebrews_list_and_is_homebrews_to_upgrade() {
        let dir = crate::store::test_dir("cliversion-brew");
        let bin = program_at(&dir, "Caskroom/antigravity-cli/1.6.3/agy");
        let a = AccountCfg { command: Some(bin.to_string_lossy().into_owned()), ..account("antigravity", "antigravity") };
        let _answers = Answers::with(|what| match what {
            "agy --version" => Ok("1.6.3".into()),
            "https://formulae.brew.sh/api/cask/antigravity-cli.json" => Ok("{\"version\":\"1.6.4,4620199824064512\"}\n200".into()),
            other => panic!("asked {other}"),
        });
        let v = read(&a);
        assert_eq!((v.latest.as_deref(), v.outdated, v.update.as_deref()), (Some("1.6.4"), true, Some("brew upgrade --cask antigravity-cli")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each harness's own installer's copy: where it is, who says its newest version, and what it's
    /// run with. Claude Code's newest goes by its settings, and is tested beside them (claude/mode.rs).
    #[test]
    fn each_harness_knows_its_own_installer() {
        let home = Path::new("/Users/me");
        let cli = |harness: &str| harness::of(&account(harness, harness)).unwrap().cli().unwrap();
        let updates = |harness: &str| format!("{} {}", cli(harness).program(), cli(harness).update(&Install::Own).join(" "));
        let newest = |harness: &str| cli(harness).newest(&account(harness, harness), &Install::Own);
        assert_eq!(["claude", "codex", "opencode", "antigravity"].map(updates), ["claude update", "codex update", "opencode upgrade --method curl", "agy update"]);
        // Not a bare `update`, which can switch the account to Grok's command line.
        assert_eq!(updates("cursor"), "cursor-agent update --channel cursor");
        assert_eq!(newest("codex"), Newest::Json("https://registry.npmjs.org/@openai/codex/latest".into(), "/version"));
        assert_eq!(newest("opencode"), Newest::Json("https://opencode.ai/update/api/latest/cli/npm".into(), "/version"));
        assert_eq!(newest("cursor"), Newest::Program(&["about", "--format", "json"], "/latestVersion"));
        let agy = newest("antigravity");
        assert!(matches!(&agy, Newest::Json(url, "/version") if url.contains("antigravity-cli-auto-updater") && url.ends_with(".json")), "{agy:?}");
        // Where each installer's files end up, on macOS.
        crate::os::as_if(crate::os::Os::MacOs, || {
            for (harness, file) in [("claude", ".local/share/claude/versions/2.1.358"), ("codex", ".codex/packages/standalone/releases/0.180.0/bin/codex"), ("opencode", ".opencode/bin/opencode"), ("antigravity", ".local/bin/agy"), ("cursor", ".local/share/cursor-agent/versions/2026.12.23-045d656/cursor-agent")] {
                let of = |file: &str| Install::of(&home.join(file), cli(harness).packages(), &cli(harness).own_folders(&account(harness, harness), home));
                assert_eq!(of(file), Some(Install::Own), "{harness}");
                assert_eq!(of("projects/build/out"), None, "{harness}");
            }
        });
        assert!(harness::adapter(crate::model::Harness::Aside).cli().is_none());
    }

    /// Only a harness whose channel is an account's is run in the account's folder.
    #[test]
    fn codex_is_updated_where_it_is_and_not_in_an_accounts_folder() {
        let env = |name: &str, harness: &str| {
            let a = account(name, harness);
            folder_env(&a, harness::of(&a).unwrap().cli().unwrap()).into_iter().map(|(var, _)| var).collect::<Vec<_>>()
        };
        assert_eq!(env("claude-work", "claude"), ["CLAUDE_CONFIG_DIR"]);
        assert_eq!(env("cursor-work", "cursor"), ["CURSOR_CONFIG_DIR"]);
        assert!(env("claude", "claude").is_empty(), "its usual folder goes unsaid");
        assert!(env("codex-work", "codex").is_empty());
    }

    #[test]
    fn a_page_that_doesnt_answer_flags_nothing_and_says_why() {
        let dir = crate::store::test_dir("cliversion-offline");
        let bin = program_at(&dir, "node_modules/@openai/codex/bin/codex");
        let a = AccountCfg { command: Some(bin.to_string_lossy().into_owned()), ..account("codex", "codex") };
        let answers = Answers::with(|what| if what.starts_with("codex") { Ok("codex-cli 0.177.3".into()) } else { Ok("Not found\n404".into()) });
        let unread = read(&a);
        assert_eq!((unread.installed.as_deref(), unread.latest.as_deref(), unread.outdated), (Some("0.177.3"), None, false));
        assert_eq!(unread.note.as_deref(), Some("Couldn't read codex's newest version: HTTP 404."));
        drop(answers);
        // The last answer stands beside what's here now.
        let mut poll = CliPoll::default();
        let was = CliVersion { latest: Some("0.180.0".into()), outdated: true, note: None, ..unread.clone() };
        poll.take(was);
        poll.take(unread.clone());
        let kept = poll.get("codex").unwrap();
        assert_eq!((kept.latest.as_deref(), kept.outdated), (Some("0.180.0"), true));
        poll.take(CliVersion { installed: Some("0.180.0".into()), ..unread });
        assert!(!poll.get("codex").unwrap().outdated, "updated by hand while offline");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_replaced_since_it_was_read_is_noticed() {
        let dir = crate::store::test_dir("cliversion-moved");
        let bin = program_at(&dir, "bin/codex");
        let a = AccountCfg { command: Some(bin.to_string_lossy().into_owned()), ..account("codex", "codex") };
        let v = CliVersion { account: a.name.clone(), file: stamp(&bin), ..CliVersion::default() };
        assert!(!moved(&a, &v));
        assert!(moved(&a, &CliVersion { file: Some((dir.join("versions/0.1"), 1)), ..v.clone() }));
        assert!(!moved(&a, &CliVersion { file: None, ..v }), "one never found is read again on the hour");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_runs_and_reads_every_account_of_the_harness_again() {
        let dir = crate::store::test_dir("cliversion-update");
        let bin = program_at(&dir, "node_modules/@openai/codex/bin/codex");
        let command = Some(bin.to_string_lossy().into_owned());
        let accounts = [AccountCfg { command: command.clone(), ..account("codex", "codex") }, account("claude", "claude"), AccountCfg { command, ..account("codex-work", "codex") }];
        let here = Rc::new(RefCell::new("0.177.3"));
        let there = here.clone();
        let answers = Answers::with(move |what| match what {
            "codex --version" => Ok(format!("codex-cli {}", there.borrow())),
            "codex update" => {
                *there.borrow_mut() = "0.180.0";
                Ok("Update ran successfully!".into())
            }
            _ => Ok("{\"version\":\"0.180.0\"}\n200".into()),
        });
        let read = RefCell::new(Vec::new());
        let publish = |a: &AccountCfg, v: CliVersion| read.borrow_mut().push((a.name.clone(), v.installed, v.outdated));
        assert_eq!(update(&accounts[0], &accounts, publish).unwrap(), "Codex is updated to 0.180.0.");
        assert_eq!(*read.borrow(), [("codex".to_string(), Some("0.180.0".to_string()), false), ("codex-work".to_string(), Some("0.180.0".to_string()), false)]);
        // Asked again, as a second click would: nothing more is run.
        assert_eq!(update(&accounts[2], &accounts, publish).unwrap(), "Codex is up to date already, at 0.180.0.");
        assert_eq!(answers.asked("codex update"), 1);
        drop(answers);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_goes_by_the_version_after_it() {
        let ran = |ok: bool, out: &str, err: &str| Ok(procs::Output { ok, out: out.into(), err: err.into() });
        let said = |now: Option<&str>, ran: Result<procs::Output>| came_to("Codex", "codex update", "0.177.3", now, ran).map_err(|e| e.to_string());
        assert_eq!(said(Some("0.180.0"), ran(true, "", "")), Ok("Codex is updated to 0.180.0.".into()));
        assert_eq!(said(Some("0.180.0"), ran(false, "", "a hook failed after it")), Ok("Codex is updated to 0.180.0.".into()));
        assert_eq!(said(Some("0.177.3"), ran(false, "Updating…", "npm error code EACCES\nnpm error permission denied, mkdir '/usr/local/lib'\n")), Err("Codex wasn't updated. `codex update` said: npm error permission denied, mkdir '/usr/local/lib'".into()));
        assert_eq!(said(Some("0.177.3"), ran(true, "Codex is managed by your organization.", "")), Err("`codex update` ran, but Codex is still 0.177.3. It said: Codex is managed by your organization.".into()));
        assert_eq!(said(None, Err(anyhow!("brew timed out"))), Err("Codex wasn't updated: brew timed out".into()));
        // OpenCode's last line is only how it ended.
        let opencode = ran(false, "┌  Upgrade\n│\n■  Could not detect the installation method.\n│\n└  Failed\n", "").unwrap();
        assert_eq!(last_words(&opencode), "Could not detect the installation method.");
        assert_eq!(last_words(&ran(true, "", "").unwrap()), "nothing.");
    }
}
