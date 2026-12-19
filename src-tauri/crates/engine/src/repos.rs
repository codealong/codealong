//! Repos and their worktrees: discovery under the scan roots, identity from the `origin`
//! remote, `git worktree list`, and the callsign and origin rules from *The model*.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::Origin;
use crate::procs;
use crate::util::file_name;

#[derive(Debug, Clone)]
pub struct Checkout {
    /// The main worktree.
    pub root: PathBuf,
    pub git_dir: PathBuf,
    /// Folder name of the main worktree, e.g. `web`.
    pub name: String,
    /// Normalized `origin` URL, e.g. `github.com/acme/web`.
    pub identity: Option<String>,
    /// `(owner, name)` when `origin` is on GitHub.
    pub github: Option<(String, String)>,
    /// Every GitHub owner that hosts this repo among the remotes (forks included), origin first.
    pub github_owners: Vec<String>,
    /// Configured remote names from `.git/config` (e.g. `origin`, `upstream`).
    pub remotes: Vec<String>,
}

impl Checkout {
    pub fn slug(&self) -> Option<String> {
        self.github.as_ref().map(|(o, n)| format!("{o}/{n}"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
}

pub fn load_checkout(root: &Path) -> Option<Checkout> {
    let git_dir = root.join(".git");
    if !git_dir.is_dir() {
        return None;
    }
    let config = std::fs::read_to_string(git_dir.join("config")).unwrap_or_default();
    let remotes = parse_remotes(&config);
    let origin = remotes.iter().find(|(n, _)| n == "origin").or_else(|| remotes.first());
    let identity = origin.and_then(|(_, url)| normalize_url(url));
    let github = identity.as_deref().and_then(github_of);
    let mut github_owners = Vec::new();
    if let Some((owner, name)) = &github {
        github_owners.push(owner.clone());
        // The forks with a remote here, then the ones a branch is pushed to by address.
        let pushed = parse_branch_urls(&config);
        for url in remotes.iter().map(|(_, url)| url).chain(&pushed) {
            if let Some((o, n)) = normalize_url(url).as_deref().and_then(github_of) {
                if &n == name && !github_owners.contains(&o) {
                    github_owners.push(o);
                }
            }
        }
    }
    let remote_names: Vec<String> = remotes.iter().map(|(n, _)| n.clone()).collect();
    Some(Checkout { root: root.to_path_buf(), git_dir, name: file_name(root), identity, github, github_owners, remotes: remote_names })
}

/// A folder `discover` never looks in: hidden ones, and the ones that hold what's built.
pub fn passed_over(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name == "target"
}

/// Finds main checkouts (folders with a `.git` directory) up to `depth` levels below each root.
pub fn discover(roots: &[PathBuf], depth: usize) -> Vec<Checkout> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<Checkout>) {
        let git = dir.join(".git");
        if git.is_dir() {
            if let Some(c) = load_checkout(dir) {
                out.push(c);
            }
            return;
        }
        if git.exists() || depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if passed_over(&name) {
                continue;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                walk(&e.path(), depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for root in roots {
        walk(root, depth, &mut out);
    }
    out.sort_by(|a, b| a.root.cmp(&b.root));
    out.dedup_by(|a, b| a.root == b.root);
    out
}

/// The git folder a linked worktree's `.git` file names (`<main>/.git/worktrees/<name>`). Git
/// writes it relative to the worktree when `worktree.useRelativePaths` is set (from 2.48), so
/// a relative one is joined to the worktree.
pub fn linked_gitdir(worktree: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(worktree.join(".git")).ok()?;
    let dir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    Some(if dir.is_absolute() { dir } else { worktree.join(dir) })
}

/// The worktree root containing `path` and the main checkout it belongs to.
pub fn locate(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut dir = Some(path);
    while let Some(d) = dir {
        let git = d.join(".git");
        if git.is_dir() {
            return Some((d.to_path_buf(), d.to_path_buf()));
        }
        if git.is_file() {
            let gitdir = linked_gitdir(d)?;
            let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
            let common = gitdir.join(common.trim());
            let common = dunce::canonicalize(&common).unwrap_or(common);
            let main = common.parent()?.to_path_buf();
            return Some((d.to_path_buf(), main));
        }
        dir = d.parent();
    }
    None
}

pub fn parse_remotes(config: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in config.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            current = t.strip_prefix("[remote \"").and_then(|r| r.strip_suffix("\"]")).map(String::from);
            continue;
        }
        if let Some(name) = &current {
            if let Some(rest) = t.strip_prefix("url") {
                if let Some(v) = rest.trim_start().strip_prefix('=') {
                    out.push((name.clone(), v.trim().to_string()));
                }
            }
        }
    }
    out
}

/// What a branch's `remote` and `pushRemote` name in a git config, which may be an address
/// rather than a remote: `git push -u <url> <branch>` writes the URL as the branch's `remote`,
/// so an agent that pushes to a fork that way leaves the fork's address and no remote for it.
/// Git reads keys in any case, and a value may be quoted.
pub fn parse_branch_urls(config: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_branch = false;
    for line in config.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_branch = t.starts_with("[branch \"");
            continue;
        }
        let Some((key, value)) = t.split_once('=').filter(|_| in_branch) else { continue };
        let key = key.trim();
        if key.eq_ignore_ascii_case("remote") || key.eq_ignore_ascii_case("pushremote") {
            out.push(value.trim().trim_matches('"').to_string());
        }
    }
    out
}

