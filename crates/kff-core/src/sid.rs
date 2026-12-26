//! `kff sid`: SID files, played by the C64 itself. The file holds the 6502
//! code of the tune; `c64/sid.s` receives and calls it.

use crate::screen::screen_codes;
use crate::{Error, Port, Result};
use std::time::Duration;

pub const PLAYER: &[u8] = include_bytes!("../../kff-cli/c64/sid.prg");
/// The parameters at the start of the player: JMP init, JMP play, song, $01,
/// mode, interrupt mask.
const PARAMETERS: u16 = 0x0334;
const SCREEN: u16 = 0x0400;
/// The code of the player that shows the time, and its place on the screen.
const CLOCK: u16 = 0x0200;
const TIME: u16 = SCREEN + 40 * 9;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Frame = 0,
    Timer = 1,
    /// The tune sets up interrupts and does not return to the player.
    Interrupts = 0x80,
}

#[derive(Debug)]
pub struct Tune {
    init: u16,
    play: u16,
    load: u16,
    data: Vec<u8>,
    speed: u32,
    rsid: bool,
    /// It uses no memory outside its data, or does not say so.
    tidy: bool,
    pub songs: u16,
    pub start: u16,
    /// Title, author and release.
    pub text: [String; 3],
    /// Its number and the count in a playlist of several, for the screen.
    pub place: Option<(usize, usize)>,
    /// How long each song plays, where known.
    pub lengths: Vec<Duration>,
}

