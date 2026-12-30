//! Antigravity conversation JSONL transcripts, tool calls, token usage, and tails.

use super::*;
use super::Antigravity;
use crate::harness::Ctx;
use crate::model::Session;
use crate::transcript::Page;
use codealong_peer::api::BlockedReply;

/* ---- A conversation's record: its steps as JSON lines ---- */

/// A conversation's steps as lines: `transcript_full.jsonl` has each call's arguments as they
/// were, `transcript.jsonl` as strings of JSON, so the first is read when it's there.
pub fn transcript_file(dir: &Path, id: &str) -> Option<PathBuf> {
    let logs = dir.join("brain").join(id).join(".system_generated/logs");
    ["transcript_full.jsonl", "transcript.jsonl"].iter().map(|f| logs.join(f)).find(|p| p.is_file())
}

/// The inverse of `transcript_file`: `<dir>/brain/<id>/.system_generated/logs/<file>` → `(dir, id)`.
pub(super) fn transcript_owner(path: &Path) -> Option<(&Path, String)> {
    let id_dir = path.ancestors().nth(3)?;
    let brain = id_dir.parent().filter(|p| file_name(p) == "brain")?;
    Some((brain.parent()?, file_name(id_dir)))
}

/// Every conversation's transcript in `account`'s folders, nested subagents included, with each
/// one's workspace folder and parent conversation ID from `conversation_summaries.db`.
/// Transcripts without a summary row yet (such as an in-flight print run) are skipped so their
/// calls aren't locked to the wrong session or scratch folder before their row lands.
pub(super) fn token_files_for(account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for folder in folders(&account.home_path()) {
        for c in read_conversations_in(&folder, 0, &HashSet::new(), true) {
            if side::is_hidden(&c.id) {
                continue;
            }
            let Some(path) = transcript_file(&c.dir, &c.id) else { continue };
            if !seen.insert(path.clone()) {
                continue;
            }
            out.push(crate::ledger::TokenFile {
                path,
                session: Session::key_for(Harness::Antigravity, &account.name, &c.id),
                folder: c.cwd.unwrap_or_default(),
                parent: c.parent.unwrap_or_default(),
                reading: 0,
            });
        }
    }
    out
}

/// The model a transcript's conversation ran on, from `conversations/<id>.db`'s
/// `executor_metadata` (`turn_model`): asked only when a call's transcript line omits `model`.
pub(super) fn token_model_for(path: &Path) -> Option<String> {
    let (dir, id) = transcript_owner(path)?;
    turn_model(dir, &id)
}

/// What a model call in an Antigravity transcript used, for the token ledger: `PLANNER_RESPONSE`
/// and `CHECKPOINT` (compaction) lines carry `input_tokens` (uncached), `cache_read_tokens` and
/// `output_tokens` (thinking included), and recent `agy` also writes `model` on each response.
/// Older transcripts and checkpoints omit `model`, inheriting `st.model` or `token_model_for`.
pub fn token_use(line: &[u8], st: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
    if memchr::memmem::find(line, br#""input_tokens""#).is_none() && memchr::memmem::find(line, br#""output_tokens""#).is_none() {
        return None;
    }
    let v: Value = serde_json::from_slice(line).ok()?;
    if v.get("input_tokens").is_none() && v.get("output_tokens").is_none() {
        return None;
    }
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let (input, cache_read, output) = (n("input_tokens"), n("cache_read_tokens"), n("output_tokens"));
    if input == 0 && cache_read == 0 && output == 0 {
        return None;
    }
    if let Some(m) = v.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        st.model = m.to_string();
    }
    let step_index = v.get("step_index").and_then(Value::as_i64)?;
    let at = v.get("created_at").and_then(Value::as_str).and_then(parse_rfc3339_ms).unwrap_or(0);
    let conv_id = st.session.rsplit(':').next().unwrap_or(&st.session);
    Some(crate::ledger::TokenUse {
        id: format!("{conv_id}:{step_index}"),
        at,
        session: st.owner(),
        folder: st.folder.clone(),
        model: st.model.clone(),
        input,
        cache_read,
        cache_write: 0,
        cache_write_1h: 0,
        output,
        reasoning: 0,
        tier: crate::prices::Tier::Standard,
        searches: 0,
        cost: None,
        sub: !st.parent.is_empty(),
    })
}

