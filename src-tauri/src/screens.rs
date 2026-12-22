//! Another of your Macs' screens, in macOS's Screen Sharing: `show` brings up the window already
//! open on it, else opens one. Screen Sharing (7.1) never looks for one it has: every `vnc:` link
//! it's handed opens another window, on another connection (its `SessionControllerManager
//! openSessionForURL:…` compares the link with none of its sessions'), and its dictionary has only
//! `GetURL`. So Codealong looks itself, for a connection from this Mac to that one's port, which
//! the kernel says (procs.rs `sockets_on`), and raises the window it's in.

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{bail, Result};

use crate::os::{self, accessibility, open, Os};
use crate::peers::DeviceScreen;
use crate::procs::Socket;

/// The port macOS shares a screen on (RFB's).
const PORT: u16 = 5900;
const APP: &str = "com.apple.ScreenSharing";
/// What Screen Sharing runs, wherever this macOS keeps it.
const RUNS: &str = "Screen Sharing.app/Contents/MacOS/Screen Sharing";
/// How long that Mac gets to answer. It's up on your tailnet, so one that shares its screen does
/// in a fraction of this; one that doesn't refuses at once.
const ANSWER_WAIT: Duration = Duration::from_secs(4);
const OPEN_WAIT: Duration = Duration::from_secs(10);

/// Shows the screen of the Mac called `name`, which is at `screen` on your tailnet.
pub fn show(app: &tauri::AppHandle, name: &str, screen: &DeviceScreen) -> Result<()> {
    if os::current() != Os::MacOs {
        return Err(os::only_on_macos("Screen Sharing"));
    }
    if let Some(pid) = connected(&crate::procs::sockets_on(PORT), &screen.addresses, screen_sharing) {
        // Without Accessibility, or with none of its windows told apart, Screen Sharing comes
        // forward with the window it had in front, which is that one unless several are open.
        let _ = accessibility::raise_window(pid, |titles| window_on(titles, name, &screen.host));
        crate::front::bring_forward(app, APP);
        return Ok(());
    }
    let at = answering(screen);
    let Some(host) = at else {
        bail!("{name} isn't sharing its screen. Turn on Screen Sharing there, in System Settings › General › Sharing.");
    };
    // Named, since another VNC app may be the one that opens these links.
    open::in_app(open::App::Id(APP), Some(&link(&host)), OPEN_WAIT)
}

/// Whether a process is Screen Sharing.
fn screen_sharing(pid: u32) -> bool {
    os::procs::exe_of(pid).is_some_and(|exe| exe.ends_with(RUNS))
}

/// The process connected from here to the screen at one of `addresses`, of those that are `ours`
/// (`screen_sharing`): another VNC app's window isn't one to bring up. Screen Sharing's socket is
/// an IPv6 one, whose other end can read as an IPv4 address in IPv6's clothes.
fn connected(sockets: &[Socket], addresses: &[IpAddr], ours: impl Fn(u32) -> bool) -> Option<u32> {
    sockets.iter().find(|s| s.open && s.remote.port() == PORT && addresses.contains(&s.remote.ip().to_canonical()) && ours(s.pid)).map(|s| s.pid)
}

/// Which of Screen Sharing's windows, by their titles, is on the Mac called `name` at `host`: the
/// one titled either, else the only one that says either, else the only one there is. None where
/// that leaves a doubt: "Mac mini" is in "Mac mini 2" too, and the wrong Mac's window would take
/// what you type.
fn window_on(titles: &[String], name: &str, host: &str) -> Option<usize> {
    let plain = |s: &str| s.to_lowercase().replace('’', "'");
    let label = host.split('.').next().unwrap_or(host);
    // An address's first number names nothing.
    let label = if label.parse::<u8>().is_ok() { host } else { label };
    let said: Vec<String> = [name, host, label].iter().map(|s| plain(s)).filter(|s| !s.is_empty()).collect();
    let only = |is: &dyn Fn(&str) -> bool| {
        let mut found = titles.iter().enumerate().filter(|(_, t)| is(&plain(t))).map(|(i, _)| i);
        found.next().filter(|_| found.next().is_none())
    };
    only(&|t| said.iter().any(|s| t == s)).or_else(|| only(&|t| said.iter().any(|s| t.contains(s)))).or_else(|| only(&|_| true))
}

/// What to open the screen by: its name where that finds it, since Screen Sharing keeps its
/// connections and their passwords by it, else its address (a Mac that doesn't use the tailnet's
/// DNS). None when neither answers.
fn answering(screen: &DeviceScreen) -> Option<String> {
    let named = (screen.host.as_str(), PORT).to_socket_addrs().map(|a| a.collect::<Vec<_>>()).unwrap_or_default();
    if named.iter().any(answers) {
        return Some(screen.host.clone());
    }
    screen.addresses.iter().find(|ip| answers(&SocketAddr::new(**ip, PORT))).map(IpAddr::to_string)
}

fn answers(at: &SocketAddr) -> bool {
    TcpStream::connect_timeout(at, ANSWER_WAIT).is_ok()
}

