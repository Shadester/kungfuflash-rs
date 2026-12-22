//! Protocol of the `ef3usb.prg` helper running on the C64.

use crate::disk::{self, Image, Kind};
use crate::formats::{self, Program};
use crate::{petscii, Error, Event, Port, Report, Result};
use std::time::Duration;

const OK: u8 = 0xff;
/// Formatting a disk takes far longer than any other single step.
const FORMAT_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_XFER: usize = 16 << 20;

#[derive(Clone, Copy)]
enum Command {
    Execute = 0x00,
    Copy = 0x01,
    Write = 0x02,
    Read = 0x03,
    Test = 0x05,
    Format = 0x06,
    Xfer = 0x07,
    TapWrite = 0x08,
    TapRead = 0x09,
}

async fn start<P: Port>(port: &mut P, command: Command, timeout: Duration) -> Result<()> {
    let t = Some(timeout);
    port.write_all(&[0xb3, 0x68, 0x92, command as u8], t)
        .await?;
    let ack =
        port.read_byte(t, "acknowledge").await.map_err(|e| {
            match e {
        Error::Timeout(_) => Error::Timeout(
            "no reply from the helper; run `kff helper ef3usb.prg` first and leave it at its menu"
                .into(),
        ),
        e => e,
    }
        })?;
    if ack != 0 {
        return Err(Error::Protocol(format!(
            "unexpected acknowledge ${ack:02X}; is the ef3usb helper running?"
        )));
    }
    Ok(())
}

async fn expect_ok<P: Port>(port: &mut P, timeout: Duration, context: &str) -> Result<()> {
    match port.read_byte(Some(timeout), "acknowledge").await? {
        OK => Ok(()),
        b => Err(Error::Protocol(format!(
            "error on the C64 side at {context} (${b:02X})"
        ))),
    }
}

fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0, |a, &b| a.wrapping_add(b))
}

/// Sends a program to the helper, which runs it.
pub async fn execute<P: Port>(
    port: &mut P,
    program: &Program,
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<()> {
    let t = Some(timeout);
    let data = &program.data;
    let sum = checksum(&data[2.min(data.len())..]);
    let len = (data.len() as u16).to_le_bytes();

    start(port, Command::Execute, timeout).await?;
    port.write_all(&[0xff, 0x00], t).await?;
    // The high nibble tells whether the USB link is 8 or 4 bits wide.
    if port.read_byte(t, "transfer mode").await? & 0xf0 == 0x10 {
        port.write_all(&[sum, len[0], len[1]], t).await?;
        port.write_all(data, t).await?;
    } else {
        let nibbles = |b: u8| [b & 0xf2, (b << 4) & 0xf2];
        port.write_all(&[sum, sum << 4], t).await?;
        port.write_all(&[len[0], len[0] << 4, len[1], len[1] << 4], t)
            .await?;
        let halves: Vec<u8> = data.iter().flat_map(|&b| nibbles(b)).collect();
        port.write_all(&halves, t).await?;
    }
    report(Event::Progress {
        done: data.len(),
        total: data.len(),
    });
    Ok(())
}

/// A file to write to the C64's drive.
pub struct CopyFile {
    pub name: [u8; 16],
    /// 1 for SEQ, 2 for PRG.
    pub file_type: u8,
    pub data: Vec<u8>,
}

/// The files that `copy` would send for a host file.
pub fn files_to_copy(file_name: &str, data: &[u8]) -> Result<Vec<CopyFile>> {
    match formats::extension(file_name).as_str() {
        "d64" | "d71" | "d81" => {
            let image = Image::parse(data)?;
            image
                .directory()?
                .iter()
                .filter(|e| e.is_copyable())
                .map(|e| {
                    Ok(CopyFile {
                        name: e.name,
                        file_type: e.file_type(),
                        data: image.read_file(e)?,
                    })
                })
                .collect()
        }
        "t64" => formats::list(file_name, data)?
            .iter()
            .map(|l| {
                let p = formats::load_program(file_name, data, Some(&l.name))?;
                Ok(CopyFile {
                    name: p.name,
                    file_type: 2,
                    data: p.data,
                })
            })
            .collect(),
        _ => {
            let p = formats::load_program(file_name, data, None)?;
            Ok(vec![CopyFile {
                name: p.name,
                file_type: 2,
                data: p.data,
            }])
        }
    }
}

/// Writes files to the current drive of the C64.
pub async fn copy<P: Port>(
    port: &mut P,
    files: &[CopyFile],
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<()> {
    let t = Some(timeout);
    start(port, Command::Copy, timeout).await?;
    for file in files {
        let name = petscii::name_to_string(&file.name);
        report(Event::File(&name));
        port.write_all(&[file.file_type], t).await?;
        port.write_all(&file.name, t).await?;
        let len = (file.data.len() as u32).to_le_bytes();
        port.write_all(&len[..3], t).await?;
        port.write_all(&[checksum(&file.data)], t).await?;
        let mut done = 0;
        for chunk in file.data.chunks(256) {
            port.write_all(chunk, t).await?;
            done += chunk.len();
            report(Event::Progress {
                done,
                total: file.data.len(),
            });
        }
        // The drive may need a long time to store a large file.
        expect_ok(port, timeout.max(FORMAT_TIMEOUT), &name).await?;
    }
    port.write_all(&[0], t).await
}

/// A file received from the C64's drive.
pub struct Received {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
}

/// Receives the files the user picks on the C64 until they press RUN/STOP.
pub async fn xfer<P: Port>(
    port: &mut P,
    timeout: Duration,
    report: &mut Report<'_>,
    mut save: impl FnMut(Received) -> Result<()>,
) -> Result<()> {
    let t = Some(timeout);
    start(port, Command::Xfer, timeout).await?;
    loop {
        report(Event::Waiting("pick a file on the C64, or RUN/STOP to end"));
        if port.read_byte(None, "status").await? != 0 {
            return Ok(());
        }
        let mut name = vec![0; port.read_byte(t, "name length").await? as usize];
        port.read_exact(&mut name, t, "file name").await?;
        let shown = petscii::name_to_string(&name);
        report(Event::File(&shown));
        let mut data = Vec::new();
        loop {
            let mut pair = [0; 2];
            port.read_exact(&mut pair, t, "file data").await?;
            data.push(pair[0]);
            if data.len() % 256 == 0 {
                report(Event::Progress {
                    done: data.len(),
                    total: 0,
                });
            }
            if pair[1] != 0 {
                break;
            }
            if data.len() > MAX_XFER {
                return Err(Error::Protocol("file from the C64 never ends".into()));
            }
        }
        save(Received { name, data })?;
    }
}

/// Screen position and character of the progress marker on the C64.
fn indicator(tracks: u8, track: u8, sector: u8) -> [u8; 3] {
    let (row, column, mark) = if tracks == 80 {
        let marks = if track % 2 == 1 {
            [0x31, 0x32]
        } else {
            [0x33, 0x2a]
        };
        (sector / 2, (track - 1) / 2, marks[(sector % 2) as usize])
    } else {
        (sector, track - 1, 0x2a)
    };
    let at = (0x0400 + (3 + row as u16) * 40 + column as u16).to_le_bytes();
    [at[0], at[1], mark]
}

#[derive(Debug, Clone, Copy)]
pub struct WriteOptions {
    /// Use the slow KERNAL routines instead of the turbo loader.
    pub kernal: bool,
    pub verify: bool,
    /// Sector interleave for turbo writes, 1 to 9.
    pub interleave: u8,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            kernal: false,
            verify: false,
            interleave: 6,
        }
    }
}

