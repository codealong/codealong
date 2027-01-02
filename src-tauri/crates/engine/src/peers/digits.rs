//! Linking with a device of yours on your tailnet, by the six digits both show (codealong-peer's
//! digits.rs has the steps, and what each side sends when). You ask from one device and say yes on
//! the other (`Peers::answer_link`), which shows the ask once the two have settled its digits.
//!
//! Both have to know the steps (`peerproto::LINK_DIGITS`, asked 2027-01-01): one on an older build is
//! told to update, and its own ask is answered no. A link code links any two.

use codealong_peer::digits::{Digits, LinkStep};

use super::*;

/// How many asks by digits show here in `ASKS_IN`, whichever devices they're from: a few more than
/// anyone linking their own would make. Each one's digits are another chance of them being some
/// others you're looking at.
const ASKS_MAX: usize = 5;
const ASKS_IN: Duration = Duration::from_secs(10 * 60);
/// How long the other device has to settle the digits: two round trips, and it needs nobody there.
const DIGITS_WAIT: Duration = Duration::from_secs(10);

/// Whether one more ask may show, and counts it when it may.
fn may_show(shown: &mut Vec<Instant>, now: Instant) -> bool {
    shown.retain(|t| now.saturating_duration_since(*t) < ASKS_IN);
    let room = shown.len() < ASKS_MAX;
    if room {
        shown.push(now);
    }
    room
}

/// Whether a device settles an ask's digits as this build does. Retire once no Mac you'd link runs
/// 0.69.0 or earlier, with `FoundView::older` and what's said of one.
pub(super) fn settles(conn: &Conn) -> bool {
    conn.knows.iter().any(|k| k == peerproto::LINK_DIGITS)
}

impl Peers {
    /// Asks a device of yours on your tailnet to link, and waits for the two to settle the digits
    /// both then show, which it returns. None when they're linked already: that device still had
    /// this one.
    pub fn link(&self, key: &str) -> std::result::Result<Option<String>, String> {
        self.link_within(key, DIGITS_WAIT)
    }

    fn link_within(&self, key: &str, wait: Duration) -> std::result::Result<Option<String>, String> {
        let inner = &self.0;
        let name = inner.ask_by_digits(key)?;
        inner.wake.notify_all();
        let until = Instant::now() + wait;
        loop {
            std::thread::sleep(Duration::from_millis(20));
            let mut st = inner.lock();
            if Inner::is_linked(&st, key) {
                return Ok(None);
            }
            // It said yes at once, and the link couldn't be kept here.
            if let Some(why) = st.link_failed.remove(key) {
                return Err(why);
            }
            match st.asking.get(key) {
                Some(Some(digits)) => return Ok(Some(digits.clone())),
                Some(None) if Instant::now() < until => {}
                Some(None) => {
                    st.asking.remove(key);
                    // A step that still comes is answered with nothing, so the ask doesn't show there.
                    if let Some(c) = st.conns.get_mut(key) {
                        c.asked_here = None;
                    }
                    st.view_dirty = true;
                    drop(st);
                    inner.wake.notify_all();
                    return Err(format!("{name} didn't answer in time."));
                }
                None if st.conns.contains_key(key) => return Err(format!("{name} isn't taking asks to link just now. Try again in ten minutes, or link it with a link code.")),
                None => return Err(format!("{name} went away.")),
            }
        }
    }
}

