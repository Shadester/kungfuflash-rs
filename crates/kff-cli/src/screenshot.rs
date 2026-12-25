//! What the VIC-II shows, drawn from its registers and memory, as a PNG.
//! Effects that change registers during a frame are not visible.

use kff_core::picture::PALETTE;
use kff_core::Result;

const WIDTH: usize = 384;
const HEIGHT: usize = 272;
/// The 320x200 pixels start here.
const LEFT: usize = 32;
const TOP: usize = 36;

// Values of $01.
pub const ALL_RAM: u8 = 0x34;
const CHARACTER_ROM: u8 = 0x33;
const IO: u8 = 0x37;

pub struct Picture {
    /// $D000 to $D02E.
    vic: Vec<u8>,
    screen: Vec<u8>,
    colours: Vec<u8>,
    /// The font or the bitmap.
    pixels: Vec<u8>,
    sprites: [Option<Vec<u8>>; 8],
}

impl Picture {
    /// Collects the memory with `read(address, length, value for $01)`.
    pub fn take(mut read: impl FnMut(u16, usize, u8) -> Result<Vec<u8>>) -> Result<Self> {
        let mut vic = read(0xd000, 0x1e, IO)?;
        vic.extend([0, 0]); // reading the collisions would clear them
        vic.extend(read(0xd020, 0x0f, IO)?);
        let bank = u16::from(3 - (read(0xdd00, 1, IO)?[0] & 3)) << 14;
        // In banks 0 and 2 the VIC sees the character ROM at $1000.
        let mut seen = |address: u16, length: usize| -> Result<Vec<u8>> {
            let mut out = Vec::new();
            while out.len() < length {
                let at = address + out.len() as u16;
                let part = (length - out.len()).min(0x1000 - usize::from(at & 0xfff));
                out.extend(if bank & 0x4000 == 0 && at & 0x3000 == 0x1000 {
                    read(0xd000 | at & 0xfff, part, CHARACTER_ROM)?
                } else {
                    read(bank | at, part, ALL_RAM)?
                });
            }
            Ok(out)
        };
        let pointers = u16::from(vic[0x18]);
        let screen = seen((pointers & 0xf0) << 6, 1024)?;
        let pixels = if vic[0x11] & 0x20 != 0 {
            seen((pointers & 8) << 10, 8000)?
        } else {
            seen((pointers & 0x0e) << 10, 2048)?
        };
        let mut sprites = [const { None }; 8];
        for (n, sprite) in sprites.iter_mut().enumerate() {
            if vic[0x15] >> n & 1 != 0 {
                *sprite = Some(seen(u16::from(screen[0x3f8 + n]) << 6, 63)?);
            }
        }
        Ok(Picture {
            vic,
            screen,
            colours: read(0xd800, 1000, IO)?,
            pixels,
            sprites,
        })
    }

    /// The characters on the screen, or nothing for a bitmap. As if the program
    /// uses the font of the C64; graphics characters become dots.
    pub fn text(&self) -> Option<String> {
        if self.vic[0x11] & 0x20 != 0 {
            return None;
        }
        let lowercase = self.vic[0x18] & 2 != 0;
        let character = |&code: &u8| match code & 0x7f {
            0 => '@',
            c @ 1..=26 if lowercase => (c + 0x60) as char,
            c @ 1..=26 => (c + 0x40) as char,
            27 => '[',
            28 => '£',
            29 => ']',
            30 => '^',
            31 => '_',
            c @ 0x20..=0x3f => c as char,
            c @ 0x41..=0x5a if lowercase => c as char,
            0x60 => ' ',
            _ => '.',
        };
        let rows = self.screen[..1000].chunks(40);
        let rows: Vec<String> = rows
            .map(|row| row.iter().map(character).collect::<String>())
            .map(|row| row.trim_end().to_string())
            .collect();
        Some(rows.join("\n").trim_end().to_string())
    }

    /// Colour of a pixel, and whether it covers sprites that go behind.
    fn graphics(&self, x: usize, y: usize) -> (u8, bool) {
        let cell = y / 8 * 40 + x / 8;
        let (code, colour) = (self.screen[cell], self.colours[cell] & 15);
        let background = |n: usize| self.vic[0x21 + n] & 15;
        let extended = self.vic[0x11] & 0x40 != 0;
        let bitmap = self.vic[0x11] & 0x20 != 0;
        let multi = self.vic[0x16] & 0x10 != 0;
        if extended && (bitmap || multi) {
            return (0, false);
        }
        let byte = if bitmap {
            self.pixels[cell * 8 + y % 8]
        } else {
            let code = if extended { code & 0x3f } else { code };
            self.pixels[usize::from(code) * 8 + y % 8]
        };
        let bit = byte >> (7 - x % 8) & 1 != 0;
        let pair = byte >> (6 - ((x % 8) & 6)) & 3;
        match (bitmap, multi) {
            (true, true) => {
                let c = [background(0), code >> 4, code & 15, colour][usize::from(pair)];
                (c, pair >= 2)
            }
            (true, false) => (if bit { code >> 4 } else { code & 15 }, bit),
            (false, true) if colour >= 8 => {
                let c = [background(0), background(1), background(2), colour & 7];
                (c[usize::from(pair)], pair >= 2)
            }
            (false, _) if bit => (colour, true),
            (false, _) => {
                let n = if extended { code >> 6 } else { 0 };
                (background(usize::from(n)), false)
            }
        }
    }