/// The link that opens it. An IPv6 address goes in brackets.
fn link(host: &str) -> String {
    if host.contains(':') {
        format!("vnc://[{host}]")
    } else {
        format!("vnc://{host}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn socket(pid: u32, remote: &str, open: bool) -> Socket {
        Socket { pid, local: "100.101.1.1:53122".parse().unwrap(), remote: remote.parse().unwrap(), listening: false, open }
    }

    #[test]
    fn a_screen_is_open_while_this_mac_is_connected_to_it() {
        let mini: Vec<IpAddr> = vec!["100.101.1.2".parse().unwrap(), "fd7a:115c:a1e0::2".parse().unwrap()];
        let connected = |sockets: &[Socket], addresses: &[IpAddr]| super::connected(sockets, addresses, |pid| pid != 666);
        assert_eq!(connected(&[], &mini), None);
        assert_eq!(connected(&[socket(7, "100.101.1.3:5900", true)], &mini), None, "another machine's");
        assert_eq!(connected(&[socket(7, "100.101.1.2:5900", false)], &mini), None, "one that's closing");
        assert_eq!(connected(&[socket(7, "100.101.1.2:22", true)], &mini), None, "not to its screen");
        assert_eq!(connected(&[socket(7, "100.101.1.3:5900", true), socket(8, "100.101.1.2:5900", true)], &mini), Some(8));
        assert_eq!(connected(&[socket(9, "[fd7a:115c:a1e0::2]:5900", true)], &mini), Some(9));
        assert_eq!(connected(&[socket(9, "[::ffff:100.101.1.2]:5900", true)], &mini), Some(9), "as Screen Sharing's own is");
        // Another VNC app's connection to the same Mac isn't one of Screen Sharing's.
        assert_eq!(connected(&[socket(666, "100.101.1.2:5900", true)], &mini), None);
        assert_eq!(connected(&[socket(666, "100.101.1.2:5900", true), socket(8, "100.101.1.2:5900", true)], &mini), Some(8));
        // Somebody looking at this Mac's own screen has the port at this end.
        let at_mine = Socket { local: "100.101.1.1:5900".parse().unwrap(), ..socket(10, "100.101.1.2:61000", true) };
        assert_eq!(connected(&[at_mine], &mini), None);
    }

    #[test]
    fn the_window_on_a_machine_is_told_by_its_title() {
        let titles = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let on = |t: &[&str]| window_on(&titles(t), "Sam’s Mac mini", "sams-mac-mini.tail1234.ts.net");
        assert_eq!(on(&["Studio", "Sam's Mac mini"]), Some(1));
        assert_eq!(on(&["Studio", "sams-mac-mini.tail1234.ts.net"]), Some(1));
        assert_eq!(on(&["sam (Kestrel)"]), Some(0), "the only one, whatever you called it");
        assert_eq!(on(&["Studio", "Kestrel"]), None);
        assert_eq!(on(&[]), None);
        // One whose name starts with this one's isn't it, in front or not.
        assert_eq!(on(&["Sam's Mac mini 2", "Sam's Mac mini"]), Some(1));
        assert_eq!(on(&["sams-mac-mini-1.tail1234.ts.net", "sams-mac-mini.tail1234.ts.net"]), Some(1));
        assert_eq!(on(&["sams-mac-mini-1", "sams-mac-mini"]), Some(1));
        assert_eq!(on(&["Sam's Mac mini 2", "Sam's Mac mini 3"]), None, "either might be");
        assert_eq!(on(&["Studio", "sam (Sam's Mac mini)"]), Some(1), "the only one that says it");
        // An address isn't told by its first number.
        assert_eq!(window_on(&titles(&["100.101.1.9", "100.101.1.2"]), "Mini", "100.101.1.2"), Some(1));
        assert_eq!(window_on(&titles(&["100.101.1.20", "100.101.1.2"]), "Mini", "100.101.1.2"), Some(1));
    }

    /// Against Screen Sharing itself, connected (or asking you to sign in) to another of your Macs:
    /// the connection is found and its window raised. It opens nothing. By hand:
    /// `CODEALONG_SCREEN=<its MagicDNS name> scripts/cargo.sh test --lib a_real_screen -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_real_screen_is_found_and_raised() {
        let host = std::env::var("CODEALONG_SCREEN").expect("CODEALONG_SCREEN names the Mac");
        let addresses: Vec<IpAddr> = (host.as_str(), PORT).to_socket_addrs().unwrap().map(|a| a.ip()).collect();
        let screen = DeviceScreen { host: host.clone(), addresses };
        assert_eq!(answering(&screen), Some(host.clone()), "it answers by its name");
        let pid = connected(&crate::procs::sockets_on(PORT), &screen.addresses, screen_sharing).expect("a connection to it");
        let raised = accessibility::raise_window(pid, |titles| {
            println!("Screen Sharing ({pid}) has {titles:?}");
            window_on(titles, "", &host)
        });
        println!("raised: {raised:?}");
    }

    #[test]
    fn links_name_the_machine_or_its_address() {
        assert_eq!(link("sams-mac-mini.tail1234.ts.net"), "vnc://sams-mac-mini.tail1234.ts.net");
        assert_eq!(link("100.101.1.2"), "vnc://100.101.1.2");
        assert_eq!(link("fd7a:115c:a1e0::2"), "vnc://[fd7a:115c:a1e0::2]");
    }
}
