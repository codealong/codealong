//! Where a new terminal belongs among the worktrees the board lists: beside which folders, and in
//! which project. Launching reads it (`launch::Placement`), and the engine's board rules
//! re-export it where they were.

use std::path::Path;

use crate::core::{Lane, Origin, ELSEWHERE};

/// Where a new terminal belongs (`terminal_neighbours`), for `[apps] new_terminal = "project"`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Neighbours {
    /// The folders it belongs beside, nearest first: its worktree, the other worktrees of its
    /// repo, then the rest of its project. A tab goes in a window already showing the nearest
    /// of them. A folder elsewhere (a project of its own that isn't one, or an app's chats) has
    /// only itself for company.
    pub folders: Vec<Vec<String>>,
    /// The project its worktree is listed in (Elsewhere for one in none of yours), for a
    /// terminal that keeps each project's tabs together on their own (Rex, in a session named
    /// for it). None for a folder in no worktree.
    pub project: Option<String>,
}

/// A new terminal with nothing to go beside: a window of its own, or the front one.
pub static ALONE: Neighbours = Neighbours { folders: Vec::new(), project: None };

/// Where a new terminal at `path` belongs: beside which folders, and in which project.
pub fn terminal_neighbours(lanes: &[Lane], path: &Path) -> Neighbours {
    let Some(home) = home_lane(lanes, path) else {
        return Neighbours { folders: vec![vec![path.to_string_lossy().into_owned()]], project: None };
    };
    let mut near = Neighbours { folders: vec![vec![home.path.clone()]], project: Some(home.project.clone()) };
    if home.origin == Origin::Other || home.project == ELSEWHERE {
        return near;
    }
    let others = |same: &dyn Fn(&Lane) -> bool| -> Vec<String> {
        lanes.iter().filter(|l| l.path != home.path && l.origin != Origin::Other && same(l)).map(|l| l.path.clone()).collect()
    };
    let repo = others(&|l| l.project == home.project && l.repo == home.repo);
    let project = others(&|l| l.project == home.project && l.repo != home.repo);
    near.folders.extend([repo, project].into_iter().filter(|g| !g.is_empty()));
    near
}

/// The worktree a folder is in: the deepest lane holding it.
pub fn home_lane<'a>(lanes: &'a [Lane], path: &Path) -> Option<&'a Lane> {
    lanes.iter().filter(|l| path.starts_with(&l.path)).max_by_key(|l| l.path.len())
}
