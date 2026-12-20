//! Antigravity sign-in detection, plan usage meters, and Cloud Code telemetry.

use super::*;
use super::{has_cli, Antigravity};
use crate::config::AccountCfg;

/* ---- The sign-in and plan usage ---- */

/// Where `agy` 1.3.4 keeps the sign-in it shares with the app, in the login keychain.
const KEYCHAIN_SERVICE: &str = "gemini";
const KEYCHAIN_ACCOUNT: &str = "antigravity";
/// The file store `agy`'s `compositeTokenStorage` mirrors its sign-in into inside its folder (and
/// falls back to when the keychain is unavailable or the token exceeds its size limit).
const OAUTH_TOKEN_FILE: &str = "antigravity-oauth-token";
/// The token file, beside the folders under ~/.gemini, that the sign-in was before `agy` moved
/// it into the keychain.
const TOKEN_FILE: &str = "jetski-standalone-oauth-token";
/// A locked keychain can hold `security` at a prompt; don't wait on it forever.
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(10);
/// A usage read takes two seconds or so. One still going after this is stuck: signed out, `agy`
/// waits for a sign-in in the browser rather than exit.
const USAGE_TIMEOUT: Duration = Duration::from_secs(30);

fn has_keychain() -> bool {
    crate::os::current() == crate::os::Os::MacOs && crate::os::secrets::keychain_has(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, KEYCHAIN_TIMEOUT)
}

fn read_keychain() -> Option<String> {
    (crate::os::current() == crate::os::Os::MacOs)
        .then(|| crate::os::secrets::keychain_read(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, KEYCHAIN_TIMEOUT))
        .flatten()
}

/// Decodes a `StoredToken` blob from either go-keyring (`go-keyring-base64:` / `-encoded:` hex)
/// or a plain JSON token file (`antigravity-oauth-token`, `jetski-standalone-oauth-token`).
pub(super) fn decode_token_blob(raw: &str) -> Option<Value> {
    let raw = raw.trim();
    let bytes = match (raw.strip_prefix("go-keyring-base64:"), raw.strip_prefix("go-keyring-encoded:")) {
        (Some(b64), _) => data_encoding::BASE64.decode(b64.as_bytes()).ok(),
        (_, Some(hex)) => data_encoding::HEXLOWER_PERMISSIVE.decode(hex.as_bytes()).ok(),
        _ => Some(raw.as_bytes().to_vec()),
    };
    bytes.and_then(|b| serde_json::from_slice(&b).ok())
}

/// The signed-in Google account email carried in a decoded `StoredToken`: `id_token_email` as
/// current `agy` writes it, else the `email` claim of `id_token` (a JWT, in older token blobs).
pub(super) fn token_email(v: &Value) -> Option<String> {
    if let Some(email) = v.get("id_token_email").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        return Some(email.to_string());
    }
    let jwt = v.get("id_token").and_then(Value::as_str)?;
    let payload = jwt.split('.').nth(1)?;
    let bytes = data_encoding::BASE64URL_NOPAD.decode(payload.trim_end_matches('=').as_bytes()).ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    claims.get("email").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The active `antigravity-oauth-token` mirror inside `home`'s folders (preferring the most
/// recently modified one, breaking ties toward the CLI folder).
fn oauth_token_file(home: &Path) -> Option<PathBuf> {
    folders(home)
        .into_iter()
        .filter_map(|f| {
            let p = f.path.join(OAUTH_TOKEN_FILE);
            p.is_file().then(|| (crate::util::mtime_ms(&p).unwrap_or(0), f.cli, p))
        })
        .max_by_key(|(mtime, cli, _)| (*mtime, *cli))
        .map(|(_, _, p)| p)
}

fn legacy_token_file(home: &Path) -> Option<PathBuf> {
    home.parent().map(|p| p.join(TOKEN_FILE)).filter(|p| p.is_file())
}

fn read_file_email(path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    token_email(&decode_token_blob(&raw)?)
}

