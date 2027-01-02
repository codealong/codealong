//! Your phone told through Codealong's own app (`[notifications] through = "codealong"`), rather
//! than the service `[paging]` names. This machine sends to Apple's push service itself, under a
//! push key of yours from your Apple developer account, so there's no server of Codealong's. A key
//! sends only to apps its own team signed, which is what you have when you build the app yourself;
//! the app from a store would need a relay with Codealong's key, in place of `deliver`.
//!
//! Each phone says where (`api::NOTIFY_ME`, peers/phones.rs): the app's token, its ID, the team that
//! signed it and which of Apple's two services the token is for. What a notification says is sealed
//! with a key that phone made for this machine alone and opened there (`api::Notice`), so what Apple
//! carries is general words, a token and which of your machines it's from. So it isn't held to
//! `include_note`, `session_link` or a boundary: the phone has all of it in this machine's feed
//! already, whole for a boundary's session too (peerfeed.rs), and nothing else can read it. iOS hides
//! it on a locked screen as Show Previews there says.
//!
//! Apple's side of it, as its documentation has it (2026-12-27):
//! https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns
//! https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns
//! https://developer.apple.com/documentation/usernotifications/handling-notification-responses-from-apns

use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use codealong_peer::api::{params::NotifyMe, Notice};
use data_encoding::{BASE64, BASE64URL_NOPAD, HEXLOWER, HEXLOWER_PERMISSIVE};
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, signature};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::config::{Config, NotifyThrough};
use crate::open_http::Http;
use crate::os;
use crate::paging::{Notification, QUEUE};
use crate::peers::{Peers, Phone};

/// Where the push key is in the OS secret store.
const KEY: &str = "Codealong Apple push key";
const SETUP: &str = "Run `codealong config apns <AuthKey_….p8>` in your own terminal to save your Apple push key.";
/// What shows where the phone can't open what's sealed, and all Apple reads of what it says: that a
/// session asks you something, or that a Loud one `stopped`. A service `[paging]` names is told no
/// more either, where it may not have a session's words (asknotify.rs).
pub(crate) fn general(stopped: bool) -> &'static str {
    if stopped { "A Loud session stopped." } else { "A session asks you something." }
}
/// The longest push Apple takes.
const LONGEST: usize = 4096;
/// A phone that's off or away gets it once it's back, for this long: a question older than that is
/// better met in Queue.
const KEPT_FOR: i64 = 24 * 60 * 60;
/// Apple turns down a provider token made within 20 minutes of the last, and one over an hour old.
const TOKEN_FOR: i64 = 40 * 60;

/// Your push key: its ID in your account, and what it signs with.
struct Key {
    id: String,
    pair: signature::EcdsaKeyPair,
}

impl Key {
    /// `der` is the key as PKCS #8, which is what the file from Apple holds. Nothing said of one
    /// that's no good has any of it.
    fn new(id: &str, der: &[u8]) -> Result<Self> {
        ensure!(id.len() == 10 && id.bytes().all(|c| c.is_ascii_alphanumeric()), "A push key's ID is 10 letters and digits: it's in its file's name, AuthKey_<ID>.p8, and beside it in your Apple developer account. Give it with --key-id.");
        let pair = signature::EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, der, &SystemRandom::new())
            .map_err(|_| anyhow!("That file doesn't hold a push key from Apple."))?;
        Ok(Self { id: id.into(), pair })
    }

    fn read() -> Result<Self> {
        let item = os::secrets::read(KEY).context(SETUP)?;
        let (id, der) = item.split_once(':').context(SETUP)?;
        Self::new(id, &BASE64.decode(der.as_bytes()).ok().context(SETUP)?)
    }

    /// The token Apple knows this machine by, for the apps of `team`, made at `at` (seconds).
    fn token(&self, team: &str, at: i64) -> Result<String> {
        let part = |v: serde_json::Value| BASE64URL_NOPAD.encode(v.to_string().as_bytes());
        let said = format!("{}.{}", part(json!({ "alg": "ES256", "kid": self.id })), part(json!({ "iss": team, "iat": at })));
        let signed = self.pair.sign(&SystemRandom::new(), said.as_bytes()).map_err(|_| anyhow!("Couldn't sign with the Apple push key."))?;
        Ok(format!("{said}.{}", BASE64URL_NOPAD.encode(signed.as_ref())))
    }
}

