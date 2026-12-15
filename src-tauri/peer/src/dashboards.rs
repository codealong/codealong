//! A dashboard publication contains a signed inventory and only the changed pages.
//! The engine retains the page format. The peer layer authenticates the exact bytes.
use std::collections::BTreeMap;
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use crate::replication::{digest, Stamp};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Inventory {
    pub proof: Stamp,
    pub pages: BTreeMap<String, String>,
    readers: Vec<String>,
}

impl Inventory {
    fn hash(pages: &BTreeMap<String, String>, readers: &[String]) -> String {
        digest(&serde_json::to_vec(&(pages, readers)).unwrap())
    }

    pub fn sign(key: &SecretKey, at: i64, pages: BTreeMap<String, String>, readers: &[String]) -> Self {
        let readers = readers.iter().map(|s| digest(s.as_bytes())).collect::<Vec<_>>();
        let proof = Stamp::sign(key, "dashboards/1", at, Self::hash(&pages, &readers));
        Self { proof, pages, readers }
    }

    pub fn allows(&self, reader: &str) -> bool {
        self.readers.contains(&digest(reader.as_bytes()))
    }

    pub fn valid(&self) -> bool {
        self.pages.len() <= 256 && self.readers.len() <= 64 &&
            self.proof.hash == Self::hash(&self.pages, &self.readers) && self.proof.verify("dashboards/1").is_ok()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Update {
    Subscribe(bool),
    Offer(Inventory),
    Fetch { origin: String, hash: String, ids: Vec<String> },
    Pages { inventory: Inventory, data: BTreeMap<String, String> },
}