/// The signed-in email from `antigravity-oauth-token` alone: fast, keychain-free, and never reads
/// a potentially stale legacy `jetski-standalone-oauth-token`.
pub(super) fn local_oauth_email(home: &Path) -> Option<String> {
    read_file_email(&oauth_token_file(home)?)
}

/// Whether the account kept in `home` is signed in, and its email when a local token file says so
/// without reading any keychain secret.
pub(super) fn signed_in_info(home: &Path) -> (bool, Option<String>) {
    signed_in_info_with(home, has_keychain)
}

fn signed_in_info_with(home: &Path, keychain_present: impl FnOnce() -> bool) -> (bool, Option<String>) {
    if let Some(path) = oauth_token_file(home) {
        return (true, read_file_email(&path));
    }
    if keychain_present() {
        return (true, None);
    }
    if let Some(legacy) = legacy_token_file(home) {
        return (true, read_file_email(&legacy));
    }
    (false, None)
}

/// Whether the account kept in `home` is signed in: the token file is there, or the keychain
/// holds the sign-in. Reads no secret.
pub(super) fn signed_in(home: &Path) -> bool {
    oauth_token_file(home).is_some() || legacy_token_file(home).is_some() || has_keychain()
}

/// The signed-in email for an accepted usage reading: prefers the local `antigravity-oauth-token`
/// mirror, then the keychain, and falls back to the legacy file only when neither exists.
fn usage_email(home: &Path) -> Option<String> {
    usage_email_with(home, read_keychain)
}

fn usage_email_with(home: &Path, keychain: impl FnOnce() -> Option<String>) -> Option<String> {
    if let Some(path) = oauth_token_file(home) {
        if let Some(email) = read_file_email(&path) {
            return Some(email);
        }
        return keychain().as_deref().and_then(decode_token_blob).as_ref().and_then(token_email);
    }
    if let Some(raw) = keychain() {
        return decode_token_blob(&raw).as_ref().and_then(token_email);
    }
    legacy_token_file(home).as_deref().and_then(read_file_email)
}

/// Where `agy` logs a usage read: one file, written over each time. Left to itself, each run
/// leaves a log of its own in the command line's folder, so a read every couple of minutes would
/// pile them up there.
pub(super) fn usage_log() -> PathBuf {
    crate::config::logs_dir().join("agy-usage.log")
}

/// An account's plan usage, from the command line's `/usage` in a print run, which answers
/// without taking a turn, spends no quota and leaves no conversation behind (`agy` 1.1.11 on).
/// Blocks for a few seconds; call it off the engine thread.
pub fn read_usage(account: &AccountCfg, now: i64) -> crate::model::Usage {
    let mut u = crate::model::Usage { loading: false, ..crate::usage::loading(account) };
    let cli = cli_command(account);
    if !signed_in(&account.home_path()) {
        u.error = Some(format!("Not signed in: run {} once to sign in", code(cli)));
        u.needs_sign_in = true;
        return u;
    }
    let log = usage_log();
    let _ = std::fs::create_dir_all(log.parent().unwrap_or(Path::new("/tmp")));
    // Through a shell, as `models` asks: an account's command may set variables first.
    let command = format!("{cli} -p /usage --output-format json --log-file {}", crate::util::sh_quote(&log.to_string_lossy()));
    kept_mode::keep(&account.home_path());
    let answer = match procs::sh().and_then(|sh| procs::run_in(&sh, &["-c", &command], &crate::util::home(), &[], "", USAGE_TIMEOUT)) {
        Ok(out) => usage_answer(&out.out),
        Err(_) => UsageAnswer::Failed(format!("{} didn't answer in {} seconds", code(cli), USAGE_TIMEOUT.as_secs())),
    };
    match answer {
        UsageAnswer::Limits(meters) => {
            u.as_of = Some(now);
            if meters.is_empty() {
                u.error = Some("This plan doesn't report usage limits.".to_string());
            }
            u.meters = meters;
            u.signed_in_as = usage_email(&account.home_path()).map(|email| crate::model::SignedInAs { email: Some(email), ..Default::default() });
        }
        UsageAnswer::SignedOut => {
            u.error = Some(format!("Sign-in expired: run {} once to sign in again", code(cli)));
            u.needs_sign_in = true;
        }
        UsageAnswer::Failed(why) => u.error = Some(format!("Couldn't read usage: {why}")),
    }
    u
}

