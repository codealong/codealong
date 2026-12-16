//! Secrets kept for Codealong (Jev's API key, this device's key), by service name: in the login
//! keychain on macOS, through `security`, and on Linux in the desktop's Secret Service (GNOME
//! Keyring, KWallet), through libsecret's `secret-tool`, which a desktop without one makes fail.
//! Both are programs, so both ways compile and are tested on either OS. On Windows they're kept
//! in Credential Manager, as generic credentials, through its own calls (`credentials`). A secret
//! never goes on a command line: `security -i` and `secret-tool store` read it from stdin. The keychain's own
//! lookups are here too, for what other programs keep in it (Claude Code's sign-in).

use std::time::Duration;

use anyhow::Result;

use super::Os;
use crate::procs;

/// A locked keychain can hold `security` at a prompt; don't wait on it forever.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The account Codealong files its items under: your user name (`USERNAME` on Windows).
pub fn account() -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok().filter(|u| !u.is_empty() && u.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))).unwrap_or_else(|| "codealong".into())
}

/// The secret kept for `service`, if there's one.
pub fn read(service: &str) -> Option<String> {
    let out = match super::current() {
        Os::MacOs => keychain_read(service, &account(), TIMEOUT)?,
        Os::Linux => secret_tool_lookup(service, &account(), TIMEOUT)?,
        Os::Windows => credentials::read(service)?,
    };
    Some(out.trim().to_string()).filter(|s| !s.is_empty())
}

/// Whether there's one: the keychain says without the secret; the Secret Service only with it.
pub fn has(service: &str) -> bool {
    match super::current() {
        Os::MacOs => keychain_has(service, &account(), TIMEOUT),
        Os::Linux | Os::Windows => read(service).is_some(),
    }
}

/// Keeps `secret` for `service`, in place of what was there. The caller checks it can be written
/// in `security`'s quotes.
pub fn save(service: &str, secret: &str) -> Result<()> {
    match super::current() {
        Os::MacOs => {
            let command = format!("add-generic-password -U -a \"{}\" -s \"{service}\" -l \"{service}\" -w \"{secret}\"\n", account());
            let out = procs::run_stdin("/usr/bin/security", &["-i"], &command, TIMEOUT)?;
            // `security -i` exits cleanly whatever its command did; errors come back as text.
            if out.to_lowercase().contains("error") {
                anyhow::bail!("The keychain didn't take it.");
            }
            Ok(())
        }
        Os::Linux => procs::run_stdin("secret-tool", &["store", &format!("--label={service}"), "service", service, "account", &account()], secret, TIMEOUT).map(drop),
        Os::Windows => credentials::save(service, &account(), secret),
    }
}

/// Takes away what's kept for `service`; nothing there is no error.
pub fn delete(service: &str) {
    let _ = match super::current() {
        Os::MacOs => procs::run("/usr/bin/security", &["delete-generic-password", "-a", &account(), "-s", service], None, TIMEOUT),
        Os::Linux => procs::run("secret-tool", &["clear", "service", service, "account", &account()], None, TIMEOUT),
        Os::Windows => {
            credentials::delete(service);
            Ok(String::new())
        }
    };
}

/// Explicit opt-in, kept separately from the device-local login keychain.
/// Read the synchronizable item back before reporting a successful save.
#[cfg(target_os = "macos")]
pub fn person_backup(id: &str, save: Option<&str>) -> Result<String> {
    use security_framework::passwords::{self, PasswordOptions};
    let options = || {
        let mut query = PasswordOptions::new_generic_password("Codealong person backup", id);
        query.set_access_synchronized(Some(true));
        query
    };
    if let Some(code) = save {
        passwords::set_generic_password_options(code.as_bytes(), options())
            .map_err(|_| anyhow::anyhow!("Couldn’t save to iCloud Keychain. Check iCloud settings or use a recovery code."))?;
    }
    let data = passwords::generic_password(options()).map_err(|_| anyhow::anyhow!("No accessible iCloud backup for this person ID."))?;
    String::from_utf8(data).map_err(|_| anyhow::anyhow!("Invalid backup."))
}

#[cfg(not(target_os = "macos"))]
pub fn person_backup(_id: &str, _save: Option<&str>) -> Result<String> {
    anyhow::bail!("iCloud Keychain needs a Mac.")
}