/// The last token made, whose (key and team) and when: Apple wants it used again for a while.
static TOKEN: Mutex<Option<(String, i64, String)>> = Mutex::new(None);

fn token(key: &Key, team: &str, now: i64) -> Result<String> {
    let whose = format!("{} {team}", key.id);
    let mut last = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, made)) = last.as_ref().filter(|(of, at, _)| *of == whose && (0..TOKEN_FOR).contains(&(now - at))) {
        return Ok(made.clone());
    }
    let made = key.token(team, now)?;
    *last = Some((whose, now, made.clone()));
    Ok(made)
}

/// Saves the push key in `file`, as Apple gave it, in the OS secret store, and says its ID.
pub(crate) fn setup(file: &Path, id: Option<&str>) -> Result<String> {
    // One of a few hundred bytes: anything else isn't read in.
    let size = std::fs::metadata(file).with_context(|| format!("Couldn't open {}.", file.display()))?.len();
    ensure!(size < 4096, "That file doesn't hold a push key from Apple.");
    let text = std::fs::read_to_string(file).ok().context("That file doesn't hold a push key from Apple.")?;
    let named = file.file_stem().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("AuthKey_"));
    let (id, der) = (id.or(named).unwrap_or_default().trim(), pem(&text).context("That file doesn't hold a push key from Apple.")?);
    Key::new(id, &der)?;
    let item = format!("{id}:{}", BASE64.encode(&der));
    ensure!(os::secrets::save(KEY, &item).is_ok() && os::secrets::read(KEY).as_deref() == Some(item.as_str()), "Couldn't save the key in the OS secret store.");
    Ok(id.to_string())
}

/// What's between a PEM private key's first and last lines.
fn pem(text: &str) -> Option<Vec<u8>> {
    let inside = text.split_once("-----BEGIN PRIVATE KEY-----")?.1.split_once("-----END PRIVATE KEY-----")?.0;
    BASE64.decode(inside.split_whitespace().collect::<String>().as_bytes()).ok()
}

/// Why a phone that says where it takes notifications gets none from here as it's set up now, for
/// the phone to show under this machine's name.
pub(crate) fn why_none(cfg: &Config) -> Option<String> {
    if !cfg.notifications.asks_you || cfg.notifications.through != NotifyThrough::Codealong {
        return Some("It isn't set to: in config.toml there, under [notifications], set asks_you = true and through = \"codealong\".".into());
    }
    (!os::secrets::has(KEY)).then(|| "It has no Apple push key: run `codealong config apns` in a terminal there.".to_string())
}

/// What a notification is about.
#[derive(Clone, Copy, Default)]
pub(crate) struct About<'a> {
    /// The session, or a bot's ask, when it's one question: another of the same takes its place on
    /// the phone, the one before it having been answered.
    pub one: Option<&'a str>,
    /// The project of every session it's about; empty when they're in several.
    pub project: &'a str,
    /// Loud sessions stopped, and none asks you anything.
    pub stopped: bool,
}

/// Tells each of your phones that take notifications of `n`, and what it's about.
pub(crate) fn notify(peers: &Peers, n: &Notification, about: About) -> Result<()> {
    let phones = peers.phones_notified();
    ensure!(!phones.is_empty(), "No phone takes notifications from this machine. On your phone, open Codealong's Macs and turn on Notifications there.");
    let mac = peers.short().context("Your phone is told through [devices], which is off in config.toml.")?;
    let key = Key::read()?;
    let sent = Sent { n, about, mac: &mac, now: crate::util::now_ms() / 1000 };
    sent.to(&phones, &|team| token(&key, team, sent.now), &deliver, &|phone| peers.notify_no_more(phone))
}

struct Sent<'a> {
    n: &'a Notification,
    about: About<'a>,
    /// This machine's short id.
    mac: &'a str,
    /// In seconds.
    now: i64,
}