/// A tool call in a planner's step.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Call {
    /// The step its result is written as: results follow their planner's step, in the calls'
    /// order.
    pub result_step: i64,
    /// The call as a line, e.g. "Run command · `cargo test`".
    pub label: String,
    /// All of it: the command, or the arguments.
    pub input: String,
    /// The command a `run_command` runs, and the folder it runs in.
    pub command: Option<String>,
    pub cwd: Option<String>,
    /// Where it works: a command's folder, or the file it writes. A view, a listing and a search
    /// work nowhere, as an agent's reads of a repo it isn't working in don't.
    pub work: Option<String>,
    /// Its command only looks (`util::only_looks`), which is work only in the conversation's
    /// own folder.
    pub looks: bool,
    /// What an `ask_question` call asks you.
    pub questions: Vec<Question>,
    /// The file it views or writes (`Path`, `TargetFile`, `AbsolutePath`) as recorded.
    pub file: Option<String>,
    /// User-facing artifact and its embedded local images (artifacts.rs).
    pub sent: Option<crate::harness::SentFiles>,
}

impl Call {
    /// What it waits on you for, as a line: the call, or what it asks you.
    pub fn asked(&self) -> String {
        match self.questions.first() {
            Some(q) => crate::board::asks_you(&q.question),
            None => self.label.clone(),
        }
    }
}

/// One line of a transcript.
pub(super) struct Step<'a> {
    pub(super) index: i64,
    pub(super) source: &'a str,
    pub(super) kind: &'a str,
    pub(super) status: &'a str,
    pub(super) at: i64,
    pub(super) content: &'a str,
    pub(super) calls: Vec<Call>,
}

pub(super) fn step(v: &Value) -> Option<Step<'_>> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    let index = v.get("step_index").and_then(Value::as_i64)?;
    let calls = v.get("tool_calls").and_then(Value::as_array).map(|a| a.iter().enumerate().map(|(k, c)| call(c, index + 1 + k as i64)).collect()).unwrap_or_default();
    Some(Step { index, source: text("source"), kind: text("type"), status: text("status"), at: parse_rfc3339_ms(text("created_at")).unwrap_or(0), content: text("content"), calls })
}

