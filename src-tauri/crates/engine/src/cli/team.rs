//! A separate list for comparing work. Shared sessions have no local action
//! keys and never participate in session lookup or personal transcript search.

use super::*;
use crate::{search, sharing::team::TeamSessionSummary, util::truncate};

#[derive(Args, Debug)]
pub(super) struct ShareArgs {
    /// A local session key, ID, or me. An agent must itself be shared on the same team.
    key: String,
    /// A unique teammate name or first name, with or without @. Includes their linked computers.
    #[arg(long)]
    to: String,
    /// Queue the fixed agent message with the confirmation from a recent preview. Only when asked.
    #[arg(long)]
    send: Option<String>,
}

pub(super) fn share(c: &mut Client, args: ShareArgs, json: bool) -> Result<()> {
    let key = resolve_session(c, &args.key)?;
    let link: crate::sharing::network::links::SessionLink = c.call_server_typed("team_session_link",
        serde_json::json!({"key": key, "to": args.to, "send": args.send}))?;
    if json { return print_json(&link); }
    println!("{} · {} · {} · {} · {} computer(s) · {}", if link.queued { "Queued" } else { "Preview" },
        cell(&link.project), cell(link.title.as_deref().unwrap_or("(title private)")), cell(&link.recipient),
        link.computers, if link.conversation { "Conversation shared" } else { "Activity only" });
    if let Some(token) = link.confirmation {
        println!("To send the direct message, repeat with --send {token}");
    }
    Ok(())
}

#[derive(Args, Debug)]
pub(super) struct AskArgs {
    /// A unique teammate name or first name, with or without @.
    to: String,
    /// The question: what you need from them and why, in a sentence or two (up to 1,000 characters). Leave it out with `--file`.
    #[arg(required_unless_present = "file", conflicts_with = "file")]
    question: Option<String>,
    /// Several questions at once, each with answers to pick, as JSON from a file (or `-` for stdin): `{"by": "2026-12-30", "text": "<what they share, if anything>", "questions": [{"header": "<1–3 words>", "question": "<what's asked, with the facts to decide it, in Markdown>", "options": [{"label": "<an answer>", "description": "<what picking it means>", "recommended": true, "reply": "<what it says on the PR as their words>"}]}]}`. `by` is the day you need it. Only `question` is required of each. Up to 8 questions of 5 answers. They can write an answer of their own to any.
    #[arg(long)]
    file: Option<String>,
    /// The PR: its URL, owner/name#number, or a number (#123) in the repo of the current folder's worktree.
    #[arg(long)]
    pr: String,
}

#[derive(serde::Serialize)]
struct AskOut {
    pr: String,
    #[serde(flatten)]
    asked: crate::sharing::network::requests::Asked,
}

/// `team ask`: what came of it, with where the answer will come.
pub(super) fn ask(c: &mut Client, args: AskArgs, json: bool) -> Result<()> {
    let pr = super::pr::resolve_pr(c, &args.pr)?;
    let card = args.file.as_deref().map(card_from).transpose()?;
    let picks = card.is_some();
    let asked: crate::sharing::network::requests::Asked = c.call_server_typed("team_ask", serde_json::json!({"pr": pr, "to": args.to, "text": args.question.unwrap_or_default(), "card": card}))?;
    if json { return print_json(&AskOut { pr, asked }); }
    if let Some(group) = &asked.held {
        println!("Not asked yet: this session is in the boundary {}, so your user lets it out first, on this session once this turn ends. You'll be told either way. Don't ask it again.", cell(group));
        return Ok(());
    }
    println!("{} {} about {pr} in {}. {} Their answer comes on the PR{}.", if asked.again { "Asked again:" } else { "Asked" }, cell(&asked.recipient), cell(&asked.project),
        if asked.online { "It’s on its way." } else { "It goes once one of their computers connects while this one is on." },
        if picks { ", and what they pick comes to you as a message" } else { "" });
    Ok(())
}

/// The JSON `team ask --file` names. The server checks what's in it (cards.rs `from_json`).
fn card_from(file: &str) -> Result<serde_json::Value> {
    let text = if file == "-" { std::io::read_to_string(std::io::stdin()).context("Couldn't read the questions from stdin")? } else { std::fs::read_to_string(file).with_context(|| format!("Couldn't read {file}"))? };
    serde_json::from_str(&text).with_context(|| format!("{} isn't JSON", if file == "-" { "What came on stdin" } else { file }))
}