/// `git@github.com:owner/repo.git`, `https://github.com/owner/repo` and
/// `ssh://git@github.com/owner/repo` all become `github.com/owner/repo`.
pub fn normalize_url(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    let (scheme_less, had_scheme) = match u.split_once("://") {
        Some((_, rest)) => (rest, true),
        None => (u, false),
    };
    let without_user = scheme_less.rsplit_once('@').map(|(_, r)| r).unwrap_or(scheme_less);
    let joined = if had_scheme {
        without_user.to_string()
    } else {
        // scp-like: host:owner/repo
        match without_user.split_once(':') {
            Some((host, path)) if !host.contains('/') => format!("{host}/{path}"),
            _ => without_user.to_string(),
        }
    };
    let joined = joined.strip_suffix(".git").unwrap_or(&joined).to_string();
    let (host, path) = joined.split_once('/')?;
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{}/{}", host.to_lowercase(), path))
}

pub fn github_of(identity: &str) -> Option<(String, String)> {
    let mut parts = identity.split('/');
    if parts.next()? != "github.com" {
        return None;
    }
    let owner = parts.next()?.to_string();
    let name = parts.next()?.to_string();
    if parts.next().is_some() {
        return None;
    }
    Some((owner, name))
}

/// `github.com/acme/*` matches every repo of that owner; anything else must match exactly.
pub fn matches(identity: &str, pattern: &str) -> bool {
    let id = identity.to_lowercase();
    let pat = pattern.trim().to_lowercase();
    match pat.strip_suffix("/*") {
        Some(prefix) => id.starts_with(&format!("{prefix}/")),
        None => id == pat,
    }
}

pub fn list_worktrees(checkout: &Checkout) -> Vec<Worktree> {
    let out = procs::run(
        "git",
        &["-C", &checkout.root.to_string_lossy(), "worktree", "list", "--porcelain"],
        None,
        Duration::from_secs(10),
    );
    match out {
        Ok(text) => parse_worktrees(&text),
        Err(_) => vec![Worktree { path: checkout.root.clone(), head: None, branch: None }],
    }
}

pub fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut path = None;
        let mut head = None;
        let mut branch = None;
        let mut skip = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                head = Some(h.to_string());
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "bare" || line.starts_with("prunable") {
                skip = true;
            }
        }
        if let (Some(path), false) = (path, skip) {
            if path.exists() {
                out.push(Worktree { path, head, branch });
            }
        }
    }
    out
}

