//! The devices this one is linked with, and how one gets on that list and off it: asking a device
//! of yours on your tailnet and answering its ask, link codes, unlinking, and what you say of a
//! linked one (its color). The list is `devices.json`, and it's what's trusted: a change is taken
//! here only once the file has it (`change_linked`), so what this device trusts now is what its
//! next launch trusts.
//!
//! hello.rs has the proof of a device's key, and peers.rs the rest: how devices are found and
//! dialed, and what goes over a connection, with the asks and codes under way in its `State`.

use super::*;
use crate::irohnet::Ticket;

pub(super) const LINK_CODE_FOR_MS: i64 = 10 * 60 * 1000;

/// A device on this device's list, as `devices.json` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    /// The device key, as hex.
    pub key: String,
    pub name: String,
    pub linked_at: i64,
    #[serde(default)]
    pub via: String,
    /// The color you gave it; none takes the one its key picks (`color_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// What kind of device it is, as its hello said (`peerproto::MAC`, `PHONE`, `TABLET`); none for
    /// devices from before kinds, which are Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its address on your tailnet, as it last connected over it. It's the same machine's while
    /// it's connected through iroh, which carries Codealong's messages alone, so its screen
    /// (`DeviceScreen`) still opens from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailnet: Option<IpAddr>,
    /// Where a phone takes this machine's notifications (phones.rs); none when it takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<codealong_peer::api::params::NotifyMe>,
    /// Its proofs name the connection's ends (hello.rs), as it has shown once: on the tailnet, only
    /// one that does is taken from it, or given to it. Retires with the older kind (proto.rs
    /// `proof_ends`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names_ends: bool,
}

impl Linked {
    /// It only watches (a phone or a tablet): it dials the devices it's linked with itself, and
    /// has no board to show or search.
    pub fn watches(&self) -> bool {
        peerproto::watches(self.kind.as_deref())
    }
}

pub(super) struct Ask {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) code: String,
}

impl Peers {
    /// Asks a device of yours on your tailnet to link. Returns the code both devices show.
    pub fn link(&self, key: &str) -> std::result::Result<String, String> {
        let inner = &self.0;
        let me = inner.me.get().ok_or("Turn on Devices first.")?;
        let mut st = inner.lock();
        let conn = st.conns.get(key).ok_or("That device isn't connected any more.")?;
        if conn.peer_user.is_none() || conn.peer_user != st.my_user {
            return Err("Only your own devices on your tailnet can be linked this way; use a link code.".into());
        }
        let _ = conn.tx.send(Msg::LinkAsk { secret: None });
        let code = peerproto::link_code(&me.key, &peerproto::parse_key(key).map_err(|e| e.to_string())?);
        st.asking.insert(key.to_string());
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        Ok(code)
    }

    /// Your answer to a device asking to link.
    pub fn answer_link(&self, key: &str, accept: bool) -> std::result::Result<(), String> {
        let inner = &self.0;
        let mut st = inner.lock();
        let i = st.asks.iter().position(|a| a.key == key).ok_or("That device isn't asking any more.")?;
        let ask = st.asks.remove(i);
        let Some(conn) = st.conns.get(key) else { return Err(format!("{} went away.", ask.name)) };
        let (tx, via) = (conn.tx.clone(), conn.via);
        // A link this device can't keep isn't made: the other is told no, and you why.
        let linked = if accept { inner.add_linked(&mut st, key, &ask.name, via).map_err(|e| format!("{} isn't linked: {e}", ask.name)) } else { Ok(()) };
        let accepted = accept && linked.is_ok();
        let _ = tx.send(Msg::LinkAnswer { accepted });
        if accepted {
            let _ = tx.send(Msg::Standing { linked: true });
        }
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        linked
    }

    /// Gives a linked device a color of your choosing; none goes back to the one its key picks.
    pub fn set_color(&self, key: &str, color: Option<String>) -> std::result::Result<(), String> {
        if let Some(c) = &color {
            if !COLORS.contains(&c.as_str()) {
                return Err(format!("{c} isn't one of the colors: {}.", COLORS.join(", ")));
            }
        }
        let inner = &self.0;
        let mut st = inner.lock();
        if !Inner::is_linked(&st, key) {
            return Err("That device isn't linked.".into());
        }
        inner.change_linked(&mut st, |linked| {
            if let Some(l) = linked.iter_mut().find(|l| l.key == key) {
                l.color = color;
            }
        })?;
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        Ok(())
    }