fn sector_count(kind: Kind, tracks: u8) -> usize {
    (1..=tracks)
        .map(|t| disk::sectors_in_track(kind, t) as usize)
        .sum()
}

/// Writes a D64 or D81 image to the disk in the C64's drive.
pub async fn write_disk<P: Port>(
    port: &mut P,
    data: &[u8],
    options: WriteOptions,
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<()> {
    let image = Image::parse(data)?;
    let (kind, tracks) = (image.kind, image.tracks);
    if kind == Kind::D71 {
        return Err(Error::Format("writing D71 images is not supported".into()));
    }
    // There is no turbo writer for the 1581.
    let kernal = options.kernal || kind == Kind::D81;
    if kernal && tracks == 40 {
        return Err(Error::Format("40 track images need turbo mode".into()));
    }
    let interleave = options.interleave;
    if !(1..=9).contains(&interleave) {
        return Err(Error::Format("interleave must be 1 to 9".into()));
    }

    let t = Some(timeout);
    let mode = if kernal { 0x00 } else { 0xff };
    let retries = if options.verify { 3 } else { 0 };
    start(port, Command::Write, timeout).await?;
    port.write_all(&[mode, retries], t).await?;

    let total = sector_count(kind, tracks);
    let mut done = 0;
    for track in 1..=tracks {
        let count = disk::sectors_in_track(kind, track);
        let order: Vec<u8> = if kernal {
            (0..count).collect()
        } else {
            (0..interleave.min(count))
                .flat_map(|first| (0..=count - 1 - first).rev().step_by(interleave as usize))
                .collect()
        };
        for sector in order {
            let block = image.sector(track, sector)?;
            port.write_all(&[OK], t).await?;
            if kernal {
                let label = format!("{track:2} {sector:2}");
                port.write_all(label.as_bytes(), t).await?;
                port.write_all(&[checksum(block)], t).await?;
                port.write_all(block, t).await?;
            } else {
                port.write_all(block, t).await?;
                port.write_all(&[track, sector], t).await?;
            }
            port.write_all(&indicator(tracks, track, sector), t).await?;
            expect_ok(port, timeout, &format!("track {track} sector {sector}")).await?;
            done += 1;
            report(Event::Progress { done, total });
        }
    }
    port.write_all(&[0], t).await
}

#[derive(Debug, Clone, Copy)]
pub enum ReadFormat {
    D64 { forty: bool },
    D81,
}

/// Reads the disk in the C64's drive into an image.
pub async fn read_disk<P: Port>(
    port: &mut P,
    format: ReadFormat,
    kernal: bool,
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<Vec<u8>> {
    let (kind, tracks) = match format {
        ReadFormat::D64 { forty: false } => (Kind::D64, 35),
        ReadFormat::D64 { forty: true } => (Kind::D64, 40),
        ReadFormat::D81 => (Kind::D81, 80),
    };
    let kernal = kernal || kind == Kind::D81;
    if kernal && tracks == 40 {
        return Err(Error::Format("40 tracks need turbo mode".into()));
    }

    let t = Some(timeout);
    start(port, Command::Read, timeout).await?;
    port.write_all(&[if kernal { 0x00 } else { 0xff }], t)
        .await?;

    let total = sector_count(kind, tracks);
    let mut image = vec![0; total * 256];
    let mut done = 0;
    for track in 1..=tracks {
        let count = disk::sectors_in_track(kind, track);
        let order: Vec<u8> = if kernal {
            (0..count).collect()
        } else {
            (0..count).rev().collect()
        };
        for sector in order {
            let at = disk::offset(kind, tracks, track, sector).expect("sector exists");
            port.write_all(&[OK], t).await?;
            if kernal {
                let label = format!("{track:2} {sector:2}");
                port.write_all(label.as_bytes(), t).await?;
                port.read_exact(&mut image[at..at + 256], t, "sector")
                    .await?;
                port.write_all(&[checksum(&image[at..at + 256])], t).await?;
            } else {
                port.write_all(&[track, sector], t).await?;
                port.read_exact(&mut image[at..at + 256], t, "sector")
                    .await?;
            }
            port.write_all(&indicator(tracks, track, sector), t).await?;
            expect_ok(port, timeout, &format!("track {track} sector {sector}")).await?;
            done += 1;
            report(Event::Progress { done, total });
        }
    }
    port.write_all(&[0], t).await?;
    Ok(image)
}

/// Turbo formats a 1541 floppy.
pub async fn format<P: Port>(port: &mut P, forty: bool, timeout: Duration) -> Result<()> {
    start(port, Command::Format, timeout).await?;
    port.write_all(&[if forty { 40 } else { 35 }], Some(timeout))
        .await?;
    port.read_byte(Some(FORMAT_TIMEOUT), "end of format")
        .await?;
    Ok(())
}

/// Writes a TAP file to tape. The C64 sets the pace.
pub async fn tap_write<P: Port>(
    port: &mut P,
    data: &[u8],
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<()> {
    if !data.starts_with(b"C64-TAPE-RAW") {
        return Err(Error::Format("not a TAP file".into()));
    }
    start(port, Command::TapWrite, timeout).await?;
    report(Event::Waiting("press RECORD on the Datasette"));
    let mut done = 0;
    for chunk in data.chunks(256) {
        port.write_all(chunk, None).await?;
        done += chunk.len();
        report(Event::Progress {
            done,
            total: data.len(),
        });
    }
    Ok(())
}

/// Reads a tape until it is stopped and returns a TAP file.
pub async fn tap_read<P: Port>(
    port: &mut P,
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<Vec<u8>> {
    const END: [u8; 5] = [0, 1, 2, 3, 4];
    start(port, Command::TapRead, timeout).await?;
    report(Event::Waiting(
        "press PLAY on the Datasette, STOP to finish",
    ));
    let mut raw = Vec::new();
    let mut buf = [0; 512];
    'read: loop {
        let n = port.read(&mut buf, None).await?;
        for &b in &buf[..n] {
            raw.push(b);
            if raw.len() > 6 && raw.ends_with(&END) {
                break 'read;
            }
        }
        report(Event::Progress {
            done: raw.len(),
            total: 0,
        });
        if raw.len() > MAX_XFER * 2 {
            return Err(Error::Protocol("tape data never ends".into()));
        }
    }
    raw.truncate(raw.len() - END.len());
    Ok(formats::build_tap(&raw))
}

/// Echo test of the USB link. The C64 has to be restarted afterwards.
pub async fn test<P: Port>(port: &mut P, timeout: Duration, report: &mut Report<'_>) -> Result<()> {
    const ROUNDS: usize = 64;
    let t = Some(timeout);
    start(port, Command::Test, timeout).await?;
    port.read_byte(t, "test start").await?;
    for round in 0..ROUNDS {
        for value in 0..=255u8 {
            port.write_all(&[value], t).await?;
            let echo = port.read_byte(t, "echo").await?;
            if echo != value {
                return Err(Error::Protocol(format!(
                    "sent ${value:02X} but received ${echo:02X}"
                )));
            }
        }
        report(Event::Progress {
            done: (round + 1) * 256,
            total: ROUNDS * 256,
        });
    }
    Ok(())
}