/// Reads a worktree's checked-out branch directly from its `<git_dir>/HEAD` file without spawning
/// git. Returns `Some(Some(branch))` for `ref: refs/heads/<branch>`, `Some(None)` for a detached
/// hex OID, or `None` when the file is unreadable or is a reftable stub (`refs/heads/.invalid`).
pub fn read_head_branch(git_dir: &Path) -> Option<Option<String>> {
    let text = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = text.trim();
    if let Some(target) = trimmed.strip_prefix("ref:") {
        let target = target.trim();
        let branch = target.strip_prefix("refs/heads/")?;
        if branch == ".invalid" || branch.is_empty() {
            return None;
        }
        return Some(Some(branch.to_string()));
    }
    if is_commit_oid(trimmed) {
        return Some(None);
    }
    None
}

/// Reads a detached worktree's HEAD commit OID directly from `<git_dir>/HEAD` without spawning git.
/// Returns `None` when HEAD is symbolic (on a branch), unreadable, or a reftable stub.
pub fn read_detached_head_oid(git_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = text.trim();
    is_commit_oid(trimmed).then(|| trimmed.to_string())
}

/// Resolves a full ref name (e.g. `refs/remotes/origin/main` or `refs/heads/topic`) to its commit
/// OID by reading its loose ref file and falling back to `packed-refs`, without spawning git.
/// Returns `None` when the ref does not exist (deleted) or lives in a reftable.
pub fn read_ref_oid(common_git_dir: &Path, full_ref: &str) -> Option<String> {
    read_ref_oid_depth(common_git_dir, full_ref, 4)
}

fn read_ref_oid_depth(common_git_dir: &Path, full_ref: &str, depth: u8) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(common_git_dir.join(full_ref)) {
        let trimmed = text.trim();
        if is_commit_oid(trimmed) {
            return Some(trimmed.to_string());
        }
        // Symbolic loose ref (rare outside HEAD): follow up to `depth` hops.
        if depth > 0 {
            if let Some(target) = trimmed.strip_prefix("ref:") {
                let target = target.trim();
                if target != full_ref && target.starts_with("refs/") {
                    return read_ref_oid_depth(common_git_dir, target, depth - 1);
                }
            }
        }
        return None;
    }
    let packed = std::fs::read_to_string(common_git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        if let Some((oid, name)) = line.split_once(' ') {
            if name == full_ref && is_commit_oid(oid) {
                return Some(oid.to_string());
            }
        }
    }
    None
}

fn is_commit_oid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The default branch as a remote ref, e.g. `origin/main`.
pub fn default_branch(checkout: &Checkout) -> Option<String> {
    let text = std::fs::read_to_string(checkout.git_dir.join("refs/remotes/origin/HEAD")).ok();
    if let Some(t) = text {
        if let Some(r) = t.trim().strip_prefix("ref: refs/remotes/") {
            return Some(r.to_string());
        }
    }
    for candidate in ["origin/main", "origin/master"] {
        let exists = procs::run(
            "git",
            &["-C", &checkout.root.to_string_lossy(), "rev-parse", "--verify", "--quiet", candidate],
            None,
            Duration::from_secs(5),
        )
        .is_ok();
        if exists {
            return Some(candidate.to_string());
        }
    }
    None
}

fn strip_hash_suffix(name: &str) -> String {
    match name.rsplit_once('-') {
        Some((head, tail)) if tail.len() == 6 && tail.chars().all(|c| c.is_ascii_hexdigit()) && !head.is_empty() => head.to_string(),
        _ => name.to_string(),
    }
}

fn is_temp(path: &Path) -> bool {
    let tmpdir = std::env::var("TMPDIR").ok().map(PathBuf::from);
    path.starts_with("/private/tmp")
        || path.starts_with("/tmp")
        || path.starts_with("/private/var/folders")
        || tmpdir.map(|t| path.starts_with(t)).unwrap_or(false)
}

