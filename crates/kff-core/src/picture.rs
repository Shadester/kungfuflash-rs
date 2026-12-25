//! Pictures for the bitmap modes of the C64: the common file formats, and
//! conversion from PNG and JPEG.

use crate::{Error, Result};
use image::{imageops, DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage};
use std::io::Cursor;

/// The C64 colours as RGB (Colodore palette).
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xff, 0xff, 0xff],
    [0x81, 0x33, 0x38],
    [0x75, 0xce, 0xc8],
    [0x8e, 0x3c, 0x97],
    [0x56, 0xac, 0x4d],
    [0x2e, 0x2c, 0x9b],
    [0xed, 0xf1, 0x71],
    [0x8e, 0x50, 0x29],
    [0x55, 0x38, 0x00],
    [0xc4, 0x6c, 0x71],
    [0x4a, 0x4a, 0x4a],
    [0x7b, 0x7b, 0x7b],
    [0xa9, 0xff, 0x9f],
    [0x70, 0x6d, 0xeb],
    [0xb2, 0xb2, 0xb2],
];

const BITMAP: usize = 8000;
const CELLS: usize = 1000;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;
const BLACK: u8 = 0;

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub bitmap: Vec<u8>,
    /// Two colours for each cell.
    pub screen: Vec<u8>,
    /// Colour memory and the background: only in multicolour mode.
    pub multicolour: Option<(Vec<u8>, u8)>,
    pub border: u8,
}

/// Reads a PNG or JPEG file.
pub fn decode(file: &[u8]) -> Result<DynamicImage> {
    let bad = |e: String| Error::Format(format!("not a picture that kff can show: {e}"));
    let reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .map_err(|e| bad(e.to_string()))?;
    if reader.format().is_none() {
        return Err(bad(
            "it must be Koala, Art Studio, Doodle, FLI, NUFLI, PNG or JPEG".into(),
        ));
    }
    let mut decoder = reader.into_decoder().map_err(|e| bad(e.to_string()))?;
    let turned = decoder.orientation().map_err(|e| bad(e.to_string()))?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| bad(e.to_string()))?;
    image.apply_orientation(turned);
    Ok(image)
}

impl Picture {
    /// The formats have no mark, but each has its own size. All start with a
    /// load address.
    pub fn from_c64(file: &[u8]) -> Option<Self> {
        let at = |start: usize, length: usize| file[start..start + length].to_vec();
        match file.len() {
            // Koala
            10003 => Some(Picture {
                bitmap: at(2, BITMAP),
                screen: at(8002, CELLS),
                multicolour: Some((at(9002, CELLS), file[10002] & 15)),
                border: BLACK,
            }),
            // Art Studio
            9002 | 9003 | 9009 => Some(Picture {
                bitmap: at(2, BITMAP),
                screen: at(8002, CELLS),
                multicolour: None,
                border: file.get(9002).map_or(BLACK, |b| b & 15),
            }),
            // Doodle
            9026 | 9218 => Some(Picture {
                bitmap: at(1026, BITMAP),
                screen: at(2, CELLS),
                multicolour: None,
                border: BLACK,
            }),
            _ => None,
        }
    }

    /// The colour that the C64 shows at a place.
    pub fn pixel(&self, x: usize, y: usize) -> u8 {
        let cell = y / 8 * 40 + x / 8;
        let byte = self.bitmap[cell * 8 + y % 8];
        let screen = self.screen[cell];
        match &self.multicolour {
            Some((colours, background)) => match byte >> (6 - (x % 8 / 2) * 2) & 3 {
                0 => *background,
                1 => screen >> 4,
                2 => screen & 15,
                _ => colours[cell] & 15,
            },
            None if byte >> (7 - x % 8) & 1 != 0 => screen >> 4,
            None => screen & 15,
        }
    }

    /// A Koala file, or an Art Studio file for a hires picture.
    pub fn to_c64(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(match self.multicolour {
            Some(_) => &[0x00, 0x60],
            None => &[0x00, 0x20],
        });
        out.extend_from_slice(&self.bitmap);
        out.extend_from_slice(&self.screen);
        match &self.multicolour {
            Some((colours, background)) => {
                out.extend_from_slice(colours);
                out.push(*background);
            }
            None => {
                out.push(self.border);
                out.resize(9009, 0);
            }
        }
        out
    }