/// An argument of a call as text, whichever way its transcript wrote it: as it was, or as a
/// string of JSON.
pub(super) fn arg(args: &Value, key: &str) -> Option<String> {
    match args.get(key)? {
        Value::String(s) if s.starts_with('"') => Some(serde_json::from_str::<String>(s).unwrap_or_else(|_| s.clone())),
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

/// Decodes one Antigravity transcript line into harness-neutral browser events for `chrometabs`,
/// reusing [`arg`] and [`result_of`] and scoping step indices by `scope` (the transcript path) so
/// parent and nested `/browser` subagent step numbers never collide.
pub(super) fn browser_events(line: &str, scope: &str) -> Vec<crate::chrometabs::Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    let Some(index) = v.get("step_index").and_then(Value::as_i64) else { return Vec::new() };
    let at = v.get("created_at").and_then(Value::as_str).and_then(parse_rfc3339_ms).unwrap_or(0);
    if let Some(calls) = v.get("tool_calls").and_then(Value::as_array) {
        let mut out = Vec::new();
        for (k, c) in calls.iter().enumerate() {
            let Some(tool) = c.get("name").and_then(Value::as_str) else { continue };
            let raw_args = c.get("args").unwrap_or(&Value::Null);
            let decoded = match raw_args.as_object() {
                Some(map) => Value::Object(
                    map.keys()
                        .filter_map(|key| Some((key.clone(), Value::String(arg(raw_args, key)?))))
                        .collect(),
                ),
                None => raw_args.clone(),
            };
            let result_step = index + 1 + k as i64;
            out.push(crate::chrometabs::Event::Call {
                id: format!("{scope}:ag:{result_step}"),
                server: None,
                tool: tool.to_string(),
                args: decoded,
            });
        }
        return out;
    }
    let status = v.get("status").and_then(Value::as_str).unwrap_or("");
    let content = v.get("content").and_then(Value::as_str).unwrap_or("");
    let (text, failed) = result_of(content, status);
    let is_error = failed || status == "FAILED";
    let succeeded = status == "DONE" && !is_error;
    vec![crate::chrometabs::Event::Result { id: format!("{scope}:ag:{index}"), text, is_error, succeeded, at }]
}

pub(super) fn call(c: &Value, result_step: i64) -> Call {
    let name = c.get("name").and_then(Value::as_str).unwrap_or("tool");
    let args = c.get("args").cloned().unwrap_or(Value::Null);
    let said = name.replace('_', " ");
    let mut said = said.chars();
    let said = said.next().map(|f| f.to_uppercase().collect::<String>() + said.as_str()).unwrap_or_default();
    let command = arg(&args, "CommandLine").filter(|_| name == "run_command");
    let cwd = arg(&args, "Cwd").filter(|c| !c.is_empty());
    let file = ["Path", "TargetFile", "AbsolutePath", "DirectoryPath", "SearchPath", "SearchDirectory"].iter().find_map(|k| arg(&args, k)).filter(|p| p.starts_with('/'));
    let label = match (&command, arg(&args, "toolSummary").filter(|s| !s.trim().is_empty())) {
        (Some(c), _) => format!("{said} · {}", code(&one_line(c, 80))),
        (None, Some(summary)) => format!("{said} · {}", one_line(&summary, 80)),
        (None, None) => match &file {
            Some(f) => format!("{said} · {}", code(&file_name(Path::new(f)))),
            None => said,
        },
    };
    // The arguments without the two that only say what the call is for.
    let rest = || {
        let kept: serde_json::Map<String, Value> = args.as_object().into_iter().flatten().filter(|(k, _)| !matches!(k.as_str(), "toolAction" | "toolSummary")).map(|(k, _)| (k.clone(), Value::String(arg(&args, k).unwrap_or_default()))).collect();
        serde_json::to_string_pretty(&kept).unwrap_or_default()
    };
    let work = match (&command, &cwd) {
        (Some(c), Some(dir)) => command_dir(c, dir),
        _ => artifacts::write_path(name, &args),
    };
    let looks = command.as_deref().is_some_and(only_looks);
    let questions = if name == ASK_QUESTION { questions_of(&args) } else { Vec::new() };
    let file = ["Path", "TargetFile", "AbsolutePath"].iter().find_map(|k| arg(&args, k));
    Call { result_step, label, input: command.clone().unwrap_or_else(rest), command, cwd, work, looks, questions, file, sent: artifacts::sent_of(&args) }
}

/// The tool that asks you questions, each with choices to pick from.
const ASK_QUESTION: &str = "ask_question";

/// The questions in an `ask_question` call's arguments: `questions`, each `{question, options,
/// is_multi_select}` with its options as plain labels, and no header or descriptions. The
/// transcript without `_full` writes the list as a string of JSON.
pub(super) fn questions_of(args: &Value) -> Vec<Question> {
    let listed = match args.get("questions") {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    let text = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    let Value::Array(listed) = listed else { return Vec::new() };
    listed
        .iter()
        .filter_map(|q| {
            let options = q.get("options").and_then(Value::as_array).map(|o| o.iter().filter_map(|c| text(c).or_else(|| c.get("label").and_then(text))).map(|label| codealong_peer::api::Choice { label, description: None, recommended: false, preview: None }).collect()).unwrap_or_default();
            Some(Question { question: q.get("question").and_then(text)?, header: None, options, multi_select: q.get("is_multi_select").and_then(Value::as_bool) == Some(true), form: None })
        })
        .collect()
}

/// What its result says for a question you skipped.
const SKIPPED: &str = "User Skipped";

/// Your answers, out of a question call's result: one for each question in its order, `A1:
/// Green`, `A2: Mon, Wed`, your own words as you wrote them (lines and all), and `User Skipped`
/// for one you skipped, which is left out. Each is keyed by its question's text.
pub(super) fn answers_of(result: &str, questions: &[Question]) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut out = std::collections::BTreeMap::new();
    let Some(mut rest) = result.strip_prefix("A1: ") else { return out };
    for (k, q) in questions.iter().enumerate() {
        let (answer, after) = rest.split_once(&format!("\nA{}: ", k + 2)).unwrap_or((rest, ""));
        let answer = answer.trim_end();
        if answer != SKIPPED && !answer.is_empty() {
            out.insert(q.question.clone(), picks_of(answer, q));
        }
        rest = after;
    }
    out
}

/// An answer as the choices it picked and your own words after them: a question that takes
/// several joins the ones ticked with ", ", in their order, then what you wrote. A label with a
/// comma of its own is still found whole, and words of yours that name a choice stay yours, the
/// choices being in their order. (Claude Code joins its in the order they were picked:
/// claude/conversation.rs `picks_in`.)
pub(super) fn picks_of(answer: &str, q: &Question) -> Vec<String> {
    if !q.multi_select || q.options.iter().any(|o| o.label == answer) {
        return vec![answer.to_string()];
    }
    let mut out = Vec::new();
    let mut rest = answer;
    for o in &q.options {
        match rest.strip_prefix(o.label.as_str()) {
            Some("") => {
                out.push(o.label.clone());
                rest = "";
            }
            Some(after) if after.starts_with(", ") => {
                out.push(o.label.clone());
                rest = &after[2..];
            }
            _ => {}
        }
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// A page with your answers on its question calls' results (`answers_of`). A result only
/// numbers them, so they're keyed by its call's questions, found on the page or, for a result
/// read without its call (one that came in after the call was read), in the record.
pub(super) fn with_answers(path: &Path, mut page: Page) -> Page {
    let mut record: Option<Vec<Call>> = None;
    for i in 0..page.items.len() {
        let Some(mut numbered) = page.items[i].answers.remove(NUMBERED) else { continue };
        let id = page.items[i].id.as_deref();
        let on_page = page.items.iter().find(|c| c.kind == "tool" && c.id.as_deref() == id && !c.questions.is_empty()).map(|c| &c.questions);
        let asked = on_page.or_else(|| record.get_or_insert_with(|| asked_in(path)).iter().find(|c| Some(c.result_step.to_string().as_str()) == id).map(|c| &c.questions));
        let answers = asked.map(|q| answers_of(&numbered.pop().unwrap_or_default(), q)).unwrap_or_default();
        page.items[i].answers = answers;
    }
    page
}

/// Where `conversation_items` keeps a result's whole text when it reads as answers (`A1: …`),
/// for `with_answers` to take apart: what the result shows is clipped, and an answer of your
/// own can be long.
const NUMBERED: &str = "A1";

/// Every question call in a record.
pub(super) fn asked_in(path: &Path) -> Vec<Call> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().filter(|l| l.contains(ASK_QUESTION)).filter_map(|l| serde_json::from_str::<Value>(l).ok()).flat_map(|v| step(&v).map(|s| s.calls).unwrap_or_default()).filter(|c| !c.questions.is_empty()).collect()
}

/// What you asked, out of a `USER_INPUT` step: Antigravity wraps it in `<USER_REQUEST>` and
/// adds the time and what settings changed after it.
pub(super) fn request_of(content: &str) -> &str {
    let inner = content.split_once("<USER_REQUEST>").and_then(|(_, rest)| rest.split_once("</USER_REQUEST>")).map(|(asked, _)| asked);
    inner.unwrap_or(content).trim()
}

/// What a tool gave back, out of its result step: the text after the times it starts with, and
/// for a command its output alone when it exited with 0. With whether it failed.
pub(super) fn result_of(content: &str, status: &str) -> (String, bool) {
    let body: Vec<&str> = content.lines().skip_while(|l| l.starts_with("Created At:") || l.starts_with("Completed At:") || l.trim().is_empty()).collect();
    let body = body.join("\n");
    let code = body.split_once("The command exited with code ").and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit() && c != '-').next()?.parse::<i32>().ok());
    let failed = code.is_some_and(|c| c != 0) || matches!(status, "ERROR" | "CANCELED");
    let text = match (code, body.split_once("Output:\n")) {
        (Some(0), Some((_, out))) => out.to_string(),
        _ => body,
    };
    (text.replace("\r\n", "\n"), failed)
}

