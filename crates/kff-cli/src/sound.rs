//! Sounds for `kff midi`: a value for each of `SETTINGS`, and the file that
//! keeps the user's own.

use kff_core::{Error, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub struct Setting {
    /// In the file, and on the screen in upper case.
    pub key: &'static str,
    pub max: u8,
    /// Names for the values, if they are not just numbers.
    pub names: &'static [&'static str],
    /// The MIDI controller that changes it.
    pub controller: Option<u8>,
    default: u8,
}

const fn number(key: &'static str, max: u8, default: u8) -> Setting {
    Setting {
        key,
        max,
        names: &[],
        controller: None,
        default,
    }
}

const fn knob(key: &'static str, max: u8, default: u8, controller: u8) -> Setting {
    Setting {
        controller: Some(controller),
        ..number(key, max, default)
    }
}

const fn choice(key: &'static str, names: &'static [&'static str]) -> Setting {
    Setting {
        names,
        ..number(key, names.len() as u8 - 1, 0)
    }
}

pub const WAVE: usize = 0;
pub const WIDTH: usize = 1;
pub const SWEEP: usize = 2;
pub const ATTACK: usize = 3;
pub const DECAY: usize = 4;
pub const SUSTAIN: usize = 5;
pub const RELEASE: usize = 6;
pub const FILTER: usize = 7;
pub const CUTOFF: usize = 8;
pub const RESONANCE: usize = 9;
pub const VIBRATO: usize = 10;
pub const GLIDE: usize = 11;
pub const ARPEGGIO: usize = 12;
pub const PACE: usize = 13;
pub const RING: usize = 14;
pub const SYNC: usize = 15;
pub const VOICES: usize = 16;
pub const DETUNE: usize = 17;

pub const NOISE: u8 = 3;
/// All three voices play one note.
pub const FAT: u8 = 1;

pub const SETTINGS: [Setting; 18] = [
    choice("wave", &["TRIANGLE", "SAW", "PULSE", "NOISE"]),
    number("width", 63, 63),
    number("sweep", 15, 0),
    knob("attack", 15, 0, 73),
    knob("decay", 15, 9, 75),
    number("sustain", 15, 8),
    knob("release", 15, 6, 72),
    choice("filter", &["OFF", "LOW", "BAND", "HIGH"]),
    knob("cutoff", 127, 64, 74),
    knob("resonance", 15, 0, 71),
    number("vibrato", 15, 0),
    number("glide", 15, 0),
    choice("arpeggio", &["OFF", "OCTAVE", "MAJOR", "MINOR", "SEVENTH"]),
    number("pace", 15, 1),
    choice("ring", &["OFF", "ON"]),
    choice("sync", &["OFF", "ON"]),
    choice("voices", &["THREE", "FAT"]),
    number("detune", 15, 4),
];

pub const NAME_LENGTH: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub name: String,
    pub values: [u8; SETTINGS.len()],
}

impl Sound {
    fn new(name: &str, changes: &[(usize, u8)]) -> Self {
        let mut values = SETTINGS.map(|s| s.default);
        for &(setting, value) in changes {
            values[setting] = value;
        }
        Sound {
            name: name.into(),
            values,
        }
    }

    /// The value as shown, and as stored if it has a name.
    pub fn value_name(&self, setting: usize) -> String {
        let value = self.values[setting];
        match SETTINGS[setting].names.get(usize::from(value)) {
            Some(name) => name.to_string(),
            None => value.to_string(),
        }
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("name".into(), self.name.clone().into());
        for (i, setting) in SETTINGS.iter().enumerate() {
            let value = if setting.names.is_empty() {
                self.values[i].into()
            } else {
                self.value_name(i).to_ascii_lowercase().into()
            };
            out.insert(setting.key.into(), value);
        }
        out.into()
    }

