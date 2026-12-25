//! A list of sounds or patterns: the built-in ones, then the user's from a file.

use kff_core::{Error, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const NAME_LENGTH: usize = 16;

pub trait Item: Clone + PartialEq {
    /// For messages.
    const WHAT: &str;
    fn name(&self) -> &str;
    fn built_in() -> Vec<Self>;
    fn to_json(&self) -> Value;
    fn from_json(json: &Value) -> std::result::Result<Self, String>;
}

pub fn check_name(name: &str) -> std::result::Result<(), String> {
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

pub struct Library<T> {
    path: PathBuf,
    items: Vec<T>,
    built_in: usize,
}

impl<T: Item> Library<T> {
    /// A missing file is an empty one. A damaged one is an error, so that
    /// saving cannot destroy it.
    pub fn open(path: &Path) -> Result<Self> {
        let mut items = T::built_in();
        let built_in = items.len();
        if path.exists() {
            let bad = |e: String| Error::Format(format!("{}: {e}", path.display()));
            let json: Value =
                serde_json::from_slice(&crate::read_file(path)?).map_err(|e| bad(e.to_string()))?;
            for item in json
                .as_array()
                .ok_or_else(|| bad(format!("not a list of {}s", T::WHAT)))?
            {
                let item = T::from_json(item).map_err(bad)?;
                if items.iter().any(|i| i.name() == item.name()) {
                    return Err(bad(format!("{:?} is there twice or built in", item.name())));
                }
                items.push(item);
            }
        }
        Ok(Library {
            path: path.into(),
            items,
            built_in,
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn get(&self, at: usize) -> Option<&T> {
        self.items.get(at)
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|i| i.name().eq_ignore_ascii_case(name))
    }

    /// The one with this name, or the first.
    pub fn choose(&self, name: Option<&str>) -> Result<usize> {
        name.map_or(Ok(0), |name| {
            self.find(name)
                .ok_or_else(|| Error::Format(format!("no {} named {name:?}", T::WHAT)))
        })
    }

    pub fn is_built_in(&self, at: usize) -> bool {
        at < self.built_in
    }

    /// Stores one, replacing the user's one with the same name.
    pub fn save(&mut self, item: T) -> Result<usize> {
        check_name(item.name()).map_err(Error::Format)?;
        let at = self.find(item.name()).unwrap_or(self.items.len());
        if self.is_built_in(at) {
            return Err(Error::Format(format!(
                "built-in {}s do not change",
                T::WHAT
            )));
        }
        let mut items = self.items.clone();
        items.truncate(at);
        items.push(item);
        items.extend(self.items.iter().skip(at + 1).cloned());
        let json: Vec<Value> = items[self.built_in..].iter().map(T::to_json).collect();
        let text = serde_json::to_string_pretty(&json).expect("plain JSON");
        crate::write_file(&self.path, text.as_bytes())?;
        self.items = items;
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{Sound, ATTACK};

    #[test]
    fn file_keeps_sounds_and_mistakes_are_errors() {
        let path = std::env::temp_dir().join(format!("kff-sounds-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut library = Library::<Sound>::open(&path).unwrap();
        let first = library.save(Sound::new("MINE", &[(ATTACK, 3)])).unwrap();
        library.save(Sound::new("OTHER", &[])).unwrap();
        // Replaced in place.
        let again = library.save(Sound::new("MINE", &[(ATTACK, 4)])).unwrap();
        assert_eq!(first, again);
        assert!(library.save(Sound::new("LEAD", &[])).is_err());
        assert!(library.save(Sound::new("", &[])).is_err());

        let library = Library::<Sound>::open(&path).unwrap();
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
            assert!(Library::<Sound>::open(&path).is_err(), "{bad}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
