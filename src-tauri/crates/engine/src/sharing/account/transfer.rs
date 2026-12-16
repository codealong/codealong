//! Approve a second computer without putting a reusable secret on the clipboard.
//! Request and response can travel offline. Compare the request on the two screens.
//! Only the requesting process has the ephemeral key to open the response.
use super::*;
use data_encoding::BASE64URL_NOPAD as BASE64;
use ring::{aead, agreement, rand::SystemRandom};
use std::time::{Duration, Instant};

struct Pending {
    secret: agreement::EphemeralPrivateKey,
    started: Instant,
}
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

fn error() -> anyhow::Error { anyhow!("Check the transfer codes or start a new transfer.") }

fn fresh() -> Result<(Pending, Vec<u8>)> {
    let secret = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new()).map_err(|_| error())?;
    let public = secret.compute_public_key().map_err(|_| error())?;
    Ok((Pending { secret, started: Instant::now() }, public.as_ref().to_vec()))
}

fn shared(secret: agreement::EphemeralPrivateKey, peer: &[u8], request: &[u8], response: &[u8]) -> Result<aead::LessSafeKey> {
    let public = agreement::UnparsedPublicKey::new(&agreement::X25519, peer);
    let key = agreement::agree_ephemeral(secret, &public, |material|
        blake3::derive_key("Codealong 2026-12 person transfer v1", &[material, request, response].concat())).map_err(|_| error())?;
    Ok(aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).map_err(|_| error())?))
}

fn decode(input: &str, prefix: &str, size: usize) -> Result<Vec<u8>> {
    ensure!(input.len() <= 200, "Invalid transfer code.");
    let data = BASE64.decode(input.trim().strip_prefix(prefix).ok_or_else(error)?.as_bytes()).map_err(|_| error())?;
    ensure!(data.len() == size, "Invalid transfer code.");
    Ok(data)
}

pub(super) fn request() -> Result<String> {
    let (pending, public) = fresh()?;
    *PENDING.lock().unwrap() = Some(pending);
    Ok(format!("ask1.{}", BASE64.encode(&public)))
}

pub(super) fn approve(keys: &Keys, code: &str) -> Result<String> {
    let request = decode(code, "ask1.", 32)?;
    let (sender, mut response) = fresh()?;
    let key = shared(sender.secret, &request, &request, &response)?;
    // A fresh sender key for every single seal, even for a repeated request.
    let mut ciphertext = keys.seed.to_vec();
    key.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key([0; 12]), aead::Aad::empty(), &mut ciphertext).map_err(|_| error())?;
    response.extend(ciphertext);
    Ok(format!("ok1.{}", BASE64.encode(&response)))
}

pub(super) fn accept(code: &str) -> Result<Keys> {
    let mut data = decode(code, "ok1.", 80)?;
    let pending = PENDING.lock().unwrap().take().ok_or_else(error)?;
    ensure!(pending.started.elapsed() < Duration::from_secs(600), "Transfer expired. Start again.");
    let request = pending.secret.compute_public_key().map_err(|_| error())?;
    let (response, ciphertext) = data.split_at_mut(32);
    let key = shared(pending.secret, response, request.as_ref(), response)?;
    let seed = key.open_in_place(aead::Nonce::assume_unique_for_key([0; 12]), aead::Aad::empty(), ciphertext).map_err(|_| error())?;
    Ok(Keys::new(seed.try_into().map_err(|_| error())?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_original_request_can_open_one_approval_once() {
        let k = Keys::new([9; 32]);
        let first = request().unwrap();
        let reply = approve(&k, &first).unwrap();
        assert_ne!(reply, approve(&k, &first).unwrap());
        assert_eq!(accept(&reply).unwrap().pin.uuid, k.pin.uuid);
        assert!(accept(&reply).is_err());
        request().unwrap();
        assert!(accept(&reply).is_err());
        let response = approve(&k, &request().unwrap()).unwrap();
        PENDING.lock().unwrap().as_mut().unwrap().started -= Duration::from_secs(601);
        assert!(accept(&response).is_err());
        assert!(approve(&k, "ask1.AA").is_err());
    }
}
