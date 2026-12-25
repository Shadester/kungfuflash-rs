//! `kff serve`: a folder on the computer as a disk drive of the C64.
//! The other side, and the protocol, is in `c64/serve.s`.

use crate::port::block_on;
use kff_core::{formats, petscii, Error, Port, Result};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

const RESIDENT: &[u8] = include_bytes!("../c64/serve.prg");
/// Memory the C64 side needs for itself.
const RESERVED: Range<usize> = 0xcd00..0xd000;
/// The C64 gives up after about 4 seconds.
const TIMEOUT: Option<Duration> = Some(Duration::from_secs(5));

// Error numbers of the KERNAL and BASIC.
const FILE_NOT_FOUND: u8 = 4;
const MISSING_FILE_NAME: u8 = 8;
const OUT_OF_MEMORY: u8 = 16;
const FILE_DATA: u8 = 24;

/// The program for the C64, answering to `device`.
pub fn resident(device: u8) -> Vec<u8> {
    let mut prg = RESIDENT.to_vec();
    // The image is the end of the file, and starts with a JMP.
    let at = prg.len() - RESERVED.len() + 3;
    prg[at] = device;
    prg
}

struct Entry {
    name: [u8; 16],
    path: PathBuf,
    size: u64,
    p00: bool,
}

fn entries(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut found = Vec::new();
    for file in fs::read_dir(dir)? {
        let path = file?.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue; // a broken link, or just deleted
        };
        let file_name = crate::file_name(&path);
        let extension = formats::extension(&file_name);
        let p00 = formats::is_p00(&extension);
        if !meta.is_file() || file_name.starts_with('.') || !(p00 || extension == "prg") {
            continue;
        }
        let name = if p00 {
            let program = fs::read(&path)
                .ok()
                .and_then(|data| formats::load_program(&file_name, &data, None).ok());
            match program {
                Some(program) => program.name,
                None => continue,
            }
        } else {
            formats::name_from_file(&file_name)
        };
        found.push(Entry {
            name,
            path,
            size: meta.len(),
            p00,
        });
    }
    found.sort_by(|a, b| (a.name, &a.path).cmp(&(b.name, &b.path)));
    Ok(found)
}

fn trimmed(name: &[u8; 16]) -> &[u8] {
    let end = name.iter().rposition(|&b| b != 0xa0).map_or(0, |i| i + 1);
    &name[..end]
}

/// Compares like a 1541: `?` is any character, `*` ends the comparison.
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    for (i, &p) in pattern.iter().enumerate() {
        match (p, name.get(i)) {
            (b'*', _) => return true,
            (b'?', Some(_)) => {}
            (p, Some(&n)) if p == n => {}
            _ => return false,
        }
    }
    pattern.len() == name.len()
}

/// Splits `@0:NAME,P` into whether to replace, and the name. A drive only has
/// room for 16 characters.
fn parse_name(name: &[u8]) -> (bool, &[u8]) {
    let (prefix, name) = match name.iter().position(|&b| b == b':') {
        Some(i) => (&name[..i], &name[i + 1..]),
        None => (&name[..0], name),
    };
    let end = name.iter().position(|&b| b == b',').unwrap_or(name.len());
    (prefix.starts_with(b"@"), &name[..end.min(16)])
}

/// The file for a name. A name that the computer cannot store was changed
/// when it was saved, so that form is tried too.
fn find(entries: Vec<Entry>, name: &[u8]) -> Option<Entry> {
    let stored = formats::name_from_file(&stored_name(name));
    let at = entries
        .iter()
        .position(|e| matches(name, trimmed(&e.name)))
        .or_else(|| entries.iter().position(|e| e.name == stored))?;
    entries.into_iter().nth(at)
}

fn stored_name(name: &[u8]) -> String {
    format!("{}.prg", petscii::safe_file_name(name))
}

/// The directory as the BASIC program that `LOAD"$",8` expects.
fn listing(title: &str, entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut line = |number: usize, text: &[u8]| {
        // BASIC corrects the link, which only must not be 0.
        out.extend_from_slice(&[1, 1]);
        out.extend_from_slice(&(number.min(0xffff) as u16).to_le_bytes());
        out.extend_from_slice(text);
        out.push(0);
    };
    let title = formats::name_from_file(&format!("{title}.prg"));
    line(0, &[b"\x12\"", &title[..], b"\" KFF  "].concat());
    for e in entries {
        let blocks = e.size.div_ceil(254) as usize;
        let indent = 4usize.saturating_sub(blocks.to_string().len());
        let name = trimmed(&e.name);
        let mut text = vec![b' '; indent];
        text.push(b'"');
        text.extend_from_slice(name);
        text.push(b'"');
        text.resize(text.len() + 17 - name.len(), b' ');
        text.extend_from_slice(b"PRG");
        line(blocks, &text);
    }
    line(entries.len(), b"FILES.");
    out.extend_from_slice(&[0, 0]);
    out
}

