//! Incremental GitHub polling: glance query, rate-limit points, and disk cache.

use super::*;

// ---- Asking only for what changed ----
//
// GitHub gives an account 5,000 GraphQL points an hour, and charges a query for the connections
// it could return, not for what comes back: a repo's PRs (then one query) were 6 points whether it has a
// hundred open PRs or none (5 before they carried their labels). Asked of seven repos every
// minute, at 5, that was 2,200 points an hour from the app alone, and 37 more for every
// `--snapshot` (each preview takes one), which left none for `gh` itself (2026-10-01). So a
// poll first takes a glance: one query for every repo,
// a point for each `GLANCE_REPOS` of them, that reads only what tells a change. A repo's PRs
// are read in full when its glance isn't the one they were read at, while its checks run, and
// every `RESYNC_MS`. Each answer is kept on disk with its glance, so the next engine to start
// (the app after a relaunch, a snapshot) reads from GitHub only what changed since.

/// Repos a glance asks about in one query. Their open PRs' merge states are what takes the
/// time (40 ms each; seven repos with 37 open PRs answered in 4 s), and GitHub gives a query 10.
const GLANCE_REPOS: usize = 8;
/// An answer whose glance hasn't changed is still read again this often, for what a glance
/// doesn't tell.
pub(super) const RESYNC_MS: i64 = 10 * 60 * 1000;
/// While a repo's checks run, its PRs are read at every poll, which come a minute apart: how
/// many have passed changes without the glance saying so.
const BUSY_MS: i64 = 45 * 1000;
/// Checks still pending this long after their PR last changed are waiting on someone, or stuck.
pub(super) const BUSY_FOR_MS: i64 = 60 * 60 * 1000;
/// With fewer points than this left in the hour, only a changed glance gets anything read: the
/// rest are for `gh`, which you and your agents use too.
pub const RESERVE: u64 = 500;
/// How long to leave GitHub alone once it says the account asked for too much in a short time (its
/// secondary rate limit), when it doesn't say how long: the least it asks for, in milliseconds.
pub const PAUSE_MS: i64 = 60 * 1000;
/// Kept answers that an engine which polls confirmed this lately are a snapshot's answers.
pub(super) const FRESH: Duration = Duration::from_secs(150);

/// The key the search for PRs that wait on your review goes by, among stamps and kept answers.
/// A repo's is its slug, which has a slash.
pub const REQUESTED: &str = "requested";

/// What an answer was read at: its glance then, and when. The glance is empty for an answer
/// read when GitHub gave none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stamp {
    pub glance: String,
    pub at: i64,
}

/// What a glance saw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Glance {
    pub login: Option<String>,
    /// Each repo's mark by slug, which changes when its PRs do. None for a repo GitHub doesn't
    /// show you; a repo whose query failed isn't listed.
    pub repos: HashMap<String, Option<String>>,
    /// The mark of the search for PRs that wait on your review.
    pub requested: String,
    pub points: Option<Points>,
}

/// What a glance says of one repo.
pub(super) enum Seen<'a> {
    /// Its mark, which changes when its PRs do.
    Mark(&'a str),
    /// GitHub doesn't show you the repo.
    Hidden,
    /// Nothing: its query failed, or GitHub gave no glance at all.
    Unknown,
}

impl Glance {
    pub(super) fn seen(&self, slug: &str) -> Seen<'_> {
        match self.repos.get(slug) {
            Some(Some(mark)) => Seen::Mark(mark),
            Some(None) => Seen::Hidden,
            None => Seen::Unknown,
        }
    }
}

/// GraphQL points left in an hour of the account's, and when that hour ends, as an answer's
/// `X-RateLimit-*` headers say, a refusal's too. GitHub counts on more than one counter, each
/// with an hour of its own: one query in ten was answered from a second one that had hardly been
/// used (2026-10-01).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Points {
    pub left: u64,
    pub resets: i64,
}

