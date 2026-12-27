//! Where your linked phones take what asks you something here (`api::NOTIFY_ME`), for phonepush.rs.
//! Each says as it connects and as it changes, and it's kept with the phone's link in devices.json:
//! unlinking the phone, here or there, forgets it, and so does Apple's push service saying the app
//! is gone from it (`Peers::notify_no_more`).

use super::*;
use codealong_peer::api::{params::NotifyMe, NotifyStands};

/// A linked phone or tablet that takes notifications.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Phone {
    /// Its device key, as hex.
    pub key: String,
    pub name: String,
    pub at: NotifyMe,
}

/// Why what a phone says isn't taken, when it isn't: what's in it goes in a request's address and
/// headers, and is what a notification is sealed with.
fn unread(at: &NotifyMe) -> Option<&'static str> {
    let hex = |s: &str| s.bytes().all(|c| c.is_ascii_hexdigit());
    // Apple says a token's length may change, so only that it's hex and no book.
    if !hex(&at.token) || at.token.len() > 512 {
        return Some("That isn't a push token.");
    }
    if at.app.is_empty() || at.app.len() > 255 || !at.app.bytes().all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c)) {
        return Some("That isn't an app's ID.");
    }
    if at.team.len() != 10 || !at.team.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Some("That isn't an Apple developer team's ID.");
    }
    (at.seal.len() != 64 || !hex(&at.seal)).then_some("That isn't a key to seal notifications with.")
}

impl Inner {
    /// `api::NOTIFY_ME`, from the linked device `from`: keeps where it takes notifications, or that
    /// it takes none any more, and says whether any go to it as this machine is set up.
    pub(super) fn notify_me(&self, from: &str, watching: bool, params: Value) -> std::result::Result<Value, String> {
        if !watching {
            return Err("Only your linked phone or tablet is told what asks you something.".into());
        }
        let at = NotifyMe::deserialize(&params).map_err(|e| format!("The request doesn't read: {e}"))?;
        let at = (!at.token.is_empty()).then_some(at);
        if let Some(why) = at.as_ref().and_then(unread) {
            return Err(why.into());
        }
        self.keep_notify(from, at)?;
        let stands = NotifyStands { why: crate::phonepush::why_none(&*self.config()?) };
        serde_json::to_value(stands).map_err(|e| e.to_string())
    }

    /// Saved only when it's another than before: a phone says it each time it connects.
    fn keep_notify(&self, key: &str, at: Option<NotifyMe>) -> std::result::Result<(), String> {
        let mut st = self.lock();
        if st.linked.iter().any(|l| l.key == key && l.notify != at) {
            self.change_linked(&mut st, |linked| linked.iter_mut().filter(|l| l.key == key).for_each(|l| l.notify = at.clone()))?;
        }
        Ok(())
    }
}

impl Peers {
    /// Your phones that take notifications, connected or not.
    pub(crate) fn phones_notified(&self) -> Vec<Phone> {
        let st = self.0.lock();
        st.linked.iter().filter(|l| l.watches()).filter_map(|l| Some(Phone { key: l.key.clone(), name: l.name.clone(), at: l.notify.clone()? })).collect()
    }

    /// Apple says `phone` no longer has the app its token was for: forgotten, unless it has said
    /// another since. One with the app still says where as it next connects.
    pub(crate) fn notify_no_more(&self, phone: &Phone) {
        let mut st = self.0.lock();
        let gone = |l: &Linked| l.key == phone.key && l.notify.as_ref() == Some(&phone.at);
        if st.linked.iter().any(gone) {
            // One that can't be saved is a notice of its own (`save_linked`), and Apple says so again.
            let _ = self.0.change_linked(&mut st, |linked| linked.iter_mut().filter(|l| gone(l)).for_each(|l| l.notify = None));
        }
    }

    /// This device's short id while `[devices]` is on: off, nothing of it goes to another.
    pub(crate) fn short(&self) -> Option<String> {
        self.0.lock().cfg.enabled.then(|| self.0.me.get().map(|m| m.short.clone())).flatten()
    }
}