    /// Stops trusting a linked device, and tells it so when it's connected. Done only once
    /// devices.json no longer has it: trust left there would come back at the next launch, so a
    /// device that can't be taken off the list stays linked, here and there, and you hear why.
    pub fn unlink(&self, key: &str) -> std::result::Result<(), String> {
        let inner = &self.0;
        let mut st = inner.lock();
        if !st.linked.iter().any(|l| l.key == key) {
            return Err("That device isn't linked.".into());
        }
        let name = inner.name_of(&st, key);
        inner.forget(&mut st, key).map_err(|e| format!("{name} is still linked: {e}"))?;
        if let Some(conn) = st.conns.get_mut(key) {
            let _ = conn.tx.send(Msg::Unlinked);
            let _ = conn.tx.send(Msg::Standing { linked: false });
            conn.outbox.restart();
        }
        drop(st);
        inner.prune_pages();
        inner.wake.notify_all();
        Ok(())
    }

    /// A link code for a device that isn't on your tailnet; it works once, for ten minutes.
    pub fn link_code(&self) -> std::result::Result<String, String> {
        let inner = &self.0;
        let mut st = inner.lock();
        if !st.cfg.enabled || !st.cfg.iroh {
            return Err("Link codes go through iroh; turn it on in Settings › Devices first.".into());
        }
        let me = inner.me.get().ok_or("This device's key isn't ready yet.")?;
        let t = Ticket::new(me.key);
        let now = now_ms();
        st.codes.retain(|(_, until)| *until > now);
        st.codes.push((t.secret.clone(), now + LINK_CODE_FOR_MS));
        Ok(t.encode())
    }

    /// Links with the device whose link code this is: dials it through iroh and asks with the
    /// code's secret. Returns the other device's name.
    pub fn link_with_code(&self, code: &str) -> std::result::Result<String, String> {
        let inner = &self.0;
        let t = Ticket::decode(code).map_err(|e| e.to_string())?;
        let me = inner.me.get().ok_or("Turn on Devices first.")?;
        if t.key == me.key {
            return Err("That's this device's own link code; enter it on the other device.".into());
        }
        let hex = peerproto::key_hex(&t.key);
        if let Some(l) = inner.lock().linked.iter().find(|l| l.key == hex) {
            return Ok(l.name.clone());
        }
        inner.lock().link_failed.remove(&hex);
        let iroh = inner.iroh.lock().ok().and_then(|i| i.clone()).ok_or("iroh isn't running; turn it on in Settings › Devices.")?;
        let wire = iroh.connect(t.key).map_err(|e| format!("Couldn't reach that device: {e:#}"))?;
        let gen = inner.gen.load(Ordering::SeqCst);
        let i = inner.clone();
        let secret = t.secret.clone();
        std::thread::spawn(move || run(i, wire, Via::Iroh, true, Some(t.key), None, None, Some(Some(secret)), gen));
        let until = Instant::now() + Duration::from_secs(20);
        let mut asked = false;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            let mut st = inner.lock();
            if let Some(l) = st.linked.iter().find(|l| l.key == hex) {
                return Ok(l.name.clone());
            }
            if let Some(why) = st.link_failed.remove(&hex) {
                return Err(why);
            }
            asked |= st.asking.contains(&hex);
            if asked && !st.asking.contains(&hex) {
                return Err("The other device didn't take that code; make a new one there.".into());
            }
        }
        Err("The other device didn't answer in time.".into())
    }
}

impl Inner {
    pub(super) fn is_linked(st: &State, key: &str) -> bool {
        st.linked.iter().any(|l| l.key == key)
    }

    /// Changes the list of linked devices, and takes the change here only once devices.json has
    /// it: what's trusted here is then always what the next launch trusts. A change that
    /// couldn't be saved is said as well as returned, for the ones made in the background.
    pub(super) fn change_linked(&self, st: &mut State, change: impl FnOnce(&mut Vec<Linked>)) -> std::result::Result<(), String> {
        let mut linked = st.linked.clone();
        change(&mut linked);
        save_linked(&self.dir, &linked).map_err(|e| format!("{e:#}"))?;
        replication::on_links(st, linked);
        Ok(())
    }

