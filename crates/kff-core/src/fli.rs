//! FLI and IFLI pictures: new colours on every line. The C64 must change the
//! registers of the video chip at an exact cycle of each line, so the program
//! that does it is made here for one picture and one video standard.

use crate::picture::{choose, dither, fit};
use crate::{Error, Result};
use image::DynamicImage;

const LINES: usize = 200;
/// Where the program goes, and where `midi.s` says if it must end.
pub const PROGRAM: u16 = 0x1000;
const IDLE: u16 = 0x0810;
const FUNPAINT: &[u8] = b"FUNPAINT (MT) ";

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Eight screens, one for each line of a cell.
    pub screens: Vec<u8>,
    pub bitmap: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fli {
    /// One, or two that take turns (IFLI).
    pub frames: Vec<Frame>,
    pub colours: Vec<u8>,
    backgrounds: Vec<u8>,
}

impl Fli {
    /// None if the file is something else. Offsets include the load address.
    pub fn open(file: &[u8]) -> Result<Option<Self>> {
        if file.get(2..16) == Some(FUNPAINT) {
            let file = unpack_funpaint(file)
                .ok_or_else(|| Error::Format("the Funpaint file is damaged".into()))?;
            let places = [(0x12, 0x2012), (0x43fa, 0x63fa)];
            return Ok(Some(Self::read(&file, &places, 0x4012, |_| 0)));
        }
        let one = [(0x402, 0x2402)];
        Ok(match file.len() {
            // FLI Designer
            17218 | 17409 => Some(Self::read(file, &one, 2, |_| 0)),
            17410 => Some(Self::read(file, &one, 2, |_| file[0x4381])),
            // FLI Graph
            17474 | 17665 | 17666 => {
                Some(Self::read(file, &[(0x502, 0x2502)], 0x102, |y| file[2 + y]))
            }
            // Gunpaint
            33602 | 33603 => {
                let places = [(2, 0x2002), (0x4402, 0x6402)];
                Some(Self::read(file, &places, 0x4002, |y| {
                    file[match y {
                        0..=176 => 0x3f51 + y,
                        177..=196 => 0x47ea + y - 177,
                        _ => 0x47fd,
                    }]
                }))
            }
            _ => None,
        })
    }

    fn read(
        file: &[u8],
        places: &[(usize, usize)],
        colours: usize,
        background: impl Fn(usize) -> u8,
    ) -> Self {
        let frame = |&(screens, bitmap): &(usize, usize)| Frame {
            screens: file[screens..screens + 0x2000].to_vec(),
            bitmap: file[bitmap..bitmap + 8000].to_vec(),
        };
        Fli {
            frames: places.iter().map(frame).collect(),
            colours: file[colours..colours + 1000].to_vec(),
            backgrounds: (0..LINES).map(|y| background(y) & 15).collect(),
        }
    }

