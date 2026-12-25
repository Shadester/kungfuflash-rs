//! The screen and keyboard of the C64 for `kff acid`: the steps of the pattern
//! and its knobs.

use crate::acid::{Sequencer, Voice};
use crate::library::Library;
use crate::pattern::*;
use crate::screen::{key, piano, Mode, Repeat, Screen, CHARACTERS, SCREEN, SPACE};
use crate::Result;
use serde_json::{json, Value};
use web_time::Instant;

/// Where the steps start on the screen: each has two characters.
const LEFT: usize = 7;
const KNOB_ROW: usize = 9;

pub struct Grid {
    library: Library<Pattern>,
    /// The pattern in the library that `pattern` started from.
    at: usize,
    pub pattern: Pattern,
    /// The one to play after the end of this.
    next: Option<usize>,
    sequencer: Option<Sequencer>,
    /// The note must end.
    stops: bool,
    /// 0 for the steps, then the knobs.
    row: usize,
    step: usize,
    octave: u8,
    mode: Mode,
    message: String,
    shift: [bool; 2],
    repeat: Repeat,
}

impl Grid {
    pub fn new(library: Library<Pattern>, at: usize) -> Self {
        let pattern = library.get(at).expect("a pattern of the library").clone();
        Grid {
            library,
            at,
            pattern,
            next: None,
            sequencer: Some(Sequencer::new(Instant::now())),
            stops: false,
            row: 0,
            step: 0,
            octave: 1,
            mode: Mode::Play,
            message: String::new(),
            shift: [false; 2],
            repeat: Repeat::default(),
        }
    }

    /// Plays what is due, and repeats a key that stays down.
    pub fn run(&mut self, voice: &mut Voice, now: Instant) {
        if std::mem::take(&mut self.stops) {
            voice.stop();
        }
        while let Some(sequencer) = &mut self.sequencer {
            if !sequencer.run(&self.pattern, voice, now) {
                break;
            }
            self.change();
        }
        if let Some(code) = self.repeat.due(now) {
            self.cursor(code);
        }
    }

