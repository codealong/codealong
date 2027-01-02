//! Automatic reviews laid over the board as it's composed (`board::AutoReviews`): which review
//! sessions it still lists when their worktrees are gone, and what each PR says of its review.

use super::*;

/// Where the reviews stand (reviews.json), whether `[reviews] auto` is on, and what each repo sets
/// of its own, as the board is composed over them.
pub struct OverBoard<'a> {
    store: &'a Store,
    cfg: &'a ReviewsCfg,
    settings: &'a crate::teamfile::RepoSettings,
    fallback: ReviewFallback<'a>,
}

impl<'a> OverBoard<'a> {
    pub fn new(store: &'a Store, cfg: &'a ReviewsCfg, settings: &'a crate::teamfile::RepoSettings) -> OverBoard<'a> {
        OverBoard { store, cfg, settings, fallback: ReviewFallback::new(store) }
    }
}

impl crate::board::AutoReviews for OverBoard<'_> {
    fn active_repo(&self, s: &Session) -> Option<&str> {
        self.fallback.active_repo(s)
    }

    fn fallback_repo<'b>(&'b self, s: &'b Session) -> Option<&'b str> {
        self.fallback.fallback_repo(s)
    }

    fn asked_again(&self, prs: &mut [PrItem], read_now: &dyn Fn(&PrItem) -> bool, machines: &Machines) {
        asked_again(prs, self.store, read_now, machines);
    }

    fn apply(&self, prs: &mut [PrItem], sessions: &crate::config::SessionsCfg, lanes: &[Lane], machines: &Machines, now: i64) {
        apply(prs, self.store, self.cfg, sessions, self.settings, lanes, machines, now);
    }

    fn nest_own(&self, lanes: &mut [Lane], prs: &[PrItem]) {
        nest_own(lanes, prs);
    }
}

/// The review sessions `reviews.json` still needs on the board when the worktree they started in
/// has been removed (`compose`): sessions of an active (`ReviewStage::Reviewing`) round (known by
/// key or still pending a key in their removed worktree) and live review sessions waiting for
/// `reviewdone` to end and archive them. Finished, non-live review sessions aren't kept, so old
/// sessions from removed worktrees never come back or crowd the repo's main checkout.
struct ReviewFallback<'a> {
    /// Session key → repo slug for sessions of an active (`PartState::Reviewing`) review part.
    active: HashMap<&'a str, &'a str>,
    /// Starts that haven't matched a session yet in an active round, with their PR's repo slug
    /// and number so `active_repo` matches only sessions whose first prompt names that PR.
    pending: Vec<(&'a Pending, &'a str, &'a str)>,
    /// Session key → repo slug for every session any PR's reviews asked, used only while `s.live`.
    asked: HashMap<&'a str, &'a str>,
}

impl<'a> ReviewFallback<'a> {
    fn new(store: &'a Store) -> ReviewFallback<'a> {
        let mut active = HashMap::new();
        let mut pending = Vec::new();
        let mut asked = HashMap::new();
        for (pr, t) in &store.prs {
            let Some((slug, number)) = pr.rsplit_once('#') else { continue };
            for key in t.asked() {
                asked.insert(key, slug);
            }
            if let Some(r) = t.rounds.last().filter(|r| r.stage == ReviewStage::Reviewing) {
                for p in r.parts.iter().filter(|p| p.state == PartState::Reviewing) {
                    if let Some(key) = p.session.as_deref() {
                        active.insert(key, slug);
                    }
                    if let Some(pend) = p.pending.as_ref() {
                        pending.push((pend, slug, number));
                    }
                }
            }
        }
        ReviewFallback { active, pending, asked }
    }

    /// Repo slug if `s` belongs to a review part currently under way (`PartState::Reviewing`).
    fn active_repo(&self, s: &Session) -> Option<&'a str> {
        if let Some(&slug) = self.active.get(s.key.as_str()) {
            return Some(slug);
        }
        if self.asked.contains_key(s.key.as_str()) {
            return None;
        }
        let first = s.first_prompt.as_deref()?;
        let started = s.started_at.unwrap_or(s.last_activity);
        let cwd = Path::new(&s.cwd);
        self.pending
            .iter()
            .find(|(p, slug, number)| !p.lane.is_empty() && s.account == p.account && started >= p.at - 60_000 && cwd.starts_with(&p.lane) && names_pr(first, slug, number))
            .map(|(_, slug, _)| *slug)
    }

    /// Repo slug to fall back to when `s`'s own worktree is gone: any session of an active review
    /// part (live or stopped, so a finished turn is still read), or any live review session (so
    /// `reviewdone` can still end and archive it once its round ends).
    fn fallback_repo<'b>(&'b self, s: &'b Session) -> Option<&'b str> {
        if let Some(slug) = self.active_repo(s) {
            return Some(slug);
        }
        if !s.live {
            return None;
        }
        self.asked
            .get(s.key.as_str())
            .copied()
            .or_else(|| s.helper.as_ref()?.pr.as_deref()?.rsplit_once('#').map(|(slug, _)| slug))
    }
}