    /// One frame with a black background, as the first three characters of a
    /// line show only that: the rest gets the image.
    pub fn convert(image: &DynamicImage) -> Self {
        const LEFT: usize = 3;
        const COLUMNS: usize = 4 * (40 - LEFT);
        let pixels = fit(image, 2, 2 * COLUMNS as u32);
        let place = |i: usize| (i % COLUMNS / 4 + LEFT, i / COLUMNS);

        // With all colours first, to see what each four pixels need.
        let mut counts = vec![[0u32; 16]; 40 * LINES];
        for (i, &colour) in dither(&pixels, |_, _| (0..16).collect()).iter().enumerate() {
            let (column, y) = place(i);
            counts[y * 40 + column][usize::from(colour)] += 1;
        }
        // Black, the colour that the cell has on all its lines, and two more.
        let mut fours = vec![Vec::new(); 40 * LINES];
        let mut fli = Fli {
            frames: Vec::new(),
            colours: vec![0; 1000],
            backgrounds: vec![0; LINES],
        };
        for (cell, colour) in fli.colours.iter_mut().enumerate() {
            let first = cell / 40 * 320 + cell % 40;
            let line = |colour, y| choose(&counts[first + 40 * y], &[0, colour], 2);
            let best = (0..16u8).min_by_key(|&c| (0..8).map(|y| line(c, y).0).sum::<u64>());
            *colour = best.expect("16 colours");
            for y in 0..8 {
                // The last three lines have the colours of the one above.
                let from = if first + 40 * y >= 197 * 40 { 4 } else { y };
                fours[first + 40 * y] = line(*colour, from).1;
            }
        }

        let allowed = |x: u32, y: u32| fours[y as usize * 40 + x as usize / 4 + LEFT].clone();
        let mut frame = Frame {
            screens: vec![0; 0x2000],
            bitmap: vec![0; 8000],
        };
        for (i, &colour) in dither(&pixels, allowed).iter().enumerate() {
            let (column, y) = place(i);
            let index = fours[y * 40 + column].iter().position(|&c| c == colour);
            let code = [0, 3, 1, 2][index.expect("an allowed colour")];
            frame.bitmap[(y / 8 * 40 + column) * 8 + y % 8] |= code << (6 - i % 4 * 2);
        }
        for (i, four) in fours.iter().enumerate() {
            let (column, y) = (i % 40, i / 40);
            let colour = |n: usize| four.get(n).copied().unwrap_or(0);
            frame.screens[y % 8 * 1024 + y / 8 * 40 + column] = colour(2) << 4 | colour(3);
        }
        fli.frames.push(frame);
        fli
    }

    /// The colours that the C64 shows at a place, in both frames.
    pub fn pixels(&self, x: usize, y: usize) -> [u8; 2] {
        let show = |frame: &Frame, x: usize| {
            let cell = y / 8 * 40 + x / 8;
            if x < 24 {
                return self.backgrounds[y];
            }
            // The last three lines have the colours of the one above.
            let screen = frame.screens[y.min(196) % 8 * 1024 + cell];
            match frame.bitmap[cell * 8 + y % 8] >> (6 - x % 8 / 2 * 2) & 3 {
                0 => self.backgrounds[y],
                1 => screen >> 4,
                2 => screen & 15,
                _ => self.colours[cell] & 15,
            }
        };
        let first = show(&self.frames[0], x);
        // The second one is half a pixel to the right.
        let second = self.frames.get(1).map(|f| show(f, x.saturating_sub(1)));
        [first, second.unwrap_or(first)]
    }

    /// A file for FLI Designer, which has one frame and a black background.
    pub fn to_c64(&self) -> Result<Vec<u8>> {
        if self.frames.len() > 1 || self.backgrounds.iter().any(|&b| b != 0) {
            return Err(Error::Format("this picture does not fit in .fli".into()));
        }
        let mut out = vec![0x00, 0x3c];
        out.extend_from_slice(&self.colours);
        out.resize(0x402, 0);
        out.extend_from_slice(&self.frames[0].screens);
        out.extend_from_slice(&self.frames[0].bitmap);
        out.resize(17409, 0);
        Ok(out)
    }