/// A request to Apple's push service.
struct Push {
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Sent<'_> {
    /// To each of `phones`, `gone` being told of one whose app is no longer there. It fails with what
    /// went wrong for each that wasn't told, though others were.
    fn to(&self, phones: &[Phone], token: &dyn Fn(&str) -> Result<String>, deliver: &dyn Fn(&Push) -> Result<(u16, String)>, gone: &dyn Fn(&Phone)) -> Result<()> {
        let (mut told, mut left, mut wrong) = (0, Vec::new(), Vec::new());
        for phone in phones {
            let went = token(&phone.at.team).and_then(|token| self.push(&phone.at, &token)).and_then(|push| deliver(&push));
            match went.map(|(status, body)| Went::of(status, &body, phone)) {
                Ok(Went::Told) => told += 1,
                Ok(Went::Gone) => {
                    gone(phone);
                    left.push(phone.name.as_str());
                }
                Ok(Went::Refused(why)) => wrong.push(why),
                Err(e) => wrong.push(crate::util::words(e)),
            }
        }
        // The app taken off one phone isn't news while another is told.
        if told == 0 && !left.is_empty() {
            wrong.push(format!("Codealong isn't on {} any more, or it was put there anew. Open it there once, with this machine connected.", left.join(" or ")));
        }
        ensure!(wrong.is_empty(), "{}", wrong.join(" "));
        Ok(())
    }

    fn push(&self, at: &NotifyMe, token: &str) -> Result<Push> {
        let link = self.n.link.as_deref().map_or(QUEUE.to_string(), |l| self.from_here(l));
        let sealed = seal(&at.seal, &Notice { title: self.n.title.clone(), body: self.n.body.clone(), link, project: self.about.project.to_string() })?;
        let body = json!({
            "aps": {
                "alert": { "title": "Codealong", "body": general(self.about.stopped) },
                "sound": "default",
                "interruption-level": "active",
                // What shows in place of the words where iOS hides them on a locked screen, which the
                // app words for each (PhoneNotices.swift there). One it doesn't know has iOS's own.
                "category": if self.about.stopped { "stopped" } else { "asks" },
                // Has iOS hand it to the app's extension, which opens it, before it shows.
                "mutable-content": 1,
            },
            "mac": self.mac,
            "sealed": sealed,
        })
        .to_string();
        ensure!(body.len() <= LONGEST, "It's too long for Apple's push service.");
        let mut headers = vec![
            ("authorization", format!("bearer {token}")),
            ("apns-topic", at.app.clone()),
            ("apns-push-type", "alert".into()),
            ("apns-priority", "10".into()),
            ("apns-expiration", (self.now + KEPT_FOR).to_string()),
        ];
        if let Some(one) = self.about.one {
            // Apple reads this, so it says nothing of what it stands for without the seal's key.
            let id = Sha256::new().chain_update(&at.seal).chain_update(one).finalize();
            headers.push(("apns-collapse-id", HEXLOWER.encode(&id[..16])));
        }
        let host = if at.sandbox { "api.sandbox.push.apple.com" } else { "api.push.apple.com" };
        Ok(Push { url: format!("https://{host}/3/device/{}", at.token), headers: headers.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), body })
    }

    /// A link to a session here, naming this machine as the phone does, which has others' too.
    fn from_here(&self, link: &str) -> String {
        match link.strip_prefix("codealong://session/") {
            Some(key) => format!("codealong://session/@{}:{key}", self.mac),
            None => link.to_string(),
        }
    }
}

/// `notice` for the phone alone (`api::Notice` has the shape). The nonce is random: one key seals a
/// few dozen a day, where chance would repeat one only after billions.
fn seal(key: &str, notice: &Notice) -> Result<String> {
    let key = HEXLOWER_PERMISSIVE.decode(key.as_bytes()).ok().and_then(|k| aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &k).ok()).context("The phone's key doesn't read. Open Codealong there once.")?;
    let mut nonce = [0; aead::NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow!("The system gave no random bytes."))?;
    sealed(aead::LessSafeKey::new(key), nonce, serde_json::to_vec(notice)?)
}

fn sealed(key: aead::LessSafeKey, nonce: [u8; aead::NONCE_LEN], mut text: Vec<u8>) -> Result<String> {
    key.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut text).map_err(|_| anyhow!("Couldn't seal the notification."))?;
    Ok(BASE64.encode(&[nonce.as_slice(), &text].concat()))
}

/// How Apple's push service took one.
#[derive(Debug, PartialEq)]
enum Went {
    Told,
    /// The app is no longer where its token was for.
    Gone,
    /// Why not, in words.
    Refused(String),
}