    pub fn convert(image: &DynamicImage, hires: bool) -> Self {
        let step = if hires { 1 } else { 2 }; // multicolour pixels are twice as wide
        let pixels = fit(image, step, WIDTH);
        let columns = WIDTH / step;
        let cell_width = 8 / step;

        // With all colours first, to see which ones each cell needs.
        let free = dither(&pixels, |_, _| (0..16).collect());
        let mut counts = vec![[0u32; 16]; CELLS];
        for (i, &colour) in free.iter().enumerate() {
            let (x, y) = (i as u32 % columns, i as u32 / columns);
            counts[(y / 8 * 40 + x / cell_width) as usize][usize::from(colour)] += 1;
        }
        let best = |background: Option<u8>| -> (u64, Vec<Vec<u8>>) {
            let cells = counts
                .iter()
                .map(|c| choose(c, background.as_slice(), if hires { 2 } else { 3 }));
            cells.fold((0, Vec::new()), |(sum, mut all), (loss, colours)| {
                all.push(colours);
                (sum + loss, all)
            })
        };
        let (background, cells) = if hires {
            (None, best(None).1)
        } else {
            (0..16)
                .map(|b| (Some(b), best(Some(b))))
                .min_by_key(|(_, (loss, _))| *loss)
                .map(|(b, (_, cells))| (b, cells))
                .expect("16 backgrounds")
        };

        let cell_of = |x: u32, y: u32| (y / 8 * 40 + x / cell_width) as usize;
        let result = dither(&pixels, |x, y| cells[cell_of(x, y)].clone());
        let mut picture = Picture {
            bitmap: vec![0; BITMAP],
            screen: Vec::with_capacity(CELLS),
            multicolour: None,
            border: BLACK,
        };
        // Bits for the colours of a cell, in the order of `choose`.
        let codes: &[u8] = if hires { &[0, 1] } else { &[0, 1, 2, 3] };
        for (i, &colour) in result.iter().enumerate() {
            let (x, y) = (i as u32 % columns, i as u32 / columns);
            let cell = cell_of(x, y);
            let index = cells[cell].iter().position(|&c| c == colour);
            let code = codes[index.expect("a colour of the cell")];
            let shift = 8 - step * (x % cell_width + 1);
            picture.bitmap[cell * 8 + y as usize % 8] |= code << shift;
        }
        let colour = |cell: &Vec<u8>, i: usize| cell.get(i).copied().unwrap_or(BLACK);
        if let Some(background) = background {
            let pairs = cells.iter().map(|c| colour(c, 1) << 4 | colour(c, 2));
            picture.screen.extend(pairs);
            let third = cells.iter().map(|c| colour(c, 3)).collect();
            picture.multicolour = Some((third, background));
        } else {
            let pairs = cells.iter().map(|c| colour(c, 1) << 4 | colour(c, 0));
            picture.screen.extend(pairs);
        }
        picture
    }
}

/// The whole image in the middle of a black screen, or of `space` pixels of it.
pub fn fit(image: &DynamicImage, step: u32, space: u32) -> RgbImage {
    let image = image.to_rgba8();
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    let scale = (f64::from(space) / w).min(f64::from(HEIGHT) / h);
    let size = |n: f64, max: u32| ((n * scale).round() as u32).clamp(1, max);
    let width = (size(w, space) / step).max(1);
    let height = size(h, HEIGHT);
    let small = imageops::resize(&image, width, height, imageops::FilterType::CatmullRom);
    let mut out = RgbImage::new(space / step, HEIGHT);
    let left = (space / step - width) / 2;
    let top = (HEIGHT - height) / 2;
    for (x, y, pixel) in small.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        let on_black = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
        out.put_pixel(left + x, top + y, Rgb([r, g, b].map(on_black)));
    }
    out
}

/// How different two colours look. The eye sees green best and blue least.
fn difference(a: [i32; 3], b: [i32; 3]) -> u32 {
    let d = |i: usize| (a[i] - b[i]).pow(2) as u32;
    3 * d(0) + 6 * d(1) + d(2)
}

fn rgb(colour: u8) -> [i32; 3] {
    PALETTE[usize::from(colour)].map(i32::from)
}

