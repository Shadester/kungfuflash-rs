//! Pictures on the C64. The program there is `c64/midi.s`.

use crate::fli::{self, Fli};
use crate::link::Link;
use crate::nufli;
use crate::picture::{self, Picture, PALETTE};
use crate::{Error, Port, Result};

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

    /// Shows the picture. `second` chooses between two places for a plain one, so
    /// that it can load next to the one on the screen. Returns the keys that went
    /// down.
    pub async fn show<P: Port>(&self, link: &mut Link<'_, P>, second: bool) -> Result<Vec<u8>> {
        match self {
            Image::Plain(picture) => return show_plain(link, picture, second).await,
            Image::Fli(fli) => show_fli(link, fli).await?,
            Image::Nufli(parts) => {
                link.store(0xd011, &[BLANK]).await?;
                link.store(0xd020, &[0]).await?;
                for (address, data) in parts {
                    link.store(*address, data).await?;
                }
                link.start().await?;
            }
        }
        Ok(Vec::new())
    }

    /// 320x200 pixels as red, green, blue and alpha. None for NUFLI, which only
    /// its own program can draw.
    pub fn preview(&self) -> Option<Vec<u8>> {
        let colours: Box<dyn Fn(usize, usize) -> [u8; 3]> = match self {
            Image::Plain(p) => Box::new(|x, y| PALETTE[usize::from(p.pixel(x, y))]),
            Image::Fli(fli) => Box::new(|x, y| {
                let [a, b] = fli.pixels(x, y).map(|c| PALETTE[usize::from(c)]);
                // The frames change too fast to see.
                std::array::from_fn(|i| ((u16::from(a[i]) + u16::from(b[i])) / 2) as u8)
            }),
            Image::Nufli(_) => return None,
        };
        let place = |i: usize| colours(i % 320, i / 320);
        Some(
            (0..64000)
                .flat_map(|i| {
                    let [r, g, b] = place(i);
                    [r, g, b, 255]
                })
                .collect(),
        )
    }
}

/// Makes the screen dark, for when it is not known which place it shows.
pub async fn blank<P: Port>(link: &mut Link<'_, P>) -> Result<()> {
    link.store(0xd011, &[BLANK]).await.map(|_| ())
}

/// Loads the picture in the dark, as it uses most of the memory, and starts the
/// program that shows it. That ends at the next key or byte.
async fn show_fli<P: Port>(link: &mut Link<'_, P>, fli: &Fli) -> Result<()> {
    link.store(0xd011, &[BLANK]).await?;
    link.store(0xd020, &[0]).await?;
    link.store(COLOURS, &fli.colours).await?;
    for (frame, base) in fli.frames.iter().zip([0x4000, 0xc000]) {
        let (low, high) = frame.screens.split_at(0x1000);
        link.store(base, low).await?;
        // See `Fli::program`.
        link.store(
            if base == 0xc000 {
                0x8000
            } else {
                base + 0x1000
            },
            high,
        )
        .await?;
        link.store(base + 0x2000, &frame.bitmap).await?;
    }
    link.store(fli::PROGRAM, &fli.program(link.pal)).await?;
    link.start().await
}

/// Shows a picture that is loaded next to the one on the screen. `second`
/// chooses between two places, $4000 apart. Returns the keys that went down.
async fn show_plain<P: Port>(
    link: &mut Link<'_, P>,
    picture: &Picture,
    second: bool,
) -> Result<Vec<u8>> {
    let base = if second { 0x4000 } else { 0 };
    let mut keys = link.store(base + 0x2000, &picture.bitmap).await?;
    keys.extend(link.store(base + 0x0400, &picture.screen).await?);
    // There is only one colour memory, so it changes in the dark.
    keys.extend(link.store(0xd011, &[BLANK]).await?);
    let mut mode = 0x08;
    if let Some((colours, background)) = &picture.multicolour {
        mode |= 0x10;
        keys.extend(link.store(COLOURS, colours).await?);
        keys.extend(link.store(0xd021, &[*background]).await?);
    }
    keys.extend(link.store(0xd016, &[mode]).await?);
    keys.extend(link.store(0xd018, &[0x18]).await?);
    keys.extend(link.store(0xdd00, &[if second { 6 } else { 7 }]).await?);
    keys.extend(link.store(0xd020, &[picture.border]).await?);
    keys.extend(link.store(0xd011, &[BITMAP_MODE]).await?);
    Ok(keys)
}

#[test]
fn previews() {
    let mut koala = vec![0; 10003];
    koala[2] = 0b0001_1011;
    koala[8002] = 0x25;
    koala[9002] = 7;
    koala[10002] = 1;
    let shown = |file: &[u8], x: usize| {
        let image = Image::open(file, Mode::Hires).unwrap();
        let pixels = image.preview().unwrap();
        assert_eq!(pixels.len(), 256_000);
        [pixels[4 * x], pixels[4 * x + 1], pixels[4 * x + 2]]
    };
    assert_eq!(
        [0, 2, 4, 6].map(|x| shown(&koala, x)),
        [1, 2, 5, 7].map(|c| PALETTE[c])
    );

    let mut ifli = vec![0; 33603];
    ifli[2 + 3] = 0x10; // white in the first frame, in the first column that shows
    ifli[0x2002 + 24] = 0x40;
    assert_eq!(shown(&ifli, 24), [127; 3]);
    assert_eq!(shown(&ifli, 26), [0; 3]);
}