#[derive(Args, Debug)]
pub(super) struct TeamArgs {
    /// Words or issue references to match, for example "checkout retry" or "#42".
    query: Vec<String>,
    /// Only this local project name. Defaults to all joined projects.
    #[arg(long)]
    project: Option<String>,
    /// A teammate’s display name or first name, with or without @. Matching names are all included.
    #[arg(long)]
    person: Option<String>,
    /// Only this status (needs, error, working, unread, idle, stopped).
    #[arg(long)]
    status: Option<String>,
    /// Only a checkout with this pull request number.
    #[arg(long)]
    pr: Option<u64>,
    /// Only live publications. Combine with --status working for current work.
    #[arg(long)]
    online: bool,
    /// Active within 90m, 24h, 3d or all (default).
    #[arg(long, default_value = "all", hide_default_value = true)]
    since: String,
    /// Return at most this many results.
    #[arg(long)]
    limit: Option<usize>,
}

fn matches_words(row: &TeamSessionSummary, words: &[String]) -> bool {
    if words.is_empty() { return true; }
    let mut text = format!("{}\n{}\n{}\n{}\n{}", row.person, row.project, row.repo,
        row.branch.as_deref().unwrap_or(""), row.title.as_deref().unwrap_or("")).to_lowercase();
    if let Some(pr) = row.pr { text.push_str(&format!("\n#{pr}")); }
    words.iter().all(|word| {
        // An issue reference is exact: #42 is not #420, even in a branch or title.
        if let Some(number) = word.strip_prefix('#').filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            return text.split('#').skip(1).any(|s| s.starts_with(number)
                && !s[number.len()..].starts_with(|c: char| c.is_ascii_digit()));
        }
        search::has_word(&text, word, words.len())
    })
}

fn select(mut rows: Vec<TeamSessionSummary>, args: &TeamArgs, now: i64) -> Result<Vec<TeamSessionSummary>> {
    let since = parse_since(&args.since)?.map(|d| now.saturating_sub(d));
    let status = args.status.as_deref().map(parse_status).transpose()?;
    let words: Vec<_> = args.query.iter().flat_map(|q| q.split_whitespace()).map(str::to_lowercase).collect();
    let person = args.person.as_ref().map(|p| p.trim().trim_start_matches('@').to_lowercase());
    rows.retain(|r| {
        (!args.online || !r.offline)
            && args.project.as_ref().is_none_or(|p| p.eq_ignore_ascii_case(&r.project))
            && args.pr.is_none_or(|pr| r.pr == Some(pr))
            && status.is_none_or(|s| s == r.status)
            && since.is_none_or(|at| r.last_activity >= at)
            && person.as_ref().is_none_or(|who| {
                let name = r.person.to_lowercase();
                *who == name || name.split_whitespace().next() == Some(who.as_str())
            })
            && matches_words(r, &words)
    });
    rows.sort_by_key(|r| std::cmp::Reverse(r.last_activity));
    if let Some(limit) = args.limit { rows.truncate(limit); }
    Ok(rows)
}

