//! Local person identity. The only long-lived secret is a random recovery seed in
//! the OS credential store. The UUID and signing generation are a public pin. A
//! locked store, damaged pin or failed write must never silently replace a person.
use std::{sync::Mutex, time::{Duration, Instant}};
use anyhow::{anyhow, bail, ensure, Result};
use data_encoding::BASE32_NOPAD;
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use crate::{config, os, store};

mod transfer;
pub mod vault;
const SERVICE: &str = "Codealong person";
static CACHE: Mutex<Cache> = Mutex::new(Cache { current: None, failed: None });

#[derive(Default)]
struct Cache {
    current: Option<Keys>,
    failed: Option<(Instant, String)>,
}

impl Cache {
    // A locked keychain is one failure on this machine. Retrying once per
    // room on every heartbeat would leave a queue of blocked sync workers.
    fn obtain(&mut self, background: bool, now: impl Fn() -> Instant, load: impl FnOnce() -> Result<Keys>) -> Result<&mut Keys> {
        if let Some((until, message)) = &self.failed {
            if background && now() < *until { bail!("{message}"); }
        }
        if self.current.is_none() {
            match load() {
                Ok(keys) => self.install(keys),
                Err(error) => {
                    self.failed = Some((now() + Duration::from_secs(30), error.to_string()));
                    return Err(error);
                }
            }
        }
        Ok(self.current.as_mut().unwrap())
    }