impl Went {
    fn of(status: u16, body: &str, phone: &Phone) -> Went {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Reply {
            reason: String,
        }
        let reason = serde_json::from_str::<Reply>(body).unwrap_or_default().reason;
        // A reason goes in a notice, so only one that looks like Apple's.
        let reason = Some(reason).filter(|r| !r.is_empty() && r.len() < 60 && r.bytes().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| format!("HTTP {status}"));
        let (name, app, team) = (&phone.name, &phone.at.app, &phone.at.team);
        let service = if phone.at.sandbox { "sandbox" } else { "production" };
        Went::Refused(match (status, reason.as_str()) {
            (200, _) => return Went::Told,
            (410, _) => return Went::Gone,
            (_, "BadEnvironmentKeyIdInToken") => format!("Your Apple push key isn't for Apple's {service} service, which {name}'s Codealong goes by. Make one that is and save it with `codealong config apns`."),
            (_, "BadDeviceToken") => format!("Apple's {service} service doesn't know {name}'s Codealong. Open it there once, with this machine connected."),
            (_, "DeviceTokenNotForTopic" | "TopicDisallowed" | "BadTopic") => format!("Your Apple push key doesn't send to {name}'s Codealong ({app}). Make one for it on the team {team} and save it with `codealong config apns`."),
            (403, _) => format!("Apple turned your push key down ({reason}). Check that it's on the team {team}, which signed {name}'s Codealong, and wasn't revoked, or save another with `codealong config apns`."),
            _ => format!("Apple's push service didn't take it for {name} ({reason})."),
        })
    }
}