/// The steps that are neither yours, the agent's, nor a tool's result: the app's own notes to
/// the model.
const ASIDES: [&str; 6] = ["SYSTEM_MESSAGE", "CHECKPOINT", "EPHEMERAL_MESSAGE", "CONVERSATION_HISTORY", "KNOWLEDGE_ARTIFACTS", "USER_INPUT"];

/// Images attached to a `USER_INPUT` step in its `media` array (`{ mime_type, uri }`), as written
/// when images arrive over ACP or are uploaded in Antigravity's UI. `transcript::shown` reads each
/// local file and keeps it under Codealong's `images/` so it renders in place.
pub(super) fn user_media(v: &Value) -> Vec<crate::transcript::Image> {
    let Some(media) = v.get("media").and_then(Value::as_array) else { return Vec::new() };
    media
        .iter()
        .filter_map(|m| {
            if let Some(mime) = m.get("mime_type").and_then(Value::as_str) {
                if !mime.is_empty() && !mime.starts_with("image/") {
                    return None;
                }
            }
            let uri = m.get("uri").and_then(Value::as_str)?.trim();
            crate::transcript::Image::from_data_url(uri).or_else(|| artifacts::local_path(uri).map(crate::transcript::Image::from_path))
        })
        .collect()
}

/// A transcript line's items (transcript.rs): your prompt, the agent's reply and its calls, or
/// a call's result, which is a step of its own. A call has no id in the record, so each gets
/// the number of the step its result is written as.
pub fn conversation_items(v: &Value, _at: i64) -> Vec<Item> {
    conversation_items_capped(v, OUTPUT_MAX)
}

