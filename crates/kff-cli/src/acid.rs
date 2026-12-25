//! `kff acid`: a bass line in the style of the TB-303, on one voice of the SID
//! and its filter. The C64 side is `c64/midi.s`.

use crate::grid::Grid;
use crate::midi::Link;
use crate::pattern::*;
use crate::synth::{tone, Changes, REGISTERS};
use kff_core::{Port, Result};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// The sound: time passes in `run`, and notes come from `start` and `stop`.
pub struct Voice {
    pal: bool,
    gate: bool,
    /// The host has not sent this start yet.
    starts: bool,
    note: f32,
    /// On its way to the note, in semitones.
    pitch: f32,
    /// 1 at the start of a note, then falls to 0.
    envelope: f32,
    accent: bool,
    /// Grows with each accent and leaks away slowly.
    charge: f32,
    sent: Changes,
}

impl Voice {
    pub fn new(pal: bool) -> Self {
        Voice {
            pal,
            gate: false,
            starts: false,
            note: 33.0,
            pitch: 33.0,
            envelope: 0.0,
            accent: false,
            charge: 0.0,
            sent: Changes::default(),
        }
    }

    pub fn start(&mut self, note: u8, accent: bool, slides: bool) {
        self.note = f32::from(note);
        if slides && self.gate {
            return; // the same note goes on, at another pitch
        }
        self.pitch = self.note;
        self.gate = true;
        self.starts = true;
        self.envelope = 1.0;
        self.accent = accent;
        if accent {
            self.charge += (1.0 - self.charge) * 0.5;
        }
    }

    pub fn stop(&mut self) {
        self.gate = false;
    }

    pub fn run(&mut self, knobs: &[u8; KNOBS], time: Duration) {
        let time = time.as_secs_f32();
        let fall = |seconds: f32| (-time / seconds).exp();
        // Nearly there after 60 ms.
        self.pitch = self.note + (self.pitch - self.note) * fall(0.02);
        let decay = if self.accent {
            0.06
        } else {
            0.05 * 12f32.powf(f32::from(knobs[DECAY]) / 127.0)
        };
        self.envelope *= fall(decay);
        self.charge *= fall(0.4);
    }

    fn registers(&self, knobs: &[u8; KNOBS]) -> [u8; REGISTERS] {
        let knob = |k: usize| f32::from(knobs[k]) / 127.0;
        let accent = if self.accent { knob(ACCENT) } else { 0.0 };
        // The ear hears cutoff in octaves, and the chip counts almost in hertz.
        let octaves = 5.0 * knob(CUTOFF)
            + 4.5 * knob(ENVELOPE) * self.envelope
            + 1.5 * knob(ACCENT) * self.charge * self.envelope.max(0.3)
            + 0.5 * accent * self.envelope;
        let cutoff = (24.0 * octaves.exp2()).min(2047.0) as u16;
        let tuning = f32::from(knobs[TUNING]) - 12.0;
        let [low, high] = tone(self.pitch + tuning, self.pal).to_le_bytes();
        let mut out = [0; REGISTERS];
        out[..7].copy_from_slice(&[
            low,
            high,
            0x00,
            0x08, // a square
            if knobs[WAVE] == 0 { 0x20 } else { 0x40 } | u8::from(self.gate),
            0x0b, // no attack and a slow decay
            0x00,
        ]);
        out[21] = (cutoff & 7) as u8;
        out[22] = (cutoff >> 3) as u8;
        out[23] = knobs[RESONANCE] << 4 | 1;
        // Low-pass and band-pass together let the resonance stand out.
        out[24] = 0x30 | (10.0 + 5.0 * accent).round() as u8;
        out
    }

    /// The registers to write now, in this order.
    pub fn changes(&mut self, knobs: &[u8; KNOBS]) -> Vec<(u8, u8)> {
        const CONTROL: usize = 4;
        let registers = self.registers(knobs);
        let mut out = Vec::new();
        if std::mem::take(&mut self.starts) {
            self.sent.restart(CONTROL, registers[CONTROL], &mut out);
        }
        // The filter first, and the gate last.
        for r in (21..REGISTERS).chain([5, 6, 2, 3, 0, 1]) {
            self.sent.write(r, registers[r], &mut out);
        }
        self.sent.write(CONTROL, registers[CONTROL], &mut out);
        out
    }
}

/// Plays the steps of a pattern at their exact times.
pub struct Sequencer {
    pub at: usize,
    since: Instant,
    /// The step at `at` has not started yet.
    starts: bool,
    /// The step before slides into this one.
    slides: bool,
}

impl Sequencer {
    pub fn new(now: Instant) -> Self {
        Sequencer {
            at: 0,
            since: now,
            starts: true,
            slides: false,
        }
    }