/// Asks Apple's push service, over HTTP/2, the only way it's spoken to.
fn deliver(push: &Push) -> Result<(u16, String)> {
    static HTTP: OnceLock<std::result::Result<Http, String>> = OnceLock::new();
    // Kept open for the next phone's, and not long: a connection takes one key's tokens.
    let http = HTTP.get_or_init(|| Http::start("phone-push", |c| c.pool_idle_timeout(Duration::from_secs(30)))).as_ref().map_err(|e| anyhow!("Couldn't set up requests to Apple's push service: {e}"))?;
    match http.post(&push.url, push.headers.clone(), push.body.clone(), Duration::from_secs(15)) {
        Ok((status, body)) => Ok((status.parse().unwrap_or(0), body)),
        // Why has the address in it, which has the phone's token.
        Err(_) => bail!("Couldn't reach Apple's push service. The notification may still be on its way."),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ring::signature::KeyPair;

    use super::*;

    const SEAL: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const TOKEN: &str = "c0ffee";
    const NOW: i64 = 1_800_000_000;

    fn phone(name: &str) -> Phone {
        let at = NotifyMe { token: TOKEN.into(), app: "dev.example.app".into(), team: "ATLAS12345".into(), sandbox: true, seal: SEAL.into() };
        Phone { key: "ab".into(), name: name.into(), at }
    }

    fn asks(link: Option<&str>) -> Notification {
        Notification { title: "Fix the login".into(), body: "Shall I land it?".into(), link: link.map(String::from) }
    }

    /// A push key as Apple's files hold one: with the curve named again inside, which one made here
    /// leaves out.
    fn made_up() -> Vec<u8> {
        let made = signature::EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
        let made = made.as_ref();
        let public = made.len() - 70;
        let scalar = &made[public - 32..public];
        let mut key = HEXLOWER.decode(b"308193020100301306072a8648ce3d020106082a8648ce3d030107047930770201010420").unwrap();
        key.extend_from_slice(scalar);
        key.extend_from_slice(&HEXLOWER.decode(b"a00a06082a8648ce3d030107").unwrap());
        key.extend_from_slice(&made[public..]);
        key
    }

    /// What the phone reads of what's sealed.
    fn opened(sealed: &str) -> Notice {
        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &HEXLOWER.decode(SEAL.as_bytes()).unwrap()).unwrap();
        let all = BASE64.decode(sealed.as_bytes()).unwrap();
        let (nonce, text) = all.split_at(aead::NONCE_LEN);
        let mut text = text.to_vec();
        let text = aead::LessSafeKey::new(key).open_in_place(aead::Nonce::try_assume_unique_for_key(nonce).unwrap(), aead::Aad::empty(), &mut text).unwrap();
        serde_json::from_slice(text).unwrap()
    }

    fn sent<'a>(n: &'a Notification, one: Option<&'a str>) -> Sent<'a> {
        Sent { n, about: About { one, project: "Northwind", stopped: false }, mac: "0123456789", now: NOW }
    }

    #[test]
    fn apple_reads_only_general_words() {
        let n = asks(Some("codealong://session/claude:atlas:oak"));
        let push = sent(&n, Some("claude:atlas:oak")).push(&phone("iPhone").at, "t.o.k").unwrap();
        assert_eq!(push.url, "https://api.sandbox.push.apple.com/3/device/c0ffee");
        let header = |name: &str| push.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        assert_eq!(header("authorization").as_deref(), Some("bearer t.o.k"));
        assert_eq!(header("apns-topic").as_deref(), Some("dev.example.app"));
        assert_eq!((header("apns-push-type").as_deref(), header("apns-priority").as_deref()), (Some("alert"), Some("10")));
        assert_eq!(header("apns-expiration"), Some((NOW + KEPT_FOR).to_string()));
        let body: serde_json::Value = serde_json::from_str(&push.body).unwrap();
        // All but what's sealed, whose letters are random and now and then spell a short word.
        let mut read = body.clone();
        read.as_object_mut().unwrap().remove("sealed");
        let all = format!("{read} {:?}", push.headers);
        for said in ["login", "land it", "oak", "atlas:", "Northwind"] {
            assert!(!all.contains(said), "{said} in {all}");
        }
        assert_eq!((&body["aps"]["alert"]["body"], &body["aps"]["category"]), (&json!(general(false)), &json!("asks")));
        // A Loud session's stop says that, which the phone shows by its kind where it hides the words.
        let stop = Sent { about: About { stopped: true, ..sent(&n, None).about }, ..sent(&n, None) }.push(&phone("iPhone").at, "t").unwrap();
        let stop: serde_json::Value = serde_json::from_str(&stop.body).unwrap();
        assert_eq!((&stop["aps"]["alert"]["body"], &stop["aps"]["category"]), (&json!("A Loud session stopped."), &json!("stopped")));
        // An ordinary one: it rings as any app's does, and goes by your Focus.
        assert_eq!((&body["aps"]["sound"], &body["aps"]["interruption-level"], &body["aps"]["mutable-content"]), (&json!("default"), &json!("active"), &json!(1)));
        assert_eq!(body["mac"], "0123456789");
        // The phone has every machine's sessions, so the link says whose.
        let notice = opened(body["sealed"].as_str().unwrap());
        assert_eq!(notice, Notice { title: "Fix the login".into(), body: "Shall I land it?".into(), link: "codealong://session/@0123456789:claude:atlas:oak".into(), project: "Northwind".into() });
        // Sealed anew each time, though it says the same, and with no session to name it opens Queue.
        let n = asks(None);
        let [a, b] = [0; 2].map(|_| serde_json::from_str::<serde_json::Value>(&sent(&n, None).push(&phone("iPhone").at, "t").unwrap().body).unwrap()["sealed"].as_str().unwrap().to_string());
        assert!(a != b && opened(&a) == opened(&b));
        assert_eq!(opened(&a).link, "codealong://queue");
        // An app from a store, or TestFlight, has the other service's token.
        let store = NotifyMe { sandbox: false, ..phone("iPhone").at };
        assert!(sent(&n, None).push(&store, "t").unwrap().url.starts_with("https://api.push.apple.com/3/device/"));
    }

    #[test]
    fn another_question_of_the_same_session_takes_the_last_ones_place() {
        let n = asks(None);
        let id = |about: Option<&str>, at: &NotifyMe| sent(&n, about).push(at, "t").unwrap().headers.into_iter().find(|(k, _)| k == "apns-collapse-id").map(|(_, v)| v);
        let at = phone("iPhone").at;
        assert_eq!(id(Some("claude:atlas:oak"), &at), id(Some("claude:atlas:oak"), &at));
        assert_ne!(id(Some("claude:atlas:oak"), &at), id(Some("claude:atlas:elm"), &at));
        assert_eq!(id(None, &at), None);
        // Nothing to tell two of your phones are told of the same by, and within Apple's 64 bytes.
        let other = NotifyMe { seal: SEAL.replace("00", "ff"), ..at.clone() };
        assert_ne!(id(Some("claude:atlas:oak"), &at), id(Some("claude:atlas:oak"), &other));
        assert!(id(Some("claude:atlas:oak"), &at).unwrap().len() <= 64);
    }

    #[test]
    fn the_longest_question_fits_in_a_push() {
        // As asknotify.rs cuts them, in characters that take the most room.
        let wide = |n: usize| "👩‍🚀\u{1}".chars().cycle().take(n).collect::<String>();
        let n = Notification { title: wide(100), body: wide(240), link: Some(format!("codealong://session/claude:{}", "a".repeat(200))) };
        assert!(sent(&n, Some("claude:atlas:oak")).push(&phone("iPhone").at, "t").is_ok());
    }

    /// What codealong-ios opens with CryptoKit (its scripts/check-push.sh has the same text): a
    /// change here that this turns up is one the phones out there can't read.
    #[test]
    fn a_notice_is_sealed_as_the_phone_opens_it() {
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &HEXLOWER.decode(SEAL.as_bytes()).unwrap()).unwrap());
        let notice = Notice { title: "Fix the login".into(), body: "Shall I land it?".into(), link: "codealong://queue".into(), project: "Northwind".into() };
        let text = serde_json::to_vec(&notice).unwrap();
        assert_eq!(String::from_utf8_lossy(&text), r#"{"title":"Fix the login","body":"Shall I land it?","link":"codealong://queue","project":"Northwind"}"#);
        assert_eq!(sealed(key, [7; aead::NONCE_LEN], text).unwrap(), "BwcHBwcHBwcHBwcH3XbpxkdeOraGs6LAcsu7gj2d5p+FawTEU8lJWvfny/0eoLZ2J+CTooExDerPJIquYkvVWzU5r3J4nd6MBVWjY4iP9oX02tyrXvv/33D07E+SvHxevfrKdSN0zB8yXrFRPOAoU2TP8LFjy0NVUXI45J8jhmU=");
    }

    #[test]
    fn each_phone_is_told_and_one_without_the_app_is_forgotten() {
        let n = asks(None);
        let phones = [phone("iPhone"), Phone { key: "cd".into(), at: NotifyMe { token: "beef".into(), ..phone("").at }, ..phone("iPad") }];
        let went = |answers: [(u16, &str); 2]| {
            let (asked, gone) = (RefCell::new(0), RefCell::new(Vec::new()));
            let said = sent(&n, None).to(
                &phones,
                &|team| Ok(format!("for {team}")),
                &|push| {
                    assert!(push.headers.contains(&("authorization".into(), "bearer for ATLAS12345".into())));
                    let i = usize::from(push.url.ends_with("/beef"));
                    *asked.borrow_mut() += 1;
                    Ok((answers[i].0, answers[i].1.to_string()))
                },
                &|phone| gone.borrow_mut().push(phone.name.clone()),
            );
            assert_eq!(*asked.borrow(), 2, "one that fails holds back no other");
            (said.map_err(crate::util::words), gone.into_inner())
        };
        const GONE: (u16, &str) = (410, r#"{"reason":"Unregistered","timestamp":1800000000000}"#);
        assert_eq!(went([(200, ""), (200, "")]), (Ok(()), vec![]));
        assert_eq!(went([(200, ""), GONE]), (Ok(()), vec!["iPad".into()]));
        let (said, gone) = went([GONE, GONE]);
        assert!(said.unwrap_err().contains("iPhone or iPad") && gone == ["iPhone", "iPad"]);
        // One that wasn't told is said, though the other was, and it's kept.
        let (said, gone) = went([(200, ""), (400, r#"{"reason":"BadDeviceToken"}"#)]);
        assert!(said.unwrap_err().contains("doesn't know iPad's Codealong") && gone.is_empty());
    }

    #[test]
    fn why_apple_turned_one_down_is_in_words() {
        let phone = phone("iPhone");
        let why = |status, body: &str| match Went::of(status, body, &phone) {
            Went::Refused(why) => why,
            other => panic!("{other:?}"),
        };
        assert!(why(403, r#"{"reason":"BadEnvironmentKeyIdInToken"}"#).contains("isn't for Apple's sandbox service"));
        assert!(why(400, r#"{"reason":"DeviceTokenNotForTopic"}"#).contains("dev.example.app"));
        assert!(why(403, r#"{"reason":"InvalidProviderToken"}"#).contains("(InvalidProviderToken)") && why(403, "").contains("ATLAS12345"));
        assert!(why(503, "<html>busy</html>").contains("(HTTP 503)"));
        assert!(why(500, r#"{"reason":"see https://example.com"}"#).contains("(HTTP 500)"), "only what looks like a reason of Apple's");
    }

    #[test]
    fn apple_knows_this_machine_by_a_token_its_key_signed() {
        let der = made_up();
        let key = Key::new("ABC123DEFG", &der).unwrap();
        let token = key.token("ATLAS12345", NOW).unwrap();
        let (said, signed) = token.rsplit_once('.').unwrap();
        let part = |i: usize| serde_json::from_slice::<serde_json::Value>(&BASE64URL_NOPAD.decode(said.split('.').nth(i).unwrap().as_bytes()).unwrap()).unwrap();
        assert_eq!((part(0), part(1)), (json!({ "alg": "ES256", "kid": "ABC123DEFG" }), json!({ "iss": "ATLAS12345", "iat": NOW })));
        let public = signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, key.pair.public_key().as_ref());
        public.verify(said.as_bytes(), &BASE64URL_NOPAD.decode(signed.as_bytes()).unwrap()).unwrap();
        // Used again for a while, for one team and key, and never past Apple's hour.
        let made = super::token(&key, "ATLAS12345", NOW).unwrap();
        assert_eq!(super::token(&key, "ATLAS12345", NOW + 30 * 60).unwrap(), made);
        assert_ne!(super::token(&key, "ATLAS12345", NOW + 50 * 60).unwrap(), made);
        for wrong in ["", "ABC", "ABC123DEF:"] {
            assert!(Key::new(wrong, &der).is_err());
        }
        assert!(Key::new("ABC123DEFG", b"nothing").is_err());
    }

    #[test]
    fn the_push_key_goes_from_its_file_to_the_secret_store() {
        let dir = crate::fixtures::scratch("push-key");
        std::fs::create_dir_all(&dir).unwrap();
        let der = made_up();
        let lines = BASE64.encode(&der).as_bytes().chunks(64).map(|l| String::from_utf8_lossy(l).into_owned()).collect::<Vec<_>>().join("\n");
        let text = format!("-----BEGIN PRIVATE KEY-----\n{lines}\n-----END PRIVATE KEY-----");
        let file = dir.join("AuthKey_ABC123DEFG.p8");
        std::fs::write(&file, &text).unwrap();
        let kept = std::rc::Rc::new(RefCell::new(String::new()));
        let store = kept.clone();
        crate::procs::stand_in::set(Some(Box::new(move |_, args, input, _| {
            assert!(!args.iter().any(|a| a.contains("ABC123DEFG:")), "never on a command line");
            // `security -i` is handed a command with the secret last, in quotes; `secret-tool` the secret.
            if let Some(input) = input {
                *store.borrow_mut() = input.trim().trim_end_matches('"').rsplit('"').next().unwrap_or_default().to_string();
            }
            Ok(store.borrow().clone())
        })));
        let saved = os::as_if(os::Os::MacOs, || (setup(&file, None).unwrap(), Key::read().map(|k| k.id).unwrap()));
        let renamed = dir.join("push.p8");
        std::fs::copy(&file, &renamed).unwrap();
        let unnamed = os::as_if(os::Os::MacOs, || (setup(&renamed, None).is_err(), setup(&renamed, Some("ZYX987WVUT")).unwrap()));
        std::fs::write(&renamed, "-----BEGIN PRIVATE KEY-----\nc2VjcmV0\n-----END PRIVATE KEY-----").unwrap();
        let bad = os::as_if(os::Os::MacOs, || crate::util::words(setup(&renamed, Some("ZYX987WVUT")).unwrap_err()));
        crate::procs::stand_in::set(None);
        assert_eq!(saved, ("ABC123DEFG".into(), "ABC123DEFG".into()));
        assert_eq!(unnamed, (true, "ZYX987WVUT".into()));
        assert!(!bad.contains("c2Vj") && bad.contains("doesn't hold a push key"));
    }

    /// Reaches Apple for real, telling no phone: `scripts/cargo.sh test apple_answers -- --ignored`.
    #[test]
    #[ignore]
    fn apple_answers() {
        let n = asks(None);
        for sandbox in [true, false] {
            let push = sent(&n, None).push(&NotifyMe { sandbox, token: "00".repeat(32), ..phone("iPhone").at }, "none").unwrap();
            let (status, body) = deliver(&push).unwrap();
            assert_eq!((status, body.contains("InvalidProviderToken")), (403, true), "{body}");
        }
    }
}
