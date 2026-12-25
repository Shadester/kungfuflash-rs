//! The host side of `c64/midi.s`, which stores memory and SID registers and
//! reports keys. `kff midi`, `show` and `acid` use it.

use crate::screen::SCREEN;
use crate::{Error, Port, Result};
use web_time::{Duration, Instant};

pub const PROGRAM: &[u8] = include_bytes!("../../kff-cli/c64/midi.prg");

pub const STORED: u8 = 0x7f;
pub const HELLO: u8 = 0x7e;
pub const START: u8 = 0x7d;
/// The C64 ends the notes after a second without a byte. A browser gets a byte in
/// time, but slows down timers when the page is hidden: there, the answers of the
/// C64 keep the time.
const ALIVE: Duration = if cfg!(target_family = "wasm") {
    Duration::ZERO
} else {
    Duration::from_millis(250)
};

/// The C64: gets changes one batch at a time, so that nothing piles up.
pub struct Link<'a, P> {
    port: &'a mut P,
    timeout: Duration,
    waiting: bool,
    last: Instant,
    screen: [Option<u8>; SCREEN],
    pub pal: bool,
    /// When the next note comes. The link is kept free for it.
    pub due: Option<Instant>,
    /// How long a byte takes, in seconds, with its share of the answer.
    pace: f32,
    /// The bytes that wait for an answer.
    sent: usize,
}

