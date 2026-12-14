//! A project's public view. Never embed a Lane, Session, or transcript Item here. Their local
//! ids include paths and accounts, and their text can include prompts even in a one-line summary.
//! A resource id belongs to one publisher and one project. It conveys no permission by itself.

use serde::{Deserialize, Serialize};
use crate::model::{PrState, Status};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectFeed {
    pub worktrees: Vec<SharedWorktree>,
    pub todos: Vec<SharedTask>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedWorktree {
    pub id: String,
    pub repo: String,
    pub branch: Option<String>,
    pub pr: Option<SharedPull>,
    pub sessions: Vec<SharedSession>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedPull {
    pub number: u64,
    pub state: PrState,
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedSession {
    pub id: String,
    pub title: Option<String>,
    pub status: Status,
    pub at: i64,
    pub conversation: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedTask {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedTurn {
    pub id: String,
    pub agent: bool,
    pub text: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedPage {
    pub turns: Vec<SharedTurn>,
    pub before: Option<u64>,
}

impl ProjectFeed {
    pub fn session(&self, id: &str) -> Option<&SharedSession> {
        self.worktrees.iter().flat_map(|w| &w.sessions).find(|s| s.id == id)
    }
}
