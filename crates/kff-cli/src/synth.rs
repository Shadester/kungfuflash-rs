//! Notes to SID registers, for `kff midi`. Time only passes in `tick()`.

use crate::sound::*;

pub const REGISTERS: usize = 25;
/// Calls of `tick` per second.
pub const TICKS: u32 = 50;
const GATE: u8 = 1;
pub const DRUMS: usize = 9;

/// The SID frequency for a pitch in semitones, as MIDI counts them.
pub fn tone(pitch: f32, pal: bool) -> u16 {
    let clock = if pal { 985_248.0 } else { 1_022_727.0 };
    let hertz = 440.0 * ((pitch - 69.0) / 12.0).exp2();
    // Saturates for the highest notes.
    (hertz * 16_777_216.0 / clock).round() as u16
}

/// Finds the registers that differ from what the C64 has.
#[derive(Default)]
pub struct Changes([Option<u8>; REGISTERS]);

impl Changes {
    pub fn write(&mut self, register: usize, value: u8, out: &mut Vec<(u8, u8)>) {
        if self.0[register] != Some(value) {
            self.0[register] = Some(value);
            out.push((register as u8, value));
        }
    }

    /// Ends the old note, so that a new one can start with the next `write`.
    pub fn restart(&mut self, control: usize, value: u8, out: &mut Vec<(u8, u8)>) {
        if self.0[control].is_some_and(|c| c & GATE != 0) {
            out.push((control as u8, value & !GATE));
            self.0[control] = None;
        }
    }
}

#[derive(Clone)]
struct Part {
    sound: Sound,
    /// In semitones.
    bend: f32,
    /// 0 to 1.
    wheel: f32,
    pedal: bool,
    /// A note can only replace one that is not more important.
    importance: u8,
}

#[derive(Clone, Copy, Default)]
struct Voice {
    part: usize,
    note: u8,
    gate: bool,
    /// The key is up, but the pedal is down.
    pedal: bool,
    /// The host has not sent this start yet.
    starts: bool,
    /// The note ended before its start was sent.
    ends: bool,
    /// When it started or ended: larger is later.
    order: u64,
    /// Semitones, on its way to the note.
    pitch: f32,
    ticks: u32,
}

pub struct Synth {
    pal: bool,
    parts: Vec<Part>,
    voices: [Voice; 3],
    /// Keys that are down, for one-note sounds.
    keys: Vec<(usize, u8)>,
    order: u64,
    last_pitch: Option<f32>,
    ticks: u32,
    /// 0 to 15.
    pub volume: u8,
    /// The part whose sound sets the only filter.
    pub filter_part: usize,
    /// Keep the highest and lowest notes, for files.
    pub keep_outer: bool,
    sent: Changes,
}

impl Synth {
    pub fn new(pal: bool, sound: &Sound) -> Self {
        let part = Part {
            sound: sound.clone(),
            bend: 0.0,
            wheel: 0.0,
            pedal: false,
            importance: 1,
        };
        Synth {
            pal,
            parts: vec![part; 16],
            voices: Default::default(),
            keys: Vec::new(),
            order: 0,
            last_pitch: None,
            ticks: 0,
            volume: 15,
            filter_part: 0,
            keep_outer: false,
            sent: Changes::default(),
        }
    }

    #[cfg(test)]
    pub fn sound(&self, part: usize) -> &Sound {
        &self.parts[part].sound
    }

    pub fn set_sound(&mut self, part: usize, sound: Sound) {
        let voices = sound.values[VOICES];
        if voices != self.parts[part].sound.values[VOICES] {
            self.silence();
        }
        self.parts[part].sound = sound;
    }

    pub fn set_importance(&mut self, part: usize, importance: u8) {
        self.parts[part].importance = importance;
    }

    fn fat(&self, part: usize) -> bool {
        self.parts[part].sound.values[VOICES] == FAT
    }

    fn start(&mut self, voice: usize, part: usize, note: u8) {
        self.order += 1;
        let target = f32::from(note);
        let glides = self.parts[part].sound.values[GLIDE] > 0;
        self.voices[voice] = Voice {
            part,
            note,
            gate: true,
            starts: true,
            order: self.order,
            pitch: self.last_pitch.filter(|_| glides).unwrap_or(target),
            ..Voice::default()
        };
    }

    fn end(&mut self, voice: usize) {
        self.order += 1;
        let voice = &mut self.voices[voice];
        voice.pedal = false;
        voice.order = self.order;
        if voice.starts {
            voice.ends = true;
        } else {
            voice.gate = false;
        }
    }