    fn install(&mut self, keys: Keys) {
        self.current = Some(keys);
        self.failed = None;
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Pin {
    uuid: String,
    generation: i64,
    #[serde(default)]
    used: bool,
}

#[derive(Clone)]
pub(super) struct Keys {
    seed: [u8; 32],
    pin: Pin,
}

fn pin_path() -> std::path::PathBuf { config::support_dir().join("person.json") }

fn save(pin: &Pin) -> Result<()> {
    store::write_private_synced(&pin_path(), serde_json::to_vec(pin)?)
}

impl Keys {
    pub(super) fn new(seed: [u8; 32]) -> Self {
        let id = blake3::derive_key("Codealong 2026-12 person UUID v1", &seed);
        let uuid = uuid::Builder::from_random_bytes(id[..16].try_into().unwrap()).into_uuid().to_string();
        Self { seed, pin: Pin { uuid, generation: 1, used: false } }
    }

    pub(super) fn generation(&self) -> i64 { self.pin.generation }

    // Include the creator even though room ids are random. A second host can
    // deliberately reuse a room id. Never publish the UUID or a global public key.
    pub(super) fn authority(&self, host: &str, room: &str) -> SecretKey {
        let input = [&self.seed[..], host.as_bytes(), room.as_bytes()].concat();
        SecretKey::from_bytes(&blake3::derive_key("Codealong 2026-12 project person v1", &input))
    }

    pub(super) fn signer(&self, host: &str, room: &str, device: &str) -> SecretKey {
        let input = [&self.seed[..], host.as_bytes(), room.as_bytes(), device.as_bytes(), &self.generation().to_be_bytes()].concat();
        SecretKey::from_bytes(&blake3::derive_key("Codealong 2026-12 device identity signer v1", &input))
    }

    fn code(&self) -> String {
        let checksum = blake3::derive_key("Codealong 2026-12 recovery check v1", &self.seed);
        let payload = BASE32_NOPAD.encode(&[&self.seed[..], &checksum[..4]].concat());
        let groups: Vec<_> = payload.as_bytes().chunks(6).map(|s| std::str::from_utf8(s).unwrap()).collect();
        format!("CA1-{}", groups.join("-"))
    }

    fn decode(text: &str) -> Option<Self> {
        if text.len() > 256 { return None; }
        let code = text.trim().to_ascii_uppercase().replace(['-', ' ', '\n', '\r'], "");
        let bytes = BASE32_NOPAD.decode(code.strip_prefix("CA1")?.as_bytes()).ok()?;
        let keys = Self::new(bytes.get(..32)?.try_into().ok()?);
        (keys.code().replace('-', "") == code).then_some(keys)
    }

    fn check(mut self, pin: Option<Pin>, active: bool, expected: Option<&str>) -> Result<Self> {
        if let Some(id) = expected {
            // A vault unlock can take long enough for another window to change identity.
            // A failed initial keychain read can only recover the pinned person.
            let current = pin.as_ref().map(|p| p.uuid.as_str()).unwrap_or_default();
            if id.is_empty() {
                ensure!(current.is_empty() || current == self.pin.uuid,
                    "This computer belongs to a different person. Choose that person’s backup or use Restore with code.");
            } else {
                ensure!(current == id, "Your identity changed. Open settings again.");
            }
        }
        if let Some(p) = pin {
            ensure!(p.generation > 0, "Invalid identity version.");
            if p.uuid == self.pin.uuid { self.pin = p; }
            else { ensure!(!p.used || !active, "Leave this computer’s independent teams before switching identities."); }
        }
        Ok(self)
    }

    fn install(&self) -> Result<()> {
        let code = self.code();
        os::secrets::save(SERVICE, &code).map_err(|_| anyhow!("Couldn’t save the identity in the keychain."))?;
        ensure!(os::secrets::read(SERVICE).as_ref() == Some(&code), "The keychain didn’t keep the identity.");
        save(&self.pin)
    }

    fn load() -> Result<Self> {
        let pin = store::read::<Pin>(&pin_path(), "person identity")?;
        if let Some(text) = os::secrets::read(SERVICE) {
            let keys = Self::decode(&text).ok_or_else(|| anyhow!("Couldn’t read the identity. Restore it from a backup."))?;
            ensure!(pin.as_ref().is_none_or(|p| p.uuid == keys.pin.uuid), "The keychain identity changed. Restore the original.");
            if pin.is_none() { save(&keys.pin)?; }
            return keys.check(pin, true, None);
        }
        ensure!(pin.is_none() && !os::secrets::has(SERVICE), "Unlock the keychain or restore your identity.");
        let keys = Self::new(SecretKey::generate().to_bytes());
        keys.install()?;
        Ok(keys)
    }
}

// Never ask the keychain under the project network lock.
pub(super) fn keys(used: bool) -> Result<Keys> {
    ensure!(!os::in_tests(), "No real identity in tests.");
    let mut cache = if used {
        CACHE.try_lock().map_err(|_| anyhow!("The keychain is busy. Retrying."))?
    } else { CACHE.lock().unwrap() };
    let keys = cache.obtain(used, Instant::now, Keys::load)?;
    if used && !keys.pin.used {
        let mut pin = keys.pin.clone();
        pin.used = true;
        save(&pin)?;
        keys.pin = pin;
    }
    Ok(keys.clone())
}

#[derive(Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PersonAction {
    View,
    Reveal { uuid: String },
    Restore { code: String },
    Rotate { uuid: String },
    Request,
    Approve { uuid: String, request: String },
    Accept { reply: String },
}

#[derive(Serialize, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PersonStatus {
    uuid: String,
    generation: i64,
    used: bool,
    // Only returned for an explicit reveal or transfer, never on a team feed.
    value: Option<String>,
}

fn restore(keys: Keys, expected: Option<&str>) -> Result<Keys> {
    let mut cache = CACHE.lock().unwrap();
    let pin = store::read::<Pin>(&pin_path(), "person identity")?;
    let keys = keys.check(pin, super::network::has_memberships()?, expected)?;
    keys.install()?;
    cache.install(keys.clone());
    Ok(keys)
}