/// Why a request failed: an error number, and a line for the screen.
type Refusal = (u8, &'static str);

/// What to load, and to which address.
fn to_load(
    dir: &Path,
    name: &[u8],
    address: u16,
    secondary: u8,
) -> std::result::Result<(u16, Vec<u8>), Refusal> {
    let unreadable = |_| (FILE_NOT_FOUND, "CANNOT READ THE FOLDER");
    if name.is_empty() {
        return Err((MISSING_FILE_NAME, ""));
    }
    let (address, data) = if name[0] == b'$' {
        let (_, pattern) = parse_name(&name[1..]);
        let mut found = entries(dir).map_err(unreadable)?;
        // `$0` is the drive number.
        if name.contains(&b':') && !pattern.is_empty() {
            found.retain(|e| matches(pattern, trimmed(&e.name)));
        }
        let title = dir
            .canonicalize()
            .map(|d| crate::file_name(&d))
            .unwrap_or_default();
        let address = if secondary == 0 { address } else { 0x0801 };
        (address, listing(&title, &found))
    } else {
        let (_, name) = parse_name(name);
        let entry = find(entries(dir).map_err(unreadable)?, name).ok_or((FILE_NOT_FOUND, ""))?;
        let file = fs::read(&entry.path).map_err(|_| (FILE_NOT_FOUND, "CANNOT READ THE FILE"))?;
        let program = formats::load_program(&crate::file_name(&entry.path), &file, None)
            .map_err(|_| (FILE_DATA, "NOT A PROGRAM"))?;
        let own = u16::from_le_bytes([program.data[0], program.data[1]]);
        eprintln!("load {}", entry.path.display());
        (
            if secondary == 0 { address } else { own },
            program.data[2..].to_vec(),
        )
    };
    let range = usize::from(address)..usize::from(address) + data.len();
    if range.end > 0x10000 || overlaps(&range, &RESERVED) {
        return Err((OUT_OF_MEMORY, "$CD00-$CFFF IS USED BY KFF SERVE"));
    }
    Ok((address, data))
}

pub fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Where to save. The flag asks for a P00 header.
fn to_save(dir: &Path, name: &[u8]) -> std::result::Result<(PathBuf, bool), Refusal> {
    let (replace, name) = parse_name(name);
    if name.is_empty() {
        return Err((MISSING_FILE_NAME, ""));
    }
    if name.iter().any(|b| b"*?$".contains(b)) {
        return Err((FILE_DATA, "NO * ? $ IN A NAME"));
    }
    let found = entries(dir).map_err(|_| (FILE_DATA, "CANNOT READ THE FOLDER"))?;
    match find(found, name) {
        Some(_) if !replace => Err((FILE_DATA, "FILE EXISTS. REPLACE IT WITH @:NAME")),
        Some(e) => Ok((e.path, e.p00)),
        None => Ok((dir.join(stored_name(name)), false)),
    }
}

fn reply<P: Port>(port: &mut P, code: u8, message: &str) -> Result<()> {
    let mut out = vec![code, 0];
    if !message.is_empty() {
        out.push(b'\r');
        out.extend_from_slice(message.as_bytes());
    }
    debug_assert!(out.len() <= 42, "the C64 has room for 40 characters");
    out[1] = (out.len() - 2) as u8;
    block_on(port.write_all(&out, TIMEOUT))
}

/// Answers one request, of which "KF" has been read.
fn answer<P: Port>(port: &mut P, dir: &Path) -> Result<()> {
    let mut head = [0; 6];
    block_on(port.read_exact(&mut head, TIMEOUT, "request"))?;
    let [command, a, b, c, d, length] = head;
    let mut name = vec![0; usize::from(length)];
    block_on(port.read_exact(&mut name, TIMEOUT, "file name"))?;
    let first = u16::from_le_bytes([a, b]);

    match command {
        b'L' => match to_load(dir, &name, first, c) {
            Ok((address, data)) => {
                reply(port, 0, "LOADING")?;
                block_on(port.read_byte(TIMEOUT, "request for the data"))?;
                let mut out = address.to_le_bytes().to_vec();
                out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                out.extend_from_slice(&data);
                block_on(port.write_all(&out, TIMEOUT))
            }
            Err((code, message)) => reply(port, code, message),
        },
        b'S' => {
            let end = u16::from_le_bytes([c, d]);
            if end <= first {
                return reply(port, FILE_DATA, "NOTHING TO SAVE");
            }
            let (path, p00) = match to_save(dir, &name) {
                Ok(target) => target,
                Err((code, message)) => return reply(port, code, message),
            };
            reply(port, 0, "SAVING")?;
            let mut data = vec![0; usize::from(end - first)];
            block_on(port.read_exact(&mut data, TIMEOUT, "data"))?;
            let mut file = Vec::new();
            if p00 {
                file.extend_from_slice(&formats::p00_header(parse_name(&name).1));
            }
            file.extend_from_slice(&first.to_le_bytes());
            file.extend_from_slice(&data);
            match fs::write(&path, file) {
                Ok(()) => {
                    eprintln!("save {}", path.display());
                    reply(port, 0, "")
                }
                Err(e) => {
                    eprintln!("cannot write {}: {e}", path.display());
                    reply(port, FILE_DATA, "CANNOT WRITE THE FILE")
                }
            }
        }
        _ => Err(Error::Protocol("unknown request from the C64".into())),
    }
}

/// Answers requests until the port fails.
pub fn run<P: Port>(port: &mut P, dir: &Path) -> Result<()> {
    let mut last = 0;
    loop {
        let byte = block_on(port.read_byte(None, "request"))?;
        if (last, byte) == (b'K', b'F') {
            match answer(port, dir) {
                Err(e @ Error::Io(_)) => return Err(e),
                Err(e) => eprintln!("error: {e}"),
                Ok(()) => {}
            }
        }
        last = byte;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_number_is_where_the_program_reads_it() {
        let at = RESIDENT.len() - RESERVED.len();
        assert_eq!(RESIDENT[at], 0x4c); // JMP install
        assert_eq!(RESIDENT[at + 3], 8);
        assert_eq!(resident(9)[at + 3], 9);
    }

    #[test]
    fn names() {
        assert_eq!(parse_name(b"GAME"), (false, &b"GAME"[..]));
        assert_eq!(parse_name(b"0:GAME,P"), (false, &b"GAME"[..]));
        assert_eq!(parse_name(b"@0:GAME"), (true, &b"GAME"[..]));
        assert!(matches(b"*", b"GAME"));
        assert!(matches(b"GA*", b"GAME"));
        assert!(matches(b"G?ME", b"GAME"));
        assert!(!matches(b"GAM", b"GAME"));
        assert!(!matches(b"GAME?", b"GAME"));
    }

    #[test]
    fn files() {
        let dir = std::env::temp_dir().join(format!("kff-serve-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("game.prg"), [0x01, 0x08, 1, 2, 3]).unwrap();
        fs::write(dir.join("high.prg"), [0xff, 0xcc, 1, 2]).unwrap();
        fs::write(dir.join("notes.txt"), "no program").unwrap();

        assert_eq!(
            to_load(&dir, b"GA*", 0x1000, 0).unwrap(),
            (0x1000, vec![1, 2, 3])
        );
        assert_eq!(
            to_load(&dir, b"GAME", 0x1000, 1).unwrap(),
            (0x0801, vec![1, 2, 3])
        );
        assert_eq!(to_load(&dir, b"HIGH", 0, 1).unwrap_err().0, OUT_OF_MEMORY);
        assert_eq!(to_load(&dir, b"NOTES", 0, 1).unwrap_err().0, FILE_NOT_FOUND);
        let (_, list) = to_load(&dir, b"$", 0x0801, 0).unwrap();
        let has = |text: &[u8]| list.windows(text.len()).any(|w| w == text);
        assert!(has(b"\x01\x00   \"GAME\"             PRG\0"));
        assert!(!has(b"NOTES"));

        assert_eq!(to_save(&dir, b"GAME").unwrap_err().0, FILE_DATA);
        assert_eq!(to_save(&dir, b"@:GAME").unwrap().0, dir.join("game.prg"));
        // Cannot leave the folder, and is found again under its own name.
        let (path, _) = to_save(&dir, b"../A/B").unwrap();
        assert_eq!(path.parent(), Some(&*dir));
        fs::write(path, [0x01, 0x08, 9]).unwrap();
        assert_eq!(to_load(&dir, b"../A/B", 0, 1).unwrap().1, [9]);
        fs::remove_dir_all(dir).unwrap();
    }
}