/// What tells that a repo's PRs changed: an open PR's `updatedAt` moves with its commits,
/// comments, reviews, review requests and assignments, its checks' state and merge state move by
/// themselves, and anything that happens to a closed PR makes it the latest updated one.
const GLANCE_FIELDS: &str = r#"
fragment glance on Repository {
  open: pullRequests(states: OPEN, first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number updatedAt headRefOid isDraft reviewDecision mergeStateStatus statusCheckRollup { state } } }
  done: pullRequests(states: [MERGED, CLOSED], first: 1, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number updatedAt } }
}
"#;

pub(super) fn glance_query(repos: usize) -> String {
    let vars: String = (0..repos).map(|i| format!(", $o{i}: String!, $n{i}: String!")).collect();
    let fields: String = (0..repos).map(|i| format!("  r{i}: repository(owner: $o{i}, name: $n{i}) {{ ...glance }}\n")).collect();
    // GitHub refuses a query with a fragment it doesn't use.
    let fragment = if repos > 0 { GLANCE_FIELDS } else { "" };
    format!(
        "query($requested: String!, $assigned: String!{vars}) {{\n  viewer {{ login }}\n{fields}  search(query: $requested, type: ISSUE, first: 50) {{ nodes {{ ... on PullRequest {{ number updatedAt repository {{ nameWithOwner }} }} }} }}\n  assigned: search(query: $assigned, type: ISSUE, first: 50) {{ nodes {{ ... on PullRequest {{ number updatedAt }} }} }}\n}}\n{fragment}"
    )
}

/// A glance at every repo, `GLANCE_REPOS` to a query, asked at once. It fails only when no
/// query was answered.
pub fn glance(slugs: &[String]) -> std::result::Result<Glance, Failure> {
    let groups: Vec<&[String]> = if slugs.is_empty() { vec![slugs] } else { slugs.chunks(GLANCE_REPOS).collect() };
    let unanswered = || Failure::Other("GitHub: couldn't load PRs".into());
    let answers: Vec<std::result::Result<Glance, Failure>> = std::thread::scope(|scope| {
        let asked: Vec<_> = groups.iter().map(|group| scope.spawn(move || glance_some(group))).collect();
        asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err(unanswered()))).collect()
    });
    whole(answers).unwrap_or_else(|| Err(unanswered()))
}

/// The glances of one poll's queries as one: what those that were answered saw, else why none
/// was. One that GitHub asked for a pause is all of them, the longest it asked for: the reads
/// after would only be more of what it turned down.
pub(super) fn whole(answers: Vec<std::result::Result<Glance, Failure>>) -> Option<std::result::Result<Glance, Failure>> {
    let pauses = answers.iter().filter_map(|a| match a {
        Err(e @ Failure::SecondaryLimit { wait, .. }) => Some((wait.unwrap_or(PAUSE_MS), e)),
        _ => None,
    });
    if let Some((_, pause)) = pauses.max_by_key(|(wait, _)| *wait) {
        return Some(Err(pause.clone()));
    }
    let mut seen: Option<Glance> = None;
    let mut failure = None;
    for answer in answers {
        match (answer, &mut seen) {
            (Ok(g), None) => seen = Some(g),
            (Ok(g), Some(all)) => {
                all.repos.extend(g.repos);
                all.points = [all.points, g.points].into_iter().flatten().min_by_key(|p| p.left);
            }
            (Err(e), _) => failure = failure.or(Some(e)),
        }
    }
    seen.map(Ok).or(failure.map(Err))
}

fn glance_some(slugs: &[String]) -> std::result::Result<Glance, Failure> {
    let mut fields = vec![format!("query={}", glance_query(slugs.len())), format!("requested={REQUESTED_SEARCH}"), format!("assigned={ASSIGNED_SEARCH}")];
    for (i, slug) in slugs.iter().enumerate() {
        let (owner, name) = slug.split_once('/').unwrap_or((slug, ""));
        fields.push(format!("o{i}={owner}"));
        fields.push(format!("n{i}={name}"));
    }
    // With the answer's headers, which say how many points are left and when the hour ends.
    let mut args = vec!["api", "graphql", "-i"];
    for field in &fields {
        args.extend(["-f", field.as_str()]);
    }
    let o = read(|| procs::run_output("gh", &args, None, Duration::from_secs(30)), said_failing).map_err(|e| failed(&e, "PRs"))?;
    let (limits, body) = answer_parts(&o.out);
    // A repo GitHub doesn't show you fails the command, with the others answered. With nothing
    // answered, why is in what it printed: a refusal for want of points comes as an error in
    // the answer, and its own headers say when the hour ends.
    match parse_glance(body, slugs) {
        Ok(seen) => Ok(Glance { points: limits.points, ..seen }),
        Err(_) => Err(failed(&super::unanswered(&o), "PRs")),
    }
}

