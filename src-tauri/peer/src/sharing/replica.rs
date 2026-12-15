//! Offline project exchange. Version-one rooms never opt into retention implicitly.
//! Presence and private messages are never in a signed public stream.
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::replication::Stamp;
use super::{ProjectFeed, ProjectMember, TeamMessage, TeamPresence};

/// An admission has a fresh stream. Removal or a role change closes the old stream
/// at the prefix the administrator accepts. A re-invite cannot revive a revoked key's queue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub member: ProjectMember,
    pub stream: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    pub grants: Vec<Grant>,
    pub channels: Vec<String>,
    /// Cumulative count and chain hash at each fetchable page boundary, including
    /// the final partial page. A client never installs an unproven partial page.
    pub closed: BTreeMap<String, Vec<(usize, String)>>,
    pub proof: Stamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub message: TeamMessage,
    pub stream: String,
    pub previous: String,
    pub proof: Stamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub feed: ProjectFeed,
    pub proof: Stamp,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heads {
    pub policy: i64,
    pub logs: BTreeMap<String, (usize, String)>,
    pub activity: BTreeMap<String, i64>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Batch {
    pub policy: Option<Policy>,
    pub posts: Vec<Record>,
    pub activity: Vec<Activity>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Exchange {
    pub have: Heads,
    pub batch: Batch,
    pub presence: TeamPresence,
}
