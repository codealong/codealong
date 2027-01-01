//! The commands that start, fork, resume and stop Claude Code sessions, and what its command
//! line takes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::attachments::{self, Style};
use crate::cleanup::AccountCommand;
use crate::config::AccountCfg;
use crate::model::{Harness, Session};

use super::transcript::transcript_cwd;
use super::{home_of_account, moved_across_accounts, resume_args, resume_job_from, teardown, ClaudeCode};
use super::{conversation, name_fork_transcript, record, resume_from, shell_word};
use super::app;
use super::{exiting, keys_reach};
use super::pending::press_in;
use super::registry::session_entry;
use super::{start_trusts, trust};
use super::trust::trust_folder;
use crate::harness::Chrome as _;

/// The models a start can ask for, as `--model` takes them: aliases for the newest
/// model of each family, the way Claude Code's own `/model` picker offers them (2.1.282 knows
/// sonnet, opus, haiku, fable, their `[1m]` variants, best and opusplan). The apps' new-session
/// links take no model; you pick it in the app.
pub(super) const MODELS: [(&str, &str); 8] = [
    ("fable", "Fable"),
    ("fable[1m]", "Fable (1M context)"),
    ("opus", "Opus"),
    ("opus[1m]", "Opus (1M context)"),
    ("sonnet", "Sonnet"),
    ("sonnet[1m]", "Sonnet (1M context)"),
    ("haiku", "Haiku"),
    ("opusplan", "Opus Plan Mode: Opus to plan, Sonnet to build"),
];

/// The families `MODELS` has aliases for, as its labels write them.
const FAMILIES: [&str; 4] = ["Fable", "Opus", "Sonnet", "Haiku"];

/// Names each alias among `models` by the version it stands for: Opus 5.6, Opus 5.6 (1M context).
/// Claude Code says nowhere which that is without asking it, so it's what the account's
/// settings.json sets the alias to (`env.ANTHROPIC_DEFAULT_OPUS_MODEL` and the other families',
/// 2.1.357), else the newest of the family its sessions `ran` on, an alias being its family's
/// newest. A family it has run none of goes without: a version guessed would be a wrong name.
pub(super) fn name_versions(a: &AccountCfg, models: &mut [crate::start::ModelOption], ran: &[&str]) {
    let settings = std::fs::read(a.home_path().join("settings.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
    for name in FAMILIES {
        let family = name.to_ascii_lowercase();
        let set = settings.pointer(&format!("/env/ANTHROPIC_DEFAULT_{}_MODEL", name.to_ascii_uppercase())).and_then(serde_json::Value::as_str).map(str::trim).filter(|m| !m.is_empty());
        let version = match set {
            Some(model) => version_of(model, &family),
            None => ran.iter().filter_map(|m| version_of(m, &family)).max(),
        };
        let Some((major, minor)) = version else { continue };
        let named = minor.map_or_else(|| format!("{name} {major}"), |minor| format!("{name} {major}.{minor}"));
        for m in models.iter_mut().filter(|m| m.id == family || m.id == format!("{family}[1m]")) {
            m.label = m.label.replacen(name, &named, 1);
        }
    }
}

/// The version of a model of `family` by its full name, wherever a provider puts it
/// (`us.anthropic.claude-opus-4-8-v1:0`): 5 and 6 of `claude-opus-5-6[1m]`, 5 alone of
/// `claude-opus-5` and of `claude-opus-5-20260301`, whose last number is its date.
fn version_of(model: &str, family: &str) -> Option<(u32, Option<u32>)> {
    let model = model.to_ascii_lowercase();
    let (_, rest) = model.split_once(&format!("claude-{family}-"))?;
    let mut parts = rest.split(|c: char| !c.is_ascii_digit());
    let major = parts.next().filter(|p| p.len() < 3)?.parse().ok()?;
    let minor = rest.strip_prefix(&format!("{major}-")).and_then(|_| parts.next()).filter(|p| p.len() < 3).and_then(|p| p.parse().ok());
    Some((major, minor))
}

/// The effort levels a start can ask for, as `--effort` takes them, named the way
/// Claude Code's own picker names them (2.1.284: `xhigh` is Extra). A model that doesn't take
/// a level gets the nearest it does (`max` and `xhigh` become `high`), and Haiku takes none.
pub(super) const EFFORTS: [(&str, &str); 5] = [("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra"), ("max", "Max")];

/// The `model` in an account's settings.json, which Claude Code starts on without
/// `--model`. A repo's own `.claude/settings.json` can still override it.
pub fn default_model(a: &AccountCfg) -> Option<String> {
    let bytes = std::fs::read(a.home_path().join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("model").and_then(serde_json::Value::as_str).map(str::trim).filter(|m| !m.is_empty()).map(str::to_string)
}

/// The effort level an account's settings.json starts Claude Code on without `--effort`:
/// `env.CLAUDE_CODE_EFFORT_LEVEL`, else `modelSettings.<default_model>.effortLevel` (matching
/// exact model ID or resolving an alias like `opus` / `opus[1m]` / `opusplan` to a
/// `claude-<family>-*` key in `modelSettings`), else top-level `effortLevel`. A repo's
/// `.claude/settings.json` or shell env can still override it.
pub fn default_effort(a: &AccountCfg) -> Option<String> {
    let bytes = std::fs::read(a.home_path().join("settings.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let clean = |val: Option<&serde_json::Value>| -> Option<String> {
        val.and_then(serde_json::Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|e| !e.is_empty() && EFFORTS.iter().any(|(id, _)| id == e))
    };
    if let Some(e) = clean(v.pointer("/env/CLAUDE_CODE_EFFORT_LEVEL")) {
        return Some(e);
    }
    if let (Some(model), Some(ms)) = (
        v.get("model").and_then(serde_json::Value::as_str).map(str::trim).filter(|m| !m.is_empty()),
        v.get("modelSettings").and_then(serde_json::Value::as_object),
    ) {
        if let Some(e) = clean(ms.get(model).and_then(|m| m.get("effortLevel"))) {
            return Some(e);
        }
        // Claude Code stores aliases like `"opus"` or `"opus[1m]"` in `model`, while `/effort`
        // writes full model IDs like `"claude-opus-5-5"` under `modelSettings`.
        let base = model.strip_suffix("[1m]").or_else(|| model.strip_suffix("[1M]")).unwrap_or(model).to_ascii_lowercase();
        let family = match base.as_str() {
            "opus" | "opusplan" => Some("opus"),
            "sonnet" => Some("sonnet"),
            "fable" => Some("fable"),
            "haiku" => Some("haiku"),
            _ => None,
        };
        if let Some(fam) = family {
            let prefix = format!("claude-{fam}-");
            if let Some(e) = ms
                .iter()
                .filter_map(|(k, m)| k.to_ascii_lowercase().starts_with(&prefix).then(|| clean(m.get("effortLevel")).map(|e| (k, e))).flatten())
                .max_by(|(a, _), (b, _)| a.cmp(b))
                .map(|(_, e)| e)
            {
                return Some(e);
            }
        }
    }
    clean(v.get("effortLevel"))
}

/// Whether a background job of the account whose folder is `home`, started in the checkout
/// `folder`, moves into a worktree of its own before it edits anything (2.1.325's code, the
/// setting's description and the job's own prompt). Such a job is told to call EnterWorktree
/// before its first edit, and an Edit or Write in the shared checkout is refused until it has
/// ("This background session hasn't isolated its changes yet…"); it reads and answers in place.
/// Its worktree is based on a freshly fetched `origin/<default branch>` unless `worktree.baseRef`
/// says `head`, so a checkout on another branch with work of its own doesn't carry into it.
///
/// It goes by `CLAUDE_BG_ISOLATION`, then `worktree.bgIsolation` in its merged settings, each
/// `worktree` or `none` and `worktree` when neither says. The variable is what the job was
/// launched with, which a settings file's `env` replaces, the highest-ranked file that sets it
/// winning, and only then is its value looked at: empty or another word, it says nothing and the
/// setting decides. Each file's setting is read for itself, another word there leaving it unset
/// in that file. Codealong starts background jobs from the login shell (`background_command`),
/// so the variable a job is launched with is taken as the login shell sets it; a background
/// service already running keeps the environment of the shell that started it, which may differ.
/// Not read: the settings `settings_files` leaves out.
pub(super) fn isolates_in_background(home: &Path, folder: &Path) -> bool {
    isolated_by(&super::mode::settings_files(home, folder), launched_with())
}

/// `CLAUDE_BG_ISOLATION` as the login shell sets it, asked once: it takes a login shell.
fn launched_with() -> Option<&'static str> {
    static SAID: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    SAID.get_or_init(|| crate::procs::login_var("CLAUDE_BG_ISOLATION")).as_deref()
}

/// Whether the settings files, lowest-ranked first as `settings_files` lists them, and the
/// variable a job is `launched` with leave a background job isolating itself
/// (`isolates_in_background`).
fn isolated_by(files: &[PathBuf], launched: Option<&str>) -> bool {
    let read: Vec<serde_json::Value> = files.iter().rev().map(|f| std::fs::read(f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(serde_json::Value::Null)).collect();
    bg_isolation(&read, launched) != Some("none")
}

/// What the settings files, highest-ranked first, and the variable a job is `launched` with
/// say of a background job's isolation: `worktree`, `none`, or nothing.
fn bg_isolation<'a>(files: &'a [serde_json::Value], launched: Option<&'a str>) -> Option<&'a str> {
    let taken = |v: &&str| matches!(*v, "worktree" | "none");
    let var = files.iter().find_map(|f| f.pointer("/env/CLAUDE_BG_ISOLATION").and_then(serde_json::Value::as_str)).or(launched);
    var.filter(taken).or_else(|| files.iter().find_map(|f| f.pointer("/worktree/bgIsolation").and_then(serde_json::Value::as_str).filter(taken)))
}

/// Environment variable that disables Claude Code's "This session belongs to another account"
/// confirmation dialog (2.1.339+, anthropics/claude-code#113656). Scoped to sessions Codealong
/// moved across accounts: Claude Code keeps the original account's `session-owner` record in
/// moved transcripts across subsequent turns (checked on 2.1.345), so later resumes and forks of
/// a moved session need it too. Anthropic's org-level policy blocks remain enforced.
pub(super) const DISABLE_ACCOUNT_DIALOG_VAR: &str = "CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG";

/// Environment entry disabling Claude Code's cross-account confirmation dialog for a terminal
/// launch.
pub(super) fn disable_account_dialog_env() -> (String, String) {
    (DISABLE_ACCOUNT_DIALOG_VAR.to_string(), "1".to_string())
}

/// Codealong's own tools for a bot's session (`harness::BotTools`), on its command line, quoted for
/// the shell: its server, for this session alone (`--mcp-config` takes the JSON as a string), and
/// its tools let through without asking, whatever the session's permission mode
/// (`--allowedTools`). Each is one `--flag=value` argument, since both take several and would take
/// what follows them. A bot that asks first is put in Manual, over the settings' `defaultMode`
/// (mode.rs `starting_mode`). Nothing for any other session.
pub fn tools_args(tools: Option<&crate::bots::tools::BotTools>) -> String {
    let Some(t) = tools else { return String::new() };
    let (command, args) = t.command();
    let config = serde_json::json!({ "mcpServers": { crate::bots::tools::BotTools::SERVER: { "type": "stdio", "command": command, "args": args } } });
    let mode = if t.asks_first { " --permission-mode=default" } else { "" };
    format!("{mode} --mcp-config={} --allowedTools={}", crate::util::sh_quote(&config.to_string()), crate::util::sh_quote(&crate::bots::tools::BotTools::TOOLS.map(|n| format!("mcp__{}__{n}", crate::bots::tools::BotTools::SERVER)).join(",")))
}

/// What follows the account's command in a background start, quoted for the shell:
/// the new worktree and attachment folders, `--bg`, the model and effort, and the prompt last,
/// after `--`. `--bg` takes itself out of the arguments before it reads them, so without the
/// `--` the prompt would follow whatever came before `--bg`: `--add-dir`, which takes several
/// folders, took it as one more and the job started with no prompt, and `--worktree`, which
/// takes an optional name, named the worktree after it. `--bg` picks the session's ID itself
/// and ignores `--session-id`.
pub(super) fn background_args(prompt: &str, model: Option<&str>, effort: Option<&str>, worktree: bool, (images_dir, files_dir): (&Path, &Path)) -> String {
    let (has_images, _) = crate::attachments::kinds(prompt);
    let has_files = crate::attachments::uses_files_dir(prompt, files_dir);
    let prompt = crate::attachments::expand_in(prompt, images_dir, files_dir, crate::attachments::Style::Mention);
    let prompt = prompt.trim();
    let mut args = String::new();
    if worktree {
        args.push_str(" --worktree");
    }
    for (has, dir) in [(has_images, images_dir), (has_files, files_dir)] {
        if has {
            args.push_str(&format!(" --add-dir {}", crate::util::sh_quote(&dir.to_string_lossy())));
        }
    }
    args.push_str(" --bg");
    if let Some(m) = model.filter(|m| crate::start::valid_model(m)) {
        args.push_str(&format!(" --model '{m}'"));
    }
    if let Some(e) = effort {
        args.push_str(&format!(" --effort {e}"));
    }
    if !prompt.is_empty() {
        args.push_str(&format!(" -- {}", crate::util::sh_quote(&crate::start::as_argument(prompt))));
    }
    args
}

/// ` --settings=<json>` with `env` as its `env`, for a background job: the session's environment
/// from the settings (session_env.rs), with `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` for one moved
/// across accounts (`bg_env`). The service runs a job in a process it started earlier, with the
/// service's own environment, and `claude --bg` hands it only a few of the shell's variables,
/// while `--settings` travels with the job (`dispatch.launch.flagArgs`, checked on 2.1.345).
/// Claude Code puts its `env` over its settings files' name by name (2.1.352), but a second
/// `--settings` replaces the first, so everything goes in one, and none goes on an account whose
/// own command passes `--settings`.
pub(super) fn settings_arg(account: &AccountCfg, env: &[(String, String)]) -> String {
    let own = super::mode::words(account.command()).iter().any(|w| *w == "--settings" || w.starts_with("--settings="));
    if env.is_empty() || own {
        return String::new();
    }
    let vars: serde_json::Map<String, serde_json::Value> = env.iter().map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone()))).collect();
    format!(" --settings={}", crate::util::sh_quote(&serde_json::json!({ "env": vars }).to_string()))
}

/// The environment a background job of a session takes: `env`, the settings' (session_env.rs),
/// with `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG=1` where it was `moved` across accounts.
pub(super) fn bg_env(env: &[(String, String)], moved: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = env.iter().filter(|(k, _)| !(moved && k == DISABLE_ACCOUNT_DIALOG_VAR)).cloned().collect();
    if moved {
        out.push(disable_account_dialog_env());
    }
    out
}

/// The session's title to carry onto a moved copy or a resumed background job (`--name`), so
/// Claude Code doesn't auto-title it onto something else on its next turn. Leaves out empty
/// titles, the fallback `Session <short id>`, titles that are just the session's first prompt
/// (which Claude Code hasn't titled yet), and orchestrators (whose board title is shortened to
/// `"Orchestrator"` while their transcript keeps the project's name).
pub(super) fn move_name(s: &Session) -> Option<&str> {
    if s.orchestrator.is_some() {
        return None;
    }
    let title = s.title.trim();
    if title.is_empty()
        || title == format!("Session {}", s.short_id)
        || s.first_prompt.as_deref().map(str::trim) == Some(title)
    {
        None
    } else {
        Some(title)
    }
}

/// ` --name <quoted>` when `name` is non-empty, else empty.
pub(super) fn name_arg(name: Option<&str>) -> String {
    name.map(str::trim).filter(|n| !n.is_empty()).map(|n| format!(" --name {}", crate::util::sh_quote(n))).unwrap_or_default()
}

/// The command that forks session `id` into a background job, on `prompt` when
/// there's one: `--bg` with `--resume` and `--fork-session` starts a copy of the conversation
/// as far as it's written, the original carrying on (checked on 2.1.286). Without a prompt the
/// job waits for one, and writes its transcript, the conversation so far included, with it.
/// With `name`, `--name` carries the session's title onto the copy so Claude Code keeps it
/// (checked on 2.1.329: sets `nameSource: "user"` in the job record).
pub fn fork_command(account: &AccountCfg, id: &str, prompt: &str, name: Option<&str>, model: Option<&str>, effort: Option<&str>, env: &[(String, String)]) -> String {
    fork_command_in(account, id, prompt, name, model, effort, (&crate::attachments::images_dir(), &crate::attachments::files_dir()), env)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fork_command_in(account: &AccountCfg, id: &str, prompt: &str, name: Option<&str>, model: Option<&str>, effort: Option<&str>, dirs: (&Path, &Path), env: &[(String, String)]) -> String {
    format!("{} --resume {id} --fork-session{}{}{}", account.command(), name_arg(name), settings_arg(account, env), background_args(prompt, model, effort, false, dirs))
}

/// The job ID `--bg` prints (`backgrounded · 34b864ad`), which is also where the session's own
/// ID begins.
pub fn background_job(output: &str) -> Option<String> {
    output.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("backgrounded")?;
        let job: String = rest.trim_start_matches(|c: char| !c.is_ascii_hexdigit()).chars().take_while(char::is_ascii_hexdigit).collect();
        (job.len() >= 8).then_some(job)
    })
}

