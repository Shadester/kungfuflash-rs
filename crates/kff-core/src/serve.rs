//! A folder on the computer as a disk drive of the C64.
//! The other side, and the protocol, is in `c64/serve.s`.

use crate::{formats, petscii, Error, Port, Result};
use std::ops::Range;
use std::time::Duration;

pub const RESIDENT: &[u8] = include_bytes!("../../kff-cli/c64/serve.prg");
/// Memory the C64 side needs for itself.
const RESERVED: Range<usize> = 0xcd00..0xd000;
/// The C64 gives up after about 4 seconds.
const TIMEOUT: Option<Duration> = Some(Duration::from_secs(5));

// Error numbers of the KERNAL and BASIC.
const FILE_NOT_FOUND: u8 = 4;
const MISSING_FILE_NAME: u8 = 8;
const OUT_OF_MEMORY: u8 = 16;
const FILE_DATA: u8 = 24;

/// The files that the C64 sees. Names have no path.
#[allow(async_fn_in_trait)]
pub trait Folder {
    fn title(&self) -> String;
    /// Names and sizes in bytes.
    async fn list(&self) -> Result<Vec<(String, u64)>>;
    async fn read(&self, name: &str) -> Result<Vec<u8>>;
    async fn write(&self, name: &str, data: &[u8]) -> Result<()>;
}

/// `RESIDENT`, or its build for VICE, answering to `device`.
pub fn resident(program: &[u8], device: u8) -> Vec<u8> {
    let mut prg = program.to_vec();
    // The image is the end of the file, and starts with a JMP.
    let at = prg.len() - RESERVED.len() + 3;
    prg[at] = device;
    prg
}

struct Entry {
    name: [u8; 16],
    file: String,
    size: u64,
    p00: bool,
}

