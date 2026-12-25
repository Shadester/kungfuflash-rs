//! The registers of the SID.

pub const REGISTERS: usize = 25;
pub const GATE: u8 = 1;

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
