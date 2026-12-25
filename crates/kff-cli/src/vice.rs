//! The VICE emulator in place of a cartridge, for `kff term --vice`. Its 6551
//! serial chip connects to us over TCP, which works on every system.

use kff_core::{Error, Port, Result};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The viewer for the emulated 6551, built from `c64/term.s`.
pub const VIEWER: &[u8] = include_bytes!("../c64/term-vice.prg");
/// How long VICE may take to start and connect.
const START: Duration = Duration::from_secs(30);

pub struct Vice {
    // Declared in the order they have to go: VICE may still read the file.
    process: Process,
    _viewer: TempFile,
    stream: TcpStream,
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn io_error(e: std::io::Error) -> Error {
    Error::Io(format!("VICE: {e}"))
}

fn store_viewer() -> std::io::Result<TempFile> {
    let path = std::env::temp_dir().join(format!("kff-term-{}.prg", std::process::id()));
    let mut file = fs::File::create_new(&path)?;
    let stored = TempFile(path);
    file.write_all(VIEWER)?;
    Ok(stored)
}

impl Vice {
    /// Starts VICE with the viewer and waits until it connects.
    pub fn start(program: &Path) -> Result<Self> {
        let viewer = store_viewer().map_err(io_error)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(io_error)?;
        listener.set_nonblocking(true).map_err(io_error)?;
        let address = listener.local_addr().map_err(io_error)?;

        let child = Command::new(program)
            // Not the user's settings: another cartridge would be in the way.
            .arg("-default")
            .args(["-acia1", "-acia1base", "0xDE00", "-acia1irq", "0"])
            .args(["-acia1mode", "0", "-myaciadev", "0"])
            .args(["-rsdev1", &address.to_string(), "-rsdev1baud", "4800"])
            .args(["-autostartprgmode", "1", "-autostart"])
            .arg(&viewer.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::Io(format!(
                    "cannot start {}: {e}. Install VICE, or give --vice=PATH to its x64sc",
                    program.display()
                ))
            })?;
        let mut process = Process(child);

        let deadline = Instant::now() + START;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(io_error(e)),
            }
            if let Some(status) = process.0.try_wait().map_err(io_error)? {
                return Err(Error::Io(format!("VICE ended at once ({status})")));
            }
            if Instant::now() > deadline {
                return Err(Error::Timeout("VICE did not connect".into()));
            }
            sleep(Duration::from_millis(50));
        };
        stream.set_nonblocking(false).map_err(io_error)?;
        stream.set_nodelay(true).map_err(io_error)?;
        Ok(Vice {
            process,
            _viewer: viewer,
            stream,
        })
    }

    /// Whether VICE has ended, or does so now that its connection is gone.
    pub fn closed(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.process.0.try_wait() {
                Ok(None) if Instant::now() < deadline => sleep(Duration::from_millis(50)),
                result => return matches!(result, Ok(Some(_))),
            }
        }
    }
}

fn timed_out(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

impl Port for Vice {
    async fn read(&mut self, buf: &mut [u8], timeout: Option<Duration>) -> Result<usize> {
        self.stream.set_read_timeout(timeout).map_err(io_error)?;
        loop {
            match self.stream.read(buf) {
                Ok(0) if !buf.is_empty() => return Err(Error::Io("VICE closed".into())),
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if timed_out(&e) => return Ok(0),
                Err(e) => return Err(io_error(e)),
            }
        }
    }

    async fn write_all(&mut self, data: &[u8], timeout: Option<Duration>) -> Result<()> {
        self.stream.set_write_timeout(timeout).map_err(io_error)?;
        self.stream.write_all(data).map_err(|e| {
            if timed_out(&e) {
                Error::Timeout("VICE stopped accepting data".into())
            } else {
                io_error(e)
            }
        })
    }
}