impl<'a, P: Port> Link<'a, P> {
    pub async fn connect(port: &'a mut P, timeout: Duration) -> Result<Self> {
        let end = Instant::now() + timeout;
        // The C64 may still be starting, so ask again.
        'ask: loop {
            port.write_all(&[HELLO], Some(timeout)).await?;
            let again = Instant::now() + Duration::from_secs(1);
            while Instant::now() < again {
                let mut byte = [0];
                let n = port
                    .read(&mut byte, Some(Duration::from_millis(100)))
                    .await?;
                if n > 0 && byte[0] & 0xfe == 0x50 {
                    return Ok(Link {
                        port,
                        timeout,
                        waiting: false,
                        last: Instant::now(),
                        screen: [None; SCREEN],
                        pal: byte[0] == 0x51,
                        due: None,
                        pace: 0.0,
                        sent: 0,
                    });
                }
            }
            if Instant::now() >= end {
                break 'ask;
            }
        }
        Err(Error::Timeout(
            "no answer from the synthesizer on the C64".into(),
        ))
    }

    /// The keys that went down within `time`, or sooner if there are some.
    pub async fn keys(&mut self, time: Duration) -> Result<Vec<u8>> {
        let mut bytes = [0; 64];
        let n = self.port.read(&mut bytes, Some(time)).await?;
        let mut keys = Vec::new();
        for &byte in &bytes[..n] {
            match byte {
                STORED => self.waiting = false,
                0x80..=0xbf => keys.push(byte & 0x3f),
                _ => {}
            }
        }
        Ok(keys)
    }

    /// Waits until the C64 has done everything so far. Returns the keys that went
    /// down meanwhile.
    pub async fn settle(&mut self) -> Result<Vec<u8>> {
        self.port.write_all(&[STORED], Some(self.timeout)).await?;
        self.waiting = true;
        self.answer().await
    }

    async fn answer(&mut self) -> Result<Vec<u8>> {
        let mut keys = Vec::new();
        let end = Instant::now() + self.timeout;
        while self.waiting {
            if Instant::now() > end {
                return Err(Error::Timeout("the C64 does not answer any more".into()));
            }
            keys.extend(self.keys(Duration::from_millis(50)).await?);
        }
        Ok(keys)
    }

    /// Starts the program at `fli::PROGRAM`. Any byte ends it, but send only one:
    /// `settle` does.
    pub async fn start(&mut self) -> Result<()> {
        self.port.write_all(&[START], Some(self.timeout)).await
    }

    /// Stores memory and waits until it is there. Returns the keys that went
    /// down meanwhile.
    pub async fn store(&mut self, address: u16, data: &[u8]) -> Result<Vec<u8>> {
        let mut keys = Vec::new();
        // Parts, so that a slow link does not look like a dead one.
        for (i, part) in data.chunks(1000).enumerate() {
            let mut out = Vec::new();
            for (j, record) in part.chunks(127).enumerate() {
                out.push(0x80 | record.len() as u8);
                let at = address + (1000 * i + 127 * j) as u16;
                out.extend_from_slice(&at.to_le_bytes());
                out.extend_from_slice(record);
            }
            self.port.write_all(&out, Some(self.timeout)).await?;
            keys.extend(self.settle().await?);
        }
        Ok(keys)
    }

    /// Sends what has changed if the C64 is ready. Returns the keys that went
    /// down or up, after at most about 2 ms.
    pub async fn turn(
        &mut self,
        changes: impl FnOnce() -> Vec<(u8, u8)>,
        screen: &[u8; SCREEN],
    ) -> Result<Vec<(u8, bool)>> {
        let mut keys = Vec::new();
        let mut bytes = [0; 64];
        let n = self
            .port
            .read(&mut bytes, Some(Duration::from_millis(2)))
            .await?;
        for &byte in &bytes[..n] {
            match byte {
                STORED => {
                    self.waiting = false;
                    let pace = self.last.elapsed().as_secs_f32() / self.sent.max(1) as f32;
                    self.pace += (pace - self.pace) / 4.0;
                }
                _ if byte & 0x40 == 0 => keys.push((byte & 0x3f, byte & 0x80 != 0)),
                _ => {}
            }
        }
        if self.waiting {
            if self.last.elapsed() > self.timeout {
                return Err(Error::Timeout("the C64 does not answer any more".into()));
            }
            return Ok(keys);
        }
        let room = self.room();
        if room < 7 {
            return Ok(keys); // the filter alone takes this many bytes
        }
        let mut out: Vec<u8> = changes().iter().flat_map(|&(r, v)| [r, v]).collect();
        // Drawing must not hold up the notes.
        let limit = if out.is_empty() { 40 } else { 8 };
        // Without the header of the record and the question for an answer.
        let limit = limit.min(room.saturating_sub(out.len() + 4));
        if limit > 0 {
            self.draw(screen, limit, &mut out);
        }
        if !out.is_empty() || self.last.elapsed() > ALIVE {
            out.push(STORED);
            self.port.write_all(&out, Some(self.timeout)).await?;
            self.waiting = true;
            self.sent = out.len();
            self.last = Instant::now();
        }
        Ok(keys)
    }

    /// How many bytes the C64 can take before the next note.
    fn room(&self) -> usize {
        let Some(due) = self.due else {
            return usize::MAX;
        };
        let free = due.saturating_duration_since(Instant::now()).as_secs_f32();
        (free / self.pace.max(1e-6)) as usize
    }

    /// Adds the first part of the screen that differs.
    fn draw(&mut self, screen: &[u8; SCREEN], limit: usize, out: &mut Vec<u8>) {
        let differs = |at: usize| self.screen[at] != Some(screen[at]);
        let Some(start) = (0..SCREEN).find(|&at| differs(at)) else {
            return;
        };
        let end = (start..SCREEN.min(start + limit))
            .rfind(|&at| differs(at))
            .unwrap_or(start)
            + 1;
        out.push(0x80 | (end - start) as u8);
        out.extend_from_slice(&(0x0400 + start as u16).to_le_bytes());
        out.extend_from_slice(&screen[start..end]);
        for at in start..end {
            self.screen[at] = Some(screen[at]);
        }
    }

    /// Sends the last changes and waits until the C64 has them all.
    pub async fn finish(
        &mut self,
        mut changes: impl FnMut() -> Vec<(u8, u8)>,
        screen: &[u8; SCREEN],
    ) -> Result<()> {
        self.answer().await?; // to something earlier
        loop {
            self.turn(&mut changes, screen).await?;
            self.answer().await?;
            if self.screen == screen.map(Some) {
                return Ok(());
            }
        }
    }
}