#[derive(Debug, PartialEq)]
pub(super) enum UsageAnswer {
    Limits(Vec<crate::model::Meter>),
    SignedOut,
    Failed(String),
}

/// What a print run's `/usage` printed: `{status, error, command: {name, data: {groups}}}` on one
/// line, `status` `SUCCESS` or `ERROR`.
pub(super) fn usage_answer(out: &str) -> UsageAnswer {
    // The answer is its last line; anything before it isn't the command's.
    let Some(v) = out.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok().filter(Value::is_object)) else {
        return UsageAnswer::Failed("unexpected response".into());
    };
    if v.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        let why = v.get("error").and_then(Value::as_str).unwrap_or("it failed");
        // What a run that couldn't sign in says.
        if why.contains("authentication") {
            return UsageAnswer::SignedOut;
        }
        return UsageAnswer::Failed(one_line(why, 120));
    }
    UsageAnswer::Limits(usage_meters(&v))
}

/// A meter for each of the answer's limits, `command.data.groups[].buckets[]`: each group of
/// models shares a limit, `{id, window, remaining_fraction, reset_time}`, weekly as seen.
pub(super) fn usage_meters(v: &Value) -> Vec<crate::model::Meter> {
    let mut out = Vec::new();
    for g in v.pointer("/command/data/groups").and_then(Value::as_array).into_iter().flatten() {
        let name = group_label(g.get("name").and_then(Value::as_str).unwrap_or_default());
        if name.is_empty() {
            continue;
        }
        for b in g.get("buckets").and_then(Value::as_array).into_iter().flatten() {
            let Some(left) = b.get("remaining_fraction").and_then(Value::as_f64) else { continue };
            let window = b.get("window").and_then(Value::as_str).unwrap_or("weekly");
            let percent = ((1.0 - left) * 100.0).clamp(0.0, 100.0);
            out.push(crate::model::Meter {
                key: if window == "weekly" { format!("model:{name}") } else { format!("model:{name}:{window}") },
                label: name.clone(),
                window: format!("{}, {name} models", crate::usage::title(window)),
                percent,
                // An untouched limit's reset is a week from whenever it's asked, so it says nothing.
                resets_at: if left < 1.0 { b.get("reset_time").and_then(Value::as_str).and_then(parse_rfc3339_ms) } else { None },
                severity: crate::usage::severity(None, percent),
                model: Some(name.clone()),
            });
        }
    }
    out
}

/// A group's name for the bar: `Gemini Models` is `Gemini`, `Claude and GPT models` is
/// `Claude & GPT`.
pub(super) fn group_label(name: &str) -> String {
    let name = name.trim();
    let cut = name.len().checked_sub(" models".len()).filter(|&i| name.get(i..).is_some_and(|end| end.eq_ignore_ascii_case(" models"))).map_or(name, |i| &name[..i]);
    cut.trim().replace(" and ", " & ")
}

/* ---- Enable Telemetry ---- */