impl Tune {
    pub fn parse(file: &[u8]) -> Result<Tune> {
        let bad = |why: &str| Error::Format(format!("cannot play this SID file: {why}"));
        let rsid = file.starts_with(b"RSID");
        if file.len() < 0x76 || !(rsid || file.starts_with(b"PSID")) {
            return Err(bad("not a PSID or RSID file"));
        }
        let word = |at: usize| u16::from_be_bytes([file[at], file[at + 1]]);
        let mut data = file
            .get(usize::from(word(6))..)
            .ok_or_else(|| bad("no data"))?;
        if word(4) >= 2 && file.len() >= 0x78 {
            let flags = word(0x76);
            if flags & 1 != 0 {
                return Err(bad("it needs Compute's Sidplayer"));
            }
            if rsid && flags & 2 != 0 {
                return Err(bad("it is a BASIC program"));
            }
        }
        let mut load = word(8);
        if load == 0 {
            let (address, rest) = data
                .split_first_chunk::<2>()
                .ok_or_else(|| bad("no data"))?;
            load = u16::from_le_bytes(*address);
            data = rest;
        }
        if data.is_empty() || load < SCREEN || usize::from(load) + data.len() > 0x10000 {
            return Err(bad("its data does not fit in memory"));
        }
        let songs = word(0xe).max(1);
        let text = |at: usize| {
            file[at..at + 32]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| char::from(b)) // Latin-1
                .collect()
        };
        Ok(Tune {
            init: if word(0xa) == 0 { load } else { word(0xa) },
            play: word(0xc),
            load,
            data: data.to_vec(),
            speed: u32::from_be_bytes([file[0x12], file[0x13], file[0x14], file[0x15]]),
            rsid,
            tidy: word(4) < 2 || file.get(0x78) != Some(&0xff),
            songs,
            start: word(0x10).clamp(1, songs),
            text: [text(0x16), text(0x36), text(0x56)],
            place: None,
            lengths: Vec::new(),
        })
    }

    fn mode(&self, song: u16) -> Mode {
        if self.rsid || self.play == 0 {
            Mode::Interrupts
        } else if self.speed >> (song - 1).min(31) & 1 != 0 {
            Mode::Timer
        } else {
            Mode::Frame
        }
    }

    /// Whether another tune can follow without a reset.
    pub fn returns(&self) -> bool {
        self.mode(1) != Mode::Interrupts
    }

    /// $01 for the tune: hides the ROMs that cover its data.
    fn bank(&self) -> u8 {
        let under_io = |a: u16| (0xd000..0xe000).contains(&a);
        let last = usize::from(self.load) + self.data.len() - 1;
        match last {
            _ if self.rsid => 0x37,
            _ if under_io(self.init) || under_io(self.play) => 0x34,
            0..0xa000 => 0x37,
            0xa000..0xd000 => 0x36,
            _ => 0x35,
        }
    }

    /// What the player receives for a song, counted from 1.
    fn records(&self, song: u16) -> Vec<u8> {
        let mut out = Vec::new();
        let mut store = |address: u16, data: &[u8]| {
            for (i, part) in data.chunks(255).enumerate() {
                out.push(part.len() as u8);
                out.extend_from_slice(&(address + 255 * i as u16).to_le_bytes());
                out.extend_from_slice(part);
            }
        };
        if self.load >= SCREEN + 1000 {
            let count = format!("SONG {song} OF {}", self.songs);
            let [title, author, released] = &self.text;
            // The keys need the player, and somebody to answer them.
            let keys = if self.returns() {
                [
                    "N: NEXT SONG    P: PREVIOUS SONG",
                    "WHILE KFF RUNS ON THE COMPUTER",
                ]
            } else {
                ["", ""]
            };
            let lines = [title, author, released, &count, keys[0], keys[1]];
            for (row, text) in [1, 3, 5, 7, 22, 23].into_iter().zip(lines) {
                store(SCREEN + 40 * row, &screen_codes(text));
            }
            if let Some((number, of)) = self.place {
                let place = format!("TUNE {number} OF {of}");
                store(SCREEN + 40 * 11, &screen_codes(&place));
                if self.returns() {
                    let keys = "F5: PREVIOUS TUNE    F7: NEXT TUNE";
                    store(SCREEN + 40 * 21, &screen_codes(keys));
                }
            }
        }
        // A tune that shares the screen, or never returns, gets no time.
        let time = self.load >= SCREEN + 1000 && self.returns() && self.tidy;
        const RTS: u8 = 0x60;
        const LDA: u8 = 0xad;
        store(CLOCK, &[if time { LDA } else { RTS }]);
        if time {
            store(TIME, b"00:00");
        }
        store(self.load, &self.data);
        let mode = self.mode(song);
        let [init_low, init_high] = self.init.to_le_bytes();
        let [play_low, play_high] = self.play.to_le_bytes();
        let mask = if mode == Mode::Interrupts { 0x81 } else { 0x7f };
        store(
            PARAMETERS,
            &[
                0x4c,
                init_low,
                init_high,
                0x4c,
                play_low,
                play_high,
                (song - 1) as u8,
                self.bank(),
                mode as u8,
                mask,
            ],
        );
        out.push(0);
        out
    }

    /// Sends the tune to the player, which starts it.
    pub async fn send<P: Port>(&self, port: &mut P, song: u16, timeout: Duration) -> Result<()> {
        let timeout = Some(timeout);
        loop {
            match port
                .read_byte(timeout, "answer from the SID player")
                .await?
            {
                b'R' => return port.write_all(&self.records(song), timeout).await,
                b'N' | b'P' | b'F' | b'B' => {} // a key, just before it stopped
                b => {
                    return Err(Error::Protocol(format!(
                        "unexpected answer {b:#04x} from the SID player"
                    )))
                }
            }
        }
    }
}

