//! `kff midi`: plays the SID from MIDI inputs, the C64 keyboard and MIDI files.
//! The other side, and the protocol, is in `c64/midi.s`.

use crate::editor::{self, Editor, Screen, SCREEN};
use crate::midifile::Song;
use crate::port::block_on;
use crate::sound::{drum, for_instrument, Sound};
use crate::synth::{Synth, DRUMS, TICKS};
use kff_core::{Error, Port, Result};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub const PROGRAM: &[u8] = include_bytes!("../c64/midi.prg");

const STORED: u8 = 0x7f;
const HELLO: u8 = 0x7e;
const START: u8 = 0x7d;
/// The C64 ends the notes after a second without a byte.
const ALIVE: Duration = Duration::from_millis(250);

/// Finds the messages in a MIDI stream.
#[derive(Default)]
pub struct Parser {
    status: u8,
    first: Option<u8>,
}

impl Parser {
    pub fn push(&mut self, byte: u8) -> Option<[u8; 3]> {
        match byte {
            0xf8.. => None, // the clock may come inside a message
            0x80.. => {
                // System messages have no use here, so their data is skipped.
                self.status = if byte < 0xf0 { byte } else { 0 };
                self.first = None;
                None
            }
            _ if self.status == 0 => None,
            _ if matches!(self.status & 0xf0, 0xc0 | 0xd0) => Some([self.status, byte, 0]),
            _ => match self.first.take() {
                Some(first) => Some([self.status, first, byte]),
                None => {
                    self.first = Some(byte);
                    None
                }
            },
        }
    }
}

/// The C64: gets changes one batch at a time, so that nothing piles up.
pub struct Link<'a, P> {
    port: &'a mut P,
    timeout: Duration,
    waiting: bool,
    last: Instant,
    screen: [Option<u8>; SCREEN],
    pub pal: bool,
}