/// A background job's session ID, from the service's roster (`<home>/daemon/roster.json`,
/// `workers.<job>.sessionId`), where it's written as the job starts.
pub fn background_session(roster: &serde_json::Value, job: &str) -> Option<String> {
    roster.get("workers")?.get(job)?.get("sessionId")?.as_str().filter(|id| id.starts_with(job)).map(str::to_string)
}

/// Runs a background start in the login shell, which knows the account's command even when it's
/// an alias, and returns the job's session ID once the service has it. Output goes to a file,
/// not a pipe: a service the command starts would hold a pipe open long after it returns.
pub(crate) fn start_background(account: &AccountCfg, cwd: &Path, command: &str) -> anyhow::Result<(String, Option<String>)> {
    start_background_env(account, cwd, command, &[])
}

/// Like `start_background`, with extra environment variables set on the shell that runs `command`.
/// The account's folder is named whoever asks, an agent on another account too (`account_command`
/// has why), and the job is no child of the session that asked.
pub(super) fn start_background_env(account: &AccountCfg, cwd: &Path, command: &str, extra_env: &[(&str, &str)]) -> anyhow::Result<(String, Option<String>)> {
    use std::process::{Command, Stdio};
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let out_path = std::env::temp_dir().join(format!("codealong-bg-{}-{}.txt", std::process::id(), crate::start::new_session_id()));
    let out = std::fs::File::create(&out_path)?;
    let (env, unset) = super::headless_env(&account.home_path());
    let mut cmd = Command::new(&shell);
    cmd.args(["-ilc", command])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out);
    for name in unset {
        cmd.env_remove(name);
    }
    cmd.envs(env).envs(extra_env.iter().copied());
    let mut child = crate::os::procs::spawn(&mut cmd).map_err(|e| anyhow::anyhow!("couldn't start {shell}: {e}"))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = std::fs::remove_file(&out_path);
            anyhow::bail!("{} didn't start in the background within a minute.", account.name);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let output = std::fs::read_to_string(&out_path).unwrap_or_default();
    let _ = std::fs::remove_file(&out_path);
    let Some(job) = background_job(&output) else {
        // Claude Code says why: an untrusted folder, a bad option, not signed in.
        let why = output.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Starting background service")).last().unwrap_or("").to_string();
        anyhow::bail!(if why.is_empty() { format!("{} didn't start in the background (exit {}).", account.name, status.code().unwrap_or(-1)) } else { why });
    };
    let roster = account.home_path().join("daemon/roster.json");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let id = std::fs::read(&roster).ok().and_then(|b| serde_json::from_slice(&b).ok()).and_then(|v| background_session(&v, &job));
        if id.is_some() || Instant::now() > deadline {
            return Ok((job, id));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `<account command> stop <job>` for a background job, its job read from its attach command.
/// None for anything else, or a job id that isn't plain letters and digits, since it's typed
/// into a shell.
pub(super) fn stop_command(account: &AccountCfg, attach: &str) -> Option<AccountCommand> {
    let (_, job) = attach.rsplit_once(" attach ")?;
    (!job.is_empty() && job.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| super::account_command(account, &format!("stop {job}")))
}

/// Forks session `from` (its ID, or its transcript's path quoted for the shell) into a new one
/// named `new_id` under `account`: `--fork-session` copies the transcript, and takes
/// `--session-id` for the copy's ID (resuming takes it only with `--fork-session`), so the
/// copy's key is known before it's written, as a start's is. With `name`, `--name` carries the
/// session's title onto the copy. With a prompt the copy starts on it at once (it comes in the
/// environment, as a resume's does); without one it waits for one.
pub(super) fn fork_as(account: &crate::config::AccountCfg, from: &str, new_id: &str, prompt: &str, name: Option<&str>, model: Option<&str>, effort: Option<&str>) -> crate::harness::Typed {
    let key = Session::key_for(Harness::Claude, &account.name, new_id);
    let mut input = account.command().to_string();
    if let Some(m) = model.filter(|m| crate::start::valid_model(m)) {
        input.push_str(&format!(" --model '{m}'"));
    }
    if let Some(e) = effort.map(str::trim).filter(|e| !e.is_empty()) {
        input.push_str(&format!(" --effort {e}"));
    }
    input.push_str(&format!(" --resume {}", fork_args(from, new_id, name)));
    let mut env = vec![(crate::start::SESSION_VAR.to_string(), key.clone())];
    let prompt = prompt.trim();
    if !prompt.is_empty() {
        input.push_str(&format!(" \"${}\"", crate::start::PROMPT_VAR));
        env.push((crate::start::PROMPT_VAR.to_string(), crate::start::as_argument(prompt)));
    }
    input.push('\n');
    crate::harness::Typed { input, env, key: Some(key) }
}

/// Copies a Claude Code `.jsonl` transcript from another account into
/// `<target_home>/projects/<project_dir>/<new_id>.jsonl`, rewriting top-level `sessionId` fields
/// to `new_id` so `claude-agent-acp` (`acp::adopt`) and `claude --resume <new_id>` load the full
/// conversation natively under the target account. Preserves every message, tool result, thinking
/// block, and metadata line verbatim, and carries `name` via `custom-title` when not already set.
pub(super) fn copy_transcript_for_account(src: &Path, target_home: &Path, new_id: &str, name: Option<&str>) -> anyhow::Result<PathBuf> {
    use std::io::{BufRead, BufReader, BufWriter, Write};
    let project_dir = src
        .parent()
        .and_then(Path::file_name)
        .ok_or_else(|| anyhow::anyhow!("Transcript path {} has no project directory.", src.display()))?;
    let dest_dir = target_home.join("projects").join(project_dir);
    std::fs::create_dir_all(&dest_dir)?;
    let dest = dest_dir.join(format!("{new_id}.jsonl"));
    let tmp = dest_dir.join(format!(".{new_id}.tmp"));

    let write_res = (|| -> anyhow::Result<()> {
        let reader = BufReader::new(std::fs::File::open(src)?);
        let mut writer = BufWriter::new(std::fs::File::create(&tmp)?);
        let mut last_title: Option<String> = None;
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&line) {
                if let Some(obj) = v.as_object_mut() {
                    if obj.get("sessionId").is_some_and(serde_json::Value::is_string) {
                        obj.insert("sessionId".into(), serde_json::Value::String(new_id.to_string()));
                    }
                    if obj.get("type").and_then(serde_json::Value::as_str) == Some("custom-title") {
                        if let Some(t) = obj.get("customTitle").and_then(serde_json::Value::as_str) {
                            last_title = Some(t.to_string());
                        }
                    }
                }
                serde_json::to_writer(&mut writer, &v)?;
                writer.write_all(b"\n")?;
            } else {
                writer.write_all(line.as_bytes())?;
                writer.write_all(b"\n")?;
            }
        }
        if let Some(title) = name.map(str::trim).filter(|t| !t.is_empty()) {
            if last_title.as_deref() != Some(title) {
                let entry = serde_json::json!({
                    "type": "custom-title",
                    "sessionId": new_id,
                    "customTitle": title,
                    "uuid": crate::start::new_session_id(),
                });
                serde_json::to_writer(&mut writer, &entry)?;
                writer.write_all(b"\n")?;
            }
        }
        writer.flush()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

/// What `--resume` takes to fork `from` (an ID, or a transcript's path quoted for the shell)
/// into a copy named `new_id`, with `--name` when `name` is set (checked on 2.1.329: sets the
/// title in memory and writes `custom-title` on the copy's first write, leaving a closed copy with
/// no transcript). While nothing has been written under that ID, the same arguments make the copy
/// again: a copy whose process ended before its first prompt left no transcript, and a second run
/// with its `--session-id` started it as the first had (checked on 2.1.288, 2026-10-03).
pub(super) fn fork_args(from: &str, new_id: &str, name: Option<&str>) -> String {
    format!("{from} --fork-session --session-id {new_id}{}", name_arg(name))
}

/// The terminal input that resumes a Claude Code session, on `model` and `effort` when they're
/// asked for and with a prompt when there's one, and the environment that carries the prompt
/// (`Adapter::resume`). `from` is what `--resume` takes: the session's ID, or `fork_args` for a
/// moved copy made again. Without a prompt it opens on the conversation and waits for one.
pub fn claude_resume_input(account: &AccountCfg, from: &str, text: &str, model: Option<&str>, effort: Option<&str>, tools: Option<&crate::bots::tools::BotTools>) -> (String, Vec<(String, String)>) {
    let (has_images, has_files) = attachments::kinds(text);
    let mut input = account.command().to_string();
    let mut env = Vec::new();
    for (has, var, dir) in [(has_images, crate::start::IMAGES_VAR, attachments::images_dir()), (has_files, crate::start::FILES_VAR, attachments::files_dir())] {
        if has {
            input.push_str(&format!(" --add-dir \"${var}\""));
            env.push((var.to_string(), dir.to_string_lossy().to_string()));
        }
    }
    if let Some(m) = model.filter(|m| crate::start::valid_model(m)) {
        input.push_str(&format!(" --model '{m}'"));
    }
    if let Some(e) = effort {
        input.push_str(&format!(" --effort {e}"));
    }
    input.push_str(&tools_args(tools));
    input.push_str(&format!(" --resume {from}"));
    let prompt = attachments::expand(text, Style::Mention);
    if !prompt.trim().is_empty() {
        input.push_str(&format!(" \"${}\"", crate::start::PROMPT_VAR));
        env.push((crate::start::PROMPT_VAR.to_string(), crate::start::as_argument(prompt.trim())));
    }
    input.push('\n');
    (input, env)
}

/// The command that goes on with a session as a background job: `--bg` with `--resume`, on
/// `model` and `effort` when they're asked for, with `name` (`--name`) so `--bg`'s auto-namer
/// keeps the session's title instead of naming the fresh job from the follow-up prompt (checked
/// on 2.1.329, by its code), `keep` a folder it may still read, and `prompt` when there's one,
/// else waiting for one. `from` is what `--resume` takes. While no background job has had the
/// session it goes on as itself; one that has is copied into a job under a new ID (`fork: true`
/// in the roster; checked on 2.1.289, 2026-10-05).
#[allow(clippy::too_many_arguments)]
pub(super) fn resume_job_command(account: &AccountCfg, from: &str, name: Option<&str>, keep: Option<&Path>, prompt: &str, model: Option<&str>, effort: Option<&str>, tools: Option<&crate::bots::tools::BotTools>, env: &[(String, String)]) -> String {
    let keep = keep.map(|d| format!(" --add-dir={}", crate::util::sh_quote(&d.to_string_lossy()))).unwrap_or_default();
    let dirs = (attachments::images_dir(), attachments::files_dir());
    format!("{} --resume {from}{}{keep}{}{}{}", account.command(), name_arg(name), tools_args(tools), settings_arg(account, env), background_args(prompt, model, effort, false, (&dirs.0, &dirs.1)))
}

/// A command that resumes a session, in `mode` where one's asked for (mode.rs `resume_modes`).
fn resumed_in_mode(command: String, mode: Option<&str>) -> String {
    match mode.filter(|m| super::mode::session_mode(m).is_some()) {
        Some(m) => command.replacen(" --resume ", &format!(" --permission-mode={m} --resume "), 1),
        None => command,
    }
}

impl crate::harness::MovesAccounts for ClaudeCode {
    /// `--resume` takes a transcript's path as well as a session's ID (2.1.287), from any
    /// account's folder, and the copy is written under the account that runs it. Another org's
    /// account goes on with it, signed thinking blocks and all (checked 2026-10-02: a Sonnet
    /// conversation from one org's account, resumed under another's in a terminal and with
    /// `-p`). Its first reply there reads the whole conversation uncached, since a prompt cache
    /// is its org's own.
    fn move_to(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, prompt: &str, model: Option<&str>, effort: Option<&str>) -> anyhow::Result<crate::harness::Typed> {
        let mut typed = fork_as(to, &crate::util::sh_quote(&self.newest_record(ctx, s)?.to_string_lossy()), &crate::start::new_session_id(), prompt, move_name(s), model, effort);
        // A bot's session moved goes on as the bot's, with its tools.
        typed.input = typed.input.replacen(" --resume ", &format!("{} --resume ", tools_args(crate::bots::tools::BotTools::of(s).as_ref())), 1);
        typed.env.push(disable_account_dialog_env());
        Ok(typed)
    }

    /// A background job takes the transcript's path too: `--bg --resume <path> --fork-session`
    /// under the other account starts a job there that goes on from it (checked on 2.1.287,
    /// 2026-10-02), its session ID the service's choice, as any `--bg` start's is.
    fn move_to_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> anyhow::Result<Option<String>> {
        let command = fork_command(to, &crate::util::sh_quote(&self.newest_record(ctx, s)?.to_string_lossy()), prompt, move_name(s), model, effort, &bg_env(ctx.env, true));
        // A bot's session moved goes on as the bot's, with its tools.
        let command = command.replacen(" --resume ", &format!("{} --resume ", tools_args(crate::bots::tools::BotTools::of(s).as_ref())), 1);
        let (_, id) = start_background_env(to, cwd, &command, &[(DISABLE_ACCOUNT_DIALOG_VAR, "1")])?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &to.name, &id)))
    }

    /// Copies the full `.jsonl` transcript into `to`'s `projects/` directory under a fresh session
    /// ID and adopts it into `to`'s `claude-agent-acp` process so Codealong-hosted Claude → Claude
    /// moves preserve the entire conversation losslessly (including model/effort switches).
    fn move_to_codealong(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<crate::acp::QueueAuthor>) -> anyhow::Result<String> {
        let src = self.newest_record(ctx, s)?;
        let new_id = crate::start::new_session_id();
        let adopt_cwd = transcript_cwd(&src).map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| cwd.to_path_buf());
        let dest = copy_transcript_for_account(&src, &to.home_path(), &new_id, move_name(s))?;
        match crate::acp::adopt_status(to, &new_id, &adopt_cwd, prompt, model, effort, author) {
            Ok(key) => Ok(key),
            Err((e, adopted)) => {
                // Only remove the copied transcript when pickup never succeeded; once `adopt`
                // resumed and persisted `new_id` (e.g. plain Stop or option-tuning error), the
                // target `.jsonl` must stay on disk so later sends and restarts can resume it.
                if !adopted {
                    let _ = std::fs::remove_file(&dest);
                }
                Err(e)
            }
        }
    }
}

