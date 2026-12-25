//! The screen and keyboard of the C64, for the editors of `kff midi` and
//! `kff acid`.

use crate::library::{Item, Library, NAME_LENGTH};
use web_time::{Duration, Instant};

pub const SCREEN: usize = 1000;
pub const WIDTH: usize = 40;

/// Keys as `c64/midi.s` numbers them.
pub mod key {
    pub const DELETE: u8 = 0;
    pub const RETURN: u8 = 1;
    pub const RIGHT: u8 = 2;
    pub const F7: u8 = 3;
    pub const F1: u8 = 4;
    pub const F3: u8 = 5;
    pub const F5: u8 = 6;
    pub const DOWN: u8 = 7;
    pub const LEFT_SHIFT: u8 = 15;
    pub const RIGHT_SHIFT: u8 = 52;
    pub const SPACE: u8 = 60;
    pub const STOP: u8 = 63;
}
pub use key::SPACE;
pub const N: u8 = 39;
pub const P: u8 = 41;

/// What the keys print; _ for the others.
pub const CHARACTERS: &[u8; 64] =
    b"________3WA4ZSE_5RD6CFTX7YG8BHUV9IJ0MKON+PL-.:@,_*;__=_/1__2 _Q_";

/// Piano keys from C: the lower rows, then an octave higher the upper ones.
pub const LOWER: &[u8] = b"ZSXDCVGBHNJM,L.:/";
pub const UPPER: &[u8] = b"Q2W3ER5T6Y7UI9O0P@-*";

pub fn piano(code: u8) -> Option<u8> {
    let c = CHARACTERS[usize::from(code)];
    let at = |row: &[u8]| row.iter().position(|&k| k == c);
    at(LOWER)
        .or_else(|| at(UPPER).map(|i| i + 12))
        .map(|i| i as u8)
}

pub const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

pub enum Mode {
    Play,
    /// Typing a name to save under.
    Name(String),
    /// Asking whether to replace the one with this name.
    Replace(String),
}

impl Mode {
    /// Asks for a name, starting with that of the user's own item.
    pub fn ask<T: Item>(library: &Library<T>, at: usize) -> Self {
        let own = library.get(at).filter(|_| !library.is_built_in(at));
        Mode::Name(own.map(|item| item.name().to_string()).unwrap_or_default())
    }

    /// A key for the questions. Returns the name when it is time to save.
    pub fn press<T: Item>(&mut self, code: u8, library: &Library<T>) -> Option<String> {
        let c = CHARACTERS[usize::from(code)];
        match std::mem::replace(self, Mode::Play) {
            Mode::Play => {}
            Mode::Replace(name) if c == b'Y' => return Some(name),
            Mode::Replace(name) if c == b'N' => *self = Mode::Name(name),
            Mode::Replace(name) => *self = Mode::Replace(name),
            Mode::Name(name) if code == key::RETURN => {
                let name = name.trim().to_string();
                match library.find(&name) {
                    Some(at) if !library.is_built_in(at) => *self = Mode::Replace(name),
                    _ => return Some(name),
                }
            }
            Mode::Name(mut name) => {
                if code == key::DELETE {
                    name.pop();
                } else if c != b'_' && name.len() < NAME_LENGTH {
                    name.push(c.into());
                }
                *self = Mode::Name(name);
            }
        }
        None
    }

    /// Shows the question, or the help if there is none.
    pub fn draw(&self, screen: &mut Screen, help: [&str; 3]) {
        match self {
            Mode::Play => (21..)
                .zip(help)
                .for_each(|(row, text)| screen.line(row, text)),
            Mode::Name(name) => {
                let text = format!("SAVE AS: {name}");
                screen.line(21, &text);
                screen.0[21 * WIDTH + text.len()] = b' ' | 0x80; // a cursor
                screen.line(22, "RETURN: SAVE         RUN/STOP: CANCEL");
            }
            Mode::Replace(name) => screen.line(21, &format!("REPLACE {name}? Y/N")),
        }
    }
}

/// A key that repeats while it is down, and when it works again.
#[derive(Default)]
pub struct Repeat(Option<(u8, Instant)>);

impl Repeat {
    pub fn press(&mut self, code: u8, now: Instant) {
        self.0 = Some((code, now + REPEAT_AFTER));
    }

    pub fn release(&mut self, code: u8) {
        self.0 = self.0.filter(|r| r.0 != code);
    }

    pub fn due(&mut self, now: Instant) -> Option<u8> {
        let (code, _) = self.0.filter(|r| r.1 <= now)?;
        self.0 = Some((code, now + REPEAT_EVERY));
        Some(code)
    }
}

pub struct Screen(pub [u8; SCREEN]);

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub fn new() -> Self {
        Screen([b' '; SCREEN])
    }

    pub fn line(&mut self, row: usize, text: &str) {
        self.0[row * WIDTH..][..WIDTH].copy_from_slice(&screen_codes(text));
    }
}

pub fn screen_codes(text: &str) -> [u8; 40] {
    let mut line = [b' '; 40];
    for (out, c) in line.iter_mut().zip(text.chars()) {
        *out = match c.to_ascii_uppercase() {
            c @ ' '..='?' => c as u8,
            c @ '@'..='Z' => c as u8 - 0x40,
            _ => b'?',
        };
    }
    line
}