/// Google's API behind Antigravity's account settings, where Enable Telemetry is kept: on, Google
/// collects the account's interactions "for use in evaluating, developing, and improving
/// Antigravity and models that support Antigravity", and Antigravity's terms say to opt out of
/// that in its settings. The app (2.23.0's language server) and `agy` 1.3.4 read it here as they
/// start (`fetchUserInfo`, `{}`, answered with `userSettings {telemetryEnabled,
/// marketingEmailsEnabled, userDataCollectionForceDisabled}`, fields that are false left out)
/// and change it with `setUserSettings {userSettings}`, which has no update mask, so what's
/// there is sent back with it. A running copy keeps the old value until it starts again.
const CLOUD_CODE: &str = "https://daily-cloudcode-pa.googleapis.com/v1internal";
/// Google turns away a call whose User-Agent doesn't say Antigravity (403, "The caller does not
/// have permission"), whatever its sign-in; one that names Codealong and says Antigravity is
/// let through (2026-10-13).
fn telemetry_agent() -> String {
    format!("User-Agent: codealong/{} (antigravity)", crate::APP_VERSION)
}

/// The access token in the keychain's sign-in, which `agy` refreshes as it runs (Codealong
/// never does, and never writes the item): go-keyring's `go-keyring-base64:` (or `-encoded:`,
/// hex) and JSON `{token: {access_token, expiry}, …}`. None when it's missing or has expired.
pub(super) fn access_token() -> Option<Result<String, &'static str>> {
    let raw = read_keychain()?;
    let v = decode_token_blob(&raw)?;
    let token = v.pointer("/token/access_token").and_then(Value::as_str).filter(|t| !t.is_empty())?;
    let expired = v.pointer("/token/expiry").and_then(Value::as_str).and_then(parse_rfc3339_ms).is_some_and(|t| t <= crate::util::now_ms() + 60_000);
    Some(if expired { Err("expired") } else { Ok(token.to_string()) })
}

pub(super) fn cloud_code(token: &str, method: &str, body: &Value) -> Result<Value, String> {
    let headers = [format!("Authorization: Bearer {token}"), telemetry_agent()];
    let reply = crate::http::call("POST", &format!("{CLOUD_CODE}:{method}"), &headers, Some(body), Duration::from_secs(15))?;
    match reply.status {
        200..=299 => reply.json().ok_or_else(|| "unexpected response".to_string()),
        401 => Err("the sign-in has expired".to_string()),
        other => Err(format!("HTTP {other}")),
    }
}

/// Where the account stands from `fetchUserInfo`'s answer.
pub(super) fn telemetry_training(account: &AccountCfg, v: &Value) -> crate::training::Training {
    use crate::training::{State, Training};
    let set = |name: &str| v.pointer(&format!("/userSettings/{name}")).and_then(Value::as_bool) == Some(true);
    if set("userDataCollectionForceDisabled") {
        Training::new(account, State::Off, "Google keeps data collection off for this account: its organization's terms apply.")
    } else if set("telemetryEnabled") {
        Training::new(account, State::On, "Enable Telemetry is on: Google may collect this account's Antigravity interactions to improve Antigravity and the models behind it. It's in Antigravity's Settings › Account, and agy's /config.").stoppable()
    } else {
        Training::new(account, State::Off, "Enable Telemetry is off in Antigravity's account settings.")
    }
}

pub(super) fn read_telemetry(account: &AccountCfg) -> crate::training::Training {
    use crate::training::Training;
    let cli = cli_command(account);
    match access_token() {
        None => Training::unknown(account, format!("Not signed in: run {} once to sign in.", code(cli))),
        Some(Err(_)) => Training::unknown(account, format!("Its sign-in needs refreshing, which {} does as it runs.", code(cli))),
        Some(Ok(token)) => match cloud_code(&token, "fetchUserInfo", &serde_json::json!({})) {
            Ok(v) => telemetry_training(account, &v),
            Err(why) => Training::unknown(account, format!("Couldn't read its account settings: {why}.")),
        },
    }
}

