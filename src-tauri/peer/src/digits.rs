//! The six digits two devices show while one asks to link with the other on a tailnet, so you can
//! see that the one asking is the one in front of you. They come of both device keys and of a nonce
//! each side makes for that ask, and each side has fixed its nonce before it sees the other's:
//!
//! 1. The one asking sends the digest of its nonce with its ask (`Msg::LinkAsk`, `commit`).
//! 2. The one asked sends the digest of its own (`LinkStep::Commit`).
//! 3. The one asking sends its nonce (`LinkStep::Asking`).
//! 4. The one asked checks it against the digest, shows the ask with its digits, and sends its own
//!    nonce (`LinkStep::Asked`), which the one asking checks the same way before it shows them.
//!
//! The one asked sends its nonce last, so no ask's digits are known over there before it shows
//! here, and how many show in a while is the engine's to limit (peers/digits.rs). Both builds have to
//! know the steps (`proto::LINK_DIGITS`): there's no other way to come by the digits.

use anyhow::{bail, Result};
use data_encoding::HEXLOWER;
use iroh::PublicKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A step after the ask itself, each with its digest or nonce as hex.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum LinkStep {
    Commit(String),
    Asking(String),
    Asked(String),
}

/// One side of settling an ask's digits.
pub struct Digits {
    mine: PublicKey,
    theirs: PublicKey,
    nonce: String,
    /// The digest the other side sent, kept as it first came.
    held: Option<String>,
}

impl Digits {
    pub fn new(mine: PublicKey, theirs: PublicKey) -> Digits {
        Digits { mine, theirs, nonce: crate::proto::nonce(), held: None }
    }

    /// The digest of this side's nonce, to send first.
    pub fn commit(&self) -> String {
        digest(&self.mine, &self.theirs, &self.nonce)
    }

    /// Keeps the other side's digest, and gives this side's nonce, which may go out from then on.
    /// None for a second one: what the other side fixed stays fixed.
    pub fn hold(&mut self, commit: String) -> Option<&str> {
        if self.held.is_some() {
            return None;
        }
        self.held = Some(commit);
        Some(&self.nonce)
    }

    /// The digits, from the other side's nonce, when it's the one its digest was of, and this
    /// side's nonce, for the one asked to send.
    pub fn settle(self, nonce: &str) -> Result<(String, String)> {
        if self.held.as_deref() != Some(&digest(&self.theirs, &self.mine, nonce)) {
            bail!("The other device's part of the digits isn't the one it began with.");
        }
        let (mine, theirs) = ((self.mine.as_bytes(), self.nonce.as_str()), (self.theirs.as_bytes(), nonce));
        let (lo, hi) = if mine.0 <= theirs.0 { (mine, theirs) } else { (theirs, mine) };
        let d = Sha256::new().chain_update(b"codealong-link-digits-v1").chain_update(lo.0).chain_update(hi.0).chain_update(lo.1).chain_update(hi.1).finalize();
        let n = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
        Ok((format!("{:03} {:03}", n / 1000, n % 1000), self.nonce))
    }
}

/// What a side sends of its nonce before the nonce itself: whose it is and for whom too, so it's no
/// use to anyone else.
fn digest(of: &PublicKey, to: &PublicKey, nonce: &str) -> String {
    let d = Sha256::new().chain_update(b"codealong-link-commit-v1").chain_update(of.as_bytes()).chain_update(to.as_bytes()).chain_update(nonce).finalize();
    HEXLOWER.encode(&d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    fn keys() -> (PublicKey, PublicKey) {
        (SecretKey::generate().public(), SecretKey::generate().public())
    }

    /// The steps between two devices, as they'd go over a connection: the digits each shows.
    fn settled(a: PublicKey, b: PublicKey) -> (String, String) {
        let (mut asking, mut asked) = (Digits::new(a, b), Digits::new(b, a));
        asked.hold(asking.commit()).unwrap();
        let a_nonce = asking.hold(asked.commit()).unwrap().to_string();
        let (there, b_nonce) = asked.settle(&a_nonce).unwrap();
        (asking.settle(&b_nonce).unwrap().0, there)
    }

    #[test]
    fn both_devices_come_to_the_same_digits_and_others_each_time() {
        let (a, b) = keys();
        let mut seen = std::collections::HashSet::new();
        for i in 0..20 {
            let (here, there) = if i % 2 == 0 { settled(a, b) } else { settled(b, a) };
            assert_eq!(here, there);
            assert_eq!(here.len(), 7);
            assert!(here.chars().enumerate().all(|(i, c)| if i == 3 { c == ' ' } else { c.is_ascii_digit() }), "{here}");
            seen.insert(here);
        }
        // The same two keys, asked again, show others: two of twenty alike is one in five thousand,
        // and three pairs of them never.
        assert!(seen.len() >= 18, "{seen:?}");
    }

    #[test]
    fn a_side_is_held_to_the_nonce_it_began_with() {
        let (a, b) = keys();
        let other = || crate::proto::nonce();
        // Another nonce than the digest was of.
        let (asking, mut asked) = (Digits::new(a, b), Digits::new(b, a));
        asked.hold(asking.commit()).unwrap();
        assert!(asked.settle(&other()).is_err());
        // A second digest changes nothing, and gets no nonce.
        let (mut asking, asked) = (Digits::new(a, b), Digits::new(b, a));
        assert!(asking.hold(asked.commit()).is_some());
        let later = Digits::new(b, a);
        assert!(asking.hold(later.commit()).is_none());
        assert!(asking.settle(&later.nonce).is_err());
        // No digest at all.
        assert!(Digits::new(a, b).settle(&other()).is_err());
        // This side's own digest and nonce, sent back to it.
        let mut asking = Digits::new(a, b);
        let back = asking.commit();
        let nonce = asking.hold(back).unwrap().to_string();
        assert!(asking.settle(&nonce).is_err());
        // One made for another device.
        let (c, _) = keys();
        let (elsewhere, mut asked) = (Digits::new(a, c), Digits::new(b, a));
        asked.hold(elsewhere.commit()).unwrap();
        assert!(asked.settle(&elsewhere.nonce).is_err());
    }
}