    /// When the sequencer has something to do next.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let sequencer = self.sequencer.as_ref()?;
        Some(sequencer.due(&self.pattern, now))
    }

    pub fn play(&mut self, on: bool) {
        self.stops = !on;
        self.sequencer = on.then(|| Sequencer::new(Instant::now()));
    }

    /// Goes to this pattern at the end of the one that plays, or at once.
    pub fn choose(&mut self, at: usize) {
        if at < self.library.len() {
            self.next = Some(at);
        }
        if self.sequencer.is_none() {
            self.change();
        }
    }

    pub fn set_step(&mut self, at: usize, step: Step) {
        if at <= self.last() {
            self.pattern.steps[at] = step;
            self.step = at;
        }
    }

    /// Goes to the next pattern, if one is chosen.
    fn change(&mut self) {
        if let Some(at) = self.next.take() {
            self.pattern = self.library.get(at).expect("a pattern").clone();
            self.at = at;
            self.step = self.step.min(self.last());
        }
    }

    fn last(&self) -> usize {
        usize::from(self.pattern.knobs[LENGTH]) - 1
    }

    pub fn set(&mut self, setting: usize, value: u8) {
        let Some(&Setting { min, max, .. }) = SETTINGS.get(setting) else {
            return;
        };
        self.pattern.knobs[setting] = value.clamp(min, max);
        self.step = self.step.min(self.last());
    }

    /// A MIDI message on any channel: only knobs do something.
    pub fn midi(&mut self, [status, a, b]: [u8; 3]) {
        let setting = SETTINGS.iter().position(|s| s.controller == Some(a));
        if let (0xb0, Some(setting)) = (status & 0xf0, setting) {
            let max = u16::from(SETTINGS[setting].max);
            self.row = setting + 1;
            self.set(setting, ((u16::from(b) * max + 63) / 127) as u8);
        }
    }

    pub fn key(&mut self, code: u8, down: bool, voice: &mut Voice, now: Instant) {
        match code {
            key::LEFT_SHIFT => self.shift[0] = down,
            key::RIGHT_SHIFT => self.shift[1] = down,
            _ if down => self.press(code, voice, now),
            _ => {
                self.repeat.release(code);
                if self.sequencer.is_none() {
                    voice.stop();
                }
            }
        }
    }

    fn press(&mut self, code: u8, voice: &mut Voice, now: Instant) {
        self.message.clear();
        if !matches!(self.mode, Mode::Play) {
            if code == key::STOP {
                self.mode = Mode::Play;
            } else if let Some(name) = self.mode.press(code, &self.library) {
                self.save(name);
            }
            return;
        }
        let count = self.library.len();
        let from = self.next.unwrap_or(self.at);
        match code {
            key::RIGHT | key::DOWN => {
                self.repeat.press(code, now);
                self.cursor(code);
            }
            SPACE if self.sequencer.is_none() => self.sequencer = Some(Sequencer::new(now)),
            SPACE | key::STOP => {
                self.sequencer = None;
                voice.stop();
            }
            key::F1 => self.octave = self.octave.saturating_sub(1),
            key::F3 => self.octave = (self.octave + 1).min(5),
            key::F5 => self.next = Some((from + count - 1) % count),
            key::F7 => self.next = Some((from + 1) % count),
            key::RETURN => self.mode = Mode::ask(&self.library, self.at),
            key::DELETE => {
                self.pattern.steps[self.step] = Step::default();
                self.advance();
            }
            _ => {
                let step = &mut self.pattern.steps[self.step];
                match CHARACTERS[usize::from(code)] {
                    b'A' => step.accent = !step.accent,
                    b'F' => step.slide = !step.slide,
                    _ => {
                        if let Some(offset) = piano(code) {
                            let note = 12 * (self.octave + 1) + offset;
                            step.note = Some(note);
                            if self.sequencer.is_none() {
                                voice.start(note, step.accent, false);
                            }
                            self.advance();
                        }
                    }
                }
            }
        }
        if self.sequencer.is_none() {
            self.change();
        }
    }

    fn advance(&mut self) {
        self.step = (self.step + 1) % (self.last() + 1);
    }

    fn cursor(&mut self, code: u8) {
        let back = self.shift[0] || self.shift[1];
        let turn = |at: usize, count: usize| (at + if back { count - 1 } else { 1 }) % count;
        if code == key::DOWN {
            self.row = turn(self.row, KNOBS + 1);
        } else if self.row == 0 {
            self.step = turn(self.step, self.last() + 1);
        } else {
            let setting = self.row - 1;
            let (value, step) = (self.pattern.knobs[setting], SETTINGS[setting].step);
            let value = if back {
                value.saturating_sub(step)
            } else {
                value + step
            };
            self.set(setting, value);
        }
    }

    /// Saves the pattern, without a question.
    pub fn store(&mut self, name: &str) -> Result<()> {
        let pattern = Pattern {
            name: name.trim().to_ascii_uppercase(),
            ..self.pattern.clone()
        };
        self.at = self.library.save(pattern.clone())?;
        self.message = format!("SAVED {}", pattern.name);
        self.pattern = pattern;
        Ok(())
    }

    fn save(&mut self, name: String) {
        if let Err(e) = self.store(&name) {
            eprintln!("cannot save {name:?}: {e}");
            self.message = e.to_string();
            self.mode = Mode::Name(name);
        }
    }

    /// For the web page.
    pub fn state(&self) -> Value {
        let steps = self.pattern.steps[..=self.last()].iter();
        json!({
            "names": self.library.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            "builtIn": (0..self.library.len()).filter(|&i| self.library.is_built_in(i)).count(),
            "at": self.at,
            "next": self.next,
            "name": self.pattern.name,
            "changed": self.library.get(self.at) != Some(&self.pattern),
            "playing": self.sequencer.as_ref().map(|s| s.at),
            "steps": steps.map(|s| json!([s.note, s.accent, s.slide])).collect::<Vec<_>>(),
            "knobs": self.pattern.knobs,
            "values": (0..KNOBS).map(|i| self.pattern.value_name(i)).collect::<Vec<_>>(),
        })
    }

    /// The whole screen, in screen codes.
    pub fn draw(&self) -> [u8; SCREEN] {
        let mut screen = Screen::new();
        let changed = self.library.get(self.at) != Some(&self.pattern);
        let changed = if changed { " (CHANGED)" } else { "" };
        let title = format!("PATTERN {}: {}{changed}", self.at, self.pattern.name);
        screen.line(0, &title);
        if let Some(next) = self.next.and_then(|at| self.library.get(at)) {
            screen.line(1, &format!("NEXT: {}", next.name));
        }

        let shown = &self.pattern.steps[..=self.last()];
        let row = |name: &str, cell: &dyn Fn(&Step) -> String| {
            let cells: String = shown.iter().map(|s| format!("{:<2}", cell(s))).collect();
            format!("{name:<LEFT$}{cells}")
        };
        let mark = |on: bool, mark: &str| if on { mark } else { "." }.to_string();
        let note = |s: &Step| s.note.map_or("-".into(), |n| note_name(n).0.into());
        let octave = |s: &Step| s.note.map_or(String::new(), |n| note_name(n).1.to_string());
        screen.line(3, &row("NOTE", &note));
        screen.line(4, &row("OCTAVE", &octave));
        screen.line(5, &row("ACCENT", &|s| mark(s.accent, "A")));
        screen.line(6, &row("SLIDE", &|s| mark(s.slide, "F")));
        let mut reverse = |row: usize, from: usize, count: usize| {
            screen.0[row * 40 + from..][..count]
                .iter_mut()
                .for_each(|c| *c |= 0x80);
        };
        (3..7).for_each(|r| reverse(r, LEFT + 2 * self.step, 2));
        if let Some(sequencer) = &self.sequencer {
            reverse(7, LEFT + 2 * sequencer.at, 2);
        }
        if self.row == 0 {
            (3..7).for_each(|r| reverse(r, 0, LEFT - 1));
        }

        for (i, setting) in SETTINGS.iter().enumerate() {
            let part = usize::from(self.pattern.knobs[i] - setting.min) * 16;
            let bar = part / usize::from(setting.max - setting.min);
            let name = setting.key.to_ascii_uppercase();
            let text = format!(" {name:<10}{:<9}", self.pattern.value_name(i));
            screen.line(KNOB_ROW + i, &text);
            let line = &mut screen.0[(KNOB_ROW + i) * 40..][..40];
            line[21..21 + 16].fill(b'.');
            line[21..21 + bar].fill(b' ' | 0x80);
            if i + 1 == self.row {
                line[..20].iter_mut().for_each(|c| *c |= 0x80);
            }
        }
        if matches!(self.mode, Mode::Play) {
            screen.line(20, "CURSOR KEYS: CHOOSE, CHANGE");
        }
        let space = if self.sequencer.is_some() {
            "STOP"
        } else {
            "PLAY"
        };
        self.mode.draw(
            &mut screen,
            [
                &format!("LETTERS: NOTE  F1 F3: OCTAVE {} DEL: REST", self.octave),
                "A: ACCENT      F: SLIDE",
                &format!("SPACE: {space}    F5 F7: PATTERN  RET: SAVE"),
            ],
        );
        screen.line(24, &self.message);
        screen.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::screen_codes;
    use web_time::Duration;

    struct Test {
        grid: Grid,
        voice: Voice,
        now: Instant,
    }

    impl Test {
        fn new() -> Self {
            Test {
                grid: Grid::new(Library::new(None, |_| Ok(())).unwrap(), 0),
                voice: Voice::new(true),
                now: Instant::now(),
            }
        }

        fn tap(&mut self, code: u8) {
            self.grid.key(code, true, &mut self.voice, self.now);
            self.grid.key(code, false, &mut self.voice, self.now);
        }

        fn letters(&mut self, text: &str) {
            for c in text.bytes() {
                self.tap(CHARACTERS.iter().position(|&k| k == c).unwrap() as u8);
            }
        }

        fn shows(&self, text: &str) -> bool {
            let codes = screen_codes(text);
            let screen = self.grid.draw();
            screen
                .windows(text.len())
                .any(|w| w.iter().zip(codes).all(|(a, b)| a & 0x7f == b))
        }
    }

    #[test]
    fn keys_change_steps() {
        let mut t = Test::new();
        assert!(!t.shows("CHANGED"));
        t.letters("AFZ"); // accent, slide, C1, and to step 1
        let step = t.grid.pattern.steps[0];
        assert_eq!((step.note, step.accent, step.slide), (Some(24), true, true));
        t.tap(key::DELETE);
        assert_eq!(t.grid.pattern.steps[1], Step::default());
        t.tap(key::F3);
        t.letters("S");
        assert_eq!(t.grid.pattern.steps[2].note, Some(37));
        assert!(t.shows("NOTE   C - C#"));
        assert!(t.shows("CHANGED"));
        t.grid.key(key::LEFT_SHIFT, true, &mut t.voice, t.now);
        (0..4).for_each(|_| t.tap(key::RIGHT));
        assert_eq!(t.grid.step, 15);
        // The highest note
        (0..9).for_each(|_| t.tap(key::F3));
        t.letters("*");
        t.grid.draw();
    }

    #[test]
    fn knobs_and_length() {
        let mut t = Test::new();
        t.grid.step = 15;
        t.grid.midi([0xb2, 74, 127]);
        t.grid.midi([0x92, 71, 0]); // a note
        assert_eq!(t.grid.pattern.knobs[CUTOFF..=RESONANCE], [127, 15]);
        t.tap(key::RIGHT);
        assert_eq!(t.grid.pattern.knobs[CUTOFF], 127);
        t.grid.row = LENGTH + 1;
        t.grid.shift[0] = true;
        (0..20).for_each(|_| t.tap(key::RIGHT));
        assert_eq!((t.grid.pattern.knobs[LENGTH], t.grid.step), (1, 0));
        t.grid.row = TEMPO + 1;
        (0..200).for_each(|_| t.tap(key::RIGHT));
        assert_eq!(t.grid.pattern.knobs[TEMPO], 60);
        t.grid.draw();
    }

    #[test]
    fn patterns_change_at_the_end() {
        let mut t = Test::new();
        let bar: Duration = (0..16).map(|s| t.grid.pattern.duration(s)).sum();
        t.grid.sequencer = Some(Sequencer::new(t.now));
        t.grid.run(&mut t.voice, t.now);
        t.tap(key::F7);
        t.tap(key::F7);
        t.grid
            .run(&mut t.voice, t.now + bar - Duration::from_millis(1));
        assert_eq!(t.grid.pattern.name, "SQUELCH");
        assert!(t.shows("NEXT: NIGHT BUS"));
        for ms in 0..20 {
            t.grid
                .run(&mut t.voice, t.now + bar + Duration::from_millis(ms));
        }
        assert_eq!(t.grid.pattern.name, "NIGHT BUS");
        // At once when it does not play
        t.tap(SPACE);
        t.tap(key::F5);
        assert_eq!(t.grid.pattern.name, "RUBBER");
    }

    #[test]
    fn saving() {
        let mut t = Test::new();
        t.letters("Z");
        t.tap(key::RETURN);
        t.letters("SQUELCH");
        t.tap(key::RETURN);
        assert!(t.shows("BUILT-IN PATTERNS DO NOT CHANGE"));
        (0..7).for_each(|_| t.tap(key::DELETE));
        t.letters("MINE");
        t.tap(key::RETURN);
        assert!(t.shows("SAVED MINE"));
        assert!(!t.shows("CHANGED"));
        assert_eq!(t.grid.pattern.steps[0].note, Some(24));
    }

    #[test]
    fn the_web_page() {
        let mut t = Test::new();
        assert_eq!(t.grid.state()["playing"], 0);
        t.grid.play(false);
        t.grid.choose(1);
        t.grid.choose(100);
        t.grid.set(LENGTH, 2);
        t.grid.set(100, 1);
        let step = Step {
            note: Some(24),
            accent: true,
            slide: false,
        };
        t.grid.set_step(1, step);
        t.grid.set_step(2, step); // past the end
        assert!(t.grid.store("rubber").is_err());
        t.grid.store(" mine ").unwrap();
        let state = t.grid.state();
        assert_eq!(state["name"], "MINE");
        assert_eq!(
            state["steps"],
            json!([[28, false, false], [24, true, false]])
        );
        assert_eq!(state["playing"], Value::Null);
        assert_eq!(state["changed"], false);
    }
}
