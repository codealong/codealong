//! One local handoff, from an explicit click in the quick panel. A single line of JSON in
//! each direction. Only the configured app gets a prompt, only for accounts named for it.
//! It takes over from here. Normal history discovery picks up any session it creates.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{config, model, os::sock::UnixStream, start, util};

#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppStart {
    target: String,
    lane_id: String,
    account: String,
    model: Option<String>,
    effort: Option<String>,
    prompt: String,
}

#[derive(Serialize)]
struct Launch<'a> {
    version: u8,
    cwd: &'a str,
    account: &'a str,
    harness: &'a str,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    prompt: &'a str,
}

fn prepare<'a>(cfg: &'a config::Config, request: &'a AppStart, cwd: &'a str) -> Result<(&'a config::SessionTargetCfg, Launch<'a>), String> {
    let target = cfg.apps.session_target.as_ref().filter(|t| t.name == request.target && t.accounts.contains(&request.account))
        .ok_or("That app or account is no longer available.")?;
    target.check(&cfg.accounts)?;
    let account = cfg.accounts.iter().find(|a| a.name == request.account).ok_or("Choose an account again.")?;
    account.ensure_on().map_err(util::words)?;
    if request.prompt.trim().is_empty() {
        return Err("Write a first prompt.".into());
    }
    let (model, effort) = start::app_tuning(cfg, account, request.model.as_deref(), request.effort.as_deref()).map_err(util::words)?;
    Ok((target, Launch {
        version: 1, cwd, account: &account.name, harness: &account.harness,
        model, effort, prompt: &request.prompt,
    }))
}

pub fn send(board: &model::Board, request: AppStart) -> Result<(), String> {
    let cfg = config::current().map_err(util::words)?;
    let lane = board.lanes.iter().find(|l| l.id == request.lane_id && l.device.is_none() && !l.starts_chats)
        .ok_or("Choose an existing worktree on this machine.")?;
    let (target, launch) = prepare(&cfg, &request, &lane.path)?;
    let socket = UnixStream::connect(util::expand(&target.socket))
        .map_err(|_| format!("Open {} on this machine and try again.", target.name))?;
    socket.set_write_timeout(Some(Duration::from_secs(5))).map_err(util::words)?;
    socket.set_read_timeout(Some(Duration::from_secs(180))).map_err(util::words)?;
    handoff(socket, &launch).map_err(|why| format!("{}: {why}", target.name))
}

fn handoff(mut socket: impl Read + Write, launch: &Launch<'_>) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        error: Option<String>,
    }
    let mut line = serde_json::to_vec(launch).map_err(util::words)?;
    line.push(b'\n');
    socket.write_all(&line).map_err(util::words)?;
    let mut reply = String::new();
    let unknown = "No confirmation. Check the other app before trying again.";
    BufReader::new(socket.take(8192)).read_line(&mut reply).map_err(|_| unknown)?;
    if !reply.ends_with('\n') {
        return Err(unknown.into());
    }
    match serde_json::from_str(&reply) {
        Ok(Reply { ok: true, error: None }) => Ok(()),
        Ok(Reply { ok: false, error: Some(why) }) => Err(why),
        _ => Err(unknown.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn one_line_with_the_exact_prompt_and_no_retry_on_failure() {
        let launch = Launch {
            version: 1, cwd: "/Users/me/projects/atlas", account: "work", harness: "codex",
            model: Some("example"), effort: Some("high"), prompt: "Look at \"search\".\nKeep $HOME literal.",
        };
        for (reply, success) in [("{\"ok\":true}\n", true), ("{\"ok\":false,\"error\":\"Cancelled\"}\n", false), ("{\"ok\":true}", false), ("", false)] {
            let mut socket = Connection { reply: reply.as_bytes(), sent: Vec::new() };
            let result = handoff(&mut socket, &launch);
            assert_eq!(result.is_ok(), success);
            let line = String::from_utf8(socket.sent).unwrap();
            assert_eq!(line.lines().count(), 1);
            assert!(line.ends_with('\n'));
            let sent: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(sent["prompt"], launch.prompt);
            assert_eq!(sent["cwd"], launch.cwd);
            assert_eq!(sent["account"], "work");
            assert_eq!(sent["effort"], "high");
        }
    }
}