/// The short name a lane goes by. See *The model*, Callsigns.
pub fn callsign(checkout: &Checkout, wt: &Path, branch: Option<&str>, home: &Path) -> String {
    if wt == checkout.root {
        return checkout.name.clone();
    }
    if let Ok(rest) = wt.strip_prefix(home.join(".codex/worktrees")) {
        if let Some(b) = branch {
            return b.strip_prefix("codex/").unwrap_or(b).to_string();
        }
        let id = rest.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
        return format!("codex-{id}");
    }
    if made_by_claude(wt) {
        return strip_hash_suffix(&file_name(wt));
    }
    let folder = file_name(wt);
    match folder.strip_prefix(&format!("{}-", checkout.name)) {
        Some(slug) if !slug.is_empty() => slug.to_string(),
        _ => folder,
    }
}

/// A worktree Claude made: `claude -w` and the Claude app put theirs in `.claude/worktrees/`
/// under whichever checkout they ran in, not only the main one.
fn made_by_claude(wt: &Path) -> bool {
    wt.parent().is_some_and(|p| p.ends_with(".claude/worktrees"))
}

/// A worktree Codealong made: `<main>/.codealong/worktrees/<slug>`.
pub fn made_by_codealong(wt: &Path) -> bool {
    wt.parent().is_some_and(|p| p.ends_with(".codealong/worktrees"))
}