// A teammate's text, including titles and branch names, is untrusted terminal data.
pub(super) fn cell(value: &str) -> String {
    value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub(super) fn list(c: &mut Client, args: TeamArgs, json: bool) -> Result<()> {
    let index = c.call_server_typed("team_session_index", serde_json::json!({}))?;
    let now = now_ms();
    let rows = select(index, &args, now)?;
    if json { return print_json(&rows); }
    let table = rows.iter().map(|r| vec![
        cell(&r.person), cell(&r.project), if r.offline { "saved" } else { "online" }.to_owned(),
        lower_debug(&r.status), ago(now.saturating_sub(r.last_activity)), cell(&r.repo),
        cell(r.branch.as_deref().unwrap_or("")), r.pr.map(|n| format!("#{n}")).unwrap_or_default(),
        truncate(&cell(r.title.as_deref().unwrap_or("(title private)")), 80),
    ]).collect();
    print!("{}", table_text(&["PERSON", "PROJECT", "SOURCE", "STATUS", "AGO", "REPO", "BRANCH", "PR", "TITLE"], table));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::team::{summaries, TeamSessions};
    use codealong_peer::sharing::{SharedSession, SharedWorktree};

    #[test]
    fn the_share_command_previews_by_default_and_cannot_carry_a_message() {
        let share = ["codealong", "session", "share", "me", "--to", "@Sam"];
        let Cmd::Session { cmd: SessionCmd::Share(a) } = Cli::try_parse_from(share).unwrap().cmd else { panic!() };
        assert!(a.send.is_none());
        assert_eq!((&*a.to, &*a.key), ("@Sam", "me"));
        let command = |args: &[&str]| Cli::try_parse_from([share.as_slice(), args].concat());
        assert!(command(&["--send", "preview"]).is_ok());
        assert!(command(&["--send"]).is_err());
        assert!(command(&["--message", "arbitrary text"]).is_err());
    }

    #[test]
    fn a_question_names_its_teammate_and_its_pr() {
        let ask = |args: &[&str]| Cli::try_parse_from([&["codealong", "team", "ask"], args].concat());
        let Cmd::Team { cmd: TeamCmd::Ask(a) } = ask(&["Sam", "Is the retry limit right?", "--pr", "#12"]).unwrap().cmd else { panic!() };
        assert_eq!((&*a.to, a.question.as_deref(), &*a.pr), ("Sam", Some("Is the retry limit right?"), "#12"));
        let Cmd::Team { cmd: TeamCmd::Ask(a) } = ask(&["Sam", "--pr", "#12", "--file", "-"]).unwrap().cmd else { panic!() };
        assert_eq!((a.question, a.file.as_deref()), (None, Some("-")));
        assert!(ask(&["Sam", "Now?", "--pr", "#12", "--file", "-"]).is_err(), "one or the other");
        assert!(ask(&["Sam", "Is the retry limit right?"]).is_err(), "every question is about a PR");
        assert!(ask(&["Sam", "--pr", "#12"]).is_err());
    }

    fn args(words: &[&str]) -> TeamArgs {
        let cli = Cli::try_parse_from([&["codealong", "sessions", "team"], words].concat()).unwrap();
        let Cmd::Sessions(SessionsArgs { cmd: Some(SessionsCmd::Team(args)), .. }) = cli.cmd else { panic!() };
        args
    }

    fn rows() -> Vec<TeamSessionSummary> {
        let one = TeamSessionSummary {
            id: "teammate:1".into(), person: "Alex Smith".into(), project: "Shop".into(), repo: "store/web".into(),
            branch: Some("cart-retry".into()), title: Some("Invoice error #42".into()),
            status: Status::Working, last_activity: 200_000, pr: Some(107), offline: false,
        };
        let two = TeamSessionSummary { title: Some("Invoice error #420".into()), last_activity: 300_000, offline: true, ..one.clone() };
        let three = TeamSessionSummary { person: "Alexa".into(), title: None, status: Status::Idle, last_activity: 100_000, ..one.clone() };
        vec![one, two, three]
    }

    #[test]
    fn team_cli_filters_by_person_project_status_and_live_source() {
        let f = args(&["--person", "@ALEx", "--project", "shop", "--online", "--status", "working", "--pr", "107"]);
        let items = select(rows(), &f, 301_000).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].person, "Alex Smith");
        assert!(!items[0].offline);
        assert_eq!(select(rows(), &args(&["--person", "Alex"]), 301_000).unwrap().len(), 2);
        assert!(select(rows(), &args(&["--project", "Other"]), 301_000).unwrap().is_empty());
        assert!(select(rows(), &args(&["--pr", "42"]), 301_000).unwrap().is_empty());
        assert!(select(rows(), &args(&["--status", "wrong"]), 301_000).is_err());
        assert!(select(rows(), &args(&["--since", "yesterday"]), 301_000).is_err());
    }

    #[test]
    fn search_matches_metadata_and_exact_issue_numbers_before_applying_limits() {
        let search = |q: &[&str]| select(rows(), &args(q), 301_000).unwrap();
        assert_eq!(search(&["INVOICE retry", "web", "#42"]).len(), 1);
        assert_eq!(search(&["#107"]).len(), 3);
        assert_eq!(search(&["#420", "--online"]).len(), 0);
        assert_eq!(search(&["--since", "1m"]).len(), 1);
        assert!(search(&["--limit", "1"])[0].offline);
        assert_eq!(search(&["--status", "idle", "--limit", "1"])[0].title, None);
        assert_eq!(cell("abc\x1b[2J\n").chars().filter(|c| c.is_control()).count(), 0);
    }

    #[test]
    fn only_disclosed_fields_reach_agents_even_for_a_hidden_title() {
        let lane = SharedWorktree {
            id: "private-lane".into(), repo: "shop/web".into(), branch: Some("cart".into()), pr: None,
            sessions: vec![SharedSession { parent: None, id: "private-session".into(), at: 5, status: Status::Working, title: None, conversation: true, emblem: None }],
        };
        let feed = TeamSessions {
            owner: "private-endpoint".into(), person: "private-key".into(), room: "private-room".into(),
            name: "Sam".into(), project: "Shop".into(), offline: false, worktrees: vec![lane.clone(), lane], prs: None,
        };
        let mut told = serde_json::to_value(summaries(vec![feed])).unwrap();
        // Its id tells it from other rows, and says nothing of where it's shared.
        let id = told[0].as_object_mut().unwrap().remove("id").unwrap();
        assert!(id.as_str().unwrap().strip_prefix("teammate:").is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())));
        assert_eq!(told, serde_json::json!([{
            "person":"Sam", "project":"Shop", "repo":"shop/web", "branch":"cart",
            "title":null, "pr":null, "status":"working", "lastActivity":5, "offline":false
        }]));
    }
}