pub(super) fn stop_telemetry(account: &AccountCfg) -> anyhow::Result<()> {
    let cli = cli_command(account);
    let token = match access_token() {
        Some(Ok(t)) => t,
        Some(Err(_)) => anyhow::bail!("{}'s sign-in needs refreshing: run {} once, then try again.", account.name, code(cli)),
        None => anyhow::bail!("{} isn't signed in: run {} once to sign in.", account.name, code(cli)),
    };
    let now = cloud_code(&token, "fetchUserInfo", &serde_json::json!({})).map_err(|why| anyhow::anyhow!("Couldn't read {}'s account settings: {why}.", account.name))?;
    let emails = now.pointer("/userSettings/marketingEmailsEnabled").and_then(Value::as_bool).unwrap_or(false);
    let body = serde_json::json!({ "userSettings": { "telemetryEnabled": false, "marketingEmailsEnabled": emails } });
    cloud_code(&token, "setUserSettings", &body).map_err(|why| anyhow::anyhow!("Couldn't turn off Enable Telemetry for {}: {why}.", account.name))?;
    Ok(())
}

impl crate::harness::Limits for Antigravity {
    /// The quotas are read through the command line (`read_usage`); without it they're only
    /// in the app.
    fn no_limits(&self, account: &AccountCfg) -> Option<&'static str> {
        (!has_cli(account, &crate::util::home())).then_some("Antigravity shows its quotas in the app. With its command line, agy, installed, Codealong shows them here.")
    }

    fn polls_usage(&self, account: &AccountCfg) -> bool {
        has_cli(account, &crate::util::home())
    }

    fn read_usage(&self, account: &AccountCfg, now: i64) -> crate::model::Usage {
        read_usage(account, now)
    }
}

