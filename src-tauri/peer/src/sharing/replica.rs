//! Offline project exchange. Version-one rooms never opt into retention implicitly.
//! Presence and private messages are never in a signed public stream.
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::replication::Stamp;
use super::{ProjectFeed, ProjectMember, TeamMessage, TeamPresence};

/// Both keys consent independently. Each declaration is signed for this project and
/// this admission. Nothing here grants access to a project, transcript or machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub admission: String,
    pub request: Option<IdentityRequest>,
    pub decisions: BTreeMap<String, LinkDecision>,
    pub proof: Stamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LinkDecision {
    Link(String),
    Dismiss(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IdentityRequest {
    pub owner: String,
    pub admission: String,
    pub challenge: String,
}

/// The host assigns admission ids for hosted teams. Offline teams already have one
/// in each grant, so only declarations need to travel in their exchange.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Directory {
    pub admissions: BTreeMap<String, String>,
    pub profiles: BTreeMap<String, Identity>,
}

/// The permanent verifier delegates to a replaceable identity signer, which
/// binds one project computer to an admission. Both signatures are room-scoped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersonClaim {
    pub authority: Stamp,
    pub signer: Stamp,
    pub admission: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub device: String,
    pub name: String,
    pub claim: PersonClaim,
}

/// The creator witnesses enrollment. Keys are hashes of room, device and
/// grant. Old entries resolve assignments but never authorize access.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct People {
    pub entries: BTreeMap<String, Binding>,
    pub proof: Stamp,
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helpers: Option<Stamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emblems: Option<Stamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prs: Option<Stamp>,
    pub feed: ProjectFeed,
    pub proof: Stamp,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<i64>,
    pub policy: i64,
    pub logs: BTreeMap<String, (usize, String)>,
    pub activity: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identities: Option<BTreeMap<String, i64>>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Batch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<Box<People>>,
    pub policy: Option<Policy>,
    pub posts: Vec<Record>,
    pub activity: Vec<Activity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Identity>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Exchange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<Box<PersonClaim>>,
    pub have: Heads,
    pub batch: Batch,
    pub presence: TeamPresence,
}
