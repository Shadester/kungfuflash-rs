//! Kung Fu Flash USB protocol and C64 file formats.
//!
//! The protocol code is written once, as async functions over [`Port`], so the
//! command line tool and the web page share it.

pub mod acid;
pub mod disk;
pub mod fli;
pub mod formats;
pub mod grid;
pub mod helper;
pub mod launcher;
pub mod library;
pub mod link;
pub mod nufli;
pub mod pattern;
pub mod petscii;
pub mod picture;
pub mod registers;
pub mod screen;
pub mod serve;
pub mod show;
pub mod sid;

use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

#[derive(Debug)]
pub enum Error {
    /// The port failed (unplugged, permission, ...).
    Io(String),
    /// The C64 did not answer in time.
    Timeout(String),
    /// The C64 answered with something unexpected.
    Protocol(String),
    /// A local file is not usable.
    Format(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(m) => write!(f, "I/O error: {m}"),
            Error::Timeout(m) => write!(f, "timeout: {m}"),
            Error::Protocol(m) | Error::Format(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// A byte stream to the cartridge. A timeout of `None` waits forever.
#[allow(async_fn_in_trait)]
pub trait Port {
    /// Reads at least one byte into `buf`. Returns 0 if the timeout expired.
    async fn read(&mut self, buf: &mut [u8], timeout: Option<Duration>) -> Result<usize>;

    /// Writes all of `data`. The timeout applies to each stall, not the total.
    async fn write_all(&mut self, data: &[u8], timeout: Option<Duration>) -> Result<()>;

    /// Fills `buf` completely or fails. `what` names the expected data.
    async fn read_exact(
        &mut self,
        buf: &mut [u8],
        timeout: Option<Duration>,
        what: &str,
    ) -> Result<()> {
        let mut filled = 0;
        while filled < buf.len() {
            let n = self.read(&mut buf[filled..], timeout).await?;
            if n == 0 {
                return Err(Error::Timeout(format!("no {what} from the C64")));
            }
            filled += n;
        }
        Ok(())
    }

    async fn read_byte(&mut self, timeout: Option<Duration>, what: &str) -> Result<u8> {
        let mut b = [0];
        self.read_exact(&mut b, timeout, what).await?;
        Ok(b[0])
    }
}

/// Runs a future that only does blocking I/O, so it is ready at once.
pub fn block_on<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("serial futures never wait"),
    }
}

/// Progress reports from long transfers.
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Progress {
        done: usize,
        total: usize,
    },
    /// A new file started (copy and xfer).
    File(&'a str),
    /// Waiting for the user to act on the C64.
    Waiting(&'a str),
}

pub type Report<'a> = dyn FnMut(Event<'_>) + 'a;