/// The file and song to play after the command `line`, or why there is none.
pub fn choose(
    tunes: &[Tune],
    (file, song): (usize, u16),
    line: &str,
) -> std::result::Result<(usize, u16), String> {
    match line.trim() {
        "" | "n" if song < tunes[file].songs => Ok((file, song + 1)),
        "" | "n" => match tunes.get(file + 1) {
            Some(next) => Ok((file + 1, next.start)),
            None => Err("this is the last song".into()),
        },
        "p" if song > 1 => Ok((file, song - 1)),
        "p" if file > 0 => Ok((file - 1, tunes[file - 1].start)),
        "p" => Err("this is the first song".into()),
        "f" => match tunes.get(file + 1) {
            Some(next) => Ok((file + 1, next.start)),
            None => Err("this is the last file".into()),
        },
        "b" if file > 0 => Ok((file - 1, tunes[file - 1].start)),
        "b" => Err("this is the first file".into()),
        number => match number.parse() {
            Ok(n) if (1..=tunes[file].songs).contains(&n) => Ok((file, n)),
            Ok(_) => Err(format!("the songs are 1 to {}", tunes[file].songs)),
            Err(_) => Err(CONTROLS.into()),
        },
    }
}

pub const CONTROLS: &str =
    "Enter or n: next song, p: previous, f: next file, b: previous file, a number: that song, q: quit";

/// The lengths of the songs of `file` in the `Songlengths.md5` of the High
/// Voltage SID Collection: lines of `MD5 of the file=m:ss.mmm m:ss ...`.
pub fn lengths(database: &str, file: &[u8]) -> Vec<Duration> {
    let digest = format!("{:x}=", md5::compute(file));
    let time = |text: &str| {
        let (minutes, seconds) = text.split_once(':')?;
        let seconds: f64 = seconds.parse().ok()?;
        let minutes: u32 = minutes.parse().ok()?;
        Duration::try_from_secs_f64(f64::from(minutes) * 60.0 + seconds).ok()
    };
    database
        .lines()
        .find_map(|line| line.strip_prefix(&digest))
        // One bad time would move the others to the wrong songs.
        .and_then(|times| times.split_whitespace().map(time).collect())
        .unwrap_or_default()
}

/// What plays after a song ends by itself, and when. A song of known length
/// goes on to the next one; else only a playlist moves on, after `each`.
pub fn after(
    tunes: &[Tune],
    (file, song): (usize, u16),
    each: Duration,
) -> Option<(Duration, (usize, u16))> {
    match tunes[file].lengths.get(usize::from(song) - 1) {
        Some(&length) if !length.is_zero() => Some((length, choose(tunes, (file, song), "").ok()?)),
        _ => Some((each, (file + 1, tunes.get(file + 1)?.start))),
    }
}