impl crate::harness::MovesFolders for ClaudeCode {
    /// Claude Code goes on with a session in whatever folder `--resume` runs in, as itself: its
    /// transcript stays where it was, in the first folder's project, and its lines say the
    /// folder it's in now (checked on 2.1.289, 2026-10-05, a session that had been a background
    /// job too). The folder it may still read comes before `--resume`, whole, so it takes
    /// nothing after it.
    fn move_folder(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, keep: Option<&Path>, prompt: &str) -> anyhow::Result<crate::harness::Typed> {
        let (input, mut env) = claude_resume_input(ctx.account, &resume_args(ctx.account, s, home_of_account), prompt, None, None, crate::bots::tools::BotTools::of(s).as_ref());
        let input = match keep {
            Some(dir) => input.replacen(" --resume ", &format!(" --add-dir={} --resume ", crate::util::sh_quote(&dir.to_string_lossy())), 1),
            None => input,
        };
        env.push((crate::start::SESSION_VAR.to_string(), s.key.clone()));
        if moved_across_accounts(ctx.account, s, home_of_account) {
            env.push(disable_account_dialog_env());
        }
        Ok(crate::harness::Typed { input, env, key: Some(s.key.clone()) })
    }

    /// As itself, unless a background job has had it (`resume_job_command`); the roster says which.
    fn move_folder_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, keep: Option<&Path>, prompt: &str) -> anyhow::Result<Option<String>> {
        let (from, name) = resume_job_from(ctx.account, s, home_of_account);
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = resume_job_command(ctx.account, &from, name, keep, prompt, None, None, crate::bots::tools::BotTools::of(s).as_ref(), &bg_env(ctx.env, moved));
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }
}