/// Like `conversation_items`, keeping full tool output up to `FULL_OUTPUT_MAX` for on-demand loads.
pub fn conversation_items_full(v: &Value, _at: i64) -> Vec<Item> {
    conversation_items_capped(v, FULL_OUTPUT_MAX)
}

fn conversation_items_capped(v: &Value, output_max: usize) -> Vec<Item> {
    let Some(s) = step(v) else { return Vec::new() };
    match (s.source, s.kind) {
        ("USER_EXPLICIT", "USER_INPUT") => {
            let asked = request_of(s.content);
            let images = user_media(v);
            if asked.is_empty() && images.is_empty() {
                Vec::new()
            } else {
                vec![Item { images, ..item(s.at, "you", asked) }]
            }
        }
        ("MODEL", "PLANNER_RESPONSE") => {
            let mut out = Vec::new();
            if !s.content.trim().is_empty() {
                out.push(item(s.at, "agent", s.content.trim()));
            }
            for c in &s.calls {
                let shell = c.command.as_deref().is_some_and(|cmd| !cmd.trim().is_empty() && kept_whole(cmd));
                out.push(Item { id: Some(c.result_step.to_string()), input: Some(clip_input(&c.input)), shell, cwd: c.cwd.clone().filter(|_| shell), questions: c.questions.clone(), file: c.file.clone(), sent: c.sent.clone(), ..item(s.at, "tool", c.label.clone()) });
            }
            out
        }
        (_, "ERROR_MESSAGE") if !s.content.trim().is_empty() => {
            let blocked = says_blocked(s.content.trim()).then(BlockedReply::default);
            vec![Item { blocked, ..item(s.at, "note", s.content.trim()) }]
        }
        ("MODEL", kind) if !ASIDES.contains(&kind) => {
            let (output, failed) = result_of(s.content, s.status);
            let answers = if output.starts_with("A1: ") { [(NUMBERED.to_string(), vec![output.clone()])].into() } else { Default::default() };
            let (clipped_out, output_clipped) = clip_output_to(&output, output_max);
            vec![Item { id: Some(s.index.to_string()), output: Some(clipped_out), output_clipped, failed, answers, ..item(s.at, "result", "") }]
        }
        _ => Vec::new(),
    }
}