/// The files that an M3U playlist names, one to a line. Lines that start with
/// `#` are comments.
pub fn playlist(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(magic: &[u8], load: u16, play: u16, speed: u32, data: &[u8]) -> Vec<u8> {
        let mut f = magic.to_vec();
        for word in [2, 0x7c, 0, load, play, 3, 2] {
            f.extend_from_slice(&u16::to_be_bytes(word));
        }
        f.extend_from_slice(&speed.to_be_bytes());
        f.resize(0x7c, 0);
        f[0x16..0x1a].copy_from_slice(b"Tune");
        f.extend_from_slice(&load.to_le_bytes());
        f.extend_from_slice(data);
        f
    }

    #[test]
    fn tune_becomes_records() {
        let tune = Tune::parse(&file(b"PSID", 0x1000, 0x1003, 2, &[7; 300])).unwrap();
        assert_eq!((tune.songs, tune.start), (3, 2));
        assert_eq!(tune.mode(1), Mode::Frame);
        assert_eq!(tune.mode(2), Mode::Timer);
        let sent = tune.records(2);
        assert_eq!(sent[..7], [40, 0x28, 0x04, 20, 21, 14, 5]);
        // The clock, and the time
        assert_eq!(sent[6 * 43..][..4], [1, 0, 2, 0xad]);
        let data = &sent[6 * 43 + 4 + 8..];
        assert_eq!(data[..4], [255, 0x00, 0x10, 7]);
        assert_eq!(data[258..262], [45, 0xff, 0x10, 7]);
        assert_eq!(
            data[258 + 48..],
            [10, 0x34, 0x03, 0x4c, 0, 0x10, 0x4c, 3, 0x10, 1, 0x37, 1, 0x7f, 0]
        );
    }

    #[test]
    fn choosing_songs() {
        let tune = || Tune::parse(&file(b"PSID", 0x1000, 0x1003, 0, &[7])).unwrap();
        let tunes = [tune(), tune()]; // three songs each, starting with 2
        let choose = |at, line| choose(&tunes, at, line).ok();
        assert_eq!(choose((0, 2), ""), Some((0, 3)));
        assert_eq!(choose((0, 3), "n"), Some((1, 2)));
        assert_eq!(choose((1, 3), "n"), None);
        assert_eq!(choose((1, 1), "p"), Some((0, 2)));
        assert_eq!(choose((0, 1), "p"), None);
        assert_eq!(choose((1, 2), "1"), Some((1, 1)));
        assert_eq!(choose((1, 2), "4"), None);
        assert_eq!(choose((1, 2), "0"), None);
        assert_eq!(choose((1, 2), "x"), None);
        // Whole files, from any song in them.
        assert_eq!(choose((0, 1), "f"), Some((1, 2)));
        assert_eq!(choose((1, 3), "f"), None);
        assert_eq!(choose((1, 3), "b"), Some((0, 2)));
        assert_eq!(choose((0, 3), "b"), None);
    }

    #[test]
    fn song_lengths() {
        let data = file(b"PSID", 0x1000, 0x1003, 0, &[7]);
        let md5 = format!("{:x}", md5::compute(&data));
        let database = format!("[Database]\r\n; /a.sid\r\n{md5}=1:02 0:00 0:05.5\r\n");
        let found = lengths(&database, &data);
        let ms = Duration::from_millis;
        assert_eq!(found, [ms(62_000), ms(0), ms(5_500)]);
        assert!(lengths(&database, b"other").is_empty());
        assert!(lengths(&format!("{md5}=1:02 x\n"), &data).is_empty());

        let mut tunes = [Tune::parse(&data).unwrap(), Tune::parse(&data).unwrap()];
        tunes[0].lengths = found;
        let after = |at| after(&tunes, at, ms(9));
        // Known lengths step through the songs, then to the next file.
        assert_eq!(after((0, 1)), Some((ms(62_000), (0, 2))));
        assert_eq!(after((0, 3)), Some((ms(5_500), (1, 2))));
        // Unknown ones only go to the next file, if there is one.
        assert_eq!(after((0, 2)), Some((ms(9), (1, 2))));
        assert_eq!(after((1, 1)), None);
    }

    #[test]
    fn playlists() {
        let text = "\u{feff}#EXTM3U\r\n a.sid \r\n\r\n# old\r\nsub/b c.sid\n";
        assert!(playlist(text).eq(["a.sid", "sub/b c.sid"]));
    }

    #[test]
    fn memory_and_interrupts() {
        let bank = |load, magic| {
            Tune::parse(&file(magic, load, 0x1003, 0, &[0; 16]))
                .unwrap()
                .bank()
        };
        assert_eq!(bank(0x1000, b"PSID"), 0x37);
        assert_eq!(bank(0xa000, b"PSID"), 0x36);
        assert_eq!(bank(0xe000, b"PSID"), 0x35);
        assert_eq!(bank(0xd000, b"PSID"), 0x34);
        assert_eq!(bank(0xa000, b"RSID"), 0x37);
        assert!(!Tune::parse(&file(b"RSID", 0x1000, 0, 0, &[0]))
            .unwrap()
            .returns());
        assert!(Tune::parse(&file(b"PSID", 0xfff8, 0, 0, &[0; 16])).is_err());
        assert!(Tune::parse(&file(b"PSID", 0x0200, 0, 0, &[0; 16])).is_err());
        assert!(Tune::parse(b"PSID").is_err());
    }
}
