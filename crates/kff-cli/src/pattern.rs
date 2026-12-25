//! Patterns for `kff acid`: 16 steps, and a value for each of `SETTINGS`.

use crate::library::{check_name, Item};
use serde_json::{Map, Value};
use std::time::Duration;

pub const STEPS: usize = 16;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Step {
    /// None is a rest.
    pub note: Option<u8>,
    pub accent: bool,
    /// Holds the note until the next one, which glides from here.
    pub slide: bool,
}

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// The key and the octave of a note.
pub fn note_name(note: u8) -> (&'static str, u8) {
    (NAMES[usize::from(note % 12)], (note / 12).saturating_sub(1))
}

impl Step {
    /// `C2`, `F#1`, or `-` for a rest; then `!` for an accent and `~` for a slide.
    fn parse(text: &str) -> Option<Self> {
        let name = text.trim_end_matches(['!', '~']);
        let marks = &text[name.len()..];
        let mut step = Step {
            note: None,
            accent: marks.contains('!'),
            slide: marks.contains('~'),
        };
        if name != "-" {
            let (key, octave) = name.split_at_checked(name.len().checked_sub(1)?)?;
            let key = NAMES.iter().position(|n| n.eq_ignore_ascii_case(key))?;
            let octave = octave.parse::<usize>().ok().filter(|&o| o <= 7)?;
            step.note = Some((12 * (octave + 1) + key) as u8);
        }
        Some(step)
    }

    fn text(self) -> String {
        let mut out = match self.note.map(note_name) {
            Some((key, octave)) => format!("{key}{octave}"),
            None => "-".into(),
        };
        out.extend(self.accent.then_some('!'));
        out.extend(self.slide.then_some('~'));
        out
    }
}

pub struct Setting {
    /// In the file, and on the screen in upper case.
    pub key: &'static str,
    pub min: u8,
    pub max: u8,
    default: u8,
    /// How much a cursor key changes it.
    pub step: u8,
    /// The MIDI controller that changes it.
    pub controller: Option<u8>,
}

const fn setting(key: &'static str, min: u8, max: u8, default: u8, step: u8) -> Setting {
    Setting {
        key,
        min,
        max,
        default,
        step,
        controller: None,
    }
}

const fn knob(key: &'static str, max: u8, default: u8, step: u8, controller: u8) -> Setting {
    Setting {
        controller: Some(controller),
        ..setting(key, 0, max, default, step)
    }
}

pub const WAVE: usize = 0;
/// In semitones, and 12 does not change the notes.
pub const TUNING: usize = 1;
pub const CUTOFF: usize = 2;
pub const RESONANCE: usize = 3;
pub const ENVELOPE: usize = 4;
pub const DECAY: usize = 5;
pub const ACCENT: usize = 6;
pub const TEMPO: usize = 7;
pub const SWING: usize = 8;
pub const LENGTH: usize = 9;
pub const KNOBS: usize = 10;

pub const SETTINGS: [Setting; KNOBS] = [
    setting("wave", 0, 1, 0, 1),
    setting("tuning", 0, 24, 12, 1),
    knob("cutoff", 127, 30, 3, 74),
    knob("resonance", 15, 15, 1, 71),
    knob("envelope", 127, 90, 3, 16),
    knob("decay", 127, 50, 3, 75),
    knob("accent", 127, 90, 3, 17),
    setting("tempo", 60, 200, 125, 1),
    setting("swing", 0, 127, 0, 3),
    setting("length", 1, STEPS as u8, STEPS as u8, 1),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub name: String,
    pub steps: [Step; STEPS],
    pub knobs: [u8; KNOBS],
}

impl Pattern {
    /// None if the steps are not right. Missing ones at the end are rests.
    pub fn new(name: &str, steps: &str, changes: &[(usize, u8)]) -> Option<Self> {
        let mut pattern = Pattern {
            name: name.into(),
            steps: Default::default(),
            knobs: SETTINGS.map(|s| s.default),
        };
        for (i, text) in steps.split_whitespace().enumerate() {
            *pattern.steps.get_mut(i)? = Step::parse(text)?;
            pattern.knobs[LENGTH] = i as u8 + 1;
        }
        for &(setting, value) in changes {
            pattern.knobs[setting] = value;
        }
        Some(pattern)
    }

    /// From this step to the next. Swing makes every other step late.
    pub fn duration(&self, step: usize) -> Duration {
        let even = 60.0 / f64::from(self.knobs[TEMPO]) / 4.0;
        let late = f64::from(self.knobs[SWING]) / 127.0 / 2.0;
        let sign = if step.is_multiple_of(2) { 1.0 } else { -1.0 };
        Duration::from_secs_f64(even * (1.0 + sign * late))
    }

    pub fn value_name(&self, setting: usize) -> String {
        let value = self.knobs[setting];
        match setting {
            WAVE => ["SAW", "SQUARE"][usize::from(value)].into(),
            TUNING => format!("{:+}", i16::from(value) - 12),
            _ => value.to_string(),
        }
    }
}