/// What the end of a conversation's record says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tail {
    /// The latest reply's start, and its end, for Jev.
    pub last_text: Option<String>,
    pub last_text_tail: Option<String>,
    /// The latest tool call, as a line.
    pub last_tool: Option<String>,
    /// The latest calls with no result yet: what runs now, or waits on you.
    pub open: Vec<Call>,
    /// Where its latest calls worked, oldest first.
    pub work: Vec<String>,
    /// Its latest step isn't a reply that ends a turn: your prompt, a call, or a call's result.
    pub turn_open: bool,
    /// The replies its provider's safety filter blocked since your last prompt, as far back as this
    /// reads.
    pub blocked: u32,
}

/// Reads the end of a transcript. `own` is the conversation's folder, where a command that
/// only looks still counts as work.
pub fn tail(path: &Path, own: Option<&str>) -> Tail {
    // Whole lines only: a cut drops the line it fell in, whatever it fell inside.
    crate::util::read_last(path, TAIL).map(|end| tail_of(&end.text(), own)).unwrap_or_default()
}

pub(super) fn tail_of(text: &str, own: Option<&str>) -> Tail {
    let values: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    // Lines aren't always in the steps' order: calls made together write their results before
    // their own step.
    let mut steps: Vec<Step> = values.iter().filter_map(step).collect();
    steps.sort_by_key(|s| s.index);
    let written: HashSet<i64> = steps.iter().map(|s| s.index).collect();
    let mut out = Tail::default();
    for s in steps.iter().filter(|s| s.source == "MODEL" && s.kind == "PLANNER_RESPONSE") {
        if !s.content.trim().is_empty() {
            out.last_text = Some(one_line(s.content, 140)).filter(|t| !t.is_empty());
            let chars: Vec<char> = s.content.trim().chars().collect();
            out.last_text_tail = Some(chars[chars.len().saturating_sub(600)..].iter().collect());
        }
        for c in &s.calls {
            out.last_tool = Some(c.label.clone());
            // The agent picks each command's folder: one run somewhere else only to look isn't
            // work there.
            if let Some(w) = c.work.as_ref().filter(|w| !c.looks || own.is_some_and(|own| Path::new(w).starts_with(own))) {
                note_work(&mut out.work, w.clone());
            }
        }
        if !s.calls.is_empty() {
            out.open = s.calls.iter().filter(|c| !written.contains(&c.result_step)).cloned().collect();
        }
    }
    let asked = steps.iter().rposition(|s| s.kind == "USER_INPUT").map_or(0, |i| i + 1);
    out.blocked = steps[asked..].iter().filter(|s| s.kind == "ERROR_MESSAGE" && says_blocked(s.content.trim())).count() as u32;
    // The app's own notes to the model don't say where a turn stands.
    out.turn_open = steps.iter().rev().find(|s| s.kind == "USER_INPUT" || s.source == "MODEL").is_some_and(|s| s.kind != "PLANNER_RESPONSE" || !s.calls.is_empty());
    out
}

/// The only way in for a conversation in the app: nothing there takes a prompt from outside, so
/// the app comes forward with the prompt on the clipboard to paste.
#[derive(Debug, Clone, PartialEq)]
pub struct OnClipboard;

impl crate::send::Own for OnClipboard {
    fn way(&self) -> crate::send::Way {
        crate::send::Way::Antigravity
    }

    fn takes_agents(&self) -> bool {
        false
    }

