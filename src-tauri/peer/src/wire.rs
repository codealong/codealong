//! A connection to another device as the rest of Codealong sees it, whatever carries it: a TCP
//! stream on the tailnet, or a QUIC stream through iroh (net.rs). Reads and writes block, since
//! everything that uses one is threads and channels.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use anyhow::Result;

/// A TCP connection's two ends, as this side's system has them. On a tailnet the other side has the
/// same two, the other way round: addresses go through it unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ends {
    pub here: SocketAddr,
    pub there: SocketAddr,
}

pub struct Wire {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    /// How long a read may wait; None waits for ever.
    pub set_timeout: Box<dyn Fn(Option<Duration>) + Send + Sync>,
    pub close: Box<dyn Fn() + Send + Sync>,
    /// The ends each side's proof names (`proto::proof_ends`). None when what carries the connection
    /// has proved both keys itself, as iroh does.
    pub ends: Option<Ends>,
}

impl Wire {
    pub fn tcp(s: TcpStream) -> Result<Wire> {
        // Accepted from a listener that doesn't block, a stream doesn't block either on macOS.
        s.set_nonblocking(false)?;
        let ends = Some(Ends { here: s.local_addr()?, there: s.peer_addr()? });
        let (reader, writer, timeouts) = (s.try_clone()?, s.try_clone()?, s.try_clone()?);
        Ok(Wire {
            reader: Box::new(reader),
            writer: Box::new(writer),
            set_timeout: Box::new(move |d| {
                let _ = timeouts.set_read_timeout(d);
            }),
            close: Box::new(move || {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }),
            ends,
        })
    }
}