async fn entries(folder: &impl Folder) -> Result<Vec<Entry>> {
    let mut found = Vec::new();
    for (file, size) in folder.list().await? {
        let extension = formats::extension(&file);
        let p00 = formats::is_p00(&extension);
        if file.starts_with('.') || !(p00 || extension == "prg") {
            continue;
        }
        let name = if p00 {
            let program = folder.read(&file).await;
            match program.and_then(|data| formats::load_program(&file, &data, None)) {
                Ok(program) => program.name,
                Err(_) => continue,
            }
        } else {
            formats::name_from_file(&file)
        };
        found.push(Entry {
            name,
            file,
            size,
            p00,
        });
    }
    found.sort_by(|a, b| (a.name, &a.file).cmp(&(b.name, &b.file)));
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
async fn to_load(
    folder: &impl Folder,
    name: &[u8],
    address: u16,
    secondary: u8,
    report: &mut dyn FnMut(String),
) -> std::result::Result<(u16, Vec<u8>), Refusal> {
    if name.is_empty() {
        return Err((MISSING_FILE_NAME, ""));
    }
    let all = entries(folder).await;
    let mut found = all.map_err(|_| (FILE_NOT_FOUND, "CANNOT READ THE FOLDER"))?;
    let (address, data) = if name[0] == b'$' {
        let (_, pattern) = parse_name(&name[1..]);
        // `$0` is the drive number.
        if name.contains(&b':') && !pattern.is_empty() {
            found.retain(|e| matches(pattern, trimmed(&e.name)));
        }
        let address = if secondary == 0 { address } else { 0x0801 };
        (address, listing(&folder.title(), &found))
    } else {
        let (_, name) = parse_name(name);
        let entry = find(found, name).ok_or((FILE_NOT_FOUND, ""))?;
        let file = folder.read(&entry.file).await;
        let file = file.map_err(|_| (FILE_NOT_FOUND, "CANNOT READ THE FILE"))?;
        let program = formats::load_program(&entry.file, &file, None)
            .map_err(|_| (FILE_DATA, "NOT A PROGRAM"))?;
        let own = u16::from_le_bytes([program.data[0], program.data[1]]);
        report(format!("load {}", entry.file));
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
async fn to_save(
    folder: &impl Folder,
    name: &[u8],
) -> std::result::Result<(String, bool), Refusal> {
    let (replace, name) = parse_name(name);
    if name.is_empty() {
        return Err((MISSING_FILE_NAME, ""));
    }
    if name.iter().any(|b| b"*?$".contains(b)) {
        return Err((FILE_DATA, "NO * ? $ IN A NAME"));
    }
    let found = entries(folder)
        .await
        .map_err(|_| (FILE_DATA, "CANNOT READ THE FOLDER"))?;
    match find(found, name) {
        Some(_) if !replace => Err((FILE_DATA, "FILE EXISTS. REPLACE IT WITH @:NAME")),
        Some(e) => Ok((e.file, e.p00)),
        None => Ok((stored_name(name), false)),
    }
}

async fn reply<P: Port>(port: &mut P, code: u8, message: &str) -> Result<()> {
    let mut out = vec![code, 0];
    if !message.is_empty() {
        out.push(b'\r');
        out.extend_from_slice(message.as_bytes());
    }
    debug_assert!(out.len() <= 42, "the C64 has room for 40 characters");
    out[1] = (out.len() - 2) as u8;
    port.write_all(&out, TIMEOUT).await
}

/// Answers one request, of which "KF" has been read.
async fn answer<P: Port>(
    port: &mut P,
    folder: &impl Folder,
    report: &mut dyn FnMut(String),
) -> Result<()> {
    let mut head = [0; 6];
    port.read_exact(&mut head, TIMEOUT, "request").await?;
    let [command, a, b, c, d, length] = head;
    let mut name = vec![0; usize::from(length)];
    port.read_exact(&mut name, TIMEOUT, "file name").await?;
    let first = u16::from_le_bytes([a, b]);

    match command {
        b'L' => match to_load(folder, &name, first, c, report).await {
            Ok((address, data)) => {
                reply(port, 0, "LOADING").await?;
                port.read_byte(TIMEOUT, "request for the data").await?;
                let mut out = address.to_le_bytes().to_vec();
                out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                out.extend_from_slice(&data);
                port.write_all(&out, TIMEOUT).await
            }
            Err((code, message)) => reply(port, code, message).await,
        },
        b'S' => {
            let end = u16::from_le_bytes([c, d]);
            if end <= first {
                return reply(port, FILE_DATA, "NOTHING TO SAVE").await;
            }
            let (target, p00) = match to_save(folder, &name).await {
                Ok(target) => target,
                Err((code, message)) => return reply(port, code, message).await,
            };
            reply(port, 0, "SAVING").await?;
            let mut data = vec![0; usize::from(end - first)];
            port.read_exact(&mut data, TIMEOUT, "data").await?;
            let mut file = Vec::new();
            if p00 {
                file.extend_from_slice(&formats::p00_header(parse_name(&name).1));
            }
            file.extend_from_slice(&first.to_le_bytes());
            file.extend_from_slice(&data);
            match folder.write(&target, &file).await {
                Ok(()) => {
                    report(format!("save {target}"));
                    reply(port, 0, "").await
                }
                Err(e) => {
                    report(format!("cannot write {target}: {e}"));
                    reply(port, FILE_DATA, "CANNOT WRITE THE FILE").await
                }
            }
        }
        _ => Err(Error::Protocol("unknown request from the C64".into())),
    }
}

/// Answers requests until `goes_on` says no, which it can do between them.
pub async fn run<P: Port>(
    port: &mut P,
    folder: &impl Folder,
    mut goes_on: impl FnMut() -> bool,
    report: &mut dyn FnMut(String),
) -> Result<()> {
    let mut last = 0;
    while goes_on() {
        let mut byte = [0];
        if port
            .read(&mut byte, Some(Duration::from_millis(500)))
            .await?
            == 0
        {
            continue;
        }
        if [last, byte[0]] == *b"KF" {
            match answer(port, folder, report).await {
                Err(e @ Error::Io(_)) => return Err(e),
                Err(e) => report(format!("error: {e}")),
                Ok(()) => {}
            }
        }
        last = byte[0];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_on;
    use std::cell::RefCell;
    use std::collections::{BTreeMap, VecDeque};

    #[test]
    fn the_device_number_is_where_the_program_reads_it() {
        let at = RESIDENT.len() - RESERVED.len();
        assert_eq!(RESIDENT[at], 0x4c); // JMP install
        assert_eq!(RESIDENT[at + 3], 8);
        assert_eq!(resident(RESIDENT, 9)[at + 3], 9);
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

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, Vec<u8>>>);

    impl Memory {
        fn put(&self, name: &str, data: &[u8]) {
            self.0.borrow_mut().insert(name.into(), data.into());
        }
    }

    impl Folder for Memory {
        fn title(&self) -> String {
            "memory".into()
        }

        async fn list(&self) -> Result<Vec<(String, u64)>> {
            let files = self.0.borrow();
            Ok(files
                .iter()
                .map(|(n, d)| (n.clone(), d.len() as u64))
                .collect())
        }

        async fn read(&self, name: &str) -> Result<Vec<u8>> {
            let file = self.0.borrow().get(name).cloned();
            file.ok_or_else(|| Error::Io("no file".into()))
        }

        async fn write(&self, name: &str, data: &[u8]) -> Result<()> {
            self.put(name, data);
            Ok(())
        }
    }

    #[test]
    fn files() {
        let dir = Memory::default();
        dir.put("game.prg", &[0x01, 0x08, 1, 2, 3]);
        dir.put("high.prg", &[0xff, 0xcc, 1, 2]);
        dir.put("notes.txt", b"no program");
        dir.put(".hidden.prg", &[0x01, 0x08, 1]);
        let load = |name: &[u8], address, secondary| {
            block_on(to_load(&dir, name, address, secondary, &mut |_| {}))
        };
        let save = |name: &[u8]| block_on(to_save(&dir, name));

        assert_eq!(load(b"GA*", 0x1000, 0).unwrap(), (0x1000, vec![1, 2, 3]));
        assert_eq!(load(b"GAME", 0x1000, 1).unwrap(), (0x0801, vec![1, 2, 3]));
        assert_eq!(load(b"HIGH", 0, 1).unwrap_err().0, OUT_OF_MEMORY);
        assert_eq!(load(b"NOTES", 0, 1).unwrap_err().0, FILE_NOT_FOUND);
        let (_, list) = load(b"$", 0x0801, 0).unwrap();
        let has = |text: &[u8]| list.windows(text.len()).any(|w| w == text);
        assert!(has(b"\x01\x00   \"GAME\"             PRG\0"));
        assert!(!has(b"NOTES") && !has(b"HIDDEN"));

        assert_eq!(save(b"GAME").unwrap_err().0, FILE_DATA);
        assert_eq!(save(b"@:GAME").unwrap().0, "game.prg");
        // Cannot leave the folder, and is found again under its own name.
        let (file, _) = save(b"../A/B").unwrap();
        assert!(!file.contains('/'));
        dir.put(&file, &[0x01, 0x08, 9]);
        assert_eq!(load(b"../A/B", 0, 1).unwrap().1, [9]);
    }

    /// Requests that are known in advance.
    struct C64 {
        sends: VecDeque<u8>,
        gets: Vec<u8>,
    }

    impl Port for C64 {
        async fn read(&mut self, buf: &mut [u8], _: Option<Duration>) -> Result<usize> {
            let Some(byte) = self.sends.pop_front() else {
                return Ok(0);
            };
            buf[0] = byte;
            Ok(1)
        }

        async fn write_all(&mut self, data: &[u8], _: Option<Duration>) -> Result<()> {
            self.gets.extend_from_slice(data);
            Ok(())
        }
    }

    #[test]
    fn saves_then_loads_and_stops() {
        let dir = Memory::default();
        let mut c64 = C64 {
            sends: [
                &b"KFS\x01\x08\x03\x08\x01A"[..], // $0801 to $0803
                &[7, 8],
                b"KFL\x01\x08\x01\0\x01A",
                b"!", // ready for the data
            ]
            .concat()
            .into(),
            gets: Vec::new(),
        };
        let mut said = Vec::new();
        let mut turns = 10;
        let goes_on = || {
            turns -= 1;
            turns > 0
        };
        block_on(run(&mut c64, &dir, goes_on, &mut |t| said.push(t))).unwrap();
        assert_eq!(dir.0.borrow().values().next().unwrap(), &[1, 8, 7, 8]);
        assert!(c64.gets.ends_with(&[1, 8, 2, 0, 7, 8]));
        assert_eq!(said.len(), 2);
    }
}
