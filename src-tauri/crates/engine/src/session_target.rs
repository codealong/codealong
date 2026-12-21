//! One local handoff, from an explicit click in the quick panel or a user's own `codealong start`.
//! A single line of JSON in each direction. Only the configured app gets a prompt, only for
//! accounts named for it. It takes over from here and returns its own receipt, not a Codealong
//! session key. Normal history discovery picks up any session it creates.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{config, model, os::sock::UnixStream, start, util};

/// Any extra fields the receiving app returned alongside `ok: true` (its own receipt, never a
/// Codealong session key).
pub type Receipt = Map<String, Value>;

#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppStart {
    target: String,
    lane_id: String,
    account: String,
    model: Option<String>,
    effort: Option<String>,
    prompt: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Launch<'a> {
    pub version: u8,
    pub cwd: &'a str,
    pub account: &'a str,
    pub harness: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub prompt: &'a str,
}

/// Stable CLI slug for a configured target's name: lowercase ASCII letters and digits joined by `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Whether `--in <given>` names `target`, by its configured name (any case) or its slug.
pub fn matches(target: &config::SessionTargetCfg, given: &str) -> bool {
    let g = given.trim();
    let name = target.name.trim();
    if g.is_empty() || name.is_empty() {
        return false;
    }
    if g.eq_ignore_ascii_case(name) {
        return true;
    }
    let s = slug(name);
    !s.is_empty() && g.eq_ignore_ascii_case(&s)
}

/// Validates the target config, account, prompt, model and effort at send time and builds the v1
/// handoff request for `cwd`. Used by both the quick panel and `codealong start --in <target>`.
pub fn prepare_folder<'a>(
    cfg: &'a config::Config,
    target_name: &str,
    account_name: &str,
    cwd: &'a str,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    prompt: &'a str,
) -> Result<(&'a config::SessionTargetCfg, Launch<'a>), String> {
    let target = cfg
        .apps
        .session_target
        .as_ref()
        .filter(|t| t.name == target_name && t.accounts.iter().any(|a| a == account_name))
        .ok_or("That app or account is no longer available.")?;
    target.check(&cfg.accounts)?;
    let account = cfg.accounts.iter().find(|a| a.name == account_name).ok_or("Choose an account again.")?;
    account.ensure_on().map_err(util::words)?;
    if prompt.trim().is_empty() {
        return Err("Write a first prompt.".into());
    }
    let (model, effort) = start::app_tuning(cfg, account, model, effort).map_err(util::words)?;
    Ok((
        target,
        Launch {
            version: 1,
            cwd,
            account: &account.name,
            harness: &account.harness,
            model,
            effort,
            prompt,
        },
    ))
}

fn prepare<'a>(cfg: &'a config::Config, request: &'a AppStart, cwd: &'a str) -> Result<(&'a config::SessionTargetCfg, Launch<'a>), String> {
    prepare_folder(cfg, &request.target, &request.account, cwd, request.model.as_deref(), request.effort.as_deref(), &request.prompt)
}

pub fn send(board: &model::Board, request: AppStart) -> Result<(), String> {
    let cfg = config::current().map_err(util::words)?;
    let lane = board
        .lanes
        .iter()
        .find(|l| l.id == request.lane_id && l.device.is_none() && !l.starts_chats)
        .ok_or("Choose an existing worktree on this machine.")?;
    let (target, launch) = prepare(&cfg, &request, &lane.path)?;
    deliver(target, &launch, |_| ()).map(|_| ())
}

/// Sends a validated v1 handoff to the configured session target for an existing local folder
/// (`cwd`). Calls `on_waiting` with the target's name once the request is written and the command
/// is waiting for the receiving app's confirmation dialog.
#[allow(clippy::too_many_arguments)]
pub fn send_folder(
    cfg: &config::Config,
    target_name: &str,
    account_name: &str,
    cwd: &str,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: &str,
    on_waiting: impl FnOnce(&str),
) -> Result<Receipt, String> {
    let (target, launch) = prepare_folder(cfg, target_name, account_name, cwd, model, effort, prompt)?;
    deliver(target, &launch, on_waiting)
}