impl Inner {
    /// The first step, from here. An ask whose digits are being settled already is left to go on.
    /// The other device's name.
    fn ask_by_digits(&self, key: &str) -> Result<String, String> {
        let me = self.me.get().ok_or("Turn on Devices first.")?;
        let theirs = peerproto::parse_key(key).map_err(|e| e.to_string())?;
        let mut st = self.lock();
        let st = &mut *st;
        let conn = st.conns.get_mut(key).ok_or("That device isn't connected any more.")?;
        if conn.peer_user.is_none() || conn.peer_user != st.my_user {
            return Err("Only your own devices on your tailnet can be linked this way; use a link code.".into());
        }
        let name = conn.name.clone();
        if !settles(conn) {
            return Err(format!("Update Codealong on {name} to link it this way, or link it with a link code."));
        }
        if !matches!(st.asking.get(key), Some(None)) {
            let digits = Digits::new(me.key, theirs);
            let _ = conn.tx.send(Msg::LinkAsk { secret: None, commit: Some(digits.commit()) });
            conn.asked_here = Some(digits);
            st.link_failed.remove(key);
            st.asking.insert(key.to_string(), None);
            st.view_dirty = true;
        }
        Ok(name)
    }

    /// The same step, from one of your devices on your tailnet: whether it's answered at once, and
    /// how. One from before the digits had steps is told no.
    pub(super) fn asked_by_digits(&self, st: &mut State, key: &str, commit: Option<String>) -> Option<bool> {
        let (Some(commit), Some(me), Ok(theirs), Some(conn)) = (commit, self.me.get(), peerproto::parse_key(key), st.conns.get_mut(key)) else { return Some(false) };
        let mut digits = Digits::new(me.key, theirs);
        digits.hold(commit);
        let _ = conn.tx.send(Msg::LinkStep { step: LinkStep::Commit(digits.commit()) });
        conn.asked_there = Some(digits);
        // It shows none of an earlier ask's digits any more.
        st.asks.retain(|a| a.key != key);
        st.view_dirty = true;
        None
    }