/// `--bg` (background_args), and what's in `<home>/jobs` (claude/teardown.rs).
impl crate::harness::Background for ClaudeCode {
    fn background_command(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> String {
        format!("{}{}{}{}{}", account.command(), name_arg(ask.name), tools_args(ask.tools), settings_arg(account, ask.env), background_args(ask.prompt, ask.model, ask.effort, ask.worktree, (ask.images_dir, ask.files_dir)))
    }

    fn start_in_background(&self, account: &AccountCfg, cwd: &Path, command: &str) -> anyhow::Result<crate::start::Started> {
        let (job, id) = start_background(account, cwd, command)?;
        Ok(match id {
            Some(id) => crate::start::Started { key: Some(Session::key_for(Harness::Claude, &account.name, &id)), message: None },
            None => crate::start::Started { key: None, message: Some(format!("{} is starting in the background as {job}.", account.name)) },
        })
    }

    /// As itself, unless a background job has had it (`resume_job_command`); the roster says which.
    fn resume_in_background(&self, ctx: &crate::harness::Ctx, s: &Session, cwd: &Path, ask: &crate::harness::StartAsk) -> anyhow::Result<Option<String>> {
        let (from, name) = resume_job_from(ctx.account, s, home_of_account);
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = resumed_in_mode(resume_job_command(ctx.account, &from, name, None, ask.prompt, ask.model, ask.effort, ask.tools, &bg_env(ctx.env, moved)), ask.mode);
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }

    /// `claude rm <job>` for each background job whose record names the worktree: once the
    /// folder is gone it drops the job's state and keeps its transcript (2.1.296).
    /// The jobs that held the worktree at `path` go with it, but for one whose scratch folder holds
    /// work that's nowhere else (`job_sweep::unsaved_in`), which `claude rm` would delete with it:
    /// that one stays, for the sweep to look at as it looks at every finished job.
    fn forget_worktree(&self, ctx: &crate::harness::Ctx, path: &Path) -> Vec<crate::cleanup::AccountCommand> {
        let home = ctx.account.home_path();
        teardown::jobs_in(&home, path).into_iter().filter(|job| crate::job_sweep::unsaved_in(&home.join("jobs").join(job)).is_none()).map(|job| teardown::forget(ctx.account, &job)).collect()
    }

    fn finished_jobs(&self, ctx: &crate::harness::Ctx) -> Vec<crate::job_sweep::Finished> {
        teardown::finished_jobs(ctx.account)
    }
}

impl crate::harness::Forks for ClaudeCode {
    fn fork(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, name: Option<&str>) -> anyhow::Result<crate::harness::Typed> {
        let mut typed = fork_as(ctx.account, &shell_word(&resume_from(ctx.account, s)), &crate::start::new_session_id(), "", name, None, None);
        if moved_across_accounts(ctx.account, s, home_of_account) {
            typed.env.push(disable_account_dialog_env());
        }
        Ok(typed)
    }

    /// A background job under the account's service, whichever way the session runs: Claude
    /// Code copies the conversation from its transcript (`fork_command`).
    fn fork_background(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        let moved = moved_across_accounts(ctx.account, s, home_of_account);
        let command = fork_command(ctx.account, &shell_word(&resume_from(ctx.account, s)), prompt, name, None, None, &bg_env(ctx.env, moved));
        let extra = moved.then_some((DISABLE_ACCOUNT_DIALOG_VAR, "1"));
        let (_, id) = start_background_env(ctx.account, cwd, &command, extra.as_slice())?;
        Ok(id.map(|id| Session::key_for(Harness::Claude, &ctx.account.name, &id)))
    }

    /// Codealong runs the copy (claude-agent-acp), whose SDK writes it without running a turn,
    /// cut at the last message before your prompt (`conversation::fork_point_before`); before your
    /// answers to an `AskUserQuestion`, at the message that asked. Claude Code, resuming a copy
    /// whose last call has no result, gives it one, "[Tool call interrupted: the session ended
    /// before this call's result was recorded…]", and the agent goes on with the call's questions
    /// in mind (2.1.326, Haiku 5.5, 2026-11-17). Rewind to this question asks you for the answers
    /// first, and the copy goes on with them rather than asking again. A
    /// background job can't cut one: `--resume-session-at` is for print mode only (2.1.305's
    /// help). The copy goes on in the folder its transcript was started in, which is where the
    /// SDK looks for the transcript, as `--resume` does. What's copied is the transcript the
    /// conversation was read from, which for a copy not yet written is the one it continues.
    /// A point the adapter doesn't find is refused before anything is copied, and said in words
    /// of what it was: a cut anywhere else would leave out what came between, a call's result or
    /// a prompt of yours, with nothing to say so.
    fn fork_from(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path, point: crate::api::ForkPoint, prompt: &str, name: Option<&str>) -> anyhow::Result<Option<String>> {
        let path = record(self, ctx, s)?;
        use crate::api::ForkPoint::*;
        let through = match point {
            Latest => None,
            First { cursor } => return crate::acp::start_as(ctx.account, cwd, &conversation::resent(&path, cursor, prompt), None, None, None, None, name).map(|(key, _)| Some(key)),
            Before { cursor } => Some(conversation::fork_point_before(&path, cursor)?.ok_or_else(|| crate::harness::nothing_before(Harness::Claude))?),
            Through { cursor } => Some(conversation::reply_id(&path, cursor)?),
        };
        // Restoring hidden artifact context by itself would send a turn before the user typed.
        let prompt = match point {
            Before { cursor } if !prompt.is_empty() => conversation::resent(&path, cursor, prompt),
            _ => String::new(),
        };
        let cwd = transcript_cwd(&path).map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| cwd.to_path_buf());
        let id = path.file_stem().and_then(|n| n.to_str()).unwrap_or(&s.id);
        let dir = path.parent();
        let title = name.map(str::trim).filter(|t| !t.is_empty());
        let key = match crate::acp::fork(ctx.account, id, &cwd, &prompt, through.as_deref(), title, |copy_id| {
            // Fallback when session/set_title is refused or times out: stamp custom-title onto the
            // forked transcript before the first prompt is sent.
            if let (Some(dir), Some(title)) = (dir, title) {
                name_fork_transcript(dir, copy_id, title);
            }
        }) {
            // claude-agent-acp 0.81.2 answers "Invalid params: Fork point message <id> was not
            // found in session <id>" (checked 2026-10-20).
            Err(e) if through.is_some_and(|id| e.to_string().contains(&format!("{id} was not found"))) => Err(anyhow::anyhow!(
                "Claude Code couldn't find that point in the current conversation. It may be on a branch the session left or follow a message it hasn't answered yet. Choose another message."
            )),
            got => got,
        }?;
        Ok(Some(key))
    }

    fn supports_edit_from(&self) -> bool { true }
}

impl crate::harness::Resuming for ClaudeCode {
    /// Anthropic's API, which a Claude.ai sign-in uses. An account sent elsewhere
    /// (`ANTHROPIC_BASE_URL`, Bedrock, Vertex) is tried here all the same: a Mac that reaches
    /// one after a sleep reaches the other.
    fn api_address(&self) -> Option<&'static str> {
        Some("api.anthropic.com:443")
    }

    /// What a window types to resume it in a terminal: a bot's session now goes on with its own
    /// tools (bots/tools.rs), as a resume from Codealong does; any other as its record says.
    fn resume_typed(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let Some(tools) = crate::bots::tools::BotTools::of(s) else { return s.resume_command.clone() };
        s.resume_command.as_ref()?;
        Some(claude_resume_input(account, &resume_args(account, s, home_of_account), "", None, None, Some(&tools)).0.trim_end().to_string())
    }

    fn resume_env(&self, account: &AccountCfg, s: &Session) -> Vec<(String, String)> {
        if moved_across_accounts(account, s, home_of_account) {
            vec![disable_account_dialog_env()]
        } else {
            Vec::new()
        }
    }

    fn resume(&self, account: &AccountCfg, s: &Session, ask: &crate::harness::StartAsk) -> anyhow::Result<(String, Vec<(String, String)>)> {
        let (input, mut env) = claude_resume_input(account, &resume_args(account, s, home_of_account), ask.prompt, ask.model, ask.effort, ask.tools);
        let input = resumed_in_mode(input, ask.mode);
        if moved_across_accounts(account, s, home_of_account) {
            env.push(disable_account_dialog_env());
        }
        Ok((input, env))
    }

    fn resume_modes(&self, account: &AccountCfg) -> Option<codealong_peer::api::ResumeModes> {
        super::mode::resume_modes(account)
    }

    /// A terminal, the background service, the Claude app (`claude://resume` takes a session
    /// the command line started) and Codealong (the ACP session is the Claude session).
    fn resumes_in(&self, place: crate::start::Place) -> bool {
        use crate::start::Place;
        matches!(place, Place::Terminal | Place::Background | Place::ClaudeApp | Place::Codealong)
    }

    fn app_way(&self) -> Option<crate::send::Route> {
        Some(app::InApp.into())
    }
}

impl crate::harness::Stopping for ClaudeCode {
    /// A background job stops under its account's service, which keeps the conversation
    /// (`claude stop <job>`).
    fn stop(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        let Some(command) = s.attach_command.as_deref().and_then(|attach| stop_command(ctx.account, attach)) else {
            anyhow::bail!("It isn't a background job, so it closes with its terminal.");
        };
        command.run(std::time::Duration::from_secs(30)).map_err(|why| anyhow::anyhow!("Couldn't stop the job: {why}"))?;
        Ok(format!("Stopped “{}”. Its conversation is kept and resumes like any other.", s.title))
    }

    /// Escape, Claude Code's own interrupt: pressed in the terminal it runs in, or, for a
    /// background job, through its account's service.
    fn interrupts(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> bool {
        keys_reach(ctx, s)
    }

    /// Presses Escape only while its own record says a turn is running: busy, or waiting on a
    /// prompt, which Escape answers No to, ending the turn. With nothing running, an Escape would
    /// go to whatever the terminal shows then (two in a row open Claude Code's rewind).
    fn interrupt(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        let home = ctx.account.home_path();
        let registry = session_entry(&home, s).ok_or_else(|| anyhow::anyhow!("It isn't running any more."))?;
        if !matches!(registry.status.as_str(), "busy" | "waiting") {
            anyhow::bail!("Its turn has already ended.");
        }
        press_in(&home, s, &registry, crate::launch::Key::Escape, "Open it to stop it there.")?;
        Ok(format!("Stopped “{}”.", s.title))
    }

    /// `/exit` asks what to do with the worktree the session made, or removes it when nothing in
    /// it would be lost, before the process ends (`transcript::own_worktree`).
    fn exit_command(&self) -> Option<&'static str> {
        Some("/exit")
    }

    /// `/exit` asks of commits counted from where the worktree started, pushed and landed ones
    /// too, of every worktree a `WorktreeCreate` hook made, clean or not, and of one whose HEAD
    /// went on to another branch: answered by its dialog's Keep (`exiting::keep`).
    fn exit_keep(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<()> {
        exiting::keep(ctx, s)
    }
}

impl crate::harness::Starting for ClaudeCode {
    /// In Codealong by default; the Claude app runs the account in `~/.claude`.
    fn places(&self, account: &crate::config::AccountCfg, home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        use crate::start::Place;
        Ok(if crate::util::expand_in(&account.home, home) == home.join(".claude") {
            vec![Place::Codealong, Place::Terminal, Place::Background, Place::ClaudeApp]
        } else {
            vec![Place::Codealong, Place::Terminal, Place::Background]
        })
    }