    /// The program for `PROGRAM`. The first frame is at $4000, the second at
    /// $c000, but the part for $d000 waits at $8000: only the program can put it
    /// under the I/O registers.
    pub fn program(&self, pal: bool) -> Vec<u8> {
        let two = self.frames.len() > 1;
        let line = if pal { 63 } else { 65 };
        let mut code = Vec::new();
        if two {
            code.extend([0xa9, 0x34, 0x85, 0x01, 0xa2, 0x00]); // RAM everywhere
            let at = PROGRAM + code.len() as u16;
            let [from, _] = (at + 2).to_le_bytes();
            let [to, high] = (at + 5).to_le_bytes();
            code.extend([0xbd, 0x00, 0x80, 0x9d, 0x00, 0xd0, 0xe8, 0xd0, 0xf7]);
            code.extend([0xee, from, high, 0xee, to, high]); // next page
            code.extend([0xad, to, high, 0xc9, 0xe0, 0xd0, 0xea]);
            code.extend([0xa9, 0x37, 0x85, 0x01]);
        }
        let [frame, frame_high] = (PROGRAM + code.len() as u16).to_le_bytes();
        // Wait for the end of the picture, and then for line 0.
        code.extend([0x2c, 0x11, 0xd0, 0x10, 0xfb, 0x2c, 0x11, 0xd0, 0x30, 0xfb]);
        if two {
            code.extend([0xa5, 0xfb, 0x49, 0x01, 0x29, 0x01, 0x85, 0xfb]);
            code.extend([0x09, 0x18, 0x8d, 0x16, 0xd0]); // half a pixel to the right
            code.extend([0xa5, 0xfb, 0x0a, 0x49, 0x06, 0x8d, 0x00, 0xdd]);
        } else {
            store(&mut code, 0x18, 0xd016);
            store(&mut code, 6, 0xdd00);
        }
        store(&mut code, self.backgrounds[0], 0xd021);
        store(&mut code, 0x08, 0xd018);
        store(&mut code, 0x3b, 0xd011);

        // Waiting for a line leaves 7 cycles of doubt. `clock` counts from the
        // look that saw the line, for the shortest wait.
        const FIRST: u8 = 44;
        code.extend([0xa9, FIRST, 0xcd, 0x12, 0xd0, 0xd0, 0xfb]);
        let mut clock = 3;
        // Each look at the line number, around the start of a line, tells if the
        // doubt is at least `late`. If so, that much is skipped: 7, 4, 2, 1.
        for (i, late) in [(1, 4), (2, 2), (3, 1)] {
            code.extend([0xa9, FIRST + i]);
            let look = usize::from(i) * line - late;
            delay(&mut code, look - 3 - (clock + 2));
            code.extend([0xcd, 0x12, 0xd0]);
            clock = look + 1;
            clock += match late {
                4 => {
                    code.extend([0xf0, 0x03, 0xea, 0x24, 0x00]);
                    7
                }
                2 => {
                    code.extend([0xf0, 0x02, 0x24, 0x00]);
                    5
                }
                _ => {
                    code.extend([0xd0, 0x00]);
                    3
                }
            };
        }
        assert!(code.len() < 256, "a branch to another page takes longer");

        // The video chip stops the processor for 43 cycles on the first line of
        // the picture. On the next ones, the write to $d011 in cycle 14 makes it
        // fetch colours again, which takes 40.
        const WRITES: usize = 18;
        let first_line = usize::from(51 - FIRST) * line;
        delay(&mut code, first_line + (line - 43) + 14 - WRITES - clock);
        for (y, &background) in self.backgrounds.iter().enumerate().skip(1) {
            match y {
                1 => {}
                // The chip does not fetch after line 247, so the last lines
                // keep the colours of line 196.
                198.. => delay(&mut code, line - WRITES),
                _ => delay(&mut code, line - 40 - WRITES),
            }
            store(&mut code, background, 0xd021);
            store(&mut code, (y as u8 & 7) << 4 | 8, 0xd018);
            store(&mut code, 0x38 | ((51 + y) as u8 & 7), 0xd011);
        }
        let [idle, idle_high] = IDLE.to_le_bytes();
        code.extend([0x20, idle, idle_high, 0xb0, 0x03, 0x4c, frame, frame_high]);
        store(&mut code, 0x0b, 0xd011);
        code.push(0x60);
        code
    }
}

/// Six cycles, and the write is in the last one.
fn store(code: &mut Vec<u8>, value: u8, address: u16) {
    let [low, high] = address.to_le_bytes();
    code.extend([0xa9, value, 0x8d, low, high]);
}