    /// The steps after the first, on the connection they began on.
    pub(super) fn link_step(&self, key: &str, serial: u64, step: LinkStep) {
        let mut st = self.lock();
        let st = &mut *st;
        let Some(conn) = st.conns.get_mut(key).filter(|c| c.serial == serial) else { return };
        match step {
            LinkStep::Commit(commit) => {
                if let Some(nonce) = conn.asked_here.as_mut().and_then(|d| d.hold(commit)) {
                    let _ = conn.tx.send(Msg::LinkStep { step: LinkStep::Asking(nonce.to_string()) });
                }
            }
            LinkStep::Asking(nonce) => {
                let Some(digits) = conn.asked_there.take() else { return };
                match digits.settle(&nonce).ok().filter(|_| may_show(&mut st.asked, Instant::now())) {
                    Some((code, nonce)) => {
                        let _ = conn.tx.send(Msg::LinkStep { step: LinkStep::Asked(nonce) });
                        let name = conn.name.clone();
                        st.asks.retain(|a| a.key != key);
                        st.asks.push(Ask { key: key.to_string(), name, code });
                    }
                    None => {
                        let _ = conn.tx.send(Msg::LinkAnswer { accepted: false });
                    }
                }
            }
            LinkStep::Asked(nonce) => {
                let Some(digits) = conn.asked_here.take() else { return };
                match digits.settle(&nonce) {
                    Ok((code, _)) => {
                        if let Some(shown) = st.asking.get_mut(key) {
                            *shown = Some(code);
                        }
                    }
                    Err(_) => {
                        st.asking.remove(key);
                    }
                }
            }
        }
        st.view_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::irohnet::Ticket;
    use crate::peers::hello::tests::{give, meets_by_hand, pair};
    use crate::peers::tests::{device, join, key_of, until, Device};

    /// A Mac played by hand, to send the steps out of order and with the wrong things in them.
    struct ByHand {
        key: PublicKey,
        hex: String,
        there: BufReader<TcpStream>,
    }

    impl ByHand {
        /// One of your Macs on your tailnet, connected to `to`, that knows all but `without`.
        fn joins(to: &Device, without: &[&str]) -> ByHand {
            let secret = SecretKey::generate();
            let (dialer, accepted) = pair();
            give(to, accepted, false);
            let there = meets_by_hand(&secret, dialer, &key_of(to), without).unwrap();
            there.get_ref().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let hex = peerproto::key_hex(&secret.public());
            until("the Mac by hand to connect", || to.peers.0.lock().conns.contains_key(&hex));
            ByHand { key: secret.public(), hex, there }
        }

        fn says(&mut self, m: Msg) {
            self.there.get_mut().write_all(m.line().as_bytes()).unwrap();
        }

        fn step(&mut self, step: LinkStep) {
            self.says(Msg::LinkStep { step });
        }

        /// The next message about linking; feeds and the like are passed over.
        fn hears(&mut self) -> Msg {
            loop {
                match peerproto::read_msg(&mut self.there).unwrap().expect("the connection to be open") {
                    m @ (Msg::LinkAsk { .. } | Msg::LinkStep { .. } | Msg::LinkAnswer { .. }) => return m,
                    _ => {}
                }
            }
        }

        fn digits(&self, with: &Device) -> Digits {
            Digits::new(self.key, peerproto::parse_key(&key_of(with)).unwrap())
        }

        /// Asks `of` to link, as far as the step its nonce goes with: what it's kept to, and that nonce.
        fn asks(&mut self, of: &Device) -> (Digits, String) {
            let mut digits = self.digits(of);
            self.says(Msg::LinkAsk { secret: None, commit: Some(digits.commit()) });
            let Msg::LinkStep { step: LinkStep::Commit(commit) } = self.hears() else { panic!("no digest") };
            let nonce = digits.hold(commit).unwrap().to_string();
            (digits, nonce)
        }
    }

    fn asks_shown(d: &Device) -> Vec<(String, String)> {
        d.peers.view().asks.into_iter().map(|a| (a.key, a.code)).collect()
    }

    fn gone(devices: &[&Device]) {
        for d in devices {
            let _ = std::fs::remove_dir_all(&d.dir);
        }
    }

    #[test]
    fn both_macs_show_an_asks_digits_and_another_asks_are_others() {
        let (a, b) = (device("Book", vec![]), device("Mini", vec![]));
        join(&a, &b);
        until("them to find each other", || [&a, &b].iter().all(|d| d.peers.view().found.len() == 1));
        assert!(!a.peers.view().found[0].older && a.peers.view().found[0].code.is_empty());
        let first = a.peers.link(&key_of(&b)).unwrap().unwrap();
        assert_eq!(asks_shown(&b), [(key_of(&a), first.clone())]);
        assert_eq!(a.peers.view().found[0].code, first);
        // Asked again, the later ask takes the place of the first, with digits of its own.
        let second = a.peers.link(&key_of(&b)).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(asks_shown(&b), [(key_of(&a), second.clone())]);
        // The other asks too, while that one waits: each ask has its own digits on both.
        let other = b.peers.link(&key_of(&a)).unwrap().unwrap();
        assert_eq!((asks_shown(&a), asks_shown(&b)), (vec![(key_of(&b), other.clone())], vec![(key_of(&a), second)]));
        assert_eq!(b.peers.view().found[0].code, other);
        b.peers.answer_link(&key_of(&a), true).unwrap();
        until("both linked", || [&a, &b].iter().all(|d| d.peers.view().devices.len() == 1 && d.peers.view().asks.is_empty()));
        // One that still has the other when it's asked again links them at once: no digits to show.
        a.peers.0.forget(&mut a.peers.0.lock(), &key_of(&b)).unwrap();
        assert_eq!(a.peers.link(&key_of(&b)).unwrap(), None);
        assert_eq!(a.peers.view().devices.len(), 1);
        gone(&[&a, &b]);
    }

    #[test]
    fn an_ask_shows_only_once_its_mac_has_sent_the_nonce_it_began_with() {
        let a = device("Book", vec![]);
        let mut mac = ByHand::joins(&a, &[]);
        // Another nonce than it began with: no ask, and none of this side's nonce.
        let _ = mac.asks(&a);
        assert!(asks_shown(&a).is_empty());
        mac.step(LinkStep::Asking(peerproto::nonce()));
        assert!(matches!(mac.hears(), Msg::LinkAnswer { accepted: false }));
        // The steps are over, so the right one is too late.
        let (_, nonce) = mac.asks(&a);
        mac.step(LinkStep::Asking(peerproto::nonce()));
        assert!(matches!(mac.hears(), Msg::LinkAnswer { accepted: false }));
        mac.step(LinkStep::Asking(nonce));
        // The one it began with.
        let (digits, nonce) = mac.asks(&a);
        assert!(asks_shown(&a).is_empty());
        mac.step(LinkStep::Asking(nonce));
        let Msg::LinkStep { step: LinkStep::Asked(theirs) } = mac.hears() else { panic!("no nonce") };
        let (code, _) = digits.settle(&theirs).unwrap();
        assert_eq!(asks_shown(&a), [(mac.hex.clone(), code)]);
        // Said no to, it isn't linked.
        a.peers.answer_link(&mac.hex, false).unwrap();
        assert!(matches!(mac.hears(), Msg::LinkAnswer { accepted: false }));
        assert!(a.peers.view().devices.is_empty());
        gone(&[&a]);
    }

    #[test]
    fn digits_show_where_you_asked_only_once_the_other_mac_kept_to_its_own() {
        let a = device("Book", vec![]);
        let mut mac = ByHand::joins(&a, &[]);
        let ask = |mac: &mut ByHand| {
            let (peers, hex) = (a.peers.clone(), mac.hex.clone());
            let asked = std::thread::spawn(move || peers.link(&hex));
            let Msg::LinkAsk { secret: None, commit: Some(commit) } = mac.hears() else { panic!("no ask") };
            let mut digits = mac.digits(&a);
            digits.hold(commit).unwrap();
            (asked, digits)
        };
        // A nonce with no digest before it.
        let (asked, _) = ask(&mut mac);
        mac.step(LinkStep::Asked(peerproto::nonce()));
        assert!(asked.join().unwrap().unwrap_err().starts_with("Attic isn't taking asks to link"));
        // Another than its digest was of.
        let (asked, digits) = ask(&mut mac);
        mac.step(LinkStep::Commit(digits.commit()));
        assert!(matches!(mac.hears(), Msg::LinkStep { step: LinkStep::Asking(_) }));
        assert!(a.peers.view().found[0].asking && a.peers.view().found[0].code.is_empty());
        mac.step(LinkStep::Asked(peerproto::nonce()));
        assert!(asked.join().unwrap().is_err());
        assert!(!a.peers.view().found[0].asking);
        // Its own.
        let (asked, digits) = ask(&mut mac);
        mac.step(LinkStep::Commit(digits.commit()));
        let Msg::LinkStep { step: LinkStep::Asking(nonce) } = mac.hears() else { panic!("no nonce") };
        let (code, theirs) = digits.settle(&nonce).unwrap();
        mac.step(LinkStep::Asked(theirs));
        assert_eq!(asked.join().unwrap().unwrap(), Some(code));
        // Gone before it's done.
        let (asked, _) = ask(&mut mac);
        mac.there.get_ref().shutdown(std::net::Shutdown::Both).unwrap();
        assert_eq!(asked.join().unwrap().unwrap_err(), "Attic went away.");
        gone(&[&a]);
    }

    #[test]
    fn an_ask_given_up_on_goes_no_further() {
        let a = device("Book", vec![]);
        let mut mac = ByHand::joins(&a, &[]);
        assert_eq!(a.peers.link_within(&mac.hex, Duration::from_millis(50)).unwrap_err(), "Attic didn't answer in time.");
        assert!(!a.peers.view().found[0].asking);
        let Msg::LinkAsk { secret: None, commit: Some(commit) } = mac.hears() else { panic!("no ask") };
        // Its digest comes after all, and gets no nonce: what's heard next answers what it asks next.
        let mut digits = mac.digits(&a);
        digits.hold(commit).unwrap();
        mac.step(LinkStep::Commit(digits.commit()));
        mac.says(Msg::LinkAsk { secret: Some("no such code".into()), commit: None });
        let heard = mac.hears();
        assert!(matches!(heard, Msg::LinkAnswer { accepted: false }), "{heard:?}");
        gone(&[&a]);
    }

    #[test]
    fn a_link_that_cant_be_kept_where_you_asked_says_why() {
        let a = device("Book", vec![]);
        let mut mac = ByHand::joins(&a, &[]);
        // devices.json can't be replaced (a folder in its place, as a full disk would refuse it).
        let file = linked_path(&a.dir);
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        let (peers, hex) = (a.peers.clone(), mac.hex.clone());
        let asked = std::thread::spawn(move || peers.link(&hex));
        assert!(matches!(mac.hears(), Msg::LinkAsk { .. }));
        // It still has this device, so it says yes at once.
        mac.says(Msg::LinkAnswer { accepted: true });
        let why = asked.join().unwrap().unwrap_err();
        assert!(why.starts_with("Attic isn't linked: ") && why.contains("devices.json"), "{why}");
        assert!(a.peers.view().devices.is_empty() && a.peers.0.lock().link_failed.is_empty());
        gone(&[&a]);
    }

    #[test]
    fn only_so_many_asks_show_in_a_while() {
        let (start, mut shown) = (Instant::now(), Vec::new());
        let at = |s: u64| start + Duration::from_secs(s);
        assert!((0..ASKS_MAX as u64).all(|s| may_show(&mut shown, at(s))));
        assert!(!may_show(&mut shown, at(10)) && !may_show(&mut shown, at(599)), "turned down, one isn't counted");
        assert!(may_show(&mut shown, at(600)), "the first is ten minutes old");
        assert!(!may_show(&mut shown, at(600)) && may_show(&mut shown, at(601)));

        // Whichever Macs they're from, and however many began before any was done.
        let a = device("Book", vec![]);
        let mut macs: Vec<ByHand> = (0..=ASKS_MAX).map(|_| ByHand::joins(&a, &[])).collect();
        let begun: Vec<(Digits, String)> = macs.iter_mut().map(|m| m.asks(&a)).collect();
        for (i, (mac, (_, nonce))) in macs.iter_mut().zip(begun).enumerate() {
            mac.step(LinkStep::Asking(nonce));
            let heard = mac.hears();
            if i < ASKS_MAX {
                assert!(matches!(heard, Msg::LinkStep { step: LinkStep::Asked(_) }), "{i}: {heard:?}");
            } else {
                assert!(matches!(heard, Msg::LinkAnswer { accepted: false }), "{i}: {heard:?}");
            }
        }
        assert_eq!(asks_shown(&a).len(), ASKS_MAX);
        gone(&[&a]);
    }

    #[test]
    fn an_older_mac_links_with_a_link_code_and_not_by_digits() {
        let a = device("Book", vec![]);
        let mut mac = ByHand::joins(&a, &[peerproto::LINK_DIGITS]);
        assert!(a.peers.view().found[0].older);
        assert_eq!(a.peers.link(&mac.hex).unwrap_err(), "Update Codealong on Attic to link it this way, or link it with a link code.");
        assert!(!a.peers.view().found[0].asking);
        // It asks, as its build does: no, at once. Nothing came to it of the ask here.
        mac.says(Msg::LinkAsk { secret: None, commit: None });
        assert!(matches!(mac.hears(), Msg::LinkAnswer { accepted: false }));
        assert!(asks_shown(&a).is_empty());
        // With a link code made here it's linked.
        a.peers.0.lock().cfg.iroh = true;
        let t = Ticket::decode(&a.peers.link_code().unwrap()).unwrap();
        mac.says(Msg::LinkAsk { secret: Some(t.secret), commit: None });
        assert!(matches!(mac.hears(), Msg::LinkAnswer { accepted: true }));
        assert_eq!(a.peers.view().devices.len(), 1);
        gone(&[&a]);
    }
}
