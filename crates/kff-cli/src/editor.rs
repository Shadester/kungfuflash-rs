//! The screen and keyboard of the C64 for `kff midi`: a piano and an editor
//! for the sound.

use crate::sid::screen_codes;
use crate::sound::*;
use crate::synth::Synth;
use std::time::{Duration, Instant};

pub const SCREEN: usize = 1000;
const WIDTH: usize = 40;

/// Keys as `c64/midi.s` numbers them.
mod key {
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
const CHARACTERS: &[u8; 64] = b"________3WA4ZSE_5RD6CFTX7YG8BHUV9IJ0MKON+PL-.:@,_*;__=_/1__2 _Q_";

/// Piano keys from C: the lower rows, then an octave higher the upper ones.
const LOWER: &[u8] = b"ZSXDCVGBHNJM,L.:/";
const UPPER: &[u8] = b"Q2W3ER5T6Y7UI9O0P@-*";

fn piano(code: u8) -> Option<u8> {
    let c = CHARACTERS[usize::from(code)];
    let at = |row: &[u8]| row.iter().position(|&k| k == c);
    at(LOWER)
        .or_else(|| at(UPPER).map(|i| i + 12))
        .map(|i| i as u8)
}

const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

enum Mode {
    Play,
    /// Typing a name to save under.
    Name(String),
    /// Asking whether to replace the sound with this name.
    Replace(String),
}

pub struct Editor {
    library: Library,
    /// The sound in the library that `sound` started from.
    at: usize,
    sound: Sound,
    row: usize,
    octave: u8,
    mode: Mode,
    message: String,
    shift: [bool; 2],
    /// Notes of the keys that are down.
    notes: Vec<(u8, u8)>,
    /// A cursor key that is down, and when it works again.
    repeat: Option<(u8, Instant)>,
}

impl Editor {
    pub fn new(library: Library, at: usize) -> Self {
        let sound = library.get(at).expect("a sound of the library").clone();
        Editor {
            library,
            at,
            sound,
            row: 0,
            octave: 4,
            mode: Mode::Play,
            message: String::new(),
            shift: [false; 2],
            notes: Vec::new(),
            repeat: None,
        }
    }

    pub fn sound(&self) -> &Sound {
        &self.sound
    }

    fn select(&mut self, at: usize, synth: &mut Synth) {
        if let Some(sound) = self.library.get(at) {
            self.sound = sound.clone();
            self.at = at;
            synth.set_sound(0, self.sound.clone());
        }
    }

    fn set(&mut self, setting: usize, value: u8, synth: &mut Synth) {
        self.sound.values[setting] = value.min(SETTINGS[setting].max);
        synth.set_sound(0, self.sound.clone());
    }

    /// A MIDI message on any channel.
    pub fn midi(&mut self, [status, a, b]: [u8; 3], synth: &mut Synth) {
        match status & 0xf0 {
            0xc0 => self.select(a.into(), synth),
            0xb0 if a == 7 => synth.volume = b / 8,
            0xb0 => match SETTINGS.iter().position(|s| s.controller == Some(a)) {
                Some(setting) => {
                    let max = u16::from(SETTINGS[setting].max);
                    let value = (u16::from(b) * max + 63) / 127;
                    self.row = setting;
                    self.set(setting, value as u8, synth);
                }
                None => synth.message(0, [status, a, b]),
            },
            _ => synth.message(0, [status, a, b]),
        }
    }

    pub fn key(&mut self, code: u8, down: bool, synth: &mut Synth, now: Instant) {
        match code {
            key::LEFT_SHIFT => self.shift[0] = down,
            key::RIGHT_SHIFT => self.shift[1] = down,
            _ if down => self.press(code, synth, now),
            _ => {
                self.repeat = self.repeat.filter(|r| r.0 != code);
                if let Some(i) = self.notes.iter().position(|n| n.0 == code) {
                    let (_, note) = self.notes.remove(i);
                    synth.note_off(0, note);
                }
            }
        }
    }

    fn press(&mut self, code: u8, synth: &mut Synth, now: Instant) {
        self.message.clear();
        if code == key::STOP {
            self.mode = Mode::Play;
            synth.silence();
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Play) {
            Mode::Play => self.play(code, synth, now),
            Mode::Name(name) => self.type_name(name, code),
            Mode::Replace(name) => match CHARACTERS[usize::from(code)] {
                b'Y' => self.save(name),
                b'N' => self.mode = Mode::Name(name),
                _ => self.mode = Mode::Replace(name),
            },
        }
    }

