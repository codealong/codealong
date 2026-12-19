//! A second opinion when the Mac's resolver can't find an API, and the local user's
//! option to clear the cache. Nothing here changes DNS settings or picks a DNS server.

use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::procs;

/// Ask dig for the same public host through the configured nameserver. It can disagree
/// with macOS on a VPN or split DNS too, so an answer suggests a flush, never triggers one.
/// Ignore ~/.digrc, aliases without addresses, and diagnostic text even on a zero exit.
pub fn answers(address: &str) -> bool {
    if !super::is_macos() {
        return false;
    }
    let Some((host, _)) = address.rsplit_once(':') else { return false };
    let result = procs::run_with("/usr/bin/dig", &["+time=2", "+tries=1", "+short", &format!("{host}."), "A"],
        None, &[("HOME".into(), "/var/empty".into())], &[], Duration::from_secs(3));
    result.is_ok_and(|out| out.lines().any(|s| s.trim().parse::<IpAddr>().is_ok()))
}

/// Only the app's Flush DNS button calls this. Two windows can have the same notice open.
/// Check again on click, and never put the address (or anything from a window) in the script.
pub fn flush_if_needed(addresses: &[&str]) -> Result<String> {
    static FLUSH: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = FLUSH.try_lock().map_err(|_| anyhow::anyhow!("A DNS flush is already in progress."))?;
    flush(addresses, |address| address.to_socket_addrs().is_ok_and(|mut a| a.next().is_some()))
}

fn flush(addresses: &[&str], resolves: impl Fn(&str) -> bool) -> Result<String> {
    if !super::is_macos() {
        return Err(super::only_on_macos("Flushing DNS"));
    }
    let Some(&address) = addresses.iter().find(|a| !resolves(a) && answers(a)) else {
        return Ok("DNS checks no longer disagree. Nothing was flushed.".into());
    };
    const SCRIPT: &str = r#"do shell script "/usr/bin/dscacheutil -flushcache && /usr/bin/killall -HUP mDNSResponder" with administrator privileges"#;
    let result = procs::run("/usr/bin/osascript", &["-e", SCRIPT], None, Duration::from_secs(120));
    if result.as_ref().is_err_and(|e| e.to_string().contains("(-128)")) {
        return Ok("DNS flush cancelled.".into());
    }
    result.context("Couldn't flush the DNS cache")?;
    if resolves(address) {
        Ok("DNS cache flushed. The Mac can find the server again.".into())
    } else {
        Ok("DNS cache flushed. The Mac still can’t find the server. Check your network or VPN.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::{as_if, Os};
    use procs::stand_in;

    const API: &str = "api.example.test:443";

    #[test]
    fn only_an_address_from_the_direct_query_counts() {
        as_if(Os::MacOs, || {
            let mut results = ["alias.example.test.\n", ";; no servers could be reached\n", "alias.example.test.\n192.0.2.3\n"].into_iter();
            stand_in::set(Some(Box::new(move |program, args, _, _| {
                assert_eq!(program, "/usr/bin/dig");
                assert_eq!(args, ["+time=2", "+tries=1", "+short", "api.example.test.", "A"]);
                Ok(results.next().unwrap().into())
            })));
            assert!(!answers(API));
            assert!(!answers(API));
            assert!(answers(API));
            stand_in::set(None);
        });
    }

    #[test]
    fn no_prompt_when_the_lookup_recovered_both_failed_or_this_isnt_a_mac() {
        stand_in::set(Some(Box::new(|program, _, _, _| {
            assert_eq!(program, "/usr/bin/dig");
            anyhow::bail!("offline")
        })));
        as_if(Os::MacOs, || {
            for resolved in [true, false] {
                assert!(flush(&[API], |_| resolved).unwrap().contains("Nothing was flushed"));
            }
        });
        for os in [Os::Linux, Os::Windows] {
            as_if(os, || {
                assert!(!answers(API));
                assert!(flush(&[API], |_| false).is_err());
            });
        }
        stand_in::set(None);
    }

    #[test]
    fn one_fixed_flush_for_several_sessions_and_a_fresh_lookup_afterwards() {
        as_if(Os::MacOs, || {
            for (cancel, recovers) in [(true, false), (false, false), (false, true)] {
                stand_in::set(Some(Box::new(move |program, args, _, _| {
                    if program == "/usr/bin/dig" {
                        return Ok("192.0.2.2\n".into());
                    }
                    assert_eq!(program, "/usr/bin/osascript");
                    assert_eq!(args, ["-e", r#"do shell script "/usr/bin/dscacheutil -flushcache && /usr/bin/killall -HUP mDNSResponder" with administrator privileges"#]);
                    if cancel { anyhow::bail!("User canceled. (-128)") }
                    Ok(String::new())
                })));
                let checked = std::cell::Cell::new(false);
                let result = flush(&[API, API], |_| checked.replace(true) && recovers);
                if cancel {
                    assert_eq!(result.unwrap(), "DNS flush cancelled.");
                } else {
                    assert_eq!(result.unwrap().contains("can find"), recovers);
                }
            }
            stand_in::set(None);
        });
    }
}
