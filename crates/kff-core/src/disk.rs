//! D64, D71 and D81 disk images.

use crate::{petscii, Error, Result};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    D64,
    D71,
    D81,
}

#[derive(Debug, Clone)]
pub struct Entry {
    /// Raw directory type byte.
    pub type_byte: u8,
    pub name: [u8; 16],
    pub track: u8,
    pub sector: u8,
    pub blocks: u16,
}

impl Entry {
    pub fn kind(&self) -> &'static str {
        ["DEL", "SEQ", "PRG", "USR", "REL", "CBM", "?", "?"][(self.type_byte & 7) as usize]
    }

    pub fn file_type(&self) -> u8 {
        self.type_byte & 7
    }

    pub fn name_string(&self) -> String {
        petscii::name_to_string(&self.name)
    }

    /// PRG or SEQ with data, not one of the separator lines that point at the
    /// directory.
    pub fn is_copyable(&self) -> bool {
        matches!(self.file_type(), 1 | 2)
            && self.track != 0
            && !(self.track == 18 && self.sector <= 1)
    }
}

#[derive(Debug)]
pub struct Image<'a> {
    data: &'a [u8],
    pub kind: Kind,
    pub tracks: u8,
}

pub fn sectors_in_track(kind: Kind, track: u8) -> u8 {
    if kind == Kind::D81 {
        return 40;
    }
    let t = if kind == Kind::D71 && track > 35 {
        track - 35
    } else {
        track
    };
    match t {
        0..=17 => 21,
        18..=24 => 19,
        25..=30 => 18,
        _ => 17,
    }
}

/// Byte offset of a sector, if it exists on a disk with `tracks` tracks.
pub fn offset(kind: Kind, tracks: u8, track: u8, sector: u8) -> Option<usize> {
    if track == 0 || track > tracks || sector >= sectors_in_track(kind, track) {
        return None;
    }
    let before: usize = (1..track).map(|t| sectors_in_track(kind, t) as usize).sum();
    Some((before + sector as usize) * 256)
}

impl<'a> Image<'a> {
    /// The image type follows from its size. Trailing error bytes are allowed.
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let (kind, tracks) = match data.len() {
            174848 | 175531 => (Kind::D64, 35),
            196608 | 197376 => (Kind::D64, 40),
            349696 | 351062 => (Kind::D71, 70),
            819200 | 822400 => (Kind::D81, 80),
            n => return Err(Error::Format(format!("unsupported disk image size {n}"))),
        };
        Ok(Image { data, kind, tracks })
    }

    pub fn sector(&self, track: u8, sector: u8) -> Result<&'a [u8]> {
        offset(self.kind, self.tracks, track, sector)
            .map(|o| &self.data[o..o + 256])
            .ok_or_else(|| {
                Error::Format(format!(
                    "bad disk image: illegal track {track} sector {sector}"
                ))
            })
    }

    pub fn disk_name(&self) -> Result<String> {
        let (track, at) = match self.kind {
            Kind::D81 => (40, 0x04),
            _ => (18, 0x90),
        };
        Ok(petscii::name_to_string(
            &self.sector(track, 0)?[at..at + 16],
        ))
    }

    pub fn directory(&self) -> Result<Vec<Entry>> {
        let (mut track, mut sector) = match self.kind {
            Kind::D81 => (40, 3),
            _ => (18, 1),
        };
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        while track != 0 {
            if !seen.insert((track, sector)) {
                return Err(Error::Format("bad disk image: directory loops".into()));
            }
            let block = self.sector(track, sector)?;
            for e in block.as_chunks::<32>().0 {
                if e[2] == 0 {
                    continue;
                }
                entries.push(Entry {
                    type_byte: e[2],
                    track: e[3],
                    sector: e[4],
                    name: e[5..21].try_into().expect("16 bytes"),
                    blocks: u16::from_le_bytes([e[30], e[31]]),
                });
            }
            (track, sector) = (block[0], block[1]);
        }
        Ok(entries)
    }

    /// Follows the sector chain of a file.
    pub fn read_file(&self, entry: &Entry) -> Result<Vec<u8>> {
        let (mut track, mut sector) = (entry.track, entry.sector);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        loop {
            if !seen.insert((track, sector)) {
                return Err(Error::Format(format!(
                    "bad disk image: file {} loops",
                    entry.name_string()
                )));
            }
            let block = self.sector(track, sector)?;
            if block[0] == 0 {
                // The second byte is the index of the last used byte.
                let end = (block[1] as usize + 1).max(2);
                out.extend_from_slice(&block[2..end]);
                return Ok(out);
            }
            out.extend_from_slice(&block[2..]);
            (track, sector) = (block[0], block[1]);
        }
    }
}