impl<'a, P: Port> Link<'a, P> {
    pub fn connect(port: &'a mut P, timeout: Duration) -> Result<Self> {
        let end = Instant::now() + timeout;
        // The C64 may still be starting, so ask again.
        'ask: loop {
            block_on(port.write_all(&[HELLO], Some(timeout)))?;
            let again = Instant::now() + Duration::from_secs(1);
            while Instant::now() < again {
                let mut byte = [0];
                let n = block_on(port.read(&mut byte, Some(Duration::from_millis(100))))?;
                if n > 0 && byte[0] & 0xfe == 0x50 {
                    return Ok(Link {
                        port,
                        timeout,
                        waiting: false,
                        last: Instant::now(),
                        screen: [None; SCREEN],
                        pal: byte[0] == 0x51,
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
    pub fn keys(&mut self, time: Duration) -> Result<Vec<u8>> {
        let mut bytes = [0; 64];
        let n = block_on(self.port.read(&mut bytes, Some(time)))?;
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
    pub fn settle(&mut self) -> Result<Vec<u8>> {
        block_on(self.port.write_all(&[STORED], Some(self.timeout)))?;
        self.waiting = true;
        let mut keys = Vec::new();
        let end = Instant::now() + self.timeout;
        while self.waiting {
            if Instant::now() > end {
                return Err(Error::Timeout("the C64 does not answer any more".into()));
            }
            keys.extend(self.keys(Duration::from_millis(50))?);
        }
        Ok(keys)
    }

    /// Starts the program at `fli::PROGRAM`. Any byte ends it, but send only one:
    /// `settle` does.
    pub fn start(&mut self) -> Result<()> {
        block_on(self.port.write_all(&[START], Some(self.timeout)))
    }

    /// Stores memory and waits until it is there. Returns the keys that went
    /// down meanwhile.
    pub fn store(&mut self, address: u16, data: &[u8]) -> Result<Vec<u8>> {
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
            block_on(self.port.write_all(&out, Some(self.timeout)))?;
            keys.extend(self.settle()?);
        }
        Ok(keys)
    }

    /// Sends what has changed if the C64 is ready. Returns the keys that went
    /// down or up, after at most about 2 ms.
    pub fn turn(
        &mut self,
        changes: impl FnOnce() -> Vec<(u8, u8)>,
        screen: &[u8; SCREEN],
    ) -> Result<Vec<(u8, bool)>> {
        let mut keys = Vec::new();
        let mut bytes = [0; 64];
        let n = block_on(self.port.read(&mut bytes, Some(Duration::from_millis(2))))?;
        for &byte in &bytes[..n] {
            match byte {
                STORED => self.waiting = false,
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
        let mut out: Vec<u8> = changes().iter().flat_map(|&(r, v)| [r, v]).collect();
        // Drawing must not hold up the notes.
        self.draw(screen, if out.is_empty() { 40 } else { 8 }, &mut out);
        if !out.is_empty() || self.last.elapsed() > ALIVE {
            out.push(STORED);
            block_on(self.port.write_all(&out, Some(self.timeout)))?;
            self.waiting = true;
            self.last = Instant::now();
        }
        Ok(keys)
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

    /// Ends the notes and waits until the C64 knows.
    fn finish(&mut self, synth: &mut Synth) -> Result<()> {
        synth.silence();
        let screen = Screen::new().0;
        for _ in 0..3 {
            // The first may still wait for an earlier answer.
            self.turn(|| synth.changes(), &screen)?;
            while self.waiting {
                self.turn(|| synth.changes(), &screen)?;
            }
        }
        Ok(())
    }
}

/// Calls `tick` as often as it should.
struct Clock(Instant);

impl Clock {
    fn run(&mut self, synth: &mut Synth) {
        let now = Instant::now();
        if now.duration_since(self.0) > Duration::from_millis(500) {
            self.0 = now; // the computer slept
        }
        while self.0 <= now {
            synth.tick();
            self.0 += Duration::from_secs(1) / TICKS;
        }
    }
}

/// Plays from the inputs and the C64 keyboard until the port fails.
pub fn live<P: Port>(
    port: &mut P,
    mut editor: Editor,
    input: &Receiver<[u8; 3]>,
    timeout: Duration,
) -> Result<()> {
    let mut link = Link::connect(port, timeout)?;
    let mut synth = Synth::new(link.pal, editor.sound());
    let mut clock = Clock(Instant::now());
    loop {
        for message in input.try_iter() {
            editor.midi(message, &mut synth);
        }
        editor.wait(&mut synth, Instant::now());
        clock.run(&mut synth);
        for (code, down) in link.turn(|| synth.changes(), &editor.draw())? {
            editor.key(code, down, &mut synth, Instant::now());
        }
    }
}

fn minutes(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Plays files, one after the other. `sound` is for all parts but the drums.
pub fn files<P: Port>(
    port: &mut P,
    songs: &[(String, Song)],
    sound: Option<&Sound>,
    timeout: Duration,
) -> Result<()> {
    let mut link = Link::connect(port, timeout)?;
    let mut at = 0;
    while let Some((name, song)) = songs.get(at) {
        eprintln!("{name} ({})", minutes(song.length));
        let first = sound.cloned().unwrap_or_else(|| for_instrument(0));
        let mut synth = Synth::new(link.pal, &first);
        synth.keep_outer = true;
        synth.filter_part = song.bass;
        synth.set_sound(DRUMS, drum());
        for (part, &importance) in song.importance.iter().enumerate() {
            synth.set_importance(part, importance);
        }

        let mut clock = Clock(Instant::now());
        let mut time = Duration::ZERO;
        let mut last = Instant::now();
        let mut paused = false;
        let mut events = song.events.iter().peekable();
        // The last notes need a moment to end.
        let end = song.length + Duration::from_secs(1);
        let next = 'song: loop {
            let now = Instant::now();
            if !paused {
                time += now - last;
            }
            last = now;
            while let Some((_, message)) = events.next_if(|e| e.0 <= time) {
                let part = usize::from(message[0] & 15);
                match message[0] & 0xf0 {
                    0xc0 if sound.is_none() && part != DRUMS => {
                        synth.set_sound(part, for_instrument(message[1]));
                    }
                    _ => synth.message(part, *message),
                }
            }
            if time >= end {
                break at + 1;
            }
            clock.run(&mut synth);

            let mut screen = Screen::new();
            screen.line(1, &name.to_ascii_uppercase());
            screen.line(3, &format!("FILE {} OF {}", at + 1, songs.len()));
            let state = if paused { "  PAUSED" } else { "" };
            let shown = minutes(time.min(song.length));
            screen.line(5, &format!("{shown} OF {}{state}", minutes(song.length)));
            screen.line(22, "SPACE: PAUSE");
            screen.line(23, "N: NEXT FILE    P: PREVIOUS FILE");
            for (code, down) in link.turn(|| synth.changes(), &screen.0)? {
                match code {
                    _ if !down => {}
                    editor::SPACE => {
                        paused = !paused;
                        synth.silence();
                    }
                    editor::N if at + 1 < songs.len() => break 'song at + 1,
                    editor::P => break 'song at.saturating_sub(1),
                    _ => {}
                }
            }
        };
        link.finish(&mut synth)?;
        at = next;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn stream() {
        let mut parser = Parser::default();
        let mut found = Vec::new();
        for byte in [
            1, 2, // the rest of a message before the start
            0x90, 60, 0xf8, 100, 62, 101, // running status, with a clock inside
            0xf0, 1, 2, 3, 0xf7, 4, // system exclusive
            0xc1, 5, 0x80, 60, // the end is missing
            0xb0, 7, 127,
        ] {
            found.extend(parser.push(byte));
        }
        assert_eq!(
            found,
            [
                [0x90, 60, 100],
                [0x90, 62, 101],
                [0xc1, 5, 0],
                [0xb0, 7, 127]
            ]
        );
    }

    /// Does what `midi.s` does, except the keyboard.
    pub struct C64 {
        pub memory: Vec<u8>,
        pub out: VecDeque<u8>,
        gates: usize,
    }

    impl Port for C64 {
        async fn read(&mut self, buf: &mut [u8], _: Option<Duration>) -> Result<usize> {
            let n = buf.len().min(self.out.len());
            for (slot, b) in buf.iter_mut().zip(self.out.drain(..n)) {
                *slot = b;
            }
            Ok(n)
        }

        async fn write_all(&mut self, mut data: &[u8], _: Option<Duration>) -> Result<()> {
            while let [first, rest @ ..] = data {
                data = match *first {
                    HELLO => {
                        self.out.push_back(0x51);
                        rest
                    }
                    STORED => {
                        self.out.push_back(STORED);
                        rest
                    }
                    START => {
                        self.memory[0xd011] = 0x3b;
                        rest
                    }
                    n @ 0x80.. => {
                        let at = usize::from(u16::from_le_bytes([rest[0], rest[1]]));
                        let (text, rest) = rest[2..].split_at(usize::from(n & 0x7f));
                        // Its own program must stay.
                        assert!(at >= 0x400 && !(0x801..0xa00).contains(&at));
                        self.memory[at..at + text.len()].copy_from_slice(text);
                        rest
                    }
                    register => {
                        assert!(register < 25);
                        let at = 0xd400 + usize::from(register);
                        if register % 7 == 4 && rest[0] & !self.memory[at] & 1 != 0 {
                            self.gates += 1;
                        }
                        self.memory[at] = rest[0];
                        &rest[1..]
                    }
                };
            }
            Ok(())
        }
    }

    #[test]
    fn a_picture_arrives() {
        let picture = crate::picture::Picture {
            bitmap: (0..8000).map(|i| (i % 251) as u8).collect(),
            screen: vec![0x12; 1000],
            multicolour: Some((vec![3; 1000], 6)),
            border: 6,
        };
        let mut c64 = C64 {
            memory: vec![0; 0x10000],
            out: VecDeque::new(),
            gates: 0,
        };
        let pictures = [(
            "one".to_string(),
            crate::show::Image::Plain(picture.clone()),
        )];
        crate::show::run(&mut c64, &pictures, None, false, Duration::from_secs(1)).unwrap();
        assert_eq!(c64.memory[0x6000..][..8000], picture.bitmap);
        assert_eq!(c64.memory[0x4400..][..1000], picture.screen);
        assert_eq!(c64.memory[0xd800..][..1000], [3; 1000]);
        let registers = [0xd011, 0xd016, 0xd018, 0xd020, 0xd021, 0xdd00];
        assert_eq!(
            registers.map(|r| c64.memory[r]),
            [0x3b, 0x18, 0x18, 6, 6, 6]
        );
    }

    #[test]
    fn an_ifli_picture_arrives() {
        let mut file = vec![0; 33603];
        file[2 + 0x1000] = 1; // line 4 of the first cell
        file[0x4402 + 0x1000] = 2;
        file[0x6402] = 3;
        let image = crate::show::Image::open(&file, crate::show::Mode::Hires).unwrap();
        let mut c64 = C64 {
            memory: vec![0; 0x10000],
            out: VecDeque::new(),
            gates: 0,
        };
        let pictures = [("one".to_string(), image)];
        crate::show::run(&mut c64, &pictures, None, false, Duration::from_secs(1)).unwrap();
        // The part for $d000 must not go to the I/O registers.
        let places = [0x5000, 0x8000, 0xe000, 0xd000, 0xd011];
        assert_eq!(places.map(|p| c64.memory[p]), [1, 2, 3, 0, 0x3b]);
    }

    #[test]
    fn a_file_arrives_and_ends_silent() {
        let ms = Duration::from_millis;
        let song = Song {
            events: vec![
                (ms(0), [0x90, 60, 90]),
                (ms(20), [0x90, 64, 90]),
                (ms(40), [0x80, 60, 0]), // 64 never ends by itself
            ],
            length: ms(40),
            importance: [1; 16],
            bass: 0,
        };
        let mut c64 = C64 {
            memory: vec![0; 0x10000],
            out: VecDeque::new(),
            gates: 0,
        };
        let library =
            crate::library::Library::<Sound>::open(std::path::Path::new("/nonexistent")).unwrap();
        let songs = [("test".to_string(), song)];
        files(&mut c64, &songs, library.get(0), ms(1000)).unwrap();
        assert_eq!(c64.gates, 2);
        for control in [0xd404, 0xd40b, 0xd412] {
            assert_eq!(c64.memory[control] & 1, 0);
        }
        assert_eq!(c64.memory[0x400..0x7e8], [b' '; SCREEN]);
    }
}