/// Instructions that only take time.
fn delay(code: &mut Vec<u8>, mut cycles: usize) {
    assert!(cycles != 1);
    if cycles % 2 == 1 {
        code.extend([0x24, 0x00]);
        cycles -= 3;
    }
    code.resize(code.len() + cycles / 2, 0xea);
}

fn unpack_funpaint(file: &[u8]) -> Option<Vec<u8>> {
    const SIZE: usize = 33694;
    let packed = *file.get(16)?;
    if packed == 0 {
        return (file.len() == SIZE).then(|| file.to_vec());
    }
    let escape = *file.get(17)?;
    let mut out = file[..18].to_vec();
    let mut bytes = file[18..].iter().copied();
    while out.len() < SIZE {
        let byte = bytes.next()?;
        if byte == escape {
            let count = usize::from(bytes.next()?);
            let value = bytes.next()?;
            out.resize(out.len() + count, value);
        } else {
            out.push(byte);
        }
    }
    out.truncate(SIZE);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        for size in [17218, 17409, 17410, 17474, 17665, 17666, 33602, 33603] {
            let fli = Fli::open(&vec![0; size]).unwrap().unwrap();
            assert_eq!(fli.frames.len(), size / 16000);
            for pal in [false, true] {
                let end = usize::from(PROGRAM) + fli.program(pal).len();
                assert!(end <= 0x4000, "{end:x}");
            }
        }
        assert!(Fli::open(&[0; 10003]).unwrap().is_none());

        let mut file = vec![0; 33603];
        file[0x3f51 + 176] = 1;
        file[0x47ea] = 0xf2;
        file[0x47fd] = 3;
        file[0x4402 + 0x1fff] = 4;
        let fli = Fli::open(&file).unwrap().unwrap();
        assert_eq!(fli.backgrounds[175..179], [0, 1, 2, 0]);
        assert_eq!(fli.backgrounds[195..], [0, 3, 3, 3, 3]);
        assert_eq!(fli.frames[1].screens[0x1fff], 4);
    }

    #[test]
    fn four_colours_on_each_line() {
        // More colours in a cell than any other mode can show.
        let colour =
            |x: u32, y: u32| [0, 7, y as usize % 7 + 8, y as usize % 6 + 1][x as usize % 4];
        let image = image::RgbImage::from_fn(148, 200, |x, y| {
            image::Rgb(crate::picture::PALETTE[colour(x, y)])
        });
        let image =
            DynamicImage::from(image).resize_exact(296, 200, image::imageops::FilterType::Nearest);
        let fli = Fli::convert(&image);
        assert_eq!(Fli::open(&fli.to_c64().unwrap()).unwrap().unwrap(), fli);
        for y in 0..LINES - 3 {
            for x in 0..148 {
                let cell = y / 8 * 40 + x / 4 + 3;
                let screen = fli.frames[0].screens[y % 8 * 1024 + cell];
                let bits = fli.frames[0].bitmap[cell * 8 + y % 8] >> (6 - x % 4 * 2) & 3;
                let shown = [0, screen >> 4, screen & 15, fli.colours[cell]][usize::from(bits)];
                assert_eq!(usize::from(shown), colour(x as u32, y as u32), "{x} {y}");
            }
        }
    }

    #[test]
    fn packed_funpaint() {
        let mut file = vec![0xf0, 0x3f];
        file.extend(FUNPAINT);
        file.extend([1, 0xfe, 7, 0xfe, 2, 8]);
        for _ in 0..133 {
            file.extend([0xfe, 255, 9]);
        }
        let fli = Fli::open(&file).unwrap().unwrap();
        assert_eq!(fli.frames[0].screens[..4], [7, 8, 8, 9]);
        assert_eq!(fli.frames[1].bitmap[7999], 9);
        assert!(Fli::open(&file[..200]).is_err());
        assert!(Fli::open(&file[..16]).is_err());
    }
}