/// An answer printed with its headers (`gh api -i`): what its `X-RateLimit-*` and `Retry-After`
/// headers tell of the account's limits, and its body.
pub(super) fn answer_parts(out: &str) -> (Limits, &str) {
    if !out.starts_with("HTTP/") {
        return (Limits::default(), out);
    }
    let (head, body) = out.split_once("\r\n\r\n").or_else(|| out.split_once("\n\n")).unwrap_or((out, ""));
    let header = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    let points = || Some(Points { left: header("x-ratelimit-remaining")?.parse().ok()?, resets: header("x-ratelimit-reset")?.parse::<i64>().ok()? * 1000 });
    let retry_after = header("retry-after").and_then(|s| s.parse::<i64>().ok()).filter(|s| *s >= 0).map(|s| s.saturating_mul(1000));
    (Limits { points: points(), retry_after }, body)
}

pub fn parse_glance(json: &str, slugs: &[String]) -> Result<Glance> {
    let v: Value = serde_json::from_str(json)?;
    let data = v.get("data").filter(|d| d.is_object()).ok_or_else(|| anyhow!("no data in response"))?;
    let search = data.get("search").filter(|s| !s.is_null()).ok_or_else(|| anyhow!("no search in response"))?;
    // The assignments go into the searches' mark alone: an assignment moves its PR's `updatedAt`,
    // which its repo's own glance sees, as a request to a team doesn't.
    let assigned = data.get("assigned").map(Value::to_string).unwrap_or_default();
    let login = data.pointer("/viewer/login").and_then(Value::as_str);
    // Whose glance it is counts: another sign-in sees other requests.
    let who = login.unwrap_or("");
    let waiting: Vec<(String, u64)> = search
        .get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n.pointer("/repository/nameWithOwner")?.as_str()?.to_lowercase(), n.get("number")?.as_u64()?)))
        .collect();
    let repos = slugs
        .iter()
        .enumerate()
        .filter_map(|(i, slug)| {
            let repo = data.get(format!("r{i}").as_str())?;
            if repo.is_null() {
                return Some((slug.clone(), None));
            }
            // A PR that starts to wait on your review through a team changes only the search.
            let lower = slug.to_lowercase();
            let asked: Vec<String> = waiting.iter().filter(|(s, _)| *s == lower).map(|(_, n)| n.to_string()).collect();
            Some((slug.clone(), Some(mark(&[who, &repo.to_string(), &asked.join(",")]))))
        })
        .collect();
    Ok(Glance {
        login: login.map(String::from),
        repos,
        requested: mark(&[who, &search.to_string(), &assigned]),
        points: None,
    })
}

/// A short deterministic mark of what a glance read, stable across builds and Rust versions.
pub(super) fn mark(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a repo's checks are running: an open PR with some pending that changed lately.
pub fn busy(prs: &[PrRaw], now: i64) -> bool {
    prs.iter().any(|p| p.state.is_open() && p.checks.pending > 0 && now - p.updated_at < BUSY_FOR_MS)
}

/// Whether an answer read at `stamp` still stands when the glance is `glance`.
pub(super) fn stands(stamp: &Stamp, glance: &str, busy: bool, thrifty: bool, now: i64) -> bool {
    stamp.glance == glance && (thrifty || now - stamp.at < if busy { BUSY_MS } else { RESYNC_MS })
}

/// What a poll goes by.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub slugs: Vec<String>,
    /// The PRs sessions made in repos `slugs` doesn't have, as `owner/name#number`, in one order
    /// for the same PRs: they're read together, again whenever they change (`made_mark`).
    pub made: Vec<String>,
    /// What the asker's answers were read at, by slug, the search's under `REQUESTED` and the
    /// made PRs' under `MADE`.
    pub have: HashMap<String, Stamp>,
    /// The repos whose checks are running (`busy`).
    pub busy: BTreeSet<String>,
    /// Read everything, whatever the glance says: after something you did on GitHub from here.
    pub all: bool,
    /// Few points are left this hour (`RESERVE`), by what the asker has heard: only a changed
    /// glance gets a repo read. The poll's own glance can say so too.
    pub thrifty: bool,
}