    fn from_json(json: &Value) -> std::result::Result<Self, String> {
        let fields = json.as_object().ok_or("a sound is not an object")?;
        let name = fields
            .get("name")
            .and_then(Value::as_str)
            .ok_or("a sound has no name")?;
        check_name(name)?;
        let mut sound = Sound::new(&name.to_ascii_uppercase(), &[]);
        for (key, value) in fields.iter().filter(|(key, _)| *key != "name") {
            let at = SETTINGS
                .iter()
                .position(|s| s.key == key)
                .ok_or_else(|| format!("{name:?} has an unknown setting {key:?}"))?;
            let setting = &SETTINGS[at];
            let number = match value.as_str() {
                Some(text) => setting
                    .names
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(text))
                    .map(|n| n as u64),
                None => value.as_u64().filter(|_| setting.names.is_empty()),
            };
            sound.values[at] = number
                .filter(|&n| n <= setting.max.into())
                .ok_or_else(|| format!("{name:?}: {value} is not possible for {key:?}"))?
                as u8;
        }
        Ok(sound)
    }
}

fn check_name(name: &str) -> std::result::Result<(), String> {
    if name.trim().is_empty()
        || name.len() > NAME_LENGTH
        || !name
            .bytes()
            .all(|b| (b' '..=b'Z').contains(&b.to_ascii_uppercase()))
    {
        return Err(format!(
            "{name:?} is not a name of 1 to {NAME_LENGTH} letters and digits"
        ));
    }
    Ok(())
}

fn built_in() -> Vec<Sound> {
    let sound = Sound::new;
    vec![
        sound(
            "LEAD",
            &[(WAVE, 1), (DECAY, 8), (SUSTAIN, 10), (VIBRATO, 3)],
        ),
        sound(
            "BASS",
            &[
                (WAVE, 2),
                (WIDTH, 40),
                (DECAY, 9),
                (SUSTAIN, 6),
                (RELEASE, 4),
                (FILTER, 1),
                (CUTOFF, 40),
                (RESONANCE, 8),
            ],
        ),
        sound(
            "PULSE",
            &[
                (WAVE, 2),
                (WIDTH, 32),
                (SWEEP, 4),
                (DECAY, 10),
                (SUSTAIN, 5),
            ],
        ),
        sound(
            "STRINGS",
            &[
                (WAVE, 2),
                (WIDTH, 45),
                (SWEEP, 6),
                (ATTACK, 9),
                (SUSTAIN, 12),
                (RELEASE, 9),
                (VIBRATO, 2),
            ],
        ),
        sound("BELL", &[(DECAY, 11), (SUSTAIN, 0), (RELEASE, 11)]),
        sound("NOISE", &[(WAVE, NOISE), (DECAY, 7), (SUSTAIN, 0)]),
        sound(
            "CHIP",
            &[
                (WAVE, 2),
                (WIDTH, 24),
                (ARPEGGIO, 2),
                (SUSTAIN, 9),
                (PACE, 0),
            ],
        ),
        sound(
            "FAT",
            &[
                (WAVE, 1),
                (SUSTAIN, 12),
                (FILTER, 1),
                (CUTOFF, 80),
                (RESONANCE, 6),
                (GLIDE, 3),
                (VOICES, FAT),
            ],
        ),
        sound(
            "SYNC",
            &[
                (WAVE, 1),
                (SUSTAIN, 11),
                (SYNC, 1),
                (VOICES, FAT),
                (GLIDE, 4),
            ],
        ),
    ]
}

/// The short noise of a drum in a MIDI file.
pub fn drum() -> Sound {
    Sound::new(
        "DRUM",
        &[(WAVE, NOISE), (DECAY, 5), (SUSTAIN, 0), (RELEASE, 5)],
    )
}

/// The built-in sound closest to a General MIDI instrument.
pub fn for_instrument(program: u8) -> Sound {
    let name = match program {
        8..=15 | 104..=119 => "BELL",
        32..=39 => "BASS",
        40..=55 | 88..=103 => "STRINGS",
        56..=87 => "LEAD",
        120..=127 => "NOISE",
        _ => "PULSE",
    };
    built_in()
        .into_iter()
        .find(|s| s.name == name)
        .expect("a built-in name")
}

