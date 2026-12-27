//! A repo's deployments to production, as GitHub records them, and the commit each of its merged
//! PRs became: what the engine tells a merged PR deployed by (its deploys.rs). Deploy tools record
//! them through GitHub's Deployments API (Vercel, Netlify, Render, a GitHub Actions job with an
//! `environment:`, a deploy script's own calls), each to an environment named as the tool names
//! it, with a status for each step: queued or in progress, then success, failure or error, and
//! inactive once a later one replaced it where the environment isn't marked production.
//!
//! They're read in a query of their own beside a repo's PRs (`DEPLOYMENTS_QUERY`), never in the
//! glance: a sign-in that may read a repo's PRs but not its deployments (a fine-grained token
//! without them) would have the glance lose the whole repo, and here it loses only the deploys.

use super::*;

/// The latest deployments a read asks for, of every environment: GitHub can't be asked for an
/// environment by the start of its name, and those that aren't production are left out here
/// (`is_production`). Fifty reach back weeks in a repo that deploys every few days, and a day or
/// two in one that deploys a preview of every push.
const DEPLOYMENTS: u64 = 50;
/// A deploy still in progress this long after it started is stuck, or its tool never said how it
/// ended: its repo isn't read more often for it (`Deploys::going`).
const GOING_FOR_MS: i64 = 3 * 60 * 60 * 1000;

const DEPLOYMENTS_QUERY: &str = r#"
query($owner: String!, $name: String!, $first: Int!) {
  repository(owner: $owner, name: $name) {
    deployments(first: $first, orderBy: {field: CREATED_AT, direction: DESC}) { nodes {
      environment commitOid createdAt state
      latestStatus { state description logUrl createdAt }
    } }
  }
}
"#;

/// Whether an environment is a repo's production, by its name: `production`, which GitHub names
/// one by default, `Production` and `Production – web`, as Vercel names a project's, and `prod`
/// or `prod-eu`.
pub fn is_production(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let prod = name.strip_prefix("prod").map(|rest| rest.is_empty() || rest.starts_with([' ', '-', '_']));
    name.starts_with("production") || prod == Some(true)
}

/// Where a deployment got to, by its latest status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    /// It succeeded: live, or replaced since by a later one (GitHub marks inactive only one that
    /// succeeded).
    Deployed,
    /// Queued, waiting on an approval, or in progress.
    Going,
    /// It failed, or its tool had an error.
    Failed,
    /// Abandoned (pending for half an hour without a word), or a transient one taken down.
    Other,
}

/// One deployment to production.
#[derive(Debug, Clone, PartialEq)]
pub struct Deployment {
    pub environment: String,
    /// The commit it deployed.
    pub commit: String,
    pub went: Went,
    pub created_at: i64,
    /// When it went live, where its latest status is that it did.
    pub live_at: Option<i64>,
    /// What its latest status says (`Deploying: Migrations`).
    pub description: Option<String>,
    /// Where it can be followed: its latest status's log, such as the run that deploys it.
    pub log_url: Option<String>,
}

/// What a repo's deploys go by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Deploys {
    /// Its deployments to production, the latest first, of the latest `DEPLOYMENTS` of all.
    pub deployments: Vec<Deployment>,
    /// The commit each of its merged PRs became on its base, by number: a squash's or a merge's
    /// own, or the last of a rebase's.
    pub merged: HashMap<u64, String>,
}

impl Deploys {
    /// Whether a deploy is on its way, which has its repo read as often as one whose checks run.
    pub fn going(&self, now: i64) -> bool {
        self.deployments.iter().any(|d| d.went == Went::Going && now - d.created_at < GOING_FOR_MS)
    }
}

/// A repo's deployments as GitHub answers (`DEPLOYMENTS_QUERY`), for `parse_deployments`. A repo
/// whose deployments this sign-in may not read answers with none.
pub(super) fn fetch_deployments(owner: &str, name: &str) -> Result<Value> {
    let (query, first) = (format!("query={DEPLOYMENTS_QUERY}"), format!("first={DEPLOYMENTS}"));
    let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
    let args = ["api", "graphql", "-f", &query, "-F", &first, "-f", &owner, "-f", &name];
    Ok(serde_json::from_str(&read(|| procs::run("gh", &args, None, Duration::from_secs(30)), |_| "")?)?)
}

