//! A list of sounds or patterns: the built-in ones, then the user's.

use crate::{Error, Result};
use serde_json::Value;

/// Keeps the user's list, as JSON.
type Store = Box<dyn Fn(&str) -> Result<()>>;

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
    store: Store,
    items: Vec<T>,
    built_in: usize,
}

impl<T: Item> Library<T> {
    /// `text` is what `store` got the last time. A damaged one is an error, so
    /// that saving cannot destroy it.
    pub fn new(text: Option<&str>, store: impl Fn(&str) -> Result<()> + 'static) -> Result<Self> {
        let mut items = T::built_in();
        let built_in = items.len();
        if let Some(text) = text {
            let json: Value =
                serde_json::from_str(text).map_err(|e| Error::Format(e.to_string()))?;
            for item in json
                .as_array()
                .ok_or_else(|| Error::Format(format!("not a list of {}s", T::WHAT)))?
            {
                let item = T::from_json(item).map_err(Error::Format)?;
                if items.iter().any(|i| i.name() == item.name()) {
                    let why = format!("{:?} is there twice or built in", item.name());
                    return Err(Error::Format(why));
                }
                items.push(item);
            }
        }
        Ok(Library {
            store: Box::new(store),
            items,
            built_in,
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    #[allow(clippy::len_without_is_empty)] // it never is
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
        (self.store)(&text)?;
        self.items = items;
        Ok(at)
    }
}
