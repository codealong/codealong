//! How a connection opens (codealong-peer's proto.rs): each side's hello, then each side's proof that
//! it holds the key it says it does. Over TCP the proofs name the connection's two ends
//! (`peerproto::proof_ends`); iroh has proved both keys before it hands a connection over, and the
//! proofs there are the ones every build signs.
//!
//! A linked device whose proof named the ends once has that kept with its link (`Linked::names_ends`),
//! and is held to it from then on, until it's unlinked. Put back on a build from before that, it's
//! still reached through iroh.

use std::io::BufRead;

use codealong_peer::wire::Ends;

use super::*;

/// The device on the other side, its key proved.
pub(super) struct Met {
    pub(super) key: PublicKey,
    pub(super) name: String,
    pub(super) app: String,
    pub(super) kind: Option<String>,
    pub(super) knows: Vec<String>,
    /// Its proofs name the connection's ends wherever there are any to name.
    pub(super) names_ends: bool,
}

impl Inner {
    /// Says hello, reads the other side's, and has each prove its key to the other. `expect` is the
    /// key iroh proved, or none for a connection on the tailnet, which has `ends`.
    pub(super) fn meet(&self, me: &Me, reader: &mut impl BufRead, tx: &Out, via: Via, ends: Option<Ends>, expect: Option<PublicKey>) -> Result<Met, String> {
        let my_nonce = peerproto::hello_nonce();
        let my_name = self.my_name(&self.lock());
        let _ = tx.send(Msg::Hello { v: VERSION, key: me.hex.clone(), name: my_name, app: APP.into(), nonce: my_nonce.clone(), kind: Some(peerproto::MAC.into()), knows: peerproto::KNOWS.map(String::from).to_vec() });
        let Ok(Some(Msg::Hello { v, key, name, app, nonce, kind, knows })) = peerproto::read_msg(reader) else { return Err("no hello".into()) };
        if v != VERSION {
            return Err(format!("{name} speaks version {v} of Codealong's protocol; update Codealong on both devices."));
        }
        let key = peerproto::parse_key(&key).map_err(|e| e.to_string())?;
        if key == me.key || expect.is_some_and(|e| e != key) {
            return Err("not the device expected".into());
        }
        if ends.is_none() && expect.is_none() {
            return Err("nothing says which connection this is".into());
        }
        let hex = peerproto::key_hex(&key);
        let does = self.lock().linked.iter().any(|l| l.key == hex && l.names_ends);
        let proved = (|| -> Result<()> {
            let ends = peerproto::proof_ends(ends, &nonce, does)?;
            let _ = tx.send(Msg::Proof { sig: peerproto::prove(&me.secret, &nonce, &key, ends)? });
            let Ok(Some(Msg::Proof { sig })) = peerproto::read_msg(reader) else { anyhow::bail!("It closed the connection without proving its key.") };
            peerproto::check_proof(&key, &sig, &my_nonce, &me.key, ends)
        })();
        if let Err(e) = proved {
            let why = e.to_string();
            self.unproved(&hex, via, &why);
            return Err(why);
        }
        Ok(Met { key, name, app, kind, knows, names_ends: peerproto::names_ends(&nonce) })
    }