impl Item for Pattern {
    const WHAT: &str = "pattern";

    fn name(&self) -> &str {
        &self.name
    }

    fn built_in() -> Vec<Self> {
        // Cutoff, resonance, envelope, decay, accent, tempo, swing
        let pattern = |name, wave, knobs: [u8; 7], steps| {
            let mut changes = vec![(WAVE, wave)];
            changes.extend((CUTOFF..).zip(knobs));
            Pattern::new(name, steps, &changes).expect("steps")
        };
        vec![
            pattern(
                "SQUELCH",
                0,
                [30, 15, 90, 50, 90, 126, 0],
                "A1 A1! A2~ A1 - A1 C2!~ D2 A1 A1 G1! A1~ A2 - E2!~ G2",
            ),
            pattern(
                "RUBBER",
                1,
                [38, 13, 70, 30, 80, 122, 24],
                "E1 - E1! E2 - E1~ G1 - E1 E1! - D2~ E2 - B1! -",
            ),
            pattern(
                "NIGHT BUS",
                0,
                [18, 14, 105, 85, 70, 130, 0],
                "D1 D1 D1~ F1! D1 D1 D2~ C2 D1 D1! D1 A1~ G1 F1! D1~ D2",
            ),
            pattern(
                "ROLLER",
                0,
                [45, 15, 60, 20, 110, 135, 0],
                "C2 C2 C2! C2 C2 C2! C2 C2 C2! C2 C2 D#2~ C2 C2! A#1 G1",
            ),
            pattern(
                "WET FLOOR",
                1,
                [22, 15, 115, 70, 100, 118, 40],
                "F1!~ F2 - F1 G#1~ F1 - C2! F1 - D#2~ F2! - F1 G#1!~ G1",
            ),
            pattern(
                "SLOW BURN",
                0,
                [12, 12, 120, 110, 60, 105, 0],
                "G1~ G1 A#1~ G1 - G2! F2~ D2 G1 - G1~ C2 A#1! - F1~ G1",
            ),
        ]
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("name".into(), self.name.clone().into());
        out.insert("steps".into(), self.steps.map(Step::text).join(" ").into());
        for (setting, &value) in SETTINGS.iter().zip(&self.knobs) {
            out.insert(setting.key.into(), value.into());
        }
        out.into()
    }

    fn from_json(json: &Value) -> Result<Self, String> {
        let fields = json.as_object().ok_or("a pattern is not an object")?;
        let text = |key| fields.get(key).and_then(Value::as_str);
        let name = text("name").ok_or("a pattern has no name")?;
        check_name(name)?;
        let steps = text("steps").ok_or_else(|| format!("{name:?} has no steps"))?;
        let mut pattern = Pattern::new(&name.to_ascii_uppercase(), steps, &[])
            .ok_or_else(|| format!("{name:?}: the steps are not right"))?;
        for (key, value) in fields.iter().filter(|(k, _)| *k != "name" && *k != "steps") {
            let at = SETTINGS
                .iter()
                .position(|s| s.key == key)
                .ok_or_else(|| format!("{name:?} has an unknown setting {key:?}"))?;
            let range = u64::from(SETTINGS[at].min)..=u64::from(SETTINGS[at].max);
            pattern.knobs[at] = value
                .as_u64()
                .filter(|n| range.contains(n))
                .ok_or_else(|| format!("{name:?}: {value} is not possible for {key:?}"))?
                as u8;
        }
        Ok(pattern)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        let step = Step::parse("F#1!~").unwrap();
        assert_eq!((step.note, step.accent, step.slide), (Some(30), true, true));
        assert_eq!(step.text(), "F#1!~");
        assert_eq!(Step::parse("-"), Some(Step::default()));
        for bad in ["", "H1", "C", "C9", "1", "é", "C1x", "!"] {
            assert_eq!(Step::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn json() {
        for pattern in Pattern::built_in() {
            assert_eq!(pattern.knobs[LENGTH], 16, "{}", pattern.name);
            assert_eq!(Pattern::from_json(&pattern.to_json()).unwrap(), pattern);
        }
        let read = |text: &str| Pattern::from_json(&serde_json::from_str(text).unwrap());
        let short = read(r#"{"name": "a", "steps": "C1 - D1", "tempo": 60}"#).unwrap();
        assert_eq!((short.knobs[LENGTH], short.knobs[TEMPO]), (3, 60));
        for bad in [
            "1",
            r#"{"name": "A"}"#,
            r#"{"steps": "C1"}"#,
            r#"{"name": "A", "steps": "C1 X"}"#,
            r#"{"name": "A", "steps": "- - - - - - - - - - - - - - - - -"}"#,
            r#"{"name": "A", "steps": "C1", "tempo": 59}"#,
            r#"{"name": "A", "steps": "C1", "length": 0}"#,
            r#"{"name": "A", "steps": "C1", "length": 17}"#,
            r#"{"name": "A", "steps": "C1", "cutoff": "x"}"#,
            r#"{"name": "A", "steps": "C1", "volume": 1}"#,
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