/// Floyd-Steinberg, with the colours that `allowed` gives for each pixel.
pub fn dither(pixels: &RgbImage, allowed: impl Fn(u32, u32) -> Vec<u8>) -> Vec<u8> {
    let (width, height) = pixels.dimensions();
    let mut out = Vec::with_capacity((width * height) as usize);
    // Errors for this row and the next, in sixteenths, with a margin.
    let mut errors = [
        vec![[0i32; 3]; width as usize + 2],
        vec![[0i32; 3]; width as usize + 2],
    ];
    for y in 0..height {
        for x in 0..width {
            let at = x as usize + 1;
            let error = errors[0][at];
            let pixel = pixels.get_pixel(x, y).0;
            let wanted: [i32; 3] =
                std::array::from_fn(|i| (i32::from(pixel[i]) + error[i] / 16).clamp(0, 255));
            let colour = allowed(x, y)
                .into_iter()
                .min_by_key(|&c| {
                    // Colours far from the image give grain, also if they mix well.
                    2 * difference(rgb(c), wanted) + difference(rgb(c), pixel.map(i32::from))
                })
                .expect("a colour");
            out.push(colour);
            let got = rgb(colour);
            for i in 0..3 {
                let left = wanted[i] - got[i];
                errors[0][at + 1][i] += left * 7;
                errors[1][at - 1][i] += left * 3;
                errors[1][at][i] += left * 5;
                errors[1][at + 1][i] += left;
            }
        }
        errors.swap(0, 1);
        errors[1].fill([0; 3]);
    }
    out
}

/// The best colours for pixels with these counts, and how much they lose: the
/// `fixed` ones and up to `room` more.
pub fn choose(counts: &[u32; 16], fixed: &[u8], room: usize) -> (u64, Vec<u8>) {
    let used: Vec<u8> = (0..16)
        .filter(|&c| counts[usize::from(c)] > 0 && !fixed.contains(&c))
        .collect();
    let mut best: Option<(u64, Vec<u8>)> = None;
    // Every way to pick `room` of them, or all if there are fewer.
    for set in 0u32..1 << used.len() {
        if set.count_ones() as usize != room.min(used.len()) {
            continue;
        }
        let picked = (0..used.len())
            .filter(|i| set >> i & 1 != 0)
            .map(|i| used[i]);
        let colours: Vec<u8> = fixed.iter().copied().chain(picked).collect();
        let loss = used
            .iter()
            .map(|&c| {
                let nearest = colours.iter().map(|&d| difference(rgb(c), rgb(d))).min();
                u64::from(nearest.unwrap_or(0)) * u64::from(counts[usize::from(c)])
            })
            .sum();
        if best.as_ref().is_none_or(|b| loss < b.0) {
            best = Some((loss, colours));
        }
    }
    best.expect("at least one way")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes(width: u32, height: u32, colours: &[u8]) -> DynamicImage {
        let n = colours.len() as u32;
        RgbImage::from_fn(width, height, |x, _| {
            Rgb(PALETTE[usize::from(colours[(x * n / width) as usize])])
        })
        .into()
    }

    #[test]
    fn c64_colours_stay_exact() {
        let colours = [2, 5, 6, 7];
        for hires in [false, true] {
            let picture = Picture::convert(&stripes(320, 200, &colours), hires);
            for (i, &colour) in colours.iter().enumerate() {
                assert_eq!(picture.pixel(80 * i + 40, 100), colour, "hires {hires}");
            }
        }
    }

    #[test]
    fn a_cell_with_four_colours() {
        // One multicolour cell is 4 pixels, so each gets its own colour.
        let image = RgbImage::from_fn(320, 200, |x, _| {
            Rgb(PALETTE[[0, 1, 2, 5][(x / 2 % 4) as usize]])
        });
        let picture = Picture::convert(&image.into(), false);
        let shown = [0, 2, 4, 6].map(|x| picture.pixel(160 + x, 100));
        assert_eq!(shown, [0, 1, 2, 5]);
    }

    #[test]
    fn other_shapes_have_black_sides() {
        let picture = Picture::convert(&stripes(10, 1000, &[1]), true);
        assert_eq!(picture.pixel(160, 100), 1);
        assert_eq!(picture.pixel(100, 100), BLACK);
        let picture = Picture::convert(&stripes(3000, 1, &[1]), false);
        assert_eq!(picture.pixel(160, 20), BLACK);
    }

    #[test]
    fn files() {
        for (hires, size) in [(false, 10003), (true, 9009)] {
            let picture = Picture::convert(&stripes(320, 200, &[0, 3, 14]), hires);
            let file = picture.to_c64();
            assert_eq!(file.len(), size);
            assert_eq!(Picture::from_c64(&file).unwrap(), picture);
        }
        let mut doodle = vec![0; 9218];
        doodle[2] = 0x15;
        doodle[2 + 1024] = 0x80;
        let doodle = Picture::from_c64(&doodle).unwrap();
        assert_eq!((doodle.pixel(0, 0), doodle.pixel(1, 0)), (1, 5));

        assert!(Picture::from_c64(&[0; 10002]).is_none());
        for file in [&b""[..], &[0; 10002], b"\x89PNG\r\n\x1a\n"] {
            assert!(decode(file).is_err());
        }
    }
}