    /// The voice for a new note, if there is one that it may use.
    fn choose(&self, part: usize, note: u8) -> Option<usize> {
        let by_order = |&v: &usize| self.voices[v].order;
        if let Some(same) = (0..3).find(|&v| {
            (self.voices[v].part, self.voices[v].note) == (part, note) && self.voices[v].order > 0
        }) {
            return Some(same);
        }
        let importance = |v: usize| self.parts[self.voices[v].part].importance;
        let own = self.parts[part].importance;
        // Two parts of a file with the same note need only one voice.
        if self.keep_outer {
            let double = |v: &usize| self.voices[*v].gate && self.voices[*v].note == note;
            if let Some(v) = (0..3).find(double) {
                return Some(v).filter(|&v| importance(v) < own);
            }
        }
        let free = |v: &usize| !self.voices[*v].gate || self.voices[*v].ends;
        if let Some(free) = (0..3).filter(free).min_by_key(by_order) {
            return Some(free);
        }
        let least = (0..3).map(importance).min()?;
        if least > own {
            return None;
        }
        let mut victims: Vec<usize> = (0..3).filter(|&v| importance(v) == least).collect();
        if self.keep_outer && victims.len() == 3 {
            victims.sort_by_key(|&v| self.voices[v].note);
            return Some(victims[1]);
        }
        victims.into_iter().min_by_key(by_order)
    }

    pub fn note_on(&mut self, part: usize, note: u8) {
        if self.fat(part) {
            self.keys.retain(|&k| k != (part, note));
            self.keys.push((part, note));
            (0..3).for_each(|v| self.start(v, part, note));
        } else if let Some(voice) = self.choose(part, note) {
            self.start(voice, part, note);
        }
        self.last_pitch = Some(f32::from(note));
    }

    pub fn note_off(&mut self, part: usize, note: u8) {
        self.keys.retain(|&k| k != (part, note));
        let fat = self.fat(part);
        for v in 0..3 {
            let voice = self.voices[v];
            if !voice.gate || voice.ends || (voice.part, voice.note) != (part, note) {
                continue;
            }
            // Back to a key that is still down.
            let below = self.keys.iter().rev().find(|k| k.0 == part);
            if let (true, Some(&(_, below))) = (fat, below) {
                self.voices[v].note = below;
                self.last_pitch = Some(f32::from(below));
            } else if self.parts[part].pedal {
                self.voices[v].pedal = true;
            } else {
                self.end(v);
            }
        }
    }

    pub fn pedal(&mut self, part: usize, down: bool) {
        self.parts[part].pedal = down;
        for v in 0..3 {
            if !down && self.voices[v].pedal && self.voices[v].part == part {
                self.end(v);
            }
        }
    }

    /// Ends all notes.
    pub fn silence(&mut self) {
        self.keys.clear();
        for part in &mut self.parts {
            part.pedal = false;
        }
        for v in 0..3 {
            if self.voices[v].gate {
                self.end(v);
            }
        }
    }

    /// A MIDI message for a part. Program changes and knobs are for the caller.
    pub fn message(&mut self, part: usize, [status, a, b]: [u8; 3]) {
        match (status & 0xf0, a) {
            (0x90, _) if b > 0 => self.note_on(part, a),
            (0x80 | 0x90, _) => self.note_off(part, a),
            (0xe0, _) => {
                let value = i32::from(b) << 7 | i32::from(a);
                self.parts[part].bend = (value - 8192) as f32 / 4096.0;
            }
            (0xb0, 1) => self.parts[part].wheel = f32::from(b) / 127.0,
            (0xb0, 64) => self.pedal(part, b >= 64),
            (0xb0, 120 | 123) => self.silence(),
            _ => {}
        }
    }