    pub(super) fn add_linked(&self, st: &mut State, key: &str, name: &str, via: Via) -> std::result::Result<(), String> {
        st.asking.remove(key);
        st.asks.retain(|a| a.key != key);
        if !Self::is_linked(st, key) {
            let via = match via {
                Via::Tailscale => "tailscale",
                Via::Iroh => "iroh",
                Via::Test => "test",
            };
            let kind = st.conns.get(key).and_then(|c| c.kind.clone());
            let names_ends = st.conns.get(key).is_some_and(|c| c.names_ends);
            let device = Linked { key: key.to_string(), name: name.to_string(), linked_at: now_ms(), via: via.into(), color: None, kind, tailnet: st.conns.get(key).and_then(Conn::tailnet), notify: None, names_ends };
            if let Err(e) = self.change_linked(st, |linked| linked.push(device)) {
                st.view_dirty = true;
                return Err(e);
            }
        }
        let trusted = st.linked.iter().find(|l| l.key == key).is_some_and(Linked::watches);
        if let Some(c) = st.conns.get_mut(key) {
            c.outbox.set_trusted(trusted);
            c.outbox.restart();
        }
        // The new device gets a whole feed at once.
        st.boards += 1;
        st.board_at = None;
        st.view_dirty = true;
        Ok(())
    }

    /// Takes a device off the list, and forgets what it last said, once devices.json no longer
    /// has it; when that can't be saved, it stays linked.
    pub(super) fn forget(&self, st: &mut State, key: &str) -> std::result::Result<(), String> {
        self.change_linked(st, |linked| linked.retain(|l| l.key != key))?;
        st.replicas.remove(key);
        st.sides_asked.remove(key);
        st.by_window.remove(key);
        st.terminals.forget(key);
        if let Some(c) = st.conns.get_mut(key) {
            c.outbox.set_trusted(false);
        }
        st.cache_dirty = true;
        st.view_dirty = true;
        Ok(())
    }
}

/// A device asks to link (`Msg::LinkAsk`), with a link code's secret when it has one.
pub(super) fn asked(inner: &Inner, key: &str, tx: &Out, secret: Option<String>) {
    let mut st = inner.lock();
    let Some(conn) = st.conns.get(key) else { return };
    let (name, via, theirs) = (conn.name.clone(), conn.via, conn.peer_user.clone());
    let accept = if Inner::is_linked(&st, key) {
        Some(true)
    } else if let Some(secret) = secret {
        // A link code made here, used once, in time.
        let now = now_ms();
        st.codes.retain(|(_, until)| *until > now);
        let found = st.codes.iter().position(|(s, _)| *s == secret);
        if let Some(i) = found {
            st.codes.remove(i);
        }
        Some(found.is_some())
    } else if theirs.is_some() && theirs == st.my_user {
        // Your own device on your tailnet: you answer here (`answer_link`).
        let code = match (inner.me.get(), peerproto::parse_key(key)) {
            (Some(m), Ok(k)) => peerproto::link_code(&m.key, &k),
            _ => String::new(),
        };
        st.asks.retain(|a| a.key != key);
        st.asks.push(Ask { key: key.to_string(), name: name.clone(), code });
        st.view_dirty = true;
        None
    } else {
        Some(false)
    };
    if let Some(accepted) = accept {
        // A link this device can't keep is answered no (the notice says why).
        let accepted = accepted && inner.add_linked(&mut st, key, &name, via).is_ok();
        let _ = tx.send(Msg::LinkAnswer { accepted });
        if accepted {
            let _ = tx.send(Msg::Standing { linked: true });
        }
    }
}

/// The answer of a device this one asked to link (`Msg::LinkAnswer`).
pub(super) fn answered(inner: &Inner, key: &str, tx: &Out, accepted: bool) {
    let mut st = inner.lock();
    if st.asking.remove(key) {
        if accepted {
            let (name, via) = st.conns.get(key).map(|c| (c.name.clone(), c.via)).unwrap_or(("device".into(), Via::Test));
            match inner.add_linked(&mut st, key, &name, via) {
                Ok(()) => {
                    let _ = tx.send(Msg::Standing { linked: true });
                }
                Err(e) => {
                    // It said yes, but this device can't keep the link: it's told to
                    // forget this one too, so neither trusts the other.
                    let _ = tx.send(Msg::Unlinked);
                    st.link_failed.insert(key.to_string(), format!("{name} isn't linked: {e}"));
                }
            }
        }
        st.view_dirty = true;
    }
}