/// What a poll brings, as it comes.
pub enum Answer {
    /// First: the glance, or why GitHub gave none.
    Glance(std::result::Result<Glance, Failure>),
    /// A repo's PRs, read from GitHub or as kept, and what they were read at.
    Repo(String, std::result::Result<RepoPrs, Failure>, Option<Stamp>),
    Requested(std::result::Result<Requested, Failure>, Option<Stamp>),
    Made(std::result::Result<Made, Failure>, Option<Stamp>),
}

/// What the made PRs' answer is read at in place of a glance: the PRs asked for, so another
/// set is read at once, and the answer stands for the same set as a repo's does for the same
/// glance; and whose glance it is, as for a repo, since another sign-in sees other requests.
pub(super) fn made_mark(made: &[String], who: &str) -> String {
    mark(&std::iter::once(who).chain(made.iter().map(String::as_str)).collect::<Vec<_>>())
}

/// One poll: a glance, then the PRs of each repo whose answer no longer stands, and the search
/// likewise, all at once. Nothing comes for an answer that stands.
pub fn poll_with(ask: &Ask, match_author: AuthorMatcher, on: &(dyn Fn(Answer) + Sync)) {
    poll_in(&saved_dir(), ask, match_author, on)
}

pub(super) fn poll_in(dir: &Path, ask: &Ask, match_author: AuthorMatcher, on: &(dyn Fn(Answer) + Sync)) {
    let now = now_ms();
    let seen = glance(&ask.slugs);
    // Out of points, or asked for a pause: the reads would be refused too. An asker with nothing
    // gets what's kept, however old, and then hears why it's no newer.
    if seen.as_ref().is_err_and(Failure::rate_limited) {
        let made = (!ask.made.is_empty()).then_some(MADE);
        for key in ask.slugs.iter().map(String::as_str).chain([REQUESTED]).chain(made).filter(|key| !ask.have.contains_key(*key)) {
            if let Some(answer) = saved(dir, key).and_then(|kept| kept_answer(key, kept, match_author)) {
                on(answer);
            }
        }
        return on(Answer::Glance(seen));
    }
    let glance = seen.as_ref().ok().cloned();
    on(Answer::Glance(seen));
    let glance = glance.as_ref();
    let short = glance.and_then(|g| g.points).is_some_and(|p| p.left < RESERVE);
    let ask = &Ask { thrifty: ask.thrifty || short, ..ask.clone() };
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mark = glance.map(|g| g.requested.as_str());
            let parse_req = |s: &str| parse_requested_with(s, match_author);
            let read = Reading { dir, ask, key: REQUESTED, mark, now, fetch: &fetch_requested_text, parse: &parse_req, busy: &|_| false }.read();
            if let Some((result, stamp)) = read {
                on(Answer::Requested(result, stamp));
            }
        });
        if !ask.made.is_empty() {
            scope.spawn(move || {
                // Without a glance, what's had stands until it would be read again anyway, as a
                // repo's does.
                let mark = glance.map(|g| made_mark(&ask.made, g.login.as_deref().unwrap_or("")));
                let busy = |made: &Made| made.prs.iter().any(|(_, p)| busy(std::slice::from_ref(p), now));
                let parse_m = |s: &str| parse_made_with(s, match_author);
                let read = Reading { dir, ask, key: MADE, mark: mark.as_deref(), now, fetch: &|| fetch_made_text(&ask.made), parse: &parse_m, busy: &busy }.read();
                if let Some((result, stamp)) = read {
                    on(Answer::Made(result, stamp));
                }
            });
        }
        for slug in &ask.slugs {
            scope.spawn(move || {
                let mark = match glance.map_or(Seen::Unknown, |g| g.seen(slug)) {
                    Seen::Hidden => return on(Answer::Repo(slug.clone(), Err(Failure::Other(format!("GitHub: couldn't load PRs for {slug}"))), None)),
                    Seen::Mark(mark) => Some(mark),
                    Seen::Unknown => None,
                };
                let Some((owner, name)) = slug.split_once('/') else { return };
                let parse_repo = |s: &str| parse_with(s, match_author);
                let read = Reading { dir, ask, key: slug, mark, now, fetch: &|| fetch_text(owner, name), parse: &parse_repo, busy: &|repo: &RepoPrs| busy(&repo.prs, now) || repo.deploys.going(now) }.read();
                if let Some((result, stamp)) = read {
                    on(Answer::Repo(slug.clone(), result, stamp));
                }
            });
        }
    });
}

