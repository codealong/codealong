//! Antigravity sign-in detection, plan usage meters, and Cloud Code telemetry.

use super::*;

/* ---- The sign-in and plan usage ---- */

/// Where `agy` 1.3.4 keeps the sign-in it shares with the app, in the login keychain.
const KEYCHAIN_SERVICE: &str = "gemini";
const KEYCHAIN_ACCOUNT: &str = "antigravity";
/// The token file, beside the folders under ~/.gemini, that the sign-in was before `agy` moved
/// it into the keychain.
const TOKEN_FILE: &str = "jetski-standalone-oauth-token";
/// A locked keychain can hold `security` at a prompt; don't wait on it forever.
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(10);
/// A usage read takes two seconds or so. One still going after this is stuck: signed out, `agy`
/// waits for a sign-in in the browser rather than exit.
const USAGE_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether the account kept in `home` is signed in: the keychain holds the sign-in, or the token
/// file is there. Reads no secret.
pub(super) fn signed_in(home: &Path) -> bool {
    home.parent().is_some_and(|p| p.join(TOKEN_FILE).is_file())
        || crate::os::secrets::keychain_has(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, KEYCHAIN_TIMEOUT)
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
const TELEMETRY_AGENT: &str = concat!("User-Agent: codealong/", env!("CODEALONG_VERSION"), " (antigravity)");

/// The access token in the keychain's sign-in, which `agy` refreshes as it runs (Codealong
/// never does, and never writes the item): go-keyring's `go-keyring-base64:` (or `-encoded:`,
/// hex) and JSON `{token: {access_token, expiry}, …}`. None when it's missing or has expired.
pub(super) fn access_token() -> Option<Result<String, &'static str>> {
    let raw = crate::os::secrets::keychain_read(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, KEYCHAIN_TIMEOUT)?;
    let raw = raw.trim();
    let bytes = match (raw.strip_prefix("go-keyring-base64:"), raw.strip_prefix("go-keyring-encoded:")) {
        (Some(b64), _) => data_encoding::BASE64.decode(b64.as_bytes()).ok(),
        (_, Some(hex)) => data_encoding::HEXLOWER_PERMISSIVE.decode(hex.as_bytes()).ok(),
        _ => Some(raw.as_bytes().to_vec()),
    };
    let v: Value = bytes.and_then(|b| serde_json::from_slice(&b).ok())?;
    let token = v.pointer("/token/access_token").and_then(Value::as_str).filter(|t| !t.is_empty())?;
    let expired = v.pointer("/token/expiry").and_then(Value::as_str).and_then(parse_rfc3339_ms).is_some_and(|t| t <= crate::util::now_ms() + 60_000);
    Some(if expired { Err("expired") } else { Ok(token.to_string()) })
}

pub(super) fn cloud_code(token: &str, method: &str, body: &Value) -> Result<Value, String> {
    let headers = [format!("Authorization: Bearer {token}"), TELEMETRY_AGENT.to_string()];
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