/// A linked device unlinked this one (`Msg::Unlinked`).
pub(super) fn unlinked(inner: &Inner, key: &str) {
    let mut st = inner.lock();
    if Inner::is_linked(&st, key) {
        // One that can't be taken off the list stays on it, as devices.json has it, and
        // the notice says why.
        let _ = inner.forget(&mut st, key);
    }
    if let Some(c) = st.conns.get_mut(key) {
        c.linked_there = false;
        c.outbox.restart();
    }
    drop(st);
    inner.prune_pages();
}

pub(super) fn linked_path(dir: &Path) -> PathBuf {
    dir.join("devices.json")
}

/// `devices.json`, the devices this one trusts.
#[derive(Serialize, Deserialize, Default)]
struct LinkedFile {
    #[serde(default)]
    linked: Vec<Linked>,
}

/// The devices this one trusts. A devices.json that doesn't read trusts none, and is left as it
/// is with a notice, rather than read as none linked and saved over (`store::load_whole`).
pub(super) fn load_linked(dir: &Path) -> Vec<Linked> {
    crate::store::load_whole::<LinkedFile>(&linked_path(dir), "a list of linked devices").linked
}

/// Writes devices.json for you alone to read; a failure is also a notice (`store::save_whole_private`).
fn save_linked(dir: &Path, linked: &[Linked]) -> Result<()> {
    crate::store::save_whole_private(&linked_path(dir), &LinkedFile { linked: linked.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peers::tests::{device, device_where, join, join_as, key_of, lane, link, until};

    #[test]
    fn saying_no_links_nothing_and_strangers_cant_ask() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        until("a to find b", || a.peers.view().found.len() == 1);
        a.peers.link(&key_of(&b)).unwrap();
        until("b to be asked", || !b.peers.view().asks.is_empty());
        b.peers.answer_link(&key_of(&a), false).unwrap();
        until("a to stop asking", || !a.peers.view().found[0].asking);
        assert!(a.peers.view().devices.is_empty() && b.peers.view().devices.is_empty());

        // A device that isn't yours on the tailnet (another user) isn't found and can't ask.
        let c = device("Alex", vec![]);
        c.peers.0.lock().my_user = Some("alex@example.com".into());
        join_as(&c, "alex@example.com", &a, "sam@example.com");
        until("a to see c connected", || a.peers.0.lock().conns.len() == 2);
        assert_eq!(a.peers.view().found.len(), 1, "only b");
        let alex_key = key_of(&c);
        let a_key = key_of(&a);
        let tx = c.peers.0.lock().conns.get(&a_key).unwrap().tx.clone();
        tx.send(Msg::LinkAsk { secret: None }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(a.peers.view().asks.is_empty() && !a.peers.view().devices.iter().any(|d| d.key == alex_key));
        for m in [&a, &b, &c] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_device_stays_linked_until_devices_json_no_longer_has_it() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let (a_key, b_key) = (key_of(&a), key_of(&b));
        // devices.json can't be replaced (a folder in its place, as a full disk would refuse it).
        let file = linked_path(&a.dir);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let e = a.peers.unlink(&b_key).unwrap_err();
        assert!(e.starts_with("Mini is still linked: Couldn't write ") && e.contains("devices.json"), "{e}");
        assert!(crate::store::problems(&a.dir).iter().any(|(f, why)| f == "devices.json" && e.ends_with(why.as_str())), "a notice says so too");
        // Still trusted here, as the next launch would have it, and the Mini wasn't told otherwise.
        assert!(a.peers.view().devices.iter().any(|d| d.key == b_key));
        std::thread::sleep(Duration::from_millis(300));
        assert!(b.peers.view().devices.iter().any(|d| d.key == a_key && d.linked_back));
        // A color that can't be saved isn't taken either.
        assert!(a.peers.set_color(&b_key, Some("green".into())).is_err());
        assert_eq!(a.peers.view().devices[0].color, color_of(&Linked { color: None, ..a.peers.0.lock().linked[0].clone() }));

        // Once it can be written, the unlink goes through on both.
        std::fs::remove_dir(&file).unwrap();
        a.peers.unlink(&b_key).unwrap();
        assert!(load_linked(&a.dir).is_empty() && a.peers.view().devices.is_empty());
        until("b to forget a", || b.peers.view().devices.is_empty());
        assert!(crate::store::problems(&a.dir).is_empty());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_devices_json_that_does_not_read_trusts_no_one_and_links_no_one() {
        let newer = r#"{"linked": {"by-key": {}}}"#;
        let a = device_where("Book", vec![], |dir| std::fs::write(linked_path(dir), newer).unwrap());
        let b = device("Mini", vec![]);
        assert!(a.peers.view().devices.is_empty());
        assert!(crate::store::problems(&a.dir).iter().any(|(f, why)| f == "devices.json" && why.starts_with("devices.json doesn't read as a list of linked devices")));
        join(&a, &b);
        until("b to find a", || b.peers.view().found.iter().any(|f| f.key == key_of(&a)));
        b.peers.link(&key_of(&a)).unwrap();
        until("a to be asked", || !a.peers.view().asks.is_empty());
        let e = a.peers.answer_link(&key_of(&b), true).unwrap_err();
        assert!(e.starts_with("Mini isn't linked: devices.json doesn't read as a list of linked devices"), "{e}");
        // The Mini heard no, and nothing was written over the file.
        until("b to stop asking", || !b.peers.view().found[0].asking);
        assert!(a.peers.view().devices.is_empty() && b.peers.view().devices.is_empty());
        assert_eq!(std::fs::read_to_string(linked_path(&a.dir)).unwrap(), newer);
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_link_code_links_once() {
        let a = device("Book", vec![]);
        let b = device("Office", vec![]);
        // Not on the same tailnet account: only a link code will do.
        b.peers.0.lock().my_user = Some("work@example.com".into());
        // Link codes need iroh on; the code's secret is what's checked, so the transport here is
        // loopback all the same.
        a.peers.0.lock().cfg.iroh = true;
        let code = a.peers.link_code().unwrap();
        let t = Ticket::decode(&code).unwrap();
        assert_eq!(t.key, a.peers.0.me.get().unwrap().key);
        join(&b, &a);
        until("connected", || a.peers.0.lock().conns.len() == 1);
        let a_key = key_of(&a);
        let tx = b.peers.0.lock().conns.get(&a_key).unwrap().tx.clone();
        b.peers.0.lock().asking.insert(a_key.clone());
        tx.send(Msg::LinkAsk { secret: Some(t.secret.clone()) }).unwrap();
        until("linked by code", || a.peers.view().devices.len() == 1 && b.peers.view().devices.len() == 1);
        // The code is used up.
        assert!(a.peers.0.lock().codes.is_empty());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn devices_have_a_color_their_key_picks_until_you_choose() {
        let l = |key: &str, color: Option<&str>| Linked { key: key.into(), name: "d".into(), linked_at: 0, via: String::new(), color: color.map(str::to_string), kind: None, tailnet: None, notify: None, names_ends: false };
        // The same key picks the same color everywhere, never red or gray.
        assert_eq!(color_of(&l("00ab", None)), "purple");
        assert_eq!(color_of(&l("01ab", None)), "teal");
        assert!(!["red", "gray"].contains(&color_of(&l("ff00", None)).as_str()));
        assert_eq!(color_of(&l("00ab", Some("red"))), "red");
        assert_eq!(color_of(&l("00ab", Some("plaid"))), "purple", "an unknown color is ignored");

        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/x", vec![])]);
        join(&a, &b);
        link(&a, &b);
        let bk = key_of(&b);
        until("b's lanes", || a.peers.view().lanes.len() == 1);
        a.peers.set_color(&bk, Some("green".into())).unwrap();
        assert!(a.peers.set_color(&bk, Some("plaid".into())).is_err());
        let view = a.peers.view();
        assert_eq!(view.devices[0].color, "green");
        let tag = view.lanes[0].device.clone().unwrap();
        assert_eq!((tag.color.as_str(), tag.name.as_str(), tag.online), ("green", "Mini", true));
        assert_eq!(load_linked(&a.dir)[0].color.as_deref(), Some("green"), "kept on disk");
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }
}