pub fn act(action: PersonAction) -> Result<PersonStatus> {
    ensure!(!os::in_tests(), "No real identity in tests.");
    use PersonAction::*;
    let mut value = None;
    let keys = match action {
        Request => return Ok(PersonStatus { value: Some(transfer::request()?), ..Default::default() }),
        Accept { reply } => restore(transfer::accept(&reply)?, None)?,
        Restore { code } => restore(Keys::decode(&code).ok_or_else(|| anyhow!("Check the recovery code and try again."))?, None)?,
        View => keys(false)?,
        Reveal { ref uuid } | Rotate { ref uuid } | Approve { ref uuid, .. } => {
            let mut current = keys(false)?;
            ensure!(&current.pin.uuid == uuid, "Your identity changed. Open settings again.");
            match action {
                Rotate { .. } => {
                    let mut cache = CACHE.lock().unwrap();
                    let Some(k) = cache.current.as_mut().filter(|k| k.pin.uuid == *uuid) else { bail!("Open settings again."); };
                    let mut pin = k.pin.clone();
                    pin.generation = pin.generation.checked_add(1).ok_or_else(|| anyhow!("Identity version exhausted."))?;
                    save(&pin)?;
                    k.pin = pin;
                    current = k.clone();
                }
                Reveal { .. } => value = Some(current.code()),
                Approve { request, .. } => value = Some(transfer::approve(&current, &request)?),
                _ => unreachable!(),
            }
            current
        }
    };
    status(keys, value)
}

fn status(keys: Keys, value: Option<String>) -> Result<PersonStatus> {
    Ok(PersonStatus { uuid: keys.pin.uuid, generation: keys.pin.generation, used: keys.pin.used && super::network::has_memberships()?, value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rooms_share_one_failed_lookup_but_settings_and_restore_can_retry_now() {
        let mut cache = Cache::default();
        let start = Instant::now();
        let locked = || Err(anyhow!("Keychain unavailable"));
        assert!(cache.obtain(true, || start, locked).is_err());
        assert!(cache.obtain(true, || start + Duration::from_secs(29), || panic!("retried early")).is_err());
        assert!(cache.obtain(true, || start + Duration::from_secs(30), || Ok(Keys::new([1;32]))).is_ok());
        let mut cache = Cache::default();
        assert!(cache.obtain(true, || start, locked).is_err());
        assert!(cache.obtain(false, || start, || Ok(Keys::new([2;32]))).is_ok());
        let mut cache = Cache::default();
        assert!(cache.obtain(true, || start, locked).is_err());
        cache.install(Keys::new([3;32]));
        assert!(cache.obtain(true, || start, || panic!("restore already installed")).is_ok());
    }

    #[test]
    fn vault_restore_checks_the_local_person_again_after_unlocking() {
        let original = Keys::new([1;32]);
        let selected = Keys::new([2;32]);
        let newer = Keys::new([3;32]);
        let expected = Some(original.pin.uuid.as_str());
        assert!(selected.clone().check(Some(newer.pin), false, expected).is_err());
        assert!(selected.clone().check(None, false, expected).is_err());
        assert!(selected.clone().check(Some(original.pin.clone()), false, expected).is_ok());
        assert!(selected.clone().check(Some(original.pin.clone()), false, Some("")).err().unwrap().to_string().contains("Choose that person"));
        assert!(original.clone().check(Some(original.pin), true, Some("")).is_ok());
    }

    #[test]
    fn recovery_and_rotation_preserve_the_person_but_never_another_projects_key() {
        let mut k = Keys::new([7; 32]);
        let id = k.pin.uuid.clone();
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
        let code = k.code();
        let restored = Keys::decode(&code.to_lowercase()).unwrap();
        assert_eq!(restored.pin.uuid, id);
        assert!(Keys::decode(&code[..code.len()-2]).is_none());
        let mut damaged = code.clone();
        damaged.replace_range(4..5, if &code[4..5] == "A" { "B" } else { "A" });
        assert!(Keys::decode(&damaged).is_none());
        let room = k.authority("host", "one").public();
        let signer = k.signer("host", "one", "mac").public();
        k.pin.generation += 1;
        assert_eq!(room, k.authority("host", "one").public());
        assert_ne!(room, k.authority("host", "two").public());
        assert_ne!(room, k.authority("other", "one").public());
        assert_ne!(signer, k.signer("host", "one", "mac").public());
        assert_ne!(signer, restored.signer("host", "one", "mini").public());
        k.pin.used = true;
        assert!(Keys::new([8;32]).check(Some(k.pin.clone()), true, None).is_err());
        assert!(Keys::new([8;32]).check(Some(k.pin.clone()), false, None).is_ok());
        assert_eq!(restored.check(Some(k.pin), true, None).unwrap().generation(), 2);
    }
}