/// Credential Manager's generic credentials, each named for its service.
#[cfg(target_os = "windows")]
mod credentials {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain([0]).collect()
    }

    pub fn read(service: &str) -> Option<String> {
        let name = wide(service);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: on success the credential is Windows' to free, after its blob is copied out.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 {
                return None;
            }
            let blob = std::slice::from_raw_parts((*cred).CredentialBlob, (*cred).CredentialBlobSize as usize).to_vec();
            CredFree(cred.cast());
            String::from_utf8(blob).ok()
        }
    }

    pub fn save(service: &str, account: &str, secret: &str) -> anyhow::Result<()> {
        let (name, user) = (wide(service), wide(account));
        // SAFETY: a zeroed credential with the fields Windows reads set; every pointer outlives
        // the call, which copies what it keeps.
        let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = name.as_ptr() as *mut u16;
        cred.UserName = user.as_ptr() as *mut u16;
        cred.CredentialBlob = secret.as_ptr() as *mut u8;
        cred.CredentialBlobSize = secret.len() as u32;
        cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
        anyhow::ensure!(unsafe { CredWriteW(&cred, 0) } != 0, "Credential Manager didn't take it.");
        Ok(())
    }

    pub fn delete(service: &str) {
        // SAFETY: a NUL-ended wide string that outlives the call; nothing there is no matter.
        unsafe { CredDeleteW(wide(service).as_ptr(), CRED_TYPE_GENERIC, 0) };
    }
}

/// Credential Manager is Windows' own; elsewhere it's asked only as if on Windows, in a test,
/// and keeps nothing.
#[cfg(not(target_os = "windows"))]
mod credentials {
    pub fn read(_service: &str) -> Option<String> {
        None
    }

    pub fn save(_service: &str, _account: &str, _secret: &str) -> anyhow::Result<()> {
        anyhow::bail!("Credential Manager is Windows'.")
    }

    pub fn delete(_service: &str) {}
}

/// Whether the macOS keychain has an item for `service` and `account`, reading no secret.
pub fn keychain_has(service: &str, account: &str, timeout: Duration) -> bool {
    procs::run("/usr/bin/security", &["find-generic-password", "-a", account, "-s", service], None, timeout).is_ok()
}

/// The secret of the macOS keychain's item for `service` and `account`. A missing item fails
/// (exit 44); stdout, the secret, is never part of an error.
pub fn keychain_read(service: &str, account: &str, timeout: Duration) -> Option<String> {
    procs::run("/usr/bin/security", &["find-generic-password", "-a", account, "-w", "-s", service], None, timeout).ok()
}

/// The secret of a Linux Secret Service item (`secret-tool lookup`) for `service` and `account`.
pub fn secret_tool_lookup(service: &str, account: &str, timeout: Duration) -> Option<String> {
    procs::run("secret-tool", &["lookup", "service", service, "account", account], None, timeout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::as_if;

    /// What each OS's store is asked, and that the secret goes on stdin.
    #[test]
    fn a_secret_goes_to_each_oses_store_on_stdin() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = sent.clone();
        procs::stand_in::set(Some(Box::new(move |program, args, input, _| {
            log.borrow_mut().push(format!("{program} {} <{}", args.join(" "), input.unwrap_or("").trim()));
            Ok(if args.first() == Some(&"lookup") { "s3cret\n".into() } else { String::new() })
        })));
        let a = account();
        let linux = as_if(Os::Linux, || {
            save("Codealong TypeSafe", "s3cret").unwrap();
            (read("Codealong TypeSafe"), has("Codealong TypeSafe"))
        });
        as_if(Os::MacOs, || save("Codealong TypeSafe", "s3cret").unwrap());
        procs::stand_in::set(None);
        assert_eq!(linux, (Some("s3cret".into()), true));
        let sent = sent.borrow();
        assert_eq!(sent[0], format!("secret-tool store --label=Codealong TypeSafe service Codealong TypeSafe account {a} <s3cret"));
        assert!(sent[1].starts_with("secret-tool lookup service Codealong TypeSafe account "));
        assert!(!sent.iter().any(|l| l.split('<').next().unwrap().contains("s3cret")), "never on a command line: {sent:?}");
        assert_eq!(sent.last().unwrap(), &format!("/usr/bin/security -i <add-generic-password -U -a \"{a}\" -s \"Codealong TypeSafe\" -l \"Codealong TypeSafe\" -w \"s3cret\""));
    }
}