/// The deployments to production in an answer of `DEPLOYMENTS_QUERY` (its `deployments`
/// connection), the latest first.
pub(super) fn parse_deployments(connection: &Value) -> Vec<Deployment> {
    let nodes = connection.get("nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    nodes.iter().filter_map(deployment_of).filter(|d| is_production(&d.environment)).collect()
}

fn deployment_of(n: &Value) -> Option<Deployment> {
    let s = |path: &str| n.pointer(path).and_then(Value::as_str);
    // Its latest status says where it got to; one with none yet goes by its own state.
    let state = s("/latestStatus/state").or_else(|| s("/state"))?;
    let went = match state {
        "SUCCESS" | "ACTIVE" | "INACTIVE" => Went::Deployed,
        "QUEUED" | "PENDING" | "WAITING" | "IN_PROGRESS" => Went::Going,
        "FAILURE" | "ERROR" => Went::Failed,
        _ => Went::Other,
    };
    let live = matches!(s("/latestStatus/state"), Some("SUCCESS"));
    Some(Deployment {
        environment: s("/environment")?.to_string(),
        commit: s("/commitOid")?.to_string(),
        went,
        created_at: s("/createdAt").and_then(parse_rfc3339_ms)?,
        live_at: live.then(|| s("/latestStatus/createdAt").and_then(parse_rfc3339_ms)).flatten(),
        description: s("/latestStatus/description").filter(|d| !d.trim().is_empty()).map(String::from),
        log_url: s("/latestStatus/logUrl").filter(|u| !u.is_empty()).map(String::from),
    })
}

/// The commit each merged PR in a repo's answer became (`mergeCommit` in `PR_FIELDS`).
pub(super) fn merged_commits(repo: &Value) -> HashMap<u64, String> {
    let nodes = repo.pointer("/done/nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    nodes
        .iter()
        .filter(|n| n.get("state").and_then(Value::as_str) == Some("MERGED"))
        .filter_map(|n| Some((n.get("number")?.as_u64()?, n.pointer("/mergeCommit/oid")?.as_str()?.to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_is_known_by_its_name() {
        for name in ["production", "Production", "Production – web", "production-eu", "prod", "Prod", "prod-us", "prod_west"] {
            assert!(is_production(name), "{name}");
        }
        for name in ["Preview", "staging", "github-pages", "product-docs", "prodigy", "copilot", "preview-production"] {
            assert!(!is_production(name), "{name}");
        }
    }

    #[test]
    fn reads_each_deployment_by_its_latest_status() {
        let answer = serde_json::json!({ "nodes": [
            { "environment": "production", "commitOid": "c3", "createdAt": "2026-12-16T10:00:00Z", "state": "IN_PROGRESS",
              "latestStatus": { "state": "IN_PROGRESS", "description": "Deploying: Migrations", "logUrl": "https://github.com/o/r/actions/runs/3", "createdAt": "2026-12-16T10:20:00Z" } },
            { "environment": "Preview", "commitOid": "p1", "createdAt": "2026-12-16T09:00:00Z", "state": "ACTIVE",
              "latestStatus": { "state": "SUCCESS", "description": "", "logUrl": "", "createdAt": "2026-12-16T09:01:00Z" } },
            { "environment": "production", "commitOid": "c2", "createdAt": "2026-12-15T10:00:00Z", "state": "ACTIVE",
              "latestStatus": { "state": "SUCCESS", "description": "Deployed", "logUrl": "https://github.com/o/r/actions/runs/2", "createdAt": "2026-12-15T11:00:00Z" } },
            { "environment": "production", "commitOid": "c1", "createdAt": "2026-12-14T10:00:00Z", "state": "INACTIVE",
              "latestStatus": { "state": "INACTIVE", "description": null, "logUrl": null, "createdAt": "2026-12-15T11:00:00Z" } },
            { "environment": "production", "commitOid": "c0", "createdAt": "2026-12-13T10:00:00Z", "state": "FAILURE", "latestStatus": null }
        ] });
        let got = parse_deployments(&answer);
        assert_eq!(got.iter().map(|d| (d.commit.as_str(), d.went)).collect::<Vec<_>>(), [("c3", Went::Going), ("c2", Went::Deployed), ("c1", Went::Deployed), ("c0", Went::Failed)]);
        assert_eq!(got[0].description.as_deref(), Some("Deploying: Migrations"));
        assert_eq!(got[0].log_url.as_deref(), Some("https://github.com/o/r/actions/runs/3"));
        assert_eq!(got[1].live_at, parse_rfc3339_ms("2026-12-15T11:00:00Z"));
        // Replaced by a later one: it was live, but when isn't said.
        assert_eq!((got[2].live_at, got[2].description.as_deref()), (None, None));
    }

    #[test]
    fn a_deploy_on_its_way_keeps_its_repo_busy_for_a_while() {
        let going = Deployment { environment: "production".into(), commit: "c".into(), went: Went::Going, created_at: 0, live_at: None, description: None, log_url: None };
        let deploys = Deploys { deployments: vec![going.clone()], ..Deploys::default() };
        assert!(deploys.going(60_000));
        assert!(!deploys.going(GOING_FOR_MS), "stuck, or its tool never said how it ended");
        assert!(!Deploys { deployments: vec![Deployment { went: Went::Deployed, ..going }], ..Deploys::default() }.going(60_000));
    }

    #[test]
    fn merged_prs_by_the_commit_they_became() {
        let repo = serde_json::json!({ "done": { "nodes": [
            { "number": 7, "state": "MERGED", "mergeCommit": { "oid": "m7" } },
            { "number": 8, "state": "CLOSED", "mergeCommit": null },
            { "number": 9, "state": "MERGED" }
        ] } });
        assert_eq!(merged_commits(&repo), HashMap::from([(7, "m7".to_string())]));
    }
}