/// One answer a poll may bring: which it is, what's known of it, and how it's asked for and
/// read.
pub(super) struct Reading<'a, T> {
    /// Where answers are kept.
    pub(super) dir: &'a Path,
    pub(super) ask: &'a Ask,
    /// A repo's slug, or `REQUESTED`.
    pub(super) key: &'a str,
    /// Its glance, None when GitHub gave none.
    pub(super) mark: Option<&'a str>,
    pub(super) now: i64,
    /// Asks GitHub.
    pub(super) fetch: &'a dyn Fn() -> std::result::Result<String, Failure>,
    pub(super) parse: &'a dyn Fn(&str) -> Result<T>,
    /// Whether an answer's checks are running (`busy`).
    pub(super) busy: &'a dyn Fn(&T) -> bool,
}

/// What a read brings: the answer or why there's none, and what it was read at.
pub(super) type Brought<T> = (std::result::Result<T, Failure>, Option<Stamp>);

impl<T> Reading<'_, T> {
    /// None when what the asker has stands; else the kept answer when that stands, else
    /// GitHub's, asked now and kept.
    pub(super) fn read(&self) -> Option<Brought<T>> {
        let Reading { dir, ask, key, mark, now, .. } = *self;
        if !ask.all {
            match (ask.have.get(key), mark) {
                (Some(have), Some(mark)) if stands(have, mark, ask.busy.contains(key), ask.thrifty, now) => {
                    confirm(dir, key);
                    return None;
                }
                // Without a glance, what's had stands until it would be read again anyway.
                (Some(have), None) if now - have.at < RESYNC_MS => return None,
                _ => {}
            }
            if let (Some(mark), Some(kept)) = (mark, saved(dir, key).filter(Saved::current)) {
                if let Ok(answer) = (self.parse)(&kept.answer) {
                    if stands(&kept.stamp, mark, ask.busy.contains(key) || (self.busy)(&answer), ask.thrifty, now) {
                        confirm(dir, key);
                        return Some((Ok(answer), Some(kept.stamp)));
                    }
                }
            }
        }
        let stamp = Stamp { glance: mark.unwrap_or_default().to_string(), at: now };
        let read = (self.fetch)().and_then(|text| {
            // An answer that doesn't read is said in the reader's own words, as it was.
            let answer = (self.parse)(&text).map_err(|e| Failure::Other(e.to_string()))?;
            if mark.is_some() {
                save(dir, key, &stamp, &text);
            }
            Ok(answer)
        });
        Some(match read {
            Ok(answer) => (Ok(answer), Some(stamp)),
            Err(e) => (Err(e), None),
        })
    }
}

/// Everything a poll would bring, for an engine that starts with nothing and doesn't stay
/// (`--snapshot`): the kept answers when an engine that polls confirmed them all lately, which
/// asks GitHub nothing, else a poll.
pub fn read_once_with(slugs: &[String], made: &[String], match_author: AuthorMatcher) -> Vec<Answer> {
    let dir = saved_dir();
    if let Some(kept) = fresh(&dir, slugs, made, SystemTime::now(), match_author) {
        return kept;
    }
    let answers = std::sync::Mutex::new(Vec::new());
    let ask = Ask { slugs: slugs.to_vec(), made: made.to_vec(), ..Ask::default() };
    poll_in(&dir, &ask, match_author, &|answer| {
        if let Ok(mut all) = answers.lock() {
            all.push(answer);
        }
    });
    answers.into_inner().unwrap_or_default()
}

