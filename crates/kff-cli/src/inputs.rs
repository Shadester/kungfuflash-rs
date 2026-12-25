//! MIDI inputs of the computer. Linux reads the devices directly, because the
//! ALSA library would make the program harder to build and to install.

use crate::midi::Parser;
use kff_core::{Error, Result};
use std::sync::mpsc::Sender;

type Events = Sender<[u8; 3]>;

fn wanted(name: &str, filter: Option<&str>) -> bool {
    filter.is_none_or(|f| name.to_lowercase().contains(&f.to_lowercase()))
}

fn none_found(filter: Option<&str>) -> Result<()> {
    match filter {
        Some(f) => Err(Error::Io(format!(
            "no MIDI input named {f:?} (see `kff midi --list`)"
        ))),
        None => Ok(()),
    }
}

#[cfg(any(target_os = "macos", windows))]
mod system {
    use super::*;
    use midir::{MidiInput, MidiInputConnection};

    /// The inputs stay open as long as this exists.
    pub struct Inputs {
        _open: Vec<MidiInputConnection<()>>,
    }

    fn error(e: impl std::fmt::Display) -> Error {
        Error::Io(format!("MIDI: {e}"))
    }

    fn client() -> Result<MidiInput> {
        MidiInput::new("kff").map_err(error)
    }

    pub fn list() -> Result<Vec<String>> {
        let client = client()?;
        Ok(client
            .ports()
            .iter()
            .filter_map(|p| client.port_name(p).ok())
            .collect())
    }

    fn receive(events: &Events) -> impl FnMut(u64, &[u8], &mut ()) + Send + 'static {
        let events = events.clone();
        let mut parser = Parser::default();
        move |_, bytes, ()| {
            for message in bytes.iter().filter_map(|&b| parser.push(b)) {
                let _ = events.send(message);
            }
        }
    }

    /// Opens the inputs with `filter` in their name, or all of them and, on
    /// macOS, one that other programs can play to. Returns their names too.
    pub fn open(filter: Option<&str>, events: &Events) -> Result<(Inputs, Vec<String>)> {
        let mut open = Vec::new();
        let mut names = Vec::new();
        for port in client()?.ports() {
            let client = client()?;
            let Ok(name) = client.port_name(&port) else {
                continue; // just removed
            };
            if !wanted(&name, filter) {
                continue;
            }
            match client.connect(&port, "kff", receive(events), ()) {
                Ok(connection) => {
                    open.push(connection);
                    names.push(name);
                }
                Err(e) => eprintln!("cannot open {name}: {e}"),
            }
        }
        if names.is_empty() {
            none_found(filter)?;
        }
        #[cfg(target_os = "macos")]
        if filter.is_none() {
            use midir::os::unix::VirtualInput;
            let connection = client()?
                .create_virtual("kff", receive(events), ())
                .map_err(error)?;
            open.push(connection);
            names.push("kff (for other programs)".into());
        }
        Ok((Inputs { _open: open }, names))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    use super::*;
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::PathBuf;

    pub struct Inputs;

    /// Path and name of each device, `/dev/snd/midiC<card>D<device>`.
    fn devices() -> Vec<(PathBuf, String)> {
        let mut found: Vec<_> = fs::read_dir("/dev/snd")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let (card, _) = file.strip_prefix("midiC")?.split_once('D')?;
                let id = fs::read_to_string(format!("/proc/asound/card{card}/id"));
                let name = format!("{} ({file})", id.unwrap_or_default().trim());
                Some((entry.path(), name))
            })
            .collect();
        found.sort();
        found
    }

    pub fn list() -> Result<Vec<String>> {
        Ok(devices().into_iter().map(|d| d.1).collect())
    }

    /// Opens the inputs with `filter` in their name, or all of them.
    pub fn open(filter: Option<&str>, events: &Events) -> Result<(Inputs, Vec<String>)> {
        let mut names = Vec::new();
        for (path, name) in devices() {
            if !wanted(&name, filter) {
                continue;
            }
            // Opening waits while another program has the device.
            let events = events.clone();
            let shown = name.clone();
            std::thread::spawn(move || {
                let mut file = match File::open(&path) {
                    Ok(file) => file,
                    Err(e) => return eprintln!("cannot open {shown}: {e}"),
                };
                let mut parser = Parser::default();
                let mut bytes = [0; 256];
                while let Ok(n @ 1..) = file.read(&mut bytes) {
                    for message in bytes[..n].iter().filter_map(|&b| parser.push(b)) {
                        if events.send(message).is_err() {
                            return;
                        }
                    }
                }
                eprintln!("lost {shown}");
                let _ = events.send([0xb0, 123, 0]); // all notes off
            });
            names.push(name);
        }
        if names.is_empty() {
            none_found(filter)?;
        }
        Ok((Inputs, names))
    }
}

pub use system::{list, open};