/// Connects to `target.socket`, writes the validated v1 `launch` request, calls `on_waiting` with
/// the target's name while waiting for confirmation, and returns the receiving app's receipt.
pub fn deliver(target: &config::SessionTargetCfg, launch: &Launch<'_>, on_waiting: impl FnOnce(&str)) -> Result<Receipt, String> {
    let socket = UnixStream::connect(util::expand(&target.socket))
        .map_err(|_| format!("Open {} on this machine and try again.", target.name))?;
    socket.set_write_timeout(Some(Duration::from_secs(5))).map_err(util::words)?;
    socket.set_read_timeout(Some(Duration::from_secs(180))).map_err(util::words)?;
    handoff_with(socket, launch, || on_waiting(&target.name)).map_err(|why| format!("{}: {why}", target.name))
}

fn handoff_with(mut socket: impl Read + Write, launch: &Launch<'_>, on_waiting: impl FnOnce()) -> Result<Receipt, String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        #[serde(default)]
        error: Option<String>,
        #[serde(flatten)]
        receipt: Receipt,
    }
    let mut line = serde_json::to_vec(launch).map_err(util::words)?;
    line.push(b'\n');
    socket.write_all(&line).map_err(util::words)?;
    socket.flush().map_err(util::words)?;
    on_waiting();
    let mut reply = String::new();
    let unknown = "No confirmation. Check the other app before trying again.";
    BufReader::new(socket.take(8192)).read_line(&mut reply).map_err(|_| unknown)?;
    if !reply.ends_with('\n') {
        return Err(unknown.into());
    }
    match serde_json::from_str(&reply) {
        Ok(Reply { ok: true, error: None, receipt }) => Ok(receipt),
        Ok(Reply { ok: false, error: Some(why), .. }) if !why.trim().is_empty() => Err(why),
        _ => Err(unknown.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_matching_accept_name_or_hyphenated_slug_in_any_case() {
        assert_eq!(slug("Atlas Desktop"), "atlas-desktop");
        assert_eq!(slug("  Kestrel  "), "kestrel");
        assert_eq!(slug("Northwind / App 2"), "northwind-app-2");
        assert_eq!(slug("   "), "");

        let cfg = config::SessionTargetCfg {
            name: "Atlas Desktop".into(),
            socket: "~/.atlas/start.sock".into(),
            accounts: vec!["work".into()],
        };
        for good in ["Atlas Desktop", "atlas desktop", "atlas-desktop", "ATLAS-DESKTOP", " atlas-desktop "] {
            assert!(matches(&cfg, good), "{good:?}");
        }
        for bad in ["", "  ", "atlas", "kestrel", "desktop"] {
            assert!(!matches(&cfg, bad), "{bad:?}");
        }
        let empty = config::SessionTargetCfg { name: "  ".into(), ..cfg };
        assert!(!matches(&empty, ""));
        assert!(!matches(&empty, "  "));
    }

    #[test]
    fn a_direct_edit_is_checked_at_handoff_and_model_settings_follow_the_account() {
        let mut cfg = config::load_text(r#"
            [apps.session_target]
            name = "Atlas"
            socket = "relative.sock"
            accounts = ["work"]
            [harnesses.claude]
            effort = "medium"
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
            effort = "high"
        "#).unwrap();
        let mut request = AppStart {
            target: "Atlas".into(), lane_id: "atlas".into(), account: "work".into(),
            model: None, effort: None, prompt: "Check the filters".into(),
        };
        assert!(prepare(&cfg, &request, "atlas").err().unwrap().contains("absolute"));
        cfg.apps.session_target.as_mut().unwrap().socket = "~/.atlas/start.sock".into();
        cfg.accounts[0].disabled = true;
        assert!(prepare(&cfg, &request, "atlas").err().unwrap().contains("turned off"));
        cfg.accounts[0].disabled = false;
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("high"));
        cfg.accounts[0].effort = None;
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("medium"));
        request.effort = Some("low".into());
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("low"));
    }

    struct Connection {
        reply: &'static [u8],
        sent: Vec<u8>,
    }

    impl Read for Connection {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reply.read(buf)
        }
    }

    impl Write for Connection {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn one_line_with_the_exact_prompt_receipt_and_no_retry_on_failure() {
        let launch = Launch {
            version: 1, cwd: "/Users/me/projects/northwind-app", account: "work", harness: "codex",
            model: Some("example"), effort: Some("high"), prompt: "Look at \"search\".\nKeep $HOME literal.",
        };
        for (reply, success) in [
            ("{\"ok\":true}\n", true),
            ("{\"ok\":true,\"receiptId\":\"r-42\"}\n", true),
            ("{\"ok\":false,\"error\":\"Cancelled\"}\n", false),
            ("{\"ok\":false,\"error\":\"   \"}\n", false),
            ("{\"ok\":true}", false),
            ("", false),
        ] {
            let mut socket = Connection { reply: reply.as_bytes(), sent: Vec::new() };
            let mut waited = false;
            let result = handoff_with(&mut socket, &launch, || waited = true);
            assert!(waited);
            assert_eq!(result.is_ok(), success, "{reply:?}");
            let line = String::from_utf8(socket.sent).unwrap();
            assert_eq!(line.lines().count(), 1);
            assert!(line.ends_with('\n'));
            let sent: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(sent["version"], 1);
            assert_eq!(sent["prompt"], launch.prompt);
            assert_eq!(sent["cwd"], launch.cwd);
            assert_eq!(sent["account"], "work");
            assert_eq!(sent["harness"], "codex");
            assert_eq!(sent["effort"], "high");
        }
        let mut with_receipt = Connection { reply: b"{\"ok\":true,\"receiptId\":\"r-42\",\"window\":3}\n", sent: Vec::new() };
        let receipt = handoff_with(&mut with_receipt, &launch, || ()).unwrap();
        assert_eq!(receipt.get("receiptId"), Some(&Value::String("r-42".into())));
        assert_eq!(receipt.get("window"), Some(&Value::from(3)));
        assert!(!receipt.contains_key("ok"));

        let mut refused = Connection { reply: b"{\"ok\":false,\"error\":\"User declined in Atlas\"}\n", sent: Vec::new() };
        assert_eq!(handoff_with(&mut refused, &launch, || ()).unwrap_err(), "User declined in Atlas");
    }

    #[test]
    #[cfg(unix)]
    fn send_folder_round_trips_over_a_unix_socket_and_reports_refusal_verbatim() {
        let dir = crate::fixtures::scratch("session-target-sock");
        let sock = dir.join("start.sock");
        let cfg = config::load_text(&format!(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#, sock.display())).unwrap();

        // Closed socket reports the friendly open-the-app message without calling on_waiting.
        let mut waited = false;
        let err = send_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", None, None, "Check tests", |_| waited = true).unwrap_err();
        assert!(!waited);
        assert_eq!(err, "Open Atlas Desktop on this machine and try again.");

        let listener = crate::os::sock::UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let replies = [
                "{\"ok\":true,\"receipt\":\"atlas-1\"}\n",
                "{\"ok\":false,\"error\":\"Declined: wrong branch\"}\n",
            ];
            let mut seen = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                seen.push(serde_json::from_str::<Value>(&line).unwrap());
                stream.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });

        let mut waited_for = None;
        let receipt = send_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", Some("sonnet"), Some("high"), "Check tests", |name| waited_for = Some(name.to_string())).unwrap();
        assert_eq!(waited_for.as_deref(), Some("Atlas Desktop"));
        assert_eq!(receipt.get("receipt"), Some(&Value::String("atlas-1".into())));

        let err = send_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", None, None, "Check tests", |_| ()).unwrap_err();
        assert_eq!(err, "Atlas Desktop: Declined: wrong branch");

        let seen = server.join().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0]["version"], 1);
        assert_eq!(seen[0]["cwd"], "/Users/me/projects/northwind-app");
        assert_eq!(seen[0]["account"], "work");
        assert_eq!(seen[0]["harness"], "claude");
        assert_eq!(seen[0]["model"], "sonnet");
        assert_eq!(seen[0]["effort"], "high");
        assert_eq!(seen[0]["prompt"], "Check tests");
    }
}