pub(super) fn fresh(dir: &Path, slugs: &[String], made: &[String], now: SystemTime, match_author: AuthorMatcher) -> Option<Vec<Answer>> {
    let lately = |key: &str| saved(dir, key).filter(|kept| kept.current() && now.duration_since(kept.stood).is_ok_and(|d| d < FRESH)).and_then(|kept| kept_answer(key, kept, match_author));
    let mut answers = vec![lately(REQUESTED)?];
    for slug in slugs {
        answers.push(lately(slug)?);
    }
    // Kept for the PRs asked for now, not others, and read as whoever the search was read as:
    // another sign-in sees other requests, and the answer taken last says who's signed in.
    if !made.is_empty() {
        let who = match &answers[0] {
            Answer::Requested(Ok(found), _) => found.login.clone(),
            _ => None,
        };
        let kept = lately(MADE).filter(|a| matches!(a, Answer::Made(Ok(found), _) if found.asked == made && found.login == who))?;
        answers.push(kept);
    }
    Some(answers)
}

/// A kept answer as a poll's.
fn kept_answer(key: &str, kept: Saved, match_author: AuthorMatcher) -> Option<Answer> {
    Some(match key {
        REQUESTED => Answer::Requested(Ok(parse_requested_with(&kept.answer, match_author).ok()?), Some(kept.stamp)),
        MADE => Answer::Made(Ok(parse_made_with(&kept.answer, match_author).ok()?), Some(kept.stamp)),
        slug => Answer::Repo(slug.to_string(), Ok(parse_with(&kept.answer, match_author).ok()?), Some(kept.stamp)),
    })
}

/// An answer kept on disk as GitHub gave it, and when it last stood: the file's time, which
/// `confirm` moves.
pub(super) struct Saved {
    pub(super) stamp: Stamp,
    pub(super) answer: String,
    pub(super) stood: SystemTime,
    /// What it was read with (`kept_as`); none for one kept before that was said.
    pub(super) fields: Option<String>,
}

impl Saved {
    /// Read with the fields asked now: one read with others is read again rather than kept
    /// without the new ones, though it's still shown while GitHub can't be asked (`poll_in`).
    fn current(&self) -> bool {
        self.fields.as_deref() == Some(kept_as().as_str())
    }
}

/// A cache: macOS may clear it, and a copy of the app with a home of its own has its own.
pub(super) fn saved_dir() -> PathBuf {
    codealong_sys::os::dirs::cache_dir().join("github")
}

pub(super) fn saved_path(dir: &Path, key: &str) -> PathBuf {
    let name: String = key.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '~' }).collect();
    dir.join(format!("{name}.json"))
}

pub(super) fn saved(dir: &Path, key: &str) -> Option<Saved> {
    let path = saved_path(dir, key);
    let stood = std::fs::metadata(&path).ok()?.modified().ok()?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    let stamp = Stamp { glance: v.get("glance")?.as_str()?.to_string(), at: v.get("at")?.as_i64()? };
    let fields = v.get("fields").and_then(Value::as_str).map(String::from);
    Some(Saved { stamp, answer: v.get("answer")?.as_str()?.to_string(), stood, fields })
}

/// What the kept answers were read with: a fingerprint of the fields asked of each PR (FNV-1a,
/// which is the same from one build to the next). A field added to them (whether you may merge a
/// PR, 2026-11-19) has every repo read in full once more, as a cache macOS cleared would, rather
/// than kept without it until the repo next changes.
fn kept_as() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in PR_FIELDS.bytes().chain(ASKED_FIELDS.bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Keeps an answer, in one step, readable only by you: it has private repos' PRs.
pub(super) fn save(dir: &Path, key: &str, stamp: &Stamp, answer: &str) {
    let text = serde_json::json!({ "glance": stamp.glance, "at": stamp.at, "fields": kept_as(), "answer": answer }).to_string();
    let _ = codealong_sys::store::write_private(&saved_path(dir, key), text);
}

/// Says a kept answer still stands now.
pub(super) fn confirm(dir: &Path, key: &str) {
    if let Ok(f) = std::fs::File::options().write(true).open(saved_path(dir, key)) {
        let _ = f.set_modified(SystemTime::now());
    }
}