    fn leaves_it_to_paste(&self) -> bool {
        true
    }

    fn deliver(&self, d: &crate::send::Delivery) -> anyhow::Result<crate::send::Sent> {
        crate::send::copy(&crate::attachments::expand(d.text, crate::attachments::Style::Path))?;
        crate::launch::open_antigravity()?;
        Ok(crate::send::opened("Antigravity is open and the prompt is on the clipboard. Paste it there to send it.".to_string()))
    }
}

/// What a conversation was first asked, and when, from the start of its record.
pub(super) fn first_request(path: &Path) -> Option<(String, Option<i64>)> {
    let text = crate::util::read_head(path, TAIL as usize)?;
    text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| {
        let s = step(&v).filter(|s| s.kind == "USER_INPUT")?;
        Some((one_line(request_of(s.content), 140), (s.at > 0).then_some(s.at))).filter(|(asked, _)| !asked.is_empty())
    })
}

/// A conversation a command line process has open that its folder's table doesn't list yet: a
/// print run writes its row only as it ends, though its record is written as it goes (checked
/// on 1.2.14). It runs in the process's folder. A print run takes its turn from the start; a
/// terminal UI waits at its box until its log says a prompt went in, `-i`'s too
/// (`Conversation::ui_turn_open`). Until its record is written it has no time of its own, and
/// shows its process's (`board::antigravity_session`): `now` would be later at every read.
pub(super) fn started(dirs: &[Folder], p: &Process) -> Option<Conversation> {
    let id = p.primary_conversation()?;
    let dir = dirs.iter().find(|f| f.cli && f.path.join("presence").join(format!("{id}.lock")).exists())?;
    let record = transcript_file(&dir.path, id);
    let (asked, at) = record.as_deref().and_then(first_request).unzip();
    let at = at.flatten();
    let cwd = procs::cwd_of(p.pid).map(|c| c.to_string_lossy().into_owned());
    let tail = record.as_deref().map(|p| tail(p, cwd.as_deref())).unwrap_or_default();
    Some(Conversation {
        id: id.to_string(),
        preview: asked.clone(),
        asked,
        started_at: at,
        workspaces: cwd.iter().cloned().collect(),
        cwd,
        status: if p.terminal { "cascade_run_status_idle" } else { "cascade_run_status_running" }.into(),
        not_fully_idle: !p.terminal,
        last_modified: record.as_deref().and_then(crate::util::mtime_ms).unwrap_or(0),
        last_input: at,
        dir: dir.path.clone(),
        cli: true,
        tail,
        ..Default::default()
    })
}

impl crate::harness::Conversation for Antigravity {
    fn conversation(&self, ctx: &Ctx, s: &Session, before: Option<u64>, limit: usize) -> anyhow::Result<Page> {
        let path = self.record(ctx, s)?;
        Ok(with_answers(&path, crate::transcript::file_page(&path, conversation_items, before, limit)?))
    }

    fn conversation_after(&self, ctx: &Ctx, s: &Session, after: u64) -> anyhow::Result<Page> {
        let path = self.record(ctx, s)?;
        Ok(with_answers(&path, crate::transcript::file_newer(&path, conversation_items, after)?))
    }

    fn tool_output(&self, ctx: &Ctx, s: &Session, cursor: u64, n: u32) -> anyhow::Result<Option<codealong_peer::api::ToolOutput>> {
        let path = self.record(ctx, s)?;
        crate::transcript::file_tool_output(&path, conversation_items_full, cursor, n)
    }

    fn conversation_at(&self, ctx: &Ctx, s: &Session, cursor: u64) -> anyhow::Result<Vec<crate::transcript::Item>> {
        crate::transcript::file_at(&self.record(ctx, s)?, conversation_items, cursor)
    }

    fn open_calls(&self, ctx: &Ctx, s: &Session) -> Vec<String> {
        self.record(ctx, s).map(|p| tail(&p, None).open.into_iter().map(|c| c.input).collect()).unwrap_or_default()
    }
}