    /// Writes down that a connection whose hello gave a linked device's key wasn't taken, and why:
    /// once until that device connects, since the tailnet is tried again every `TAILNET_EVERY`.
    fn unproved(&self, hex: &str, via: Via, why: &str) {
        let mut st = self.lock();
        let Some(name) = st.linked.iter().find(|l| l.key == hex).map(|l| l.name.clone()) else { return };
        if st.unproved.insert(hex.to_string()) {
            log_device(&format!("{} {name} ({}) connection {} not taken: {why}\n", crate::perf::stamp(), short_of(hex), via_words(via)));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::net::TcpListener;

    use data_encoding::HEXLOWER;

    use super::*;
    use crate::peers::tests::{device, device_where, join, key_of, link, until, Device};

    /// A loopback connection: the end that dialed, and the one that answered. Everything here has
    /// one address, as two programs on one Mac do on its tailnet, and ports of its own.
    pub(in crate::peers) fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let dialer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (accepted, _) = l.accept().unwrap();
        (dialer, accepted)
    }

    /// Hands a device one end of a connection, as the tailnet does: no key is expected on it.
    pub(in crate::peers) fn give(d: &Device, end: TcpStream, dialed: bool) {
        d.peers.attach(Wire::tcp(end).unwrap(), Via::Test, dialed, None, Some("sam@example.com".into()), None);
    }

    /// Hands a device one end of a connection that proved `key` itself, as iroh does.
    fn give_proved(d: &Device, end: TcpStream, key: Option<PublicKey>) {
        d.peers.attach(Wire { ends: None, ..Wire::tcp(end).unwrap() }, Via::Iroh, false, key, None, None);
    }

    fn connected(d: &Device, key: &str) -> bool {
        d.peers.0.lock().conns.contains_key(key)
    }

    /// Ends what connections two devices have to each other.
    fn part(a: &Device, b: &Device) {
        for d in [a, b] {
            d.peers.0.lock().conns.values().for_each(|c| c.close.close("the test parts them"));
        }
        until("both to have parted", || [a, b].iter().all(|d| d.peers.0.lock().conns.is_empty()));
    }

    /// What a build from before proofs named the ends signs, written out here and not asked of
    /// proto.rs, so that what this build takes from one and gives it can't drift.
    fn older_signs(nonce: &str, signer: &PublicKey, verifier: &PublicKey) -> Vec<u8> {
        [&b"codealong-peer-proof-v1"[..], &HEXLOWER.decode(nonce.as_bytes()).unwrap(), signer.as_bytes(), verifier.as_bytes()].concat()
    }

    /// A Mac on such a build saying hello over a connection with `expect` at the other end: whether
    /// each proved its key to the other as that build has it, with the connection, kept open.
    fn older_meets(secret: &SecretKey, stream: TcpStream, expect: &str) -> std::result::Result<BufReader<TcpStream>, String> {
        meets_by_hand(secret, stream, expect, &[peerproto::LINK_DIGITS])
    }

    /// The same, from a Mac that knows all this build does but `without`.
    pub(in crate::peers) fn meets_by_hand(secret: &SecretKey, stream: TcpStream, expect: &str, without: &[&str]) -> std::result::Result<BufReader<TcpStream>, String> {
        let (mut w, mut r) = (stream.try_clone().unwrap(), BufReader::new(stream));
        let nonce = peerproto::nonce();
        let hello = Msg::Hello { v: VERSION, key: peerproto::key_hex(&secret.public()), name: "Attic".into(), app: "0.69.0".into(), nonce: nonce.clone(), kind: Some(peerproto::MAC.into()), knows: peerproto::KNOWS.iter().filter(|k| !without.contains(k)).map(|k| k.to_string()).collect() };
        w.write_all(hello.line().as_bytes()).unwrap();
        let Ok(Some(Msg::Hello { key, nonce: theirs, .. })) = peerproto::read_msg(&mut r) else { return Err("no hello".into()) };
        assert_eq!(key, expect);
        let key = peerproto::parse_key(&key).unwrap();
        let sig = secret.sign(&older_signs(&theirs, &secret.public(), &key));
        w.write_all(Msg::Proof { sig: HEXLOWER.encode(&sig.to_bytes()) }.line().as_bytes()).unwrap();
        let Ok(Some(Msg::Proof { sig })) = peerproto::read_msg(&mut r) else { return Err("no proof".into()) };
        let sig: [u8; 64] = HEXLOWER.decode(sig.as_bytes()).unwrap().try_into().unwrap();
        key.verify(&older_signs(&nonce, &key, &secret.public()), &iroh::Signature::from_bytes(&sig)).map_err(|e| e.to_string())?;
        Ok(r)
    }

    /// What a go-between makes of a message on its way through.
    type Change = fn(Msg) -> Msg;

    /// The same hello as an older build would say it, with a nonce of an older build's.
    fn as_older(m: Msg) -> Msg {
        match m {
            Msg::Hello { v, key, name, kind, .. } => Msg::Hello { v, key, name, app: "0.69.0".into(), nonce: peerproto::nonce(), kind, knows: vec![] },
            m => m,
        }
    }

    /// The same, with the nonce as it came.
    fn as_older_same_nonce(m: Msg) -> Msg {
        match m {
            Msg::Hello { v, key, name, kind, nonce, .. } => Msg::Hello { v, key, name, app: "0.69.0".into(), nonce, kind, knows: vec![] },
            m => m,
        }
    }

    /// Hands each of two connections what the other says, changed by `change`, until both have
    /// closed: how many proofs went through, or none when what follows the proofs came too, as it
    /// does once one of them has taken the other's.
    fn pass(a: TcpStream, b: TcpStream, change: Change) -> Option<usize> {
        let one_way = |from: TcpStream, mut to: TcpStream| {
            std::thread::spawn(move || {
                let mut r = BufReader::new(from);
                let mut proofs = Some(0);
                while let Ok(Some(m)) = peerproto::read_msg(&mut r) {
                    proofs = match m {
                        Msg::Hello { .. } => proofs,
                        Msg::Proof { .. } => proofs.map(|n| n + 1),
                        _ => None,
                    };
                    if proofs.is_none() || to.write_all(change(m).line().as_bytes()).is_err() {
                        break;
                    }
                }
                for s in [r.get_ref(), &to] {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
                proofs
            })
        };
        let there = one_way(a.try_clone().unwrap(), b.try_clone().unwrap());
        let back = one_way(b, a).join().unwrap();
        Some(there.join().unwrap()? + back?)
    }

    /// Passes messages between two devices over a connection to each, whoever dialed: neither takes
    /// the connection for the other's. `held` says each has been shown that the other's proofs name
    /// the ends, and then an older build's hello gets no proof at all.
    fn assert_never_met_through(a: &Device, b: &Device, held: bool, what: &str) {
        for (how, change) in [("as it came", (|m| m) as Change), ("as older", as_older), ("as older, nonce kept", as_older_same_nonce)] {
            for (a_dials, b_dials) in [(false, false), (true, false), (false, true), (true, true)] {
                let ends = |dials: bool| {
                    let (dialer, accepted) = pair();
                    if dials { (dialer, accepted) } else { (accepted, dialer) }
                };
                let ((at_a, a_side), (at_b, b_side)) = (ends(a_dials), ends(b_dials));
                give(a, at_a, a_dials);
                give(b, at_b, b_dials);
                let proofs = pass(a_side, b_side, change);
                let said = format!("{what}, {how}, dialing {a_dials} {b_dials}");
                assert!(!connected(a, &key_of(b)) && !connected(b, &key_of(a)), "{said}");
                let proofs = proofs.unwrap_or_else(|| panic!("{said}: one took the other's proof"));
                assert_eq!(proofs == 0, held && how == "as older", "{said}: {proofs} proofs");
            }
        }
    }

    #[test]
    fn two_macs_meet_only_on_a_connection_they_share() {
        let (a, b) = (device("Book", vec![]), device("Mini", vec![]));
        assert_never_met_through(&a, &b, false, "never met");
        // The two of them, on one they share, meet and link whoever dials; each has what the other's
        // proofs name.
        join(&a, &b);
        link(&a, &b);
        for d in [&a, &b] {
            assert!(load_linked(&d.dir)[0].names_ends);
        }
        part(&a, &b);
        assert_never_met_through(&a, &b, true, "linked");
        join(&b, &a);
        until("them to meet again", || connected(&a, &key_of(&b)) && connected(&b, &key_of(&a)));
        // Linked before either build named the ends, they're held to it from their first meeting too,
        // which devices.json then has.
        part(&a, &b);
        for d in [&a, &b] {
            d.peers.0.change_linked(&mut d.peers.0.lock(), |linked| linked[0].names_ends = false).unwrap();
            assert!(!load_linked(&d.dir)[0].names_ends);
        }
        assert_never_met_through(&a, &b, false, "linked on older builds");
        join(&a, &b);
        until("both to keep what the other's proofs name", || [&a, &b].iter().all(|d| load_linked(&d.dir)[0].names_ends));
        part(&a, &b);
        assert_never_met_through(&a, &b, true, "linked on older builds, and met since");
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_mac_on_an_older_build_connects_whoever_dials() {
        let a = device("Book", vec![]);
        let older = SecretKey::generate();
        let hex = peerproto::key_hex(&older.public());
        let meets = |dialed: bool| {
            let (dialer, accepted) = pair();
            let (ours, theirs) = if dialed { (dialer, accepted) } else { (accepted, dialer) };
            give(&a, ours, dialed);
            let open = older_meets(&older, theirs, &key_of(&a)).unwrap();
            until("the older Mac to connect", || connected(&a, &hex));
            open.get_ref().shutdown(std::net::Shutdown::Both).unwrap();
            until("it to go", || !connected(&a, &hex));
        };
        meets(true);
        meets(false);
        // Linked, it still does, and nothing says its proofs name the ends.
        a.peers.0.add_linked(&mut a.peers.0.lock(), &hex, "Attic", Via::Test).unwrap();
        meets(true);
        meets(false);
        assert!(!load_linked(&a.dir)[0].names_ends);
        assert!(!std::fs::read_to_string(linked_path(&a.dir)).unwrap().contains("namesEnds"));
        let _ = std::fs::remove_dir_all(&a.dir);
    }

    /// Once a linked Mac's proofs have named the ends, the older kind is neither taken from it nor
    /// given to it, in this run or after the next start, until it's unlinked. What iroh carries has
    /// its key proved already, and is taken as before.
    #[test]
    fn a_linked_mac_whose_proofs_named_the_ends_is_held_to_it() {
        let secret = SecretKey::generate();
        let hex = peerproto::key_hex(&secret.public());
        let listed = serde_json::json!({ "linked": [{ "key": hex, "name": "Attic", "linkedAt": 1, "namesEnds": true }] });
        // As the next start finds it in devices.json.
        let a = device_where("Book", vec![], |dir| std::fs::write(linked_path(dir), listed.to_string()).unwrap());
        let over_tcp = || {
            let (dialer, accepted) = pair();
            give(&a, accepted, false);
            older_meets(&secret, dialer, &key_of(&a))
        };
        for _ in 0..2 {
            let why = over_tcp().map(|_| ()).unwrap_err();
            assert!(["no hello", "no proof"].contains(&why.as_str()), "it's given no proof: {why}");
            assert!(!connected(&a, &hex));
            assert!(a.peers.0.lock().unproved.contains(&hex), "devices.log says why");
        }
        // Through iroh it connects, and that loosens nothing on the tailnet.
        let (dialer, accepted) = pair();
        give_proved(&a, accepted, Some(secret.public()));
        let open = older_meets(&secret, dialer, &key_of(&a)).unwrap();
        until("it to connect through iroh", || connected(&a, &hex));
        assert!(a.peers.0.lock().unproved.is_empty());
        drop(open);
        until("it to go", || !connected(&a, &hex));
        assert!(load_linked(&a.dir)[0].names_ends);
        assert!(over_tcp().is_err());
        // Unlinked, it's a device like any other, and can link again.
        a.peers.unlink(&hex).unwrap();
        let _open = over_tcp().unwrap();
        until("it to connect", || connected(&a, &hex));
        let _ = std::fs::remove_dir_all(&a.dir);
    }

    #[test]
    fn a_connection_with_no_ends_to_name_needs_its_key_proved() {
        let a = device("Book", vec![]);
        let secret = SecretKey::generate();
        for (key, met) in [(Some(secret.public()), true), (Some(SecretKey::generate().public()), false), (None, false)] {
            let (dialer, accepted) = pair();
            give_proved(&a, accepted, key);
            assert_eq!(older_meets(&secret, dialer, &key_of(&a)).is_ok(), met);
        }
        let _ = std::fs::remove_dir_all(&a.dir);
    }
}