    /// `-w/--worktree` makes one and chooses its folder, branch and base itself (or a repo's
    /// WorktreeCreate hook does).
    fn makes_worktrees(&self) -> bool {
        true
    }

    /// `--name` on its command line, in a terminal or the background (`start_in_terminal`,
    /// `background_command`). The Claude app's link takes none, and claude-agent-acp 0.114.0 no
    /// title (acp/start_mode.rs `entitle`).
    fn names_at_start(&self, place: crate::start::Place) -> bool {
        matches!(place, crate::start::Place::Terminal | crate::start::Place::Background)
    }

    /// By `--permission-mode` on its command line (`tools_args`), which its settings' default mode
    /// gives way to, but `--dangerously-skip-permissions` in the account's own command doesn't.
    fn asks_first(&self, account: &AccountCfg, place: crate::start::Place) -> std::result::Result<(), String> {
        match place {
            crate::start::Place::Terminal | crate::start::Place::Background if super::mode::words(account.command()).contains(&"--dangerously-skip-permissions") =>
                Err(format!("{}’s command skips permission prompts", account.name)),
            crate::start::Place::Terminal | crate::start::Place::Background | crate::start::Place::Codealong => Ok(()),
            _ => Err("The Claude app starts a session in the mode you last picked there".into()),
        }
    }

    /// A background job is told to call EnterWorktree before its first edit, and its edits in
    /// the shared checkout are refused until it has, unless the settings say otherwise
    /// (`start::isolates_in_background`).
    fn isolates(&self, account: &AccountCfg, place: crate::start::Place, folder: &Path) -> bool {
        place == crate::start::Place::Background && isolates_in_background(&account.home_path(), folder)
    }

    /// The repo's `WorktreeCreate` hooks (`teardown::create_hooks`), which Claude Code runs only
    /// in a folder the account trusts.
    fn setup_worktree(&self, ctx: &crate::harness::Ctx, main: &Path, name: &str) -> Result<Vec<crate::cleanup::Hook>, String> {
        let hooks = teardown::create_hooks(main, name);
        if hooks.is_empty() || trust::trusts(&ctx.account.home_path(), main) {
            return Ok(hooks);
        }
        Err(format!("{} doesn't trust {}, so Codealong won't run its WorktreeCreate hook", ctx.account.name, crate::util::tilde(main)))
    }

    /// The repo's `WorktreeRemove` hooks (`teardown::remove_hooks`), which Claude Code runs only
    /// in a folder the account trusts.
    fn teardown(&self, ctx: &crate::harness::Ctx, main: &Path, worktree: &Path) -> Result<Vec<crate::cleanup::Hook>, String> {
        let hooks = teardown::remove_hooks(main, worktree);
        if hooks.is_empty() || trust::trusts(&ctx.account.home_path(), main) {
            return Ok(hooks);
        }
        Err(format!("{} doesn't trust {}, so Claude Code wouldn't run its WorktreeRemove hook", ctx.account.name, crate::util::tilde(main)))
    }

    /// Trusts the folder for the account (`trust_folder`): Claude Code stops a new session at
    /// its trust prompt in a folder it hasn't trusted, where the default answer quits, and
    /// `--bg` refuses to start there. You chose the folder, as answering the prompt would. A
    /// start goes ahead without it, and Claude Code asks. Codealong's folders of attachments are
    /// trusted too (`start_trusts`), which a start, resume or fork adds (`--add-dir`) when its
    /// prompt has any: from 2.1.326 Claude Code checks an added folder as it does the session's,
    /// `--bg` refusing an untrusted one ("Added folder not trusted") and a terminal start
    /// stopping at a prompt about it, whose No quits. They hold only what Codealong kept there.
    fn before_start(&self, account: &AccountCfg, folder: &Path) {
        let attachments = [crate::attachments::images_dir(), crate::attachments::files_dir()];
        for f in start_trusts(folder, &crate::config::chats_dir(), attachments) {
            if let Err(e) = trust_folder(&account.home_path(), &f) {
                eprintln!("Couldn't trust {} for {}: {e:#}", crate::util::tilde(&f), account.name);
            }
        }
        if let Err(e) = self.sync_chrome_profile(account) {
            eprintln!("Couldn't pair Chrome profile for {}: {e:#}", account.name);
        }
    }

    /// Claude Code takes `session_id` as its own (`--session-id`), so the board knows the
    /// session the moment it appears. `--worktree` takes an optional name, so it goes first:
    /// followed by the prompt it would take the prompt as a name. Attachments go as file
    /// mentions, with their folders added so it can read them without asking; `--add-dir` takes
    /// several folders, so each comes before `--session-id`, which ends it.
    /// A schedule's or a bot's session goes by its name (`--name`) from its first line: Claude Code
    /// writes it as the user's own (`nameSource: "user"`) and never titles it itself (with `--bg`,
    /// 2.1.346).
    fn start_in_terminal(&self, account: &AccountCfg, ask: &crate::harness::StartAsk) -> crate::harness::Typed {
        use crate::start::{FILES_VAR, IMAGES_VAR, PROMPT_VAR, SESSION_VAR};
        let (has_images, _) = crate::attachments::kinds(ask.prompt);
        let has_files = crate::attachments::uses_files_dir(ask.prompt, ask.files_dir);
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Mention);
        let prompt = prompt.trim();
        let key = Session::key_for(Harness::Claude, &account.name, ask.session_id);
        let mut input = account.command().to_string();
        let mut env = Vec::new();
        if ask.worktree {
            input.push_str(" --worktree");
        }
        for (has, var, dir) in [(has_images, IMAGES_VAR, ask.images_dir), (has_files, FILES_VAR, ask.files_dir)] {
            if has {
                input.push_str(&format!(" --add-dir \"${var}\""));
                env.push((var.to_string(), dir.to_string_lossy().to_string()));
            }
        }
        input.push_str(&name_arg(ask.name));
        input.push_str(&tools_args(ask.tools));
        input.push_str(&format!(" --session-id {}", ask.session_id));
        env.push((SESSION_VAR.to_string(), key.clone()));
        if let Some(m) = ask.model {
            input.push_str(&format!(" --model '{m}'"));
        }
        if let Some(e) = ask.effort {
            input.push_str(&format!(" --effort {e}"));
        }
        if !prompt.is_empty() {
            input.push_str(&format!(" \"${PROMPT_VAR}\""));
            env.push((PROMPT_VAR.to_string(), crate::start::as_argument(prompt)));
        }
        input.push('\n');
        crate::harness::Typed { input, env, key: Some(key) }
    }

    /// `claude://code/new` opens the Claude app's new-session page with the folder and prompt
    /// filled in; it takes no model or worktree, which the page has its own choices for.
    fn app_link(&self, folder: &Path, ask: &crate::harness::StartAsk) -> Option<String> {
        let prompt = crate::attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, crate::attachments::Style::Mention);
        Some(crate::start::with_param(format!("claude://code/new?folder={}", urlencoding::encode(&folder.to_string_lossy())), "q", prompt.trim()))
    }

    fn start_in_app(&self, _account: &AccountCfg, lane: &str, _folder: &Path, ask: &crate::harness::StartAsk, link: &str) -> anyhow::Result<crate::start::Started> {
        crate::launch::open_url(link)?;
        let message = if ask.prompt.trim().is_empty() { format!("A new Claude app session is open in {lane}.") } else { "Your prompt is waiting in a new Claude app session. Send it from there.".to_string() };
        Ok(crate::start::Started { key: None, message: Some(message) })
    }

    fn place_bundle(&self, place: crate::start::Place) -> Option<&'static str> {
        (place == crate::start::Place::ClaudeApp).then_some(app::BUNDLE_ID)
    }
}







#[cfg(test)]
mod tests {
    use super::*;