/// The built-in sounds, then the user's.
pub struct Library {
    path: PathBuf,
    sounds: Vec<Sound>,
    built_in: usize,
}

impl Library {
    /// A missing file is an empty one. A damaged one is an error, so that
    /// saving cannot destroy it.
    pub fn open(path: &Path) -> Result<Self> {
        let mut sounds = built_in();
        let built_in = sounds.len();
        if path.exists() {
            let bad = |e: String| Error::Format(format!("{}: {e}", path.display()));
            let json: Value =
                serde_json::from_slice(&crate::read_file(path)?).map_err(|e| bad(e.to_string()))?;
            for item in json
                .as_array()
                .ok_or_else(|| bad("not a list of sounds".into()))?
            {
                let sound = Sound::from_json(item).map_err(bad)?;
                if sounds.iter().any(|s| s.name == sound.name) {
                    return Err(bad(format!("{:?} is there twice or built in", sound.name)));
                }
                sounds.push(sound);
            }
        }
        Ok(Library {
            path: path.into(),
            sounds,
            built_in,
        })
    }

    pub fn len(&self) -> usize {
        self.sounds.len()
    }

    pub fn get(&self, at: usize) -> Option<&Sound> {
        self.sounds.get(at)
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.sounds
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn is_built_in(&self, at: usize) -> bool {
        at < self.built_in
    }

    /// Stores a sound, replacing the user's one with the same name.
    pub fn save(&mut self, sound: Sound) -> Result<usize> {
        check_name(&sound.name).map_err(Error::Format)?;
        let at = self.find(&sound.name).unwrap_or(self.sounds.len());
        if self.is_built_in(at) {
            return Err(Error::Format("built-in sounds do not change".into()));
        }
        let mut sounds = self.sounds.clone();
        sounds.truncate(at);
        sounds.push(sound);
        sounds.extend(self.sounds.iter().skip(at + 1).cloned());
        let json: Vec<Value> = sounds[self.built_in..].iter().map(Sound::to_json).collect();
        let text = serde_json::to_string_pretty(&json).expect("plain JSON");
        crate::write_file(&self.path, text.as_bytes())?;
        self.sounds = sounds;
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sounds_are_possible() {
        for sound in built_in().iter().chain([&drum()]) {
            assert_eq!(&Sound::from_json(&sound.to_json()).unwrap(), sound);
        }
        (0..=127).for_each(|program| drop(for_instrument(program)));
    }

    #[test]
    fn file_keeps_sounds_and_mistakes_are_errors() {
        let path = std::env::temp_dir().join(format!("kff-sounds-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut library = Library::open(&path).unwrap();
        let first = library.save(Sound::new("MINE", &[(ATTACK, 3)])).unwrap();
        library.save(Sound::new("OTHER", &[])).unwrap();
        // Replaced in place.
        let again = library.save(Sound::new("MINE", &[(ATTACK, 4)])).unwrap();
        assert_eq!(first, again);
        assert!(library.save(Sound::new("LEAD", &[])).is_err());
        assert!(library.save(Sound::new("", &[])).is_err());

        let library = Library::open(&path).unwrap();
        assert_eq!(library.get(first).unwrap().values[ATTACK], 4);
        assert_eq!(library.find("other"), Some(first + 1));

        for bad in [
            "{",
            "{}",
            "[1]",
            r#"[{"attack": 1}]"#,
            r#"[{"name": "A", "attack": 16}]"#,
            r#"[{"name": "A", "attack": "saw"}]"#,
            r#"[{"name": "A", "wave": 1}]"#,
            r#"[{"name": "A", "volume": 1}]"#,
            r#"[{"name": "LEAD"}]"#,
            r#"[{"name": "THIS NAME IS TOO LONG"}]"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(Library::open(&path).is_err(), "{bad}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
