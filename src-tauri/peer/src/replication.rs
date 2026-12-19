//! Portable proof of who published a particular revision. A carrier is authenticated by
//! the connection, the author by this signature. Callers supply the expected scope and
//! audience from local policy. No record confers the right to send a command.
use anyhow::{ensure, Result};
use data_encoding::HEXLOWER;
use iroh::{SecretKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{feed::Replica, model::Lane, proto};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stamp {
    pub author: String,
    pub revision: i64,
    pub hash: String,
    signature: String,
}

pub fn digest(bytes: &[u8]) -> String {
    HEXLOWER.encode(&Sha256::digest(bytes))
}

impl Stamp {
    fn signing_bytes(&self, scope: &str) -> Vec<u8> {
        serde_json::to_vec(&("codealong/replication/1", scope, &self.author, self.revision, &self.hash)).unwrap()
    }

    pub fn sign(key: &SecretKey, scope: &str, revision: i64, hash: String) -> Self {
        let mut s = Self { author: proto::key_hex(&key.public()), revision, hash, signature: String::new() };
        s.signature = HEXLOWER.encode(&key.sign(&s.signing_bytes(scope)).to_bytes());
        s
    }

    pub fn verify(&self, scope: &str) -> Result<()> {
        ensure!(self.signature.len() == 128 && self.hash.len() == 64, "Invalid publication.");
        let raw: [u8; 64] = HEXLOWER.decode(self.signature.as_bytes())?.try_into().unwrap();
        let author = proto::parse_key(&self.author)?;
        ensure!(proto::key_hex(&author) == self.author, "Invalid author.");
        author.verify(&self.signing_bytes(scope), &Signature::from_bytes(&raw))?;
        Ok(())
    }
}

/// Only a contemporary desktop projection qualifies. The authenticated carrier and
/// destination must both be explicitly named by the source. A watcher never participates.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub stamp: Stamp,
    readers: Vec<String>,
}

impl Checkpoint {
    fn scope(readers: &[String]) -> String {
        format!("desktop/{}/{}", crate::feed::READS, digest(&serde_json::to_vec(readers).unwrap()))
    }

    pub fn sign(key: &SecretKey, readers: Vec<String>, at: i64, hash: String) -> Self {
        // A carrier doesn't need the public keys of unlinked machines.
        let readers = readers.iter().map(|k| digest(k.as_bytes())).collect::<Vec<_>>();
        Self { stamp: Stamp::sign(key, &Self::scope(&readers), at, hash), readers }
    }

    pub fn same_readers<'a>(&self, keys: impl Iterator<Item = &'a str>) -> bool {
        keys.map(|k| digest(k.as_bytes())).eq(self.readers.iter().cloned())
    }

    pub fn includes(&self, key: &str) -> bool {
        self.readers.contains(&digest(key.as_bytes()))
    }

    pub fn permits(&self, carrier: &str, reader: &str) -> bool {
        self.readers.len() <= 64 && self.includes(carrier) && self.includes(reader)
            && self.stamp.verify(&Self::scope(&self.readers)).is_ok()
    }
}