    /// A schedule's or a bot's session is named on the command line that starts it, in a terminal
    /// or in the background, so Claude Code never shows a title of its own for it; any other start
    /// is as before.
    #[test]
    fn a_named_start_goes_by_its_name_from_the_start() {
        use crate::harness::{Background, StartAsk, Starting};
        let a = AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: Some("claude2".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let ask = StartAsk { prompt: "Watch the deploys", session_id: id, model: None, effort: None, mode: None, worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: Some("Kestrel's watch"), env: &[] };
        let claude = crate::claude::ClaudeCode;
        assert_eq!(claude.background_command(&a, &ask), "claude2 --name 'Kestrel'\\''s watch' --bg -- 'Watch the deploys'");
        assert_eq!(claude.start_in_terminal(&a, &ask).input, format!("claude2 --name 'Kestrel'\\''s watch' --session-id {id} \"${}\"\n", crate::start::PROMPT_VAR));
        let unnamed = StartAsk { name: None, ..ask };
        assert!(!claude.background_command(&a, &unnamed).contains("--name"));
        assert!(!claude.start_in_terminal(&a, &unnamed).input.contains("--name"));
        // So it goes by its name from its start there, and is named after its first prompt
        // anywhere else: the Claude app's link and Codealong's own agent take no name.
        use crate::start::Place;
        assert!(claude.names_at_start(Place::Terminal) && claude.names_at_start(Place::Background));
        assert!(!claude.names_at_start(Place::ClaudeApp) && !claude.names_at_start(Place::Codealong));
    }

    /// A bot's session starts and resumes with Codealong's own server for it alone, its tools let
    /// through without asking, ahead of `--bg` and its prompt; any other session as before.
    #[test]
    fn a_bots_session_is_started_and_resumed_with_its_own_tools() {
        let tools = crate::bots::tools::BotTools { bot: "b-sec".into(), n: 14, asks_first: false };
        let args = tools_args(Some(&tools));
        assert!(args.starts_with(" --mcp-config='{\"mcpServers\":{\"codealong-bot\":{"), "{args}");
        assert!(args.contains("\"args\":[\"bot\",\"mcp\",\"b-sec\",\"--n\",\"14\"]"), "{args}");
        assert!(args.ends_with(" --allowedTools='mcp__codealong-bot__say,mcp__codealong-bot__ask,mcp__codealong-bot__asks,mcp__codealong-bot__dismiss_ask,mcp__codealong-bot__status,mcp__codealong-bot__hand_over,mcp__codealong-bot__hand_back,mcp__codealong-bot__hand_overs,mcp__codealong-bot__reply,mcp__codealong-bot__draft_reply,mcp__codealong-bot__remember'"), "{args}");
        assert_eq!(tools_args(None), "");
        assert_eq!(tools_args(Some(&crate::bots::tools::BotTools { asks_first: true, ..tools.clone() })), format!(" --permission-mode=default{args}"));
        let a = AccountCfg { name: "claude".into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let job = resume_job_command(&a, "c0", None, None, "go on", None, None, Some(&tools), &[]);
        let (at_tools, at_bg) = (job.find("--mcp-config=").unwrap(), job.find(" --bg").unwrap());
        assert!(at_tools < at_bg && job.ends_with("--bg -- 'go on'"), "{job}");
        let (input, _) = claude_resume_input(&a, "c0", "go on", None, None, Some(&tools));
        assert!(input.find("--allowedTools=").unwrap() < input.find(" --resume c0").unwrap(), "{input}");
        assert_eq!(resume_job_command(&a, "c0", None, None, "go on", None, None, None, &[]), "claude --resume c0 --bg -- 'go on'");
        // In a mode picked for it, and only one Claude Code has.
        let job = |mode| resumed_in_mode(resume_job_command(&a, "c0", None, None, "--resume this", None, None, None, &[]), mode);
        assert_eq!(job(Some("plan")), "claude --permission-mode=plan --resume c0 --bg -- ' --resume this'");
        assert_eq!(job(Some("x; rm -rf ~")), job(None));
    }

    /// A bot that asks before it changes anything starts only where it can be told to: not under a
    /// command that skips permission prompts whatever its flags, nor in the Claude app; another
    /// harness's only where Codealong runs it.
    #[test]
    fn a_bot_that_asks_first_starts_only_where_it_can_be_told_to() {
        use crate::{harness::Starting, start::Place};
        let a = |command: Option<&str>| AccountCfg { name: "claude".into(), harness: "claude".into(), home: "/h".into(), command: command.map(String::from), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let claude = |command, place| crate::claude::ClaudeCode.asks_first(&a(command), place);
        assert!(claude(None, Place::Background).is_ok() && claude(None, Place::Codealong).is_ok());
        assert!(claude(Some("claude --dangerously-skip-permissions"), Place::Background).is_err_and(|why| why.contains("skips permission prompts")));
        assert!(claude(None, Place::ClaudeApp).is_err());
        let codex = |home: &str| AccountCfg { name: "codex".into(), harness: "codex".into(), home: home.into(), ..a(None) };
        assert!(crate::codex::Codex.asks_first(&codex("/h"), Place::Terminal).is_err() && crate::codex::Codex.asks_first(&codex("/h"), Place::Codealong).is_ok());
        let home = crate::fixtures::scratch("asks-first-codex");
        std::fs::write(home.join("config.toml"), "approvals_reviewer = \"auto_review\"\n").unwrap();
        assert!(crate::codex::Codex.asks_first(&codex(&home.to_string_lossy()), Place::Codealong).is_err_and(|why| why.contains("reviewer agent")));
        assert!(crate::opencode::OpenCode.asks_first(&a(None), Place::Codealong).is_err());
    }

    /// A background job runs in a process the service started earlier, so the environment the
    /// settings give a session (session_env.rs) goes on its command line as `--settings`' `env`,
    /// ahead of `--bg`, on a start, a resume and a fork alike; a session with none gets no flag.
    #[test]
    fn a_background_job_takes_its_settings_env_as_settings() {
        use crate::harness::{Background, StartAsk};
        let a = AccountCfg { name: "claude".into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let env = vec![("GOMAXPROCS".to_string(), "2".to_string()), ("NOTE".to_string(), "it's \"quoted\"".to_string())];
        let flag = " --settings='{\"env\":{\"GOMAXPROCS\":\"2\",\"NOTE\":\"it'\\''s \\\"quoted\\\"\"}}'";
        assert_eq!(settings_arg(&a, &env), flag);
        assert_eq!(settings_arg(&a, &[]), "");
        let ask = StartAsk { prompt: "Build it", session_id: "s1", model: None, effort: None, mode: None, worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None, env: &env };
        assert_eq!(crate::claude::ClaudeCode.background_command(&a, &ask), format!("claude{flag} --bg -- 'Build it'"));
        assert_eq!(resume_job_command(&a, "c0", None, None, "go on", None, None, None, &env), format!("claude --resume c0{flag} --bg -- 'go on'"));
        let dirs = (Path::new("/i"), Path::new("/f"));
        assert_eq!(fork_command_in(&a, "c0", "go on", None, None, None, dirs, &env), format!("claude --resume c0 --fork-session{flag} --bg -- 'go on'"));
        // The shell that asks for the job reads the flag back as the JSON it was.
        let out = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", &format!("printf %s {}", flag.trim_start_matches(" --settings="))]).output().unwrap();
        let read: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(read["env"]["NOTE"], "it's \"quoted\"");
    }

    /// An alias says the version it stands for, so `claude 5.6` finds Opus: the one the account's
    /// settings set it to, else the newest its sessions ran on, and none where neither says.
    #[test]
    fn an_alias_is_named_by_the_version_it_stands_for() {
        use crate::harness::Models;
        let home = crate::fixtures::scratch("alias-versions");
        let a = AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let named = |ran: &[&str]| {
            let mut models = crate::claude::ClaudeCode.models(&a);
            crate::claude::ClaudeCode.name_versions(&a, &mut models, ran);
            models.into_iter().map(|m| m.label).collect::<Vec<_>>()
        };
        let ran = ["claude-opus-5-5", "claude-opus-5-6", "claude-opus-5-20260301", "claude-fable-5", "gpt-6-astra"];
        assert_eq!(named(&ran), ["Fable 5", "Fable 5 (1M context)", "Opus 5.6", "Opus 5.6 (1M context)", "Sonnet", "Sonnet (1M context)", "Haiku", "Opus Plan Mode: Opus to plan, Sonnet to build"]);
        std::fs::write(home.join("settings.json"), r#"{"env":{"ANTHROPIC_DEFAULT_OPUS_MODEL":"us.anthropic.claude-opus-4-8-v1:0","ANTHROPIC_DEFAULT_FABLE_MODEL":"my-gateway-model"}}"#).unwrap();
        assert_eq!(named(&ran)[..4], ["Fable", "Fable (1M context)", "Opus 4.8", "Opus 4.8 (1M context)"], "what the settings set it to, though newer ones ran");
    }

    #[test]
    fn a_background_job_isolates_itself_unless_its_settings_say_none() {
        let dir = crate::fixtures::scratch("bg-isolation");
        // The account's, the repo's, its local ones and the managed ones: scratch files all.
        let files: Vec<PathBuf> = ["account.json", "repo.json", "local.json", "managed.json"].iter().map(|f| dir.join(f)).collect();
        let set = |i: usize, text: &str| std::fs::write(&files[i], text).unwrap();
        let isolated = |launched: Option<&str>| isolated_by(&files, launched);
        assert!(isolated(None), "with no file, it isolates");
        set(0, r#"{"worktree":{"bgIsolation":"none"}}"#);
        assert!(!isolated(None));
        set(1, r#"{"worktree":{"bgIsolation":"worktree"}}"#);
        assert!(isolated(None), "the repo's over the account's");
        set(2, r#"{"worktree":{"bgIsolation":"none"}}"#);
        assert!(!isolated(None), "the local ones over the repo's");
        set(3, r#"{"worktree":{"bgIsolation":"worktree"}}"#);
        assert!(isolated(None), "the managed ones over all");
        set(3, r#"{"worktree":{"bgIsolation":"off"}}"#);
        assert!(!isolated(None), "a word it doesn't take leaves the setting unset in that file");
        // The variable, launched with or from any file's `env`, wins over the setting in a file
        // ranked higher, and a file's over the one it was launched with.
        assert!(isolated(Some("worktree")));
        set(0, r#"{"env":{"CLAUDE_BG_ISOLATION":"worktree"}}"#);
        assert!(isolated(None));
        assert!(isolated(Some("none")), "a file's variable over the one it was launched with");
        set(3, "not json");
        set(1, r#"{"env":{"CLAUDE_BG_ISOLATION":"none"}}"#);
        assert!(!isolated(None), "the higher file's variable, a broken file passed over");
        // The variable is replaced before its value is looked at: an empty one in a higher file
        // says nothing, and the setting decides.
        set(1, "{}");
        set(3, r#"{"env":{"CLAUDE_BG_ISOLATION":""},"worktree":{"bgIsolation":"none"}}"#);
        assert!(!isolated(None), "the managed variable empties the account's, and its setting decides");
        assert!(!isolated(Some("worktree")));
        set(0, "{}");
        set(2, "{}");
        set(3, "{}");
        assert!(!isolated(Some("none")), "launched with none, nothing replacing it");
        assert!(isolated(Some("")), "an empty one says nothing");
    }

    #[test]
    fn stops_a_job_by_the_id_it_attaches_to() {
        let a = crate::config::AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert_eq!(stop_command(&a, "claude2 attach 6e07c149").map(|c| c.command).as_deref(), Some("claude2 stop 6e07c149"));
        assert_eq!(stop_command(&a, "claude2 attach 6e07c149; rm -rf ~"), None);
        assert_eq!(stop_command(&a, "claude2 --resume 6e07c149"), None);
    }

    #[test]
    fn forks_under_an_id_it_picks() {
        let a = crate::config::AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let f = fork_as(&a, "4f1c2a9e-0b7d-4e21-9c55-1a2b3c4d5e6f", "9d8c7b6a-5f4e-4d3c-8b2a-1f0e9d8c7b6a", "", None, None, None);
        assert_eq!(f.input, "claude2 --resume 4f1c2a9e-0b7d-4e21-9c55-1a2b3c4d5e6f --fork-session --session-id 9d8c7b6a-5f4e-4d3c-8b2a-1f0e9d8c7b6a\n");
        assert_eq!(f.key.as_deref(), Some("claude:claude2:9d8c7b6a-5f4e-4d3c-8b2a-1f0e9d8c7b6a"));
        assert_eq!(f.env, vec![("CODEALONG_SESSION".to_string(), "claude:claude2:9d8c7b6a-5f4e-4d3c-8b2a-1f0e9d8c7b6a".to_string())]);
    }

    #[test]
    fn reads_the_effort_a_claude_account_starts_on() {
        let home = crate::fixtures::scratch("claude-default-effort");
        let a = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert_eq!(default_effort(&a), None);
        std::fs::write(home.join("settings.json"), r#"{"model":"opus","effortLevel":"xhigh"}"#).unwrap();
        assert_eq!(default_effort(&a).as_deref(), Some("xhigh"));
        // Per-model modelSettings.<default_model>.effortLevel takes precedence over top-level effortLevel.
        std::fs::write(home.join("settings.json"), r#"{"model":"opus","effortLevel":"medium","modelSettings":{"opus":{"effortLevel":"high"}}}"#).unwrap();
        assert_eq!(default_effort(&a).as_deref(), Some("high"));
        // Alias `model: "opus"` (or `opus[1m]`) resolves to `modelSettings["claude-opus-5-5"].effortLevel`
        // even without a top-level `effortLevel` (matching claude/switch.rs's fixture shape).
        std::fs::write(home.join("settings.json"), r#"{"model":"opus","modelSettings":{"claude-opus-5-5":{"effortLevel":"high"}}}"#).unwrap();
        assert_eq!(default_effort(&a).as_deref(), Some("high"));
        std::fs::write(home.join("settings.json"), r#"{"model":"opus[1m]","modelSettings":{"claude-opus-5-5":{"effortLevel":"xhigh"}}}"#).unwrap();
        assert_eq!(default_effort(&a).as_deref(), Some("xhigh"));
        // env.CLAUDE_CODE_EFFORT_LEVEL overrides both.
        std::fs::write(home.join("settings.json"), r#"{"model":"opus","effortLevel":"medium","modelSettings":{"opus":{"effortLevel":"high"}},"env":{"CLAUDE_CODE_EFFORT_LEVEL":"max"}}"#).unwrap();
        assert_eq!(default_effort(&a).as_deref(), Some("max"));
        // Unknown levels are ignored.
        std::fs::write(home.join("settings.json"), r#"{"effortLevel":"turbo"}"#).unwrap();
        assert_eq!(default_effort(&a), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn moves_a_session_to_another_folder_as_itself() {
        use crate::harness::MovesFolders;
        let id = "4f1c2a9e-0b7d-4e21-9c55-1a2b3c4d5e6f";
        let home = crate::fixtures::scratch("move-folder");
        let a = crate::config::AccountCfg { name: "claude2".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&a);
        let s = Session::new(Harness::Claude, "claude2", id);
        // It resumes by its own ID wherever the terminal opens, so its key stays.
        let moved = super::super::ClaudeCode.move_folder(&ctx, &s, None, "You moved").unwrap();
        assert_eq!(moved.input, format!("claude2 --resume {id} \"$CODEALONG_PROMPT\"\n"));
        assert_eq!(moved.key.as_deref(), Some(s.key.as_str()));
        assert!(moved.env.contains(&("CODEALONG_SESSION".to_string(), s.key.clone())));
        assert!(moved.env.contains(&("CODEALONG_PROMPT".to_string(), "You moved".to_string())));
        // A chat's folder stays readable, given whole before --resume so it takes nothing more.
        let from_chat = super::super::ClaudeCode.move_folder(&ctx, &s, Some(Path::new("/c/chats/2026-10-05-a1b2c3")), "You moved").unwrap();
        assert_eq!(from_chat.input, format!("claude2 --add-dir='/c/chats/2026-10-05-a1b2c3' --resume {id} \"$CODEALONG_PROMPT\"\n"));
    }

    #[test]
    fn moves_a_session_by_resuming_its_transcript_under_the_other_account() {
        use crate::harness::{MovesAccounts, Resuming};
        let home = crate::fixtures::scratch("move");
        let id = "4f1c2a9e-0b7d-4e21-9c55-1a2b3c4d5e6f";
        // Resumed from another folder once, it has a transcript in each; the later one goes on.
        let (old, new) = (home.join("projects").join("-r-old"), home.join("projects").join("-r-it's"));
        for dir in [&old, &new] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{id}.jsonl")), "{}\n").unwrap();
        }
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(old.join(format!("{id}.jsonl"))).unwrap().set_modified(earlier).unwrap();
        let from = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let to = crate::config::AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&from);
        let moved = super::super::ClaudeCode.move_to(&ctx, &Session::new(Harness::Claude, "claude", id), &to, "", None, None).unwrap();
        let path = new.join(format!("{id}.jsonl")).to_string_lossy().replace('\'', "'\\''");
        let key = moved.key.clone().unwrap();
        let copy = key.strip_prefix("claude:claude2:").unwrap();
        assert_ne!(copy, id);
        assert_eq!(moved.input, format!("claude2 --resume '{path}' --fork-session --session-id {copy}\n"));
        assert_eq!(moved.env, vec![("CODEALONG_SESSION".to_string(), key.clone()), ("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG".to_string(), "1".to_string())]);
        // Model and effort go before --resume on a native Claude → Claude move.
        let tuned = super::super::ClaudeCode.move_to(&ctx, &Session::new(Harness::Claude, "claude", id), &to, "", Some("claude-opus-4-7[1m]"), Some("high")).unwrap();
        let tuned_id = tuned.key.as_deref().unwrap().strip_prefix("claude:claude2:").unwrap();
        assert_eq!(tuned.input, format!("claude2 --model 'claude-opus-4-7[1m]' --effort high --resume '{path}' --fork-session --session-id {tuned_id}\n"));
        // Moved with a prompt, the copy starts on it, which comes in the environment.
        let going = super::super::ClaudeCode.move_to(&ctx, &Session::new(Harness::Claude, "claude", id), &to, "-go on", None, None).unwrap();
        let copy = going.key.clone().unwrap();
        let copy_id = copy.strip_prefix("claude:claude2:").unwrap();
        assert_eq!(going.input, format!("claude2 --resume '{path}' --fork-session --session-id {copy_id} \"$CODEALONG_PROMPT\"\n"));
        assert_eq!(
            going.env,
            vec![
                ("CODEALONG_SESSION".to_string(), copy.clone()),
                ("CODEALONG_PROMPT".to_string(), " -go on".to_string()),
                ("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG".to_string(), "1".to_string()),
            ]
        );
        // A titled session carries its name onto the moved copy so Claude Code doesn't re-title it.
        let named = Session { title: "northwind 3d model's mocks".into(), ..Session::new(Harness::Claude, "claude", id) };
        let kept = super::super::ClaudeCode.move_to(&ctx, &named, &to, "", None, None).unwrap();
        let kept_key = kept.key.clone().unwrap();
        let kept_id = kept_key.strip_prefix("claude:claude2:").unwrap();
        assert_eq!(kept.input, format!("claude2 --resume '{path}' --fork-session --session-id {kept_id} --name 'northwind 3d model'\\''s mocks'\n"));
        // The fallback "Session <short id>" and an untitled first prompt aren't locked in as a name.
        let fallback = Session { title: format!("Session {}", crate::model::short_id(id)), ..Session::new(Harness::Claude, "claude", id) };
        assert!(!super::super::ClaudeCode.move_to(&ctx, &fallback, &to, "", None, None).unwrap().input.contains("--name"));
        let prompt_only = Session { title: "Fix the billing chart".into(), first_prompt: Some("Fix the billing chart".into()), ..Session::new(Harness::Claude, "claude", id) };
        assert!(!super::super::ClaudeCode.move_to(&ctx, &prompt_only, &to, "", None, None).unwrap().input.contains("--name"));
        // A bot's session moved goes on as the bot's, with its tools; one whose bot mark was taken
        // off (a copy kept beside it, start.rs `move_to_with`) goes without.
        let bot = crate::model::SessionBot { id: "b-sec".into(), n: 14, current: true, ..crate::model::SessionBot::default() };
        let bots = Session { bot: Some(bot), ..Session::new(Harness::Claude, "claude", id) };
        let moved = super::super::ClaudeCode.move_to(&ctx, &bots, &to, "", None, None).unwrap();
        assert!(moved.input.starts_with("claude2 --mcp-config=") && moved.input.find("--allowedTools=").unwrap() < moved.input.find(" --resume ").unwrap(), "{}", moved.input);
        assert!(moved.input.contains("\"args\":[\"bot\",\"mcp\",\"b-sec\",\"--n\",\"14\"]"), "{}", moved.input);
        let kept = super::super::ClaudeCode.move_to(&ctx, &Session { bot: None, ..bots.clone() }, &to, "", None, None).unwrap();
        assert!(!kept.input.contains("--mcp-config"), "{}", kept.input);
        // A window's Resume of it in a terminal goes on with them too; another session's as its record says.
        let typed = super::super::ClaudeCode.resume_typed(&from, &Session { resume_command: Some(format!("claude --resume {id}")), ..bots.clone() }).unwrap();
        assert!(typed.starts_with("claude --mcp-config=") && typed.ends_with(&format!(" --resume {id}")), "{typed}");
        assert_eq!(super::super::ClaudeCode.resume_typed(&from, &Session { resume_command: Some(format!("claude --resume {id}")), ..Session::new(Harness::Claude, "claude", id) }).as_deref(), Some(format!("claude --resume {id}").as_str()));
        assert_eq!(super::super::ClaudeCode.resume_typed(&from, &bots), None, "none to resume by");
        // A live session that hasn't said anything has no transcript yet.
        let quiet = Session { live: true, ..Session::new(Harness::Claude, "claude", "0f5e1d2c") };
        assert!(super::super::ClaudeCode.move_to(&ctx, &quiet, &to, "", None, None).unwrap_err().to_string().contains("Nothing's been said"));
    }

    #[test]
    fn copies_transcript_for_another_claude_account_preserving_messages_and_title() {
        let src_home = crate::fixtures::scratch("copy-src");
        let dst_home = crate::fixtures::scratch("copy-dst");
        let old_id = "11111111-2222-4333-8444-555555555555";
        let new_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let src_dir = src_home.join("projects").join("-Users-me-app");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src_path = src_dir.join(format!("{old_id}.jsonl"));
        std::fs::write(
            &src_path,
            format!(
                "{{\"type\":\"user\",\"uuid\":\"u1\",\"parentUuid\":null,\"sessionId\":\"{old_id}\",\"cwd\":\"/Users/me/app\",\"message\":{{\"role\":\"user\",\"content\":\"Hello\"}}}}\n\
                 {{\"type\":\"assistant\",\"uuid\":\"a1\",\"parentUuid\":\"u1\",\"sessionId\":\"{old_id}\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"thinking\",\"thinking\":\"step\",\"signature\":\"sig\"}},{{\"type\":\"text\",\"text\":\"World\"}}]}}}}\n"
            ),
        )
        .unwrap();

        let dest = copy_transcript_for_account(&src_path, &dst_home, new_id, Some("Northwind release notes")).unwrap();
        assert_eq!(dest, dst_home.join("projects").join("-Users-me-app").join(format!("{new_id}.jsonl")));
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&dest).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["sessionId"], new_id);
        assert_eq!(lines[1]["sessionId"], new_id);
        assert_eq!(lines[1]["message"]["content"][0]["signature"], "sig");
        assert_eq!(lines[2]["type"], "custom-title");
        assert_eq!(lines[2]["sessionId"], new_id);
        assert_eq!(lines[2]["customTitle"], "Northwind release notes");
        // Original transcript stays untouched.
        assert!(std::fs::read_to_string(&src_path).unwrap().contains(old_id));
    }

    #[test]
    fn forks_into_the_background_with_the_prompt_quoted_last() {
        let a = AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: Some("claude2".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let dirs = (Path::new("/i"), Path::new("/f"));
        let id = "3628c9e6-0309-4a30-aed9-3e68d0e66b7e";
        assert_eq!(fork_command_in(&a, id, "", None, None, None, dirs, &[]), format!("claude2 --resume {id} --fork-session --bg"));
        assert_eq!(fork_command_in(&a, id, "  try it the other way's round  ", None, None, None, dirs, &[]), format!("claude2 --resume {id} --fork-session --bg -- 'try it the other way'\\''s round'"));
        assert_eq!(
            fork_command_in(&a, id, "look\n![image](images/0123456789abcdef.png)", None, None, None, dirs, &[]),
            format!("claude2 --resume {id} --fork-session --add-dir '/i' --bg -- 'look\n@\"/i/0123456789abcdef.png\"'")
        );
        assert_eq!(
            fork_command_in(&a, id, "go on", Some("northwind 3d model ui mocks"), Some("sonnet"), Some("high"), dirs, &[]),
            format!("claude2 --resume {id} --fork-session --name 'northwind 3d model ui mocks' --bg --model 'sonnet' --effort high -- 'go on'")
        );
        // A job of a session moved across accounts takes the dialog's variable in `--settings`
        // (`claude --bg` drops the shell's), one flag with the settings' env, since a second
        // replaces the first; none where the account's own command passes `--settings`.
        let moved = bg_env(&[("GOMAXPROCS".to_string(), "2".to_string())], true);
        assert_eq!(
            fork_command_in(&a, id, "go on", None, None, None, dirs, &moved),
            format!("claude2 --resume {id} --fork-session --settings='{}' --bg -- 'go on'", r#"{"env":{"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG":"1","GOMAXPROCS":"2"}}"#)
        );
        assert_eq!(bg_env(&[], true), vec![disable_account_dialog_env()]);
        assert_eq!(bg_env(&[(DISABLE_ACCOUNT_DIALOG_VAR.to_string(), "0".to_string())], true), vec![disable_account_dialog_env()]);
        assert!(bg_env(&[], false).is_empty());
        let with_custom = AccountCfg { command: Some("claude2 --settings /tmp/custom.json".into()), ..a.clone() };
        assert_eq!(settings_arg(&with_custom, &moved), "");
        assert_eq!(fork_command_in(&with_custom, id, "go on", None, None, None, dirs, &moved), format!("claude2 --settings /tmp/custom.json --resume {id} --fork-session --bg -- 'go on'"));
        let with_custom_eq = AccountCfg { command: Some("claude2 --settings=/tmp/custom.json".into()), ..a };
        assert_eq!(settings_arg(&with_custom_eq, &moved), "");
    }

    #[test]
    fn suppresses_account_dialog_only_on_sessions_moved_from_another_account() {
        use crate::harness::{Forks, MovesFolders, Resuming, StartAsk};
        use crate::model::{OriginHow, SessionOrigin};
        let home = crate::fixtures::scratch("moved-resume-env");
        let a = AccountCfg { name: "claude-work2".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let ctx = crate::harness::Ctx::of(&a);
        let id = "4f1c2a9e-0b7d-4e21-9c55-1a2b3c4d5e6f";
        let ask = StartAsk { prompt: "carry on", session_id: id, model: None, effort: None, mode: None, worktree: false, images_dir: Path::new("/i"), files_dir: Path::new("/f"), tools: None, name: None, env: &[] };

        // A normal session on claude-work2 gets no account-dialog override.
        let plain = Session::new(Harness::Claude, "claude-work2", id);
        let (_, plain_resume_env) = super::super::ClaudeCode.resume(&a, &plain, &ask).unwrap();
        assert!(!plain_resume_env.iter().any(|(k, _)| k == DISABLE_ACCOUNT_DIALOG_VAR));
        assert!(super::super::ClaudeCode.resume_env(&a, &plain).is_empty());
        assert!(!super::super::ClaudeCode.fork(&ctx, &plain, None).unwrap().env.iter().any(|(k, _)| k == DISABLE_ACCOUNT_DIALOG_VAR));
        let named_fork = super::super::ClaudeCode.fork(&ctx, &plain, Some("Qdrant image 1.20.4 on Debian (fork)")).unwrap();
        assert!(named_fork.input.contains("--name 'Qdrant image 1.20.4 on Debian (fork)'"), "{}", named_fork.input);
        assert!(!super::super::ClaudeCode.move_folder(&ctx, &plain, None, "moved").unwrap().env.iter().any(|(k, _)| k == DISABLE_ACCOUNT_DIALOG_VAR));

        // A session moved from claude-work gets CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG=1 on resume,
        // terminal open, fork, and move_folder.
        let moved = Session {
            origin: Some(SessionOrigin { key: "claude:claude-work:11111111-2222-4333-8444-555555555555".into(), how: OriginHow::Fork }),
            ..plain
        };
        let (_, moved_resume_env) = super::super::ClaudeCode.resume(&a, &moved, &ask).unwrap();
        assert!(moved_resume_env.contains(&disable_account_dialog_env()));
        assert_eq!(super::super::ClaudeCode.resume_env(&a, &moved), vec![disable_account_dialog_env()]);
        assert!(super::super::ClaudeCode.fork(&ctx, &moved, None).unwrap().env.contains(&disable_account_dialog_env()));
        assert!(super::super::ClaudeCode.move_folder(&ctx, &moved, None, "moved").unwrap().env.contains(&disable_account_dialog_env()));
    }

    #[test]
    fn resumes_in_the_background_with_the_previous_name() {
        let a = AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: Some("claude2".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let id = "5a8b7c6d-1234-4e56-9abc-def012345678";
        assert_eq!(
            resume_job_command(&a, id, Some("northwind release pipeline"), None, "check build", None, None, None, &[]),
            format!("claude2 --resume {id} --name 'northwind release pipeline' --bg -- 'check build'")
        );
        assert_eq!(
            resume_job_command(&a, id, None, Some(Path::new("/c/chats/old")), "go on", Some("sonnet"), Some("high"), None, &[]),
            format!("claude2 --resume {id} --add-dir='/c/chats/old' --bg --model 'sonnet' --effort high -- 'go on'")
        );
        // An orchestrator's board title is shortened to "Orchestrator" while its transcript keeps
        // its project's name, so move_name leaves it alone rather than overwriting it.
        let orch = Session {
            title: "Orchestrator".into(),
            orchestrator: Some(crate::model::Orchestrator { schedule: "s1".into(), project: Some("Northwind".into()), paused: false, looked_at: None }),
            ..Session::new(Harness::Claude, "claude2", id)
        };
        assert_eq!(move_name(&orch), None);
    }

    #[test]
    fn finds_the_background_session_it_started() {
        let out = "backgrounded · 34b864ad\n  claude agents             list sessions\n  claude attach 34b864ad    open in this terminal\n";
        assert_eq!(background_job(out).as_deref(), Some("34b864ad"));
        assert_eq!(background_job("backgrounded · 3a6096ed (idle — send a prompt to start)\n").as_deref(), Some("3a6096ed"));
        // Started with `--name`, the job's name follows its ID (2.1.346).
        assert_eq!(background_job("backgrounded · ab44d774 · Deploys: #12 Dark mode\n").as_deref(), Some("ab44d774"));
        assert_eq!(background_job("Workspace not trusted. Run `claude` in /r/x once and accept the trust prompt, then retry.\n"), None);
        let roster = serde_json::json!({"workers": {"34b864ad": {"sessionId": "34b864ad-b397-4f98-96fe-b06f41bb2653"}, "11111111": {"sessionId": "22222222-0000-4000-8000-000000000000"}}});
        assert_eq!(background_session(&roster, "34b864ad").as_deref(), Some("34b864ad-b397-4f98-96fe-b06f41bb2653"));
        assert_eq!(background_session(&roster, "11111111"), None);
        assert_eq!(background_session(&roster, "99999999"), None);
    }

    /// Asked from a session of one account, as an agent's `codealong` is when no server answers, a
    /// job still starts and stops on the account it's for. In a process of its own, started as
    /// that session's shell would.
    #[test]
    fn a_job_starts_and_stops_on_its_own_account_whatever_session_asks() {
        let Some(home) = std::env::var_os("CODEALONG_TEST_HOME").map(PathBuf::from) else {
            let home = std::env::temp_dir().join(format!("codealong-job-account-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["claude::start::tests::a_job_starts_and_stops_on_its_own_account_whatever_session_asks", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env("SHELL", crate::procs::posix_tool("sh"))
                .env("CLAUDE_CONFIG_DIR", home.join(".claude-kestrel"))
                .env("CLAUDE_CODE_SESSION_ID", "0f0f0f0f-asks")
                .env("CLAUDE_CODE_CHILD_SESSION", "1")
                .env(crate::start::SESSION_VAR, "claude:claude-kestrel:0f0f0f0f-asks")
                .env_remove("XDG_CONFIG_HOME")
                // Startup files of whoever runs the tests, which could name a real account's folder.
                .env_remove("ENV")
                .env_remove("BASH_ENV")
                .env_remove("ZDOTDIR")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), home, "never the real home folder");
        // Stands in for `claude`: its service is the one in the folder it's told, and knows the
        // jobs that folder's roster has. It touches no folder but the test's own.
        let script = r#"folder="${CLAUDE_CONFIG_DIR-$CODEALONG_TEST_HOME/.claude}"
case "$folder" in "$CODEALONG_TEST_HOME"*) ;; *) echo "not the test's folder: $folder" >&2; exit 1 ;; esac
roster="$folder/daemon/roster.json"
case "$1" in
  --bg)
    [ -z "${CLAUDE_CODE_SESSION_ID-}${CLAUDE_CODE_CHILD_SESSION-}${CODEALONG_SESSION-}" ] || { echo "a child of the session that asked"; exit 1; }
    mkdir -p "$folder/daemon"
    printf '{"workers":{"34b864ad":{"sessionId":"34b864ad-%s"}}}' "$EXTRA" > "$roster"
    echo "backgrounded · 34b864ad" ;;
  stop)
    grep -qs "\"$2\"" "$roster" || { echo "No session matching '$2'" >&2; exit 1; }
    rm "$roster" ;;
esac
"#;
        std::fs::write(home.join("claude.sh"), script).unwrap();
        let command = format!("{} {}", crate::util::sh_quote(&crate::procs::posix_tool("sh")), crate::util::sh_quote(&home.join("claude.sh").to_string_lossy()));
        for folder in [".claude", ".claude-atlas"] {
            let a = AccountCfg { name: "atlas".into(), harness: "claude".into(), home: home.join(folder).to_string_lossy().into_owned(), command: Some(command.clone()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
            let started = start_background_env(&a, &home, &format!("{command} --bg"), &[("EXTRA", "kept")]).map_err(|e| e.to_string());
            assert_eq!(started, Ok(("34b864ad".into(), Some("34b864ad-kept".into()))), "started on {folder}");
            let s = Session { attach_command: Some(format!("{command} attach 34b864ad")), ..Session::new(Harness::Claude, &a.name, "34b864ad-kept") };
            crate::harness::of(&a).unwrap().stop(&crate::harness::Ctx::of(&a), &s).unwrap();
            assert!(!home.join(folder).join("daemon/roster.json").exists(), "stopped on {folder}");
        }
        std::fs::write(home.join("ran"), "").unwrap();
    }

    /// Starts a real background session on Haiku in a folder Claude Code trusts, checks that its
    /// transcript has the prompt exactly as given, then stops and removes it. Opt in:
    /// `CODEALONG_TEST_FOLDER=<trusted git folder> cargo test background_round_trip -- --ignored`.
    #[test]
    #[ignore]
    fn background_round_trip() {
        let folder = PathBuf::from(std::env::var("CODEALONG_TEST_FOLDER").expect("CODEALONG_TEST_FOLDER"));
        let a = AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let prompt = "Reply with just ok. Don't expand $HOME or `this` or $(say nope) -v";
        let crate::start::Plan::Background { cwd, command } = crate::start::plan(&a, crate::start::Place::Background, &folder, prompt, "unused", Some("haiku"), None, false) else { panic!() };
        let (job, id) = start_background(&a, &cwd, &command).unwrap();
        let id = id.expect("the roster names the session");
        assert!(id.starts_with(&job));
        let mut seen = false;
        for _ in 0..100 {
            let found = crate::util::home().join(".claude/projects").read_dir().unwrap().flatten().map(|d| d.path().join(format!("{id}.jsonl"))).find(|p| p.exists());
            if let Some(text) = found.and_then(|p| std::fs::read_to_string(p).ok()) {
                // Nothing in it needs escaping in JSON.
                if text.contains(prompt) {
                    seen = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let _ = crate::procs::run("claude", &["stop", &job], Some(&folder), std::time::Duration::from_secs(20));
        let _ = crate::procs::run("claude", &["rm", &job], Some(&folder), std::time::Duration::from_secs(20));
        assert!(seen, "the transcript never showed the prompt");
    }
}
