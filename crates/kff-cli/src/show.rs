//! `kff show`: pictures on the C64. The program there is the one of `kff midi`,
//! which stores memory and reports keys.

use crate::editor::{N, P, SPACE};
use crate::fli::{self, Fli};
use crate::midi::Link;
use crate::nufli;
use crate::picture::{self, Picture};
use kff_core::{Error, Port, Result};
use std::time::{Duration, Instant};

const COLOURS: u16 = 0xd800;
const BLANK: u8 = 0x0b;
const BITMAP_MODE: u8 = 0x3b;

pub enum Image {
    Plain(Picture),
    Fli(Fli),
    Nufli(Vec<(u16, Vec<u8>)>),
}

/// What PNG and JPEG become.
#[derive(Clone, Copy)]
pub enum Mode {
    Multicolour,
    Hires,
    Fli,
}

impl Image {
    pub fn open(file: &[u8], mode: Mode) -> Result<Self> {
        if let Some(fli) = Fli::open(file)? {
            return Ok(Image::Fli(fli));
        }
        if let Some(parts) = nufli::open(file) {
            return Ok(Image::Nufli(parts));
        }
        if let Some(picture) = Picture::from_c64(file) {
            return Ok(Image::Plain(picture));
        }
        let image = picture::decode(file)?;
        Ok(match mode {
            Mode::Fli => Image::Fli(Fli::convert(&image)),
            _ => Image::Plain(Picture::convert(&image, matches!(mode, Mode::Hires))),
        })
    }

    /// A file for the C64, and how its name must end.
    pub fn to_c64(&self) -> Result<(Vec<u8>, &'static str)> {
        Ok(match self {
            Image::Fli(fli) => (fli.to_c64()?, "fli"),
            Image::Nufli(_) => return Err(Error::Format("a NUFLI picture cannot change".into())),
            Image::Plain(p) if p.multicolour.is_some() => (p.to_c64(), "koa"),
            Image::Plain(p) => (p.to_c64(), "art"),
        })
    }
}

/// Loads the picture in the dark, as it uses most of the memory, and starts the
/// program that shows it. That ends at the next key or byte.
fn show_fli<P: Port>(link: &mut Link<P>, fli: &Fli) -> Result<()> {
    link.store(0xd011, &[BLANK])?;
    link.store(0xd020, &[0])?;
    link.store(COLOURS, &fli.colours)?;
    for (frame, base) in fli.frames.iter().zip([0x4000, 0xc000]) {
        let (low, high) = frame.screens.split_at(0x1000);
        link.store(base, low)?;
        // See `Fli::program`.
        link.store(
            if base == 0xc000 {
                0x8000
            } else {
                base + 0x1000
            },
            high,
        )?;
        link.store(base + 0x2000, &frame.bitmap)?;
    }
    link.store(fli::PROGRAM, &fli.program(link.pal))?;
    link.start()
}

/// Shows a picture that is loaded next to the one on the screen. `second`
/// chooses between two places, $4000 apart. Returns the keys that went down.
fn show<P: Port>(link: &mut Link<P>, picture: &Picture, second: bool) -> Result<Vec<u8>> {
    let base = if second { 0x4000 } else { 0 };
    let mut keys = link.store(base + 0x2000, &picture.bitmap)?;
    keys.extend(link.store(base + 0x0400, &picture.screen)?);
    // There is only one colour memory, so it changes in the dark.
    keys.extend(link.store(0xd011, &[BLANK])?);
    let mut mode = 0x08;
    if let Some((colours, background)) = &picture.multicolour {
        mode |= 0x10;
        keys.extend(link.store(COLOURS, colours)?);
        keys.extend(link.store(0xd021, &[*background])?);
    }
    keys.extend(link.store(0xd016, &[mode])?);
    keys.extend(link.store(0xd018, &[0x18])?);
    keys.extend(link.store(0xdd00, &[if second { 6 } else { 7 }])?);
    keys.extend(link.store(0xd020, &[picture.border])?);
    keys.extend(link.store(0xd011, &[BITMAP_MODE])?);
    Ok(keys)
}

/// Shows one picture and returns, or changes between several until the port
/// fails. `running` says that the C64 may show a picture already.
pub fn run<P: Port>(
    port: &mut P,
    pictures: &[(String, Image)],
    each: Option<Duration>,
    running: bool,
    timeout: Duration,
) -> Result<()> {
    let mut link = Link::connect(port, timeout)?;
    if running {
        link.store(0xd011, &[BLANK])?; // it is not known which place it uses
    }
    let count = pictures.len();
    let mut at = 0;
    // The first one leaves the text screen alone.
    let mut second = true;
    loop {
        let (name, picture) = &pictures[at];
        let mut keys = match picture {
            Image::Plain(picture) => show(&mut link, picture, second)?,
            Image::Fli(fli) => {
                show_fli(&mut link, fli)?;
                Vec::new()
            }
            Image::Nufli(parts) => {
                link.store(0xd011, &[BLANK])?;
                link.store(0xd020, &[0])?;
                for (address, data) in parts {
                    link.store(*address, data)?;
                }
                link.start()?;
                Vec::new()
            }
        };
        eprintln!("{name}");
        if count == 1 {
            return Ok(());
        }
        second = !second;
        let end = each.map(|each| Instant::now() + each);
        let next = loop {
            if let Some(next) = keys.iter().find_map(|&key| match key {
                N | SPACE => Some((at + 1) % count),
                P => Some((at + count - 1) % count),
                _ => None,
            }) {
                break next;
            }
            if end.is_some_and(|end| Instant::now() >= end) {
                break (at + 1) % count;
            }
            keys = link.keys(Duration::from_millis(50))?;
        };
        if !matches!(picture, Image::Plain(_)) {
            link.settle()?; // ends its program
        }
        at = next;
    }
}