    /// Does all that is due. Returns early with true at the end of the pattern,
    /// when it can change.
    pub fn run(&mut self, pattern: &Pattern, voice: &mut Voice, now: Instant) -> bool {
        if now.saturating_duration_since(self.since) > Duration::from_secs(2) {
            self.since = now; // the computer slept
        }
        loop {
            let step = pattern.steps[self.at];
            if std::mem::take(&mut self.starts) {
                match step.note {
                    Some(note) => voice.start(note, step.accent, self.slides),
                    None => voice.stop(),
                }
            }
            let length = pattern.duration(self.at);
            if now < self.since + length {
                if !step.slide && now >= self.since + length.mul_f32(0.55) {
                    voice.stop();
                }
                return false;
            }
            self.since += length;
            self.slides = step.slide && step.note.is_some();
            self.starts = true;
            self.at += 1;
            if self.at >= usize::from(pattern.knobs[LENGTH]) {
                self.at = 0;
                return true;
            }
        }
    }
}

/// Plays until the port fails.
pub fn live<P: Port>(
    port: &mut P,
    mut grid: Grid,
    input: &Receiver<[u8; 3]>,
    timeout: Duration,
) -> Result<()> {
    let mut link = Link::connect(port, timeout)?;
    let mut voice = Voice::new(link.pal);
    let mut last = Instant::now();
    loop {
        for message in input.try_iter() {
            grid.midi(message);
        }
        let now = Instant::now();
        voice.run(&grid.pattern.knobs, now - last);
        last = now;
        grid.run(&mut voice, now);
        let screen = grid.draw();
        for (code, down) in link.turn(|| voice.changes(&grid.pattern.knobs), &screen)? {
            grid.key(code, down, &mut voice, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(steps: &str) -> Pattern {
        // 120 ms for each step
        Pattern::new("TEST", steps, &[(TEMPO, 125)]).unwrap()
    }

    /// Plays in steps of 1 ms: when the gate changed, and the note.
    fn play(pattern: &Pattern, milliseconds: u64) -> Vec<(u64, bool, f32)> {
        let start = Instant::now();
        let mut voice = Voice::new(true);
        let mut sequencer = Sequencer::new(start);
        let mut out = Vec::new();
        for time in 0..milliseconds {
            while sequencer.run(pattern, &mut voice, start + Duration::from_millis(time)) {}
            let now = (voice.gate, voice.note);
            let same = out.last().is_some_and(|&(_, g, n)| (g, n) == now);
            if voice.starts || !same {
                out.push((time, now.0, now.1));
            }
            voice.changes(&pattern.knobs);
        }
        out
    }

    #[test]
    fn times_rests_and_slides() {
        assert_eq!(
            play(&pattern("C2 - D2~ E2"), 480),
            [
                (0, true, 36.0),
                (67, false, 36.0),
                (240, true, 38.0),
                (360, true, 40.0), // the gate stayed on
                (427, false, 40.0),
            ]
        );
        let mut swing = pattern("C2 C2 C2 C2");
        swing.knobs[SWING] = 127;
        let starts: Vec<u64> = play(&swing, 480)
            .iter()
            .filter(|e| e.1)
            .map(|e| e.0)
            .collect();
        assert_eq!(starts, [0, 180, 240, 420]);
    }

    #[test]
    fn a_slide_glides_without_a_new_note() {
        let knobs = pattern("C2").knobs;
        let gates = |c: Vec<(u8, u8)>| c.iter().filter(|c| c.0 == 4).count();
        let mut voice = Voice::new(true);
        voice.start(36, false, false);
        assert_eq!(gates(voice.changes(&knobs)), 1);
        voice.run(&knobs, Duration::from_millis(100));
        let envelope = voice.envelope;
        voice.start(48, false, true);
        assert_eq!((voice.pitch, voice.envelope), (36.0, envelope));
        assert_eq!(gates(voice.changes(&knobs)), 0);
        voice.run(&knobs, Duration::from_millis(60));
        assert!(voice.pitch > 47.0 && voice.pitch < 48.0);
        // A new note at once: the gate must go off and on.
        voice.start(36, false, false);
        assert_eq!(gates(voice.changes(&knobs)), 2);
    }

    #[test]
    fn accents_are_louder_brighter_and_shorter() {
        let knobs = pattern("C2").knobs;
        let cutoff = |v: &Voice| {
            let r = v.registers(&knobs);
            u16::from(r[22]) << 3 | u16::from(r[21])
        };
        let mut plain = Voice::new(true);
        let mut accent = Voice::new(true);
        plain.start(36, false, false);
        accent.start(36, true, false);
        assert!(cutoff(&accent) > cutoff(&plain));
        assert!(accent.registers(&knobs)[24] > plain.registers(&knobs)[24]);
        let once = accent.charge;
        for voice in [&mut plain, &mut accent] {
            voice.run(&knobs, Duration::from_millis(100));
        }
        assert!(accent.envelope < plain.envelope);
        accent.start(36, true, false);
        assert!(accent.charge > once);
    }
}