/// The feed preserves lane order across deltas, which can differ from a fresh snapshot.
/// Hash the same projection at either end. This deliberately excludes executable state.
pub fn board_hash(lanes: &[Lane], prs: &[crate::pr::PrCard], usage: &[crate::model::Usage]) -> String {
    let mut ordered: Vec<_> = lanes.iter().collect();
    ordered.sort_by_key(|l| &l.id);
    digest(&serde_json::to_vec(&(ordered, prs, usage)).expect("serializable board"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Exchange {
    /// Desktop to desktop only. Requires TEAM_LINK as well as REPLICA.
    TeamLink(Box<crate::sharing::ComputerLink>),
    /// Follows a direct incremental feed. No duplicate board on the live path.
    Seal(Checkpoint),
    Offer { author: String, at: i64 },
    Fetch { author: String, at: i64 },
    Board { proof: Checkpoint, lanes: Vec<Lane>, prs: Vec<crate::pr::PrCard>, usage: Vec<crate::model::Usage> },
}

impl Exchange {
    pub fn board(proof: Checkpoint, r: &Replica) -> Self {
        Self::Board { proof, lanes: r.lanes.clone(), prs: r.prs.clone(), usage: r.usage.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_binds_the_scope_author_revision_and_content() {
        let k = SecretKey::generate();
        let s = Stamp::sign(&k, "team/a", 1, digest(b"hi"));
        s.verify("team/a").unwrap();
        assert!(s.verify("team/b").is_err());
        let mut t = s.clone();
        t.author = proto::nonce();
        assert!(t.verify("team/a").is_err());
        t = s.clone();
        t.hash = digest(b"changed");
        assert!(t.verify("team/a").is_err());
        t = s.clone();
        t.revision += 1;
        assert!(t.verify("team/a").is_err());
        let mut p = Checkpoint::sign(&k, vec!["b".into(), "c".into()], 1, digest(b"ok"));
        assert!(p.permits("b", "c"));
        assert!(!p.permits("b", "d"));
        p.readers.push(digest(b"d"));
        assert!(!p.permits("b", "d"));
    }

    #[test]
    fn a_relayed_board_hashes_as_its_source_signed_it() {
        // A reader checks a relayed board against the hash its source signed, once the board has
        // come through JSON. Without serde_json's `float_roundtrip` (Cargo.toml) a decimal can read
        // back as another number, 11 × 1.1 = 12.100000000000001 as 12.1, and the copy hashes as
        // another board. This can't fail in CI by itself: CI tests the whole workspace, where
        // codealong-unify asks for the feature whatever this crate does. The test after it holds
        // the feature where it matters, in this crate built by itself, as the phone builds it.
        let percent = 11.0_f64 * 1.1;
        let usage: Vec<crate::model::Usage> = serde_json::from_value(serde_json::json!([{
            "account": "work", "harness": "claude", "needsSignIn": false, "loading": false,
            "meters": [{ "key": "week", "label": "Week", "window": "7d", "percent": percent, "severity": "normal" }],
        }]))
        .expect("a usage reading");
        let signed = board_hash(&[], &[], &usage);
        let proof = Checkpoint::sign(&SecretKey::generate(), vec![], 1, signed.clone());
        let sent = serde_json::to_string(&Exchange::Board { proof, lanes: vec![], prs: vec![], usage }).expect("a board writes");
        assert!(sent.contains("12.100000000000001"), "{sent}");
        let Exchange::Board { lanes, prs, usage, .. } = serde_json::from_str(&sent).expect("a relayed board reads") else { panic!("not a board: {sent}") };
        assert_eq!(board_hash(&lanes, &prs, &usage), signed);
    }

    #[test]
    fn this_crate_built_by_itself_gets_serde_json_s_float_roundtrip() {
        // What cargo turns on of serde_json for this crate alone and what it ships (no dev
        // dependencies), for the phone, which builds it so. Asked at run time, of the checkout the
        // test runs in: `cargo tree` builds nothing, and answers for a target that isn't installed.
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs a test with CARGO_MANIFEST_DIR set");
        let args = ["tree", "--locked", "--package", "codealong-peer", "--target", "aarch64-apple-ios", "--edges", "normal,features", "--invert", "serde_json", "--prefix", "none"];
        let out = std::process::Command::new(env!("CARGO")).current_dir(dir).args(args).output().expect("run cargo tree");
        assert!(out.status.success(), "cargo tree failed: {}", String::from_utf8_lossy(&out.stderr));
        let listing = String::from_utf8_lossy(&out.stdout);
        assert!(
            listing.lines().any(|line| line.starts_with("serde_json feature \"float_roundtrip\"")),
            "codealong-peer built by itself gets serde_json without float_roundtrip, so a relayed board's decimals can read back as other numbers (a_relayed_board_hashes_as_its_source_signed_it):\n{listing}"
        );
    }
}