    fn play(&mut self, code: u8, synth: &mut Synth, now: Instant) {
        let count = self.library.len();
        match code {
            key::RIGHT | key::DOWN => {
                self.repeat = Some((code, now + REPEAT_AFTER));
                self.cursor(code, synth);
            }
            key::F1 => self.octave = self.octave.saturating_sub(1),
            key::F3 => self.octave = (self.octave + 1).min(7),
            key::F5 => self.select((self.at + count - 1) % count, synth),
            key::F7 => self.select((self.at + 1) % count, synth),
            key::RETURN => {
                let name = if self.library.is_built_in(self.at) {
                    String::new()
                } else {
                    self.sound.name.clone()
                };
                self.mode = Mode::Name(name);
            }
            _ => {
                if let Some(offset) = piano(code) {
                    let note = 12 * (self.octave + 1) + offset;
                    if note < 128 {
                        self.notes.push((code, note));
                        synth.note_on(0, note);
                    }
                }
            }
        }
    }

    fn cursor(&mut self, code: u8, synth: &mut Synth) {
        let back = self.shift[0] || self.shift[1];
        let rows = SETTINGS.len();
        if code == key::DOWN {
            self.row = (self.row + if back { rows - 1 } else { 1 }) % rows;
        } else {
            let value = self.sound.values[self.row];
            let value = if back {
                value.saturating_sub(1)
            } else {
                value + 1
            };
            self.set(self.row, value, synth);
        }
    }

    /// Repeats a cursor key that stays down.
    pub fn wait(&mut self, synth: &mut Synth, now: Instant) {
        if let Some((code, _)) = self.repeat.filter(|r| r.1 <= now) {
            self.repeat = Some((code, now + REPEAT_EVERY));
            self.cursor(code, synth);
        }
    }

    fn type_name(&mut self, mut name: String, code: u8) {
        match (code, CHARACTERS[usize::from(code)]) {
            (key::DELETE, _) => {
                name.pop();
            }
            (key::RETURN, _) => {
                let name = name.trim().to_string();
                return match self.library.find(&name) {
                    Some(at) if !self.library.is_built_in(at) => self.mode = Mode::Replace(name),
                    _ => self.save(name),
                };
            }
            (_, b'_') => {}
            (_, c) if name.len() < NAME_LENGTH => name.push(c.into()),
            _ => {}
        }
        self.mode = Mode::Name(name);
    }

    fn save(&mut self, name: String) {
        let sound = Sound {
            name: name.clone(),
            values: self.sound.values,
        };
        match self.library.save(sound.clone()) {
            Ok(at) => {
                self.at = at;
                self.sound = sound;
                self.message = format!("SAVED {name}");
            }
            Err(e) => {
                eprintln!("cannot save {name:?}: {e}");
                self.message = e.to_string();
                self.mode = Mode::Name(name);
            }
        }
    }

    /// The whole screen, in screen codes.
    pub fn draw(&self) -> [u8; SCREEN] {
        let mut screen = Screen::new();
        let changed = self.library.get(self.at) != Some(&self.sound);
        screen.line(
            0,
            &format!(
                "SOUND {}: {}{}",
                self.at,
                self.sound.name,
                if changed { " (CHANGED)" } else { "" }
            ),
        );
        for (i, setting) in SETTINGS.iter().enumerate() {
            let bar = usize::from(self.sound.values[i]) * 16 / usize::from(setting.max);
            let text = format!(
                " {:<10}{:<9}",
                setting.key.to_ascii_uppercase(),
                self.sound.value_name(i)
            );
            screen.line(2 + i, &text);
            let line = &mut screen.0[(2 + i) * WIDTH..][..WIDTH];
            line[21..21 + 16].fill(b'.');
            line[21..21 + bar].fill(b' ' | 0x80);
            if i == self.row {
                line[..20].iter_mut().for_each(|c| *c |= 0x80);
            }
        }
        match &self.mode {
            Mode::Play => {
                let octave = format!("CURSOR KEYS: CHANGE  F1 F3: OCTAVE {}", self.octave);
                screen.line(21, &octave);
                screen.line(22, "F5 F7: SOUND         RETURN: SAVE");
                screen.line(23, "LETTERS: PLAY        RUN/STOP: SILENCE");
            }
            Mode::Name(name) => {
                screen.line(21, &format!("SAVE AS: {name}_"));
                screen.line(22, "RETURN: SAVE         RUN/STOP: CANCEL");
            }
            Mode::Replace(name) => screen.line(21, &format!("REPLACE {name}? Y/N")),
        }
        screen.line(24, &self.message);
        screen.0
    }
}

pub struct Screen(pub [u8; SCREEN]);

impl Screen {
    pub fn new() -> Self {
        Screen([b' '; SCREEN])
    }