    pub fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        for v in &mut self.voices {
            v.ticks += 1;
            let glide = self.parts[v.part].sound.values[GLIDE];
            let left = f32::from(v.note) - v.pitch;
            v.pitch += if glide == 0 || left.abs() < 0.03 {
                left
            } else {
                left / (1.0 + f32::from(glide))
            };
        }
    }

    fn frequency(&self, v: usize) -> u16 {
        let voice = &self.voices[v];
        let part = &self.parts[voice.part];
        let value = |setting: usize| f32::from(part.sound.values[setting]);
        let mut pitch = voice.pitch + part.bend;
        let steps: &[f32] = match part.sound.values[ARPEGGIO] {
            1 => &[0.0, 12.0],
            2 => &[0.0, 4.0, 7.0],
            3 => &[0.0, 3.0, 7.0],
            4 => &[0.0, 4.0, 7.0, 10.0],
            _ => &[0.0],
        };
        let pace = u32::from(part.sound.values[PACE]) + 1;
        pitch += steps[(voice.ticks / pace) as usize % steps.len()];
        let vibrato = (value(VIBRATO) / 15.0 + part.wheel).min(1.0) * 0.8;
        let turn = self.ticks as f32 / TICKS as f32 * 5.5;
        pitch += vibrato * (turn * std::f32::consts::TAU).sin();
        if part.sound.values[VOICES] == FAT {
            let detune = value(DETUNE) / 50.0;
            pitch += [0.0, detune, -detune][v];
            // Ring and sync need another pitch to work with.
            if v == 2 && part.sound.values[RING] + part.sound.values[SYNC] > 0 {
                pitch += 7.0;
            }
        }
        tone(pitch, self.pal)
    }

    fn width(&self, v: usize) -> u16 {
        let values = &self.parts[self.voices[v].part].sound.values;
        let mut width = 64 + i32::from(values[WIDTH]) * 31;
        if values[SWEEP] > 0 {
            let at = (self.ticks * u32::from(values[SWEEP]) * 2 % 512) as i32;
            // A triangle from 0 to 1024.
            width += (256 - (at - 256).abs()) * 4;
        }
        width.clamp(0, 4095) as u16
    }

    fn registers(&self) -> [u8; REGISTERS] {
        let mut out = [0; REGISTERS];
        let filter = &self.parts[self.filter_part].sound.values;
        let mut filtered = 0;
        for (v, voice) in self.voices.iter().enumerate() {
            let values = &self.parts[voice.part].sound.values;
            let [low, high] = self.frequency(v).to_le_bytes();
            let [width_low, width_high] = self.width(v).to_le_bytes();
            let mut control = 0x10 << values[WAVE] | u8::from(voice.gate);
            control |= values[SYNC] << 1 | values[RING] << 2;
            if values[VOICES] == FAT && v == 2 {
                control &= !6;
            }
            out[7 * v..7 * v + 7].copy_from_slice(&[
                low,
                high,
                width_low,
                width_high,
                control,
                values[ATTACK] << 4 | values[DECAY],
                values[SUSTAIN] << 4 | values[RELEASE],
            ]);
            if values[FILTER] > 0 {
                filtered |= 1 << v;
            }
        }
        let cutoff = u16::from(filter[CUTOFF]) * 16;
        out[21] = (cutoff & 7) as u8;
        out[22] = (cutoff >> 3) as u8;
        out[23] = filter[RESONANCE] << 4;
        out[24] = self.volume;
        if filter[FILTER] > 0 {
            out[23] |= filtered;
            out[24] |= 8 << filter[FILTER];
        }
        out
    }

    /// The registers to write now, in this order.
    pub fn changes(&mut self) -> Vec<(u8, u8)> {
        let registers = self.registers();
        let mut out = Vec::new();
        for v in 0..3 {
            let control = 7 * v + 4;
            if self.voices[v].starts {
                self.sent.restart(control, registers[control], &mut out);
                self.voices[v].starts = false;
            }
            for r in [5, 6, 2, 3, 0, 1, 4].map(|r| 7 * v + r) {
                self.sent.write(r, registers[r], &mut out);
            }
            if std::mem::take(&mut self.voices[v].ends) {
                self.voices[v].gate = false; // with the next changes
            }
        }
        for (r, &value) in registers.iter().enumerate().skip(21) {
            self.sent.write(r, value, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth(sound: &str) -> Synth {
        let library =
            crate::library::Library::<Sound>::open(std::path::Path::new("/nonexistent")).unwrap();
        let mut sound = library.get(library.find(sound).unwrap()).unwrap().clone();
        sound.values[VIBRATO] = 0;
        Synth::new(true, &sound)
    }

    fn sounding(synth: &Synth) -> Vec<u8> {
        let mut notes: Vec<u8> = synth
            .voices
            .iter()
            .filter(|v| v.gate && !v.ends)
            .map(|v| v.note)
            .collect();
        notes.sort();
        notes
    }

    #[test]
    fn pitch() {
        let mut s = synth("LEAD");
        s.note_on(0, 69);
        assert_eq!(s.frequency(0), 7493); // 440 Hz on PAL
        s.message(0, [0xe0, 0, 0x60]); // up by one semitone
        assert_eq!(s.frequency(0), 7938);
        s.pal = false;
        s.message(0, [0xe0, 0, 0x40]);
        assert_eq!(s.frequency(0), 7218);
        s.note_on(0, 127);
        s.message(0, [0xe0, 127, 127]);
        assert_eq!(s.frequency(1), 65535);
    }

    #[test]
    fn a_fourth_note_replaces_the_oldest() {
        let mut s = synth("LEAD");
        [60, 64, 67, 72].iter().for_each(|&n| s.note_on(0, n));
        assert_eq!(sounding(&s), [64, 67, 72]);
        s.note_off(0, 60); // no longer there
        s.note_off(0, 67);
        s.changes();
        s.note_on(0, 50); // takes the free voice
        assert_eq!(sounding(&s), [50, 64, 72]);
        s.note_on(0, 64); // again, on the same voice
        assert_eq!(sounding(&s), [50, 64, 72]);
    }

    #[test]
    fn files_keep_melody_and_bass() {
        let mut s = synth("LEAD");
        s.keep_outer = true;
        [40, 60, 72, 64].iter().for_each(|&n| s.note_on(0, n));
        assert_eq!(sounding(&s), [40, 64, 72]);
        s.set_importance(DRUMS, 0);
        s.note_on(DRUMS, 38);
        assert_eq!(sounding(&s), [40, 64, 72]);
        s.set_importance(1, 2);
        s.note_on(1, 80);
        assert_eq!(sounding(&s), [40, 72, 80]);
        // The same note in two parts takes one voice, for the main part.
        s.note_on(2, 80);
        assert_eq!(sounding(&s), [40, 72, 80]);
        s.note_on(1, 72);
        assert_eq!(sounding(&s), [40, 72, 80]);
        assert_eq!(s.voices.iter().filter(|v| v.part == 1).count(), 2);
    }

    #[test]
    fn pedal_holds_notes() {
        let mut s = synth("LEAD");
        s.message(0, [0xb0, 64, 127]);
        s.message(0, [0x90, 60, 100]);
        s.message(0, [0x90, 60, 0]);
        assert_eq!(sounding(&s), [60]);
        s.message(0, [0xb0, 64, 0]);
        assert!(sounding(&s).is_empty());
    }

    #[test]
    fn one_note_sounds_go_back_to_the_key_below() {
        let mut s = synth("FAT");
        s.note_on(0, 40);
        s.note_on(0, 47);
        assert_eq!(sounding(&s), [47; 3]);
        s.note_off(0, 47);
        assert_eq!(sounding(&s), [40; 3]);
        s.note_off(0, 40);
        assert!(sounding(&s).is_empty());
    }

    #[test]
    fn register_order() {
        let mut s = synth("LEAD");
        let gates = |changes: Vec<(u8, u8)>| -> Vec<u8> {
            changes
                .iter()
                .filter(|c| c.0 == 4)
                .map(|c| c.1 & GATE)
                .collect()
        };
        s.changes();
        s.note_on(0, 60);
        let first = s.changes();
        assert_eq!(first.last(), Some(&(4, 0x21))); // the gate after the pitch
        assert_eq!(s.changes(), []);
        s.note_on(0, 60);
        assert_eq!(gates(s.changes()), [0, 1]);
        // A note that is over before it was sent still sounds.
        s.note_off(0, 60);
        s.changes();
        s.note_on(0, 60);
        s.note_off(0, 60);
        assert_eq!(gates(s.changes()), [1]);
        assert_eq!(gates(s.changes()), [0]);
    }

    #[test]
    fn glide_and_arpeggio() {
        let mut s = synth("FAT");
        s.note_on(0, 40);
        s.note_on(0, 52);
        assert_eq!(s.voices[0].pitch, 40.0);
        s.tick();
        assert!(s.voices[0].pitch > 40.0 && s.voices[0].pitch < 52.0);
        (0..100).for_each(|_| s.tick());
        assert_eq!(s.voices[0].pitch, 52.0);

        let mut s = synth("CHIP");
        s.note_on(0, 60);
        let low = s.frequency(0);
        s.tick();
        assert!(s.frequency(0) > low);
        s.tick();
        s.tick();
        assert_eq!(s.frequency(0), low);
    }
}