impl crate::harness::Training for Antigravity {
    /// Enable Telemetry, in the account's settings on Google's servers, which the app and `agy`
    /// share.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        read_telemetry(account)
    }

    fn stop_training(&self, account: &AccountCfg) -> anyhow::Result<()> {
        stop_telemetry(account)
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Accounts as _;
    use serde_json::json;

    /// What Google let through (2026-10-13), with the app's version as tauri.conf.json gives it,
    /// not this crate's own.
    #[test]
    fn telemetry_agent_names_the_apps_version() {
        let conf: Value = serde_json::from_str(include_str!("../../../../tauri.conf.json")).unwrap();
        let version = conf["version"].as_str().unwrap();
        assert_eq!(telemetry_agent(), format!("User-Agent: codealong/{version} (antigravity)"));
    }

    fn fake_jwt(payload: &Value) -> String {
        let head = data_encoding::BASE64URL_NOPAD.encode(br#"{"alg":"RS256"}"#);
        let body = data_encoding::BASE64URL_NOPAD.encode(payload.to_string().as_bytes());
        format!("{head}.{body}.sig")
    }

    fn antigravity_account(home: &Path) -> AccountCfg {
        AccountCfg {
            name: "antigravity".into(),
            harness: "antigravity".into(),
            home: home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        }
    }

    #[test]
    fn token_email_reads_id_token_email_and_falls_back_to_jwt_claim() {
        let current = json!({ "id_token_email": "  ada@example.com  ", "id_token": fake_jwt(&json!({ "email": "old@example.com" })) });
        assert_eq!(token_email(&current).as_deref(), Some("ada@example.com"));

        let legacy = json!({ "id_token": fake_jwt(&json!({ "sub": "123", "email": "legacy@example.com" })) });
        assert_eq!(token_email(&legacy).as_deref(), Some("legacy@example.com"));

        let blank_email = json!({ "id_token_email": "   ", "id_token": fake_jwt(&json!({ "email": "fallback@example.com" })) });
        assert_eq!(token_email(&blank_email).as_deref(), Some("fallback@example.com"));

        assert_eq!(token_email(&json!({ "id_token": "not-a-jwt" })), None);
        assert_eq!(token_email(&json!({})), None);
    }

    #[test]
    fn decode_token_blob_handles_plain_json_and_go_keyring_encodings() {
        let raw = r#"{"id_token_email":"ada@example.com"}"#;
        let b64 = format!("go-keyring-base64:{}", data_encoding::BASE64.encode(raw.as_bytes()));
        let hex = format!("go-keyring-encoded:{}", data_encoding::HEXLOWER.encode(raw.as_bytes()));
        for blob in [raw.to_string(), b64, hex] {
            let v = decode_token_blob(&blob).expect("decodes blob");
            assert_eq!(token_email(&v).as_deref(), Some("ada@example.com"));
        }
    }

    #[test]
    fn signed_in_info_and_local_sign_in_read_sibling_cli_oauth_file_without_keychain() {
        let root = crate::store::test_dir("antigravity-oauth-email");
        let app_dir = root.join(APP_DIR);
        let cli_dir = root.join(CLI_DIR);
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&cli_dir).unwrap();

        // A stale legacy token beside the folders must not win over the active mirror.
        std::fs::write(root.join(TOKEN_FILE), json!({ "id_token": fake_jwt(&json!({ "email": "stale@example.com" })) }).to_string()).unwrap();
        std::fs::write(cli_dir.join(OAUTH_TOKEN_FILE), json!({ "id_token_email": "active@example.com" }).to_string()).unwrap();

        // `signed_in_info_with` should never need to touch the keychain once `antigravity-oauth-token` exists.
        assert_eq!(signed_in_info_with(&app_dir, || panic!("should not check keychain")), (true, Some("active@example.com".into())));

        // `Adapter::local_sign_in` reads the same active file and never touches the keychain.
        let local = super::super::Antigravity.local_sign_in(&antigravity_account(&app_dir)).expect("local sign-in");
        assert_eq!(local.said.email.as_deref(), Some("active@example.com"));
        assert_eq!(local.identity, "active@example.com");

        // An account pointing straight at `antigravity-cli` reads it too.
        let cli_local = super::super::Antigravity.local_sign_in(&antigravity_account(&cli_dir)).expect("cli local sign-in");
        assert_eq!(cli_local.said.email.as_deref(), Some("active@example.com"));
    }

    #[test]
    fn signed_in_info_and_usage_email_avoid_stale_legacy_when_keychain_is_active() {
        let root = crate::store::test_dir("antigravity-stale-legacy");
        let app_dir = root.join(APP_DIR);
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(root.join(TOKEN_FILE), json!({ "id_token": fake_jwt(&json!({ "email": "stale@example.com" })) }).to_string()).unwrap();

        // Without `antigravity-oauth-token`, `local_sign_in` stays None so it neither touches the
        // keychain nor labels a newer keychain sign-in with a stale legacy file's email.
        assert!(super::super::Antigravity.local_sign_in(&antigravity_account(&app_dir)).is_none());

        // With keychain present, `signed_in_info` reports signed in without reading a secret or
        // trusting the stale legacy file.
        assert_eq!(signed_in_info_with(&app_dir, || true), (true, None));
        // Without keychain, the legacy file is the only sign-in.
        assert_eq!(signed_in_info_with(&app_dir, || false), (true, Some("stale@example.com".into())));

        // In `read_usage`, the keychain takes priority over the legacy file.
        let kc_json = json!({ "id_token_email": "keychain@example.com" }).to_string();
        let kc_blob = format!("go-keyring-base64:{}", data_encoding::BASE64.encode(kc_json.as_bytes()));
        assert_eq!(usage_email_with(&app_dir, || Some(kc_blob)).as_deref(), Some("keychain@example.com"));
        // Without keychain, `usage_email` falls back to the legacy JWT.
        assert_eq!(usage_email_with(&app_dir, || None).as_deref(), Some("stale@example.com"));
    }

    #[test]
    fn signed_in_info_returns_false_when_no_token_or_keychain_exists() {
        let root = crate::store::test_dir("antigravity-signed-out");
        let app_dir = root.join(APP_DIR);
        std::fs::create_dir_all(&app_dir).unwrap();
        assert_eq!(signed_in_info_with(&app_dir, || false), (false, None));
        assert_eq!(usage_email_with(&app_dir, || None), None);
    }
}