    pub fn line(&mut self, row: usize, text: &str) {
        self.0[row * WIDTH..][..WIDTH].copy_from_slice(&screen_codes(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(c: u8) -> u8 {
        CHARACTERS.iter().position(|&k| k == c).unwrap() as u8
    }

    struct Test {
        editor: Editor,
        synth: Synth,
        now: Instant,
    }

    impl Test {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("kff-{name}-{}.json", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let editor = Editor::new(Library::open(&path).unwrap(), 0);
            let synth = Synth::new(true, editor.sound());
            Test {
                editor,
                synth,
                now: Instant::now(),
            }
        }

        fn tap(&mut self, code: u8) {
            self.editor.key(code, true, &mut self.synth, self.now);
            self.editor.key(code, false, &mut self.synth, self.now);
        }

        fn shows(&self, text: &str) -> bool {
            let codes = screen_codes(text);
            let screen = self.editor.draw();
            screen
                .windows(text.len())
                .any(|w| w.iter().zip(codes).all(|(a, b)| a & 0x7f == b))
        }
    }

    #[test]
    fn key_table() {
        assert_eq!(CHARACTERS[usize::from(N)], b'N');
        assert_eq!(CHARACTERS[usize::from(P)], b'P');
        assert_eq!(CHARACTERS[usize::from(SPACE)], b' ');
        assert_eq!(piano(code(b'Z')), Some(0));
        assert_eq!(piano(code(b'Q')), Some(12));
        assert_eq!(piano(key::RETURN), None);
        for k in LOWER.iter().chain(UPPER) {
            assert!(CHARACTERS.contains(k), "{}", char::from(*k));
        }
    }

    #[test]
    fn cursor_keys_change_the_sound() {
        let mut t = Test::new("cursor");
        (0..ATTACK).for_each(|_| t.tap(key::DOWN));
        t.tap(key::RIGHT);
        t.tap(key::RIGHT);
        assert_eq!(t.synth.sound(0).values[ATTACK], 2);
        assert!(t.shows("LEAD (CHANGED)"));
        t.editor.key(key::LEFT_SHIFT, true, &mut t.synth, t.now);
        (0..4).for_each(|_| t.tap(key::RIGHT));
        assert_eq!(t.synth.sound(0).values[ATTACK], 0);
        t.tap(key::DOWN);
        assert_eq!(t.editor.row, ATTACK - 1);
        t.editor.key(key::LEFT_SHIFT, false, &mut t.synth, t.now);

        // Held down
        t.editor.key(key::RIGHT, true, &mut t.synth, t.now);
        t.editor.wait(&mut t.synth, t.now);
        assert_eq!(t.editor.sound.values[SWEEP], 1);
        t.editor.wait(&mut t.synth, t.now + REPEAT_AFTER);
        assert_eq!(t.editor.sound.values[SWEEP], 2);

        // Not past the end
        t.editor.set(SWEEP, 255, &mut t.synth);
        t.tap(key::RIGHT);
        assert_eq!(t.editor.sound.values[SWEEP], 15);
    }

    #[test]
    fn midi_knobs_and_programs() {
        let mut t = Test::new("knobs");
        t.editor.midi([0xb3, 74, 127], &mut t.synth);
        assert_eq!(t.synth.sound(0).values[CUTOFF], 127);
        t.editor.midi([0xb3, 73, 64], &mut t.synth);
        assert_eq!(t.synth.sound(0).values[ATTACK], 8);
        t.editor.midi([0xc0, 1, 0], &mut t.synth);
        assert_eq!(t.synth.sound(0).name, "BASS");
        t.editor.midi([0xc0, 100, 0], &mut t.synth); // there is none
        assert_eq!(t.synth.sound(0).name, "BASS");
    }

    #[test]
    fn saving() {
        let mut t = Test::new("saving");
        let write = |t: &mut Test, name: &[u8]| {
            t.tap(key::RETURN);
            name.iter().for_each(|&c| t.tap(code(c)));
            t.tap(key::RETURN);
        };
        write(&mut t, b"LEAD");
        assert!(t.shows("BUILT-IN SOUNDS DO NOT CHANGE"));
        (0..4).for_each(|_| t.tap(key::DELETE));
        b"MINE".iter().for_each(|&c| t.tap(code(c)));
        t.tap(key::RETURN);
        assert!(t.shows("SAVED MINE"));
        let count = t.editor.library.len();

        // Again: the name is there already, so it asks.
        t.tap(key::RIGHT);
        t.tap(key::RETURN);
        t.tap(key::RETURN);
        assert!(t.shows("REPLACE MINE? Y/N"));
        t.tap(code(b'Y'));
        assert_eq!(t.editor.library.len(), count);
        assert!(!t.shows("CHANGED"));
        // The letters of a name are not notes.
        assert_eq!(
            t.synth
                .changes()
                .iter()
                .filter(|c| c.1 & 0xf1 == 0x21)
                .count(),
            0
        );
    }
}
