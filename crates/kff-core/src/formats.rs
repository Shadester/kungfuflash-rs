//! PRG, P00, T64 and TAP files.

use crate::disk::Image;
use crate::{petscii, Error, Result};

/// A program ready to send. `data` starts with the two-byte load address.
#[derive(Debug, Clone)]
pub struct Program {
    /// PETSCII name, padded with `$A0`.
    pub name: [u8; 16],
    pub data: Vec<u8>,
}

/// A file inside a disk or tape image.
#[derive(Debug, Clone)]
pub struct Listing {
    pub name: String,
    pub kind: &'static str,
    pub blocks: u16,
    pub runnable: bool,
}

const P00_MAGIC: &[u8] = b"C64File\0";
const P00_HEADER: usize = 0x1a;

pub fn extension(file_name: &str) -> String {
    file_name
        .rsplit_once('.')
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

pub fn is_p00(ext: &str) -> bool {
    ext.len() == 3 && ext.starts_with('p') && ext[1..].bytes().all(|b| b.is_ascii_digit())
}

/// PETSCII name from a host file name, without directory or extension.
pub fn name_from_file(file_name: &str) -> [u8; 16] {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let mut name = [0xa0; 16];
    for (out, c) in name.iter_mut().zip(stem.chars()) {
        *out = if c.is_ascii() {
            petscii::from_ascii(c as u8)
        } else {
            b'?'
        };
    }
    name
}

fn parse_p00(data: &[u8]) -> Result<Program> {
    if data.len() < P00_HEADER || !data.starts_with(P00_MAGIC) {
        return Err(Error::Format("not a P00 file".into()));
    }
    let mut name = [0xa0; 16];
    for (out, &b) in name.iter_mut().zip(&data[8..24]) {
        if b != 0 {
            *out = b;
        }
    }
    Ok(Program {
        name,
        data: data[P00_HEADER..].to_vec(),
    })
}

struct T64Entry {
    name: [u8; 16],
    start: u16,
    data: std::ops::Range<usize>,
}

fn t64_entries(data: &[u8]) -> Result<Vec<T64Entry>> {
    if data.len() < 0x60 || !data.starts_with(b"C64") {
        return Err(Error::Format("not a T64 file".into()));
    }
    let word = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let count = word(0x22) as usize;
    let records: Vec<&[u8; 32]> = data[0x40..]
        .as_chunks::<32>()
        .0
        .iter()
        .take(count.max(1))
        .filter(|r| r[0] != 0)
        .collect();
    let offset_of = |r: &[u8; 32]| u32::from_le_bytes([r[8], r[9], r[10], r[11]]) as usize;

    records
        .iter()
        .map(|r| {
            let start = u16::from_le_bytes([r[2], r[3]]);
            let end = u16::from_le_bytes([r[4], r[5]]);
            let from = offset_of(r);
            if from >= data.len() {
                return Err(Error::Format("bad T64 file: data outside file".into()));
            }
            // Many T64 files carry a wrong end address, so never read past the
            // next entry or the end of the file.
            let limit = records
                .iter()
                .map(|r| offset_of(r))
                .filter(|&o| o > from)
                .min()
                .unwrap_or(data.len())
                .min(data.len());
            let claimed = from + end.saturating_sub(start) as usize;
            let to = if claimed > from {
                claimed.min(limit)
            } else {
                limit
            };
            Ok(T64Entry {
                name: r[16..32].try_into().expect("16 bytes"),
                start,
                data: from..to,
            })
        })
        .collect()
}

/// Lists a disk or tape image.
pub fn list(file_name: &str, data: &[u8]) -> Result<Vec<Listing>> {
    if extension(file_name) == "t64" {
        return Ok(t64_entries(data)?
            .iter()
            .map(|e| Listing {
                name: t64_name(&e.name),
                kind: "PRG",
                blocks: e.data.len().div_ceil(254) as u16,
                runnable: true,
            })
            .collect());
    }
    Image::parse(data)?
        .directory()?
        .iter()
        .map(|e| {
            Ok(Listing {
                name: e.name_string(),
                kind: e.kind(),
                blocks: e.blocks,
                runnable: e.file_type() == 2 && e.is_copyable(),
            })
        })
        .collect()
}

/// T64 pads names with spaces.
fn t64_name(name: &[u8]) -> String {
    petscii::name_to_string(name).trim_end().to_string()
}

/// Loads something runnable. `entry` picks a file inside an image; without it
/// the first program is used.
pub fn load_program(file_name: &str, data: &[u8], entry: Option<&str>) -> Result<Program> {
    let ext = extension(file_name);
    let wanted = |name: &str| entry.is_none_or(|e| e.eq_ignore_ascii_case(name));
    let missing = || {
        Error::Format(match entry {
            Some(e) => format!("no program named {e:?} in {file_name}"),
            None => format!("no program in {file_name}"),
        })
    };

    let program =
        match ext.as_str() {
            "crt" | "bin" | "rom" => return Err(Error::Format(
                "the firmware cannot load cartridge images over USB; copy the file to the SD card"
                    .into(),
            )),
            "d64" | "d71" | "d81" => {
                let image = Image::parse(data)?;
                let found = image
                    .directory()?
                    .into_iter()
                    .find(|e| e.file_type() == 2 && e.is_copyable() && wanted(&e.name_string()))
                    .ok_or_else(missing)?;
                Program {
                    name: found.name,
                    data: image.read_file(&found)?,
                }
            }
            "t64" => {
                let found = t64_entries(data)?
                    .into_iter()
                    .find(|e| wanted(&t64_name(&e.name)))
                    .ok_or_else(missing)?;
                let mut bytes = found.start.to_le_bytes().to_vec();
                bytes.extend_from_slice(&data[found.data]);
                Program {
                    name: found.name,
                    data: bytes,
                }
            }
            _ => {
                if entry.is_some() {
                    return Err(Error::Format("--entry only applies to images".into()));
                }
                if is_p00(&ext) {
                    parse_p00(data)?
                } else {
                    Program {
                        name: name_from_file(file_name),
                        data: data.to_vec(),
                    }
                }
            }
        };

    if program.data.len() < 3 {
        return Err(Error::Format("program is empty".into()));
    }
    if program.data.len() > 0xffff {
        return Err(Error::Format("program is larger than 64 KiB".into()));
    }
    Ok(program)
}

/// Header of a P00 file for a name received from the C64.
pub fn p00_header(name: &[u8]) -> [u8; P00_HEADER] {
    let mut header = [0; P00_HEADER];
    header[..8].copy_from_slice(P00_MAGIC);
    for (out, &b) in header[8..24].iter_mut().zip(name) {
        *out = b;
    }
    header
}

/// Builds a version 1 TAP file from the raw timing bytes the helper sends.
pub fn build_tap(raw: &[u8]) -> Vec<u8> {
    // The helper measures in different units; 1.35 converts to TAP units.
    let scale = |b: u8| {
        let v = b as f32 * 1.35;
        if v > 255.0 {
            0
        } else {
            v as u8
        }
    };

    let mut body = Vec::with_capacity(raw.len());
    let mut zeros = 0u32;
    let flush = |body: &mut Vec<u8>, zeros: &mut u32| {
        if *zeros > 0 {
            let cycles = zeros.saturating_mul(2900).min(0xff_ffff).to_le_bytes();
            body.extend_from_slice(&[0, cycles[0], cycles[1], cycles[2]]);
            *zeros = 0;
        }
    };
    for &b in raw {
        match scale(b) {
            0 => zeros += 1,
            v => {
                flush(&mut body, &mut zeros);
                body.push(v);
            }
        }
    }
    flush(&mut body, &mut zeros);

    let mut tap = b"C64-TAPE-RAW\x01\0\0\0".to_vec();
    tap.extend_from_slice(&(body.len() as u32).to_le_bytes());
    tap.extend_from_slice(&body);
    tap
}