    /// Colour of a sprite at a place in the picture.
    fn sprite(&self, n: usize, x: usize, y: usize) -> Option<u8> {
        let data = self.sprites[n].as_ref()?;
        let has = |register: usize| self.vic[register] >> n & 1 != 0;
        // $18 and $32 are the top left corner of the 320x200 pixels.
        let left = usize::from(self.vic[2 * n]) + if has(0x10) { 256 } else { 0 };
        let across = (x + 24 - LEFT).checked_sub(left)? >> u8::from(has(0x1d));
        let down =
            (y + 50 - TOP).checked_sub(usize::from(self.vic[2 * n + 1]))? >> u8::from(has(0x17));
        if across >= 24 || down >= 21 {
            return None;
        }
        let byte = data[down * 3 + across / 8];
        let own = self.vic[0x27 + n] & 15;
        if has(0x1c) {
            match byte >> (6 - ((across % 8) & 6)) & 3 {
                0 => None,
                1 => Some(self.vic[0x25] & 15),
                2 => Some(own),
                _ => Some(self.vic[0x26] & 15),
            }
        } else {
            (byte >> (7 - across % 8) & 1 != 0).then_some(own)
        }
    }

    fn pixel(&self, x: usize, y: usize) -> u8 {
        let (d011, d016) = (self.vic[0x11], self.vic[0x16]);
        let wide = d016 & 8 != 0;
        let tall = d011 & 8 != 0;
        let columns = if wide { 0..320 } else { 7..311 };
        let rows = if tall { 0..200 } else { 4..196 };
        let inside =
            x >= LEFT && y >= TOP && columns.contains(&(x - LEFT)) && rows.contains(&(y - TOP));
        if !inside || d011 & 0x10 == 0 {
            return self.vic[0x20] & 15;
        }
        let sx = (x - LEFT).checked_sub(usize::from(d016 & 7));
        let sy = (y - TOP + 3).checked_sub(usize::from(d011 & 7));
        let (colour, front) = match (sx, sy) {
            (Some(sx), Some(sy)) if sy < 200 => self.graphics(sx, sy),
            _ => (self.vic[0x21] & 15, false),
        };
        (0..8)
            .find_map(|n| Some((n, self.sprite(n, x, y)?)))
            .filter(|(n, _)| !(front && self.vic[0x1b] >> n & 1 != 0))
            .map_or(colour, |(_, c)| c)
    }

    pub fn png(&self) -> Vec<u8> {
        let mut rows = Vec::with_capacity((WIDTH + 1) * HEIGHT);
        for y in 0..HEIGHT {
            rows.push(0); // no filter
            rows.extend((0..WIDTH).map(|x| self.pixel(x, y)));
        }
        encode(&rows)
    }
}

/// A PNG with a palette and no compression, which needs no library.
fn encode(rows: &[u8]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let body = [&kind[..], data].concat();
        png.extend_from_slice(&body);
        png.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&(WIDTH as u32).to_be_bytes());
    header.extend_from_slice(&(HEIGHT as u32).to_be_bytes());
    header.extend_from_slice(&[8, 3, 0, 0, 0]); // 8 bits, palette
    chunk(b"IHDR", &header);
    chunk(b"PLTE", PALETTE.as_flattened());

    let mut data = vec![0x78, 0x01];
    let mut parts = rows.chunks(0xffff).peekable();
    while let Some(part) = parts.next() {
        let length = part.len() as u16;
        data.push(u8::from(parts.peek().is_none()));
        data.extend_from_slice(&length.to_le_bytes());
        data.extend_from_slice(&(!length).to_le_bytes());
        data.extend_from_slice(part);
    }
    data.extend_from_slice(&adler32(rows).to_be_bytes());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    png
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            c >> 1 ^ if c & 1 != 0 { 0xedb8_8320 } else { 0 }
        })
    })
}

fn adler32(data: &[u8]) -> u32 {
    let (a, b) = data.iter().fold((1, 0), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn text_and_a_sprite() {
        let mut ram = vec![0u8; 0x10000];
        ram[0x0400] = 1; // the first character
        ram[0x2008] = 0x80; // its top left pixel
        ram[0x07f8] = 0x0d;
        ram[0x0340] = 0x80; // top left pixel of the sprite
        let mut io = ram.clone();
        io[0xd000] = 24 + 2;
        io[0xd001] = 50;
        io[0xd011] = 0x1b;
        io[0xd015] = 1;
        io[0xd016] = 0x08;
        io[0xd018] = 0x18; // screen $0400, font $2000
        io[0xd020] = 14;
        io[0xd021] = 6;
        io[0xd027] = 7;
        io[0xd800] = 5;
        io[0xdd00] = 3;
        let picture = Picture::take(|address, length, port| {
            let memory = if port == IO { &io } else { &ram };
            Ok(memory[usize::from(address)..][..length].to_vec())
        })
        .unwrap();
        assert_eq!(picture.pixel(0, 0), 14);
        assert_eq!(picture.pixel(LEFT, TOP), 5);
        assert_eq!(picture.pixel(LEFT + 1, TOP), 6);
        assert_eq!(picture.pixel(LEFT + 2, TOP), 7);
        assert_eq!(picture.pixel(LEFT + 2, TOP + 1), 6);
    }
}