/// Who made the lane. See *The model*, Where a lane came from.
pub fn origin(checkout: &Checkout, wt: &Path, home: &Path) -> Origin {
    if wt == checkout.root {
        Origin::Main
    } else if wt.starts_with(home.join(".codex/worktrees")) {
        Origin::Codex
    } else if made_by_claude(wt) {
        Origin::ClaudeApp
    } else if crate::harness::scratch_owner(wt).is_some() {
        Origin::Scratchpad
    } else if is_temp(wt) {
        Origin::Temp
    } else if wt.parent() == checkout.root.parent() && file_name(wt).starts_with(&format!("{}-", checkout.name)) {
        Origin::Script
    } else {
        Origin::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout(root: &str) -> Checkout {
        Checkout {
            root: PathBuf::from(root),
            git_dir: PathBuf::from(root).join(".git"),
            name: file_name(Path::new(root)),
            identity: Some("github.com/sprucehq/spark".into()),
            github: Some(("sprucehq".into(), "spark".into())),
            github_owners: vec!["sprucehq".into(), "gwen".into()],
            remotes: vec!["origin".into(), "gwen".into()],
        }
    }

    #[test]
    fn reads_head_branch_and_loose_or_packed_ref_oids() {
        let root = crate::fixtures::scratch("ref-oids");
        let git_dir = root.join(".git");
        std::fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
        std::fs::create_dir_all(git_dir.join("refs/remotes/origin")).unwrap();
        let sha1 = "0123456789abcdef0123456789abcdef01234567";
        let sha2 = "fedcba9876543210fedcba9876543210fedcba98";

        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/feat/sub\n").unwrap();
        assert_eq!(read_head_branch(&git_dir), Some(Some("feat/sub".into())));
        assert_eq!(read_detached_head_oid(&git_dir), None);
        std::fs::write(git_dir.join("HEAD"), format!("{sha1}\n")).unwrap();
        assert_eq!(read_head_branch(&git_dir), Some(None));
        assert_eq!(read_detached_head_oid(&git_dir).as_deref(), Some(sha1));
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/.invalid\n").unwrap();
        assert_eq!(read_head_branch(&git_dir), None);
        assert_eq!(read_detached_head_oid(&git_dir), None);

        std::fs::write(git_dir.join("refs/remotes/origin/main"), format!("{sha1}\n")).unwrap();
        std::fs::write(git_dir.join("packed-refs"), format!("# pack-refs with: peeled\n{sha2} refs/remotes/origin/main\n{sha2} refs/remotes/origin/packed\n^{sha1}\n")).unwrap();
        assert_eq!(read_ref_oid(&git_dir, "refs/remotes/origin/main").as_deref(), Some(sha1), "loose beats packed");
        assert_eq!(read_ref_oid(&git_dir, "refs/remotes/origin/packed").as_deref(), Some(sha2), "falls back to packed-refs");
        assert_eq!(read_ref_oid(&git_dir, "refs/remotes/origin/missing"), None);
    }

    #[test]
    fn a_worktree_with_a_relative_gitdir_is_located() {
        // As `git worktree add` writes them with `worktree.useRelativePaths` (git 2.48).
        let root = crate::fixtures::scratch("relative-gitdir");
        let (main, wt) = (root.join("main"), root.join("wt"));
        let admin = main.join(".git/worktrees/wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(wt.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
        let gitdir = linked_gitdir(&wt).unwrap();
        assert_eq!(dunce::canonicalize(&gitdir).unwrap(), dunce::canonicalize(&admin).unwrap());
        let (worktree, checkout) = locate(&wt.join("src")).or_else(|| locate(&wt)).unwrap();
        assert_eq!(worktree, wt);
        assert_eq!(dunce::canonicalize(checkout).unwrap(), dunce::canonicalize(&main).unwrap());
        // An absolute one reads as it's written.
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(linked_gitdir(&wt).unwrap(), admin);
    }

    #[test]
    fn normalizes_remote_urls() {
        assert_eq!(normalize_url("git@github.com:sprucehq/spark.git").as_deref(), Some("github.com/sprucehq/spark"));
        assert_eq!(normalize_url("https://github.com/spurhq/spur.git/").as_deref(), Some("github.com/spurhq/spur"));
        assert_eq!(normalize_url("ssh://git@GitHub.com/o/r").as_deref(), Some("github.com/o/r"));
        assert_eq!(normalize_url("https://user:tok@github.com/o/r").as_deref(), Some("github.com/o/r"));
        assert_eq!(normalize_url("nonsense"), None);
    }

    #[test]
    fn reads_remotes_and_github_slugs() {
        let cfg = "[core]\n\tbare = false\n[remote \"gwen\"]\n\turl = git@github.com:gwen/spark.git\n[remote \"origin\"]\n\turl = git@github.com:sprucehq/spark.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";
        let remotes = parse_remotes(cfg);
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[1], ("origin".to_string(), "git@github.com:sprucehq/spark.git".to_string()));
        assert_eq!(github_of("github.com/sprucehq/spark"), Some(("sprucehq".into(), "spark".into())));
        assert_eq!(github_of("gitlab.com/a/b"), None);
    }

    #[test]
    fn a_fork_a_branch_is_pushed_to_by_address_is_one_of_the_checkouts_owners() {
        let root = crate::fixtures::scratch("branch-urls");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let cfg = "[remote \"origin\"]\n\turl = git@github.com:sprucehq/spark.git\n[branch \"portal\"]\n\tremote = https://github.com/ana/spark.git\n\tmerge = refs/heads/portal\n[branch \"router\"]\n\tremote = origin\n\tpushRemote = \"git@github.com:Ken/spark.git\"\n[branch \"docs\"]\n\tremote = https://github.com/lee/spark-docs.git\n[remote \"upstream\"]\n\tpushremote = https://github.com/max/spark.git\n";
        std::fs::write(root.join(".git/config"), cfg).unwrap();
        // A branch's `remote` or `pushRemote` given as a URL, not a remote's name; the URL of
        // another repo isn't a fork of this one, and only a branch's say counts.
        let c = load_checkout(&root).unwrap();
        assert_eq!(c.github_owners, vec!["sprucehq", "ana", "Ken"]);
        assert_eq!(parse_branch_urls(cfg), vec!["https://github.com/ana/spark.git", "origin", "git@github.com:Ken/spark.git", "https://github.com/lee/spark-docs.git"]);
    }

    #[test]
    fn matches_patterns() {
        assert!(matches("github.com/sprucehq/spark", "github.com/sprucehq/*"));
        assert!(!matches("github.com/sprucehqx/spark", "github.com/sprucehq/*"));
        assert!(matches("github.com/spurhq/spur", "github.com/spurhq/spur"));
    }

    #[test]
    fn parses_worktree_lists() {
        let text = "worktree /\nHEAD abc\nbranch refs/heads/app\n\nworktree /nope/missing\nHEAD def\ndetached\n\nworktree /tmp\nHEAD 123\ndetached\nprunable gitdir file points to non-existent location\n\n";
        let wts = parse_worktrees(text);
        assert_eq!(wts.len(), 1);
        assert_eq!(wts[0].branch.as_deref(), Some("app"));
    }

    #[test]
    fn derives_callsigns_and_origins() {
        let home = PathBuf::from("/Users/me");
        let c = checkout("/Users/me/projects/sparkhq/spark");
        let cs = |p: &str, b: Option<&str>| callsign(&c, Path::new(p), b, &home);
        assert_eq!(cs("/Users/me/projects/sparkhq/spark", Some("app")), "spark");
        assert_eq!(cs("/Users/me/projects/sparkhq/spark-app4", Some("app4")), "app4");
        assert_eq!(cs("/Users/me/.codex/worktrees/e8e5/spark", Some("codex/class-c-secure-configuration")), "class-c-secure-configuration");
        assert_eq!(cs("/Users/me/.codex/worktrees/5941/spark", None), "codex-5941");
        assert_eq!(cs("/Users/me/projects/sparkhq/spark/.claude/worktrees/bold-fermi-1ac421", Some("claude/bold-fermi-1ac421")), "bold-fermi");
        assert_eq!(cs("/Users/me/projects/sparkhq/spark-app4/.claude/worktrees/keen-fox", Some("worktree-keen-fox")), "keen-fox");
        assert_eq!(cs("/private/tmp/spark-fix-vulns-2026-09-21", Some("codex/fix-vulns")), "fix-vulns-2026-09-21");
        assert_eq!(cs("/Users/me/projects/spurhq/spur-worktrees/beacon-diag", Some("beacon-diag")), "beacon-diag");

        let or = |p: &str| origin(&c, Path::new(p), &home);
        assert_eq!(or("/Users/me/projects/sparkhq/spark"), Origin::Main);
        assert_eq!(or("/Users/me/projects/sparkhq/spark-app4"), Origin::Script);
        assert_eq!(or("/Users/me/.codex/worktrees/e8e5/spark"), Origin::Codex);
        assert_eq!(or("/Users/me/projects/sparkhq/spark/.claude/worktrees/bold-fermi-1ac421"), Origin::ClaudeApp);
        assert_eq!(or("/Users/me/projects/sparkhq/spark-app4/.claude/worktrees/keen-fox"), Origin::ClaudeApp);
        assert_eq!(or("/private/tmp/spark-fix-vulns-2026-09-21"), Origin::Temp);
        let scratch = "/private/tmp/claude-501/-Users-me-projects-vault/59530ddd-e0c9-4a13-8eed-6b14db725855/scratchpad/spark-nx-cache";
        assert_eq!(or(scratch), Origin::Scratchpad);
        assert_eq!(crate::harness::scratch_owner(Path::new(scratch)), Some((crate::model::Harness::Claude, "59530ddd-e0c9-4a13-8eed-6b14db725855".to_string())));
        assert_eq!(cs(scratch, Some("nx-cache")), "nx-cache");
        assert_eq!(crate::harness::scratch_owner(Path::new("/private/tmp/spark-x")), None);
    }
}
