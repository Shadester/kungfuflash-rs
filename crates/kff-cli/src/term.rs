//! A terminal on the C64. The command runs here in a pseudo terminal, the
//! screen is drawn here, and the changes are sent to `c64/term.s`, which stores
//! them in its memory and sends back key presses.
//!
//! Host to C64: records of `length, address, data`; length 0 ends a frame.
//! Address 0 is a scroll: the data is the old row to show in each row. The C64
//! answers it before the rest of the frame is sent, as copying takes a while.
//! Address 1 is the border: the data is its colour.
//! Addresses 2 to 4 show and hide the help, see `help()`.
//! C64 to host: 0 when a scroll or a frame is done, or
//! `$80 | modifiers, PETSCII`.

use crate::font::{self, Glyph};
use kff_core::block_on;
use kff_core::picture::PALETTE;
use kff_core::{Error, Port, Result};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

/// The viewer, built from `c64/term.s`.
pub const VIEWER: &[u8] = include_bytes!("../c64/term.prg");

const ROWS: u16 = 25;
/// How many lines that left the screen can be shown again.
const SCROLLBACK: usize = 2000;
const BITMAP: usize = 8000;
const COLOURS: usize = 1000;
/// Copying the rows takes the C64 about 110 000 cycles. A scroll that saves less
/// still moves the text sooner than sending it, but one that saves fewer cycles
/// than this is not worth it.
const SCROLL_GAIN: usize = 36_000;
const BITMAP_ADDRESS: u16 = 0x2000;
const COLOURS_ADDRESS: u16 = 0x0400;
const FONT_ADDRESS: u16 = 0x1000;
/// Not a real address, as the viewer can only store below $8000.
const BORDER_ADDRESS: u8 = 1;
/// Marks the address of a record with character codes.
const TEXT: u16 = 0x8000;

/// The bitmap followed by the colour of every 8x8 cell.
type Frame = [u8; BITMAP + COLOURS];

const BLACK: u8 = 0;
const WHITE: u8 = 1;
const BLUE: u8 = 6;
const DARK_GREY: u8 = 11;
const GREY: u8 = 12;
const LIGHT_BLUE: u8 = 14;
const LIGHT_GREY: u8 = 15;

/// The colours where a program does not choose any.
#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    text: u8,
    background: u8,
    border: u8,
}

/// What the viewer shows when it starts.
pub const DARK: Theme = Theme {
    text: LIGHT_GREY,
    background: BLACK,
    border: BLACK,
};

/// The colours of the C64 after power-on.
pub const CLASSIC: Theme = Theme {
    text: LIGHT_BLUE,
    background: BLUE,
    border: LIGHT_BLUE,
};

/// An empty screen.
fn blank_frame(theme: Theme) -> Frame {
    let mut frame = [0; BITMAP + COLOURS];
    frame[BITMAP..].fill(theme.text << 4 | theme.background);
    frame
}

/// The nearest C64 colour.
fn nearest(r: u8, g: u8, b: u8) -> u8 {
    let distance = |p: &[u8; 3]| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        2 * d(p[0], r) + 4 * d(p[1], g) + 3 * d(p[2], b)
    };
    (0..16u8)
        .min_by_key(|&i| distance(&PALETTE[usize::from(i)]))
        .unwrap_or(BLACK)
}

fn colour(c: vt100::Color, default: u8) -> u8 {
    const ANSI: [u8; 16] = [0, 2, 5, 7, 6, 4, 3, 15, 12, 10, 13, 7, 14, 4, 3, 1];
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i @ 0..=15) => ANSI[usize::from(i)],
        vt100::Color::Idx(i @ 16..=231) => {
            let level = |n: u8| [0, 95, 135, 175, 215, 255][usize::from(n)];
            let i = i - 16;
            nearest(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        vt100::Color::Idx(i) => {
            let v = 8 + 10 * (i - 232);
            nearest(v, v, v)
        }
        vt100::Color::Rgb(r, g, b) => nearest(r, g, b),
    }
}

/// One character as it should look, four pixels wide.
#[derive(Clone, Copy)]
struct Character {
    glyph: Glyph,
    fg: u8,
    bg: u8,
}

impl Character {
    fn blank(&self) -> bool {
        self.glyph == [0; 8]
    }
}

fn character(screen: &vt100::Screen, row: u16, col: u16, theme: Theme) -> Character {
    let mut out = Character {
        glyph: [0; 8],
        fg: theme.text,
        bg: theme.background,
    };
    if let Some(cell) = screen.cell(row, col) {
        if let Some(c) = cell.contents().chars().next() {
            out.glyph = font::glyph(c);
        }
        if cell.underline() {
            out.glyph[7] = 0xf;
        }
        let default = if cell.bold() { WHITE } else { theme.text };
        out.fg = colour(cell.fgcolor(), default);
        if cell.dim() {
            out.fg = GREY;
        }
        out.bg = colour(cell.bgcolor(), theme.background);
        // Two different colours must not become the same one.
        if out.fg == out.bg && cell.fgcolor() != cell.bgcolor() {
            out.fg = if out.bg == BLACK { DARK_GREY } else { BLACK };
        }
        if cell.inverse() {
            std::mem::swap(&mut out.fg, &mut out.bg);
        }
    }
    // Looking back moves the cursor down with its line.
    let (cursor_row, cursor_col) = screen.cursor_position();
    let cursor_row = usize::from(cursor_row) + screen.scrollback();
    if !screen.hide_cursor() && (cursor_row, cursor_col) == (usize::from(row), col) {
        out.glyph.iter_mut().for_each(|bits| *bits ^= 0xf);
    }
    out
}

/// Two characters in one 8x8 cell, which only has two colours. A visible
/// character decides them.
fn pair(left: Character, right: Character) -> (Glyph, u8) {
    let right_wins = left.blank() && !right.blank();
    let (main, other) = if right_wins {
        (right, left)
    } else {
        (left, right)
    };
    let bg = main.bg;
    // With nothing to draw, the two colours are the two backgrounds. If those are
    // the same, keep the text colour, so that typing there changes no colours.
    let fg = if main.blank() && other.blank() && other.bg != bg {
        other.bg
    } else {
        main.fg
    };
    let reversed = other.bg == fg && other.bg != bg;
    let pixels: Glyph = other
        .glyph
        .map(|bits| if reversed { bits ^ 0xf } else { bits });
    let (l, r) = if right_wins {
        (pixels, main.glyph)
    } else {
        (main.glyph, pixels)
    };
    (std::array::from_fn(|i| l[i] << 4 | r[i]), fg << 4 | bg)
}

/// Doubles each pixel for the 40 column mode.
fn stretch(bits: u8) -> u8 {
    (0..4).fold(0, |out, i| out | ((bits >> i & 1) * 3) << (2 * i))
}

/// Draws a screen of 25 rows and 40 or 80 columns.
fn render(screen: &vt100::Screen, theme: Theme) -> Frame {
    let narrow = screen.size().1 > 40;
    let mut frame = blank_frame(theme);
    for row in 0..ROWS {
        for x in 0..40 {
            let (pixels, colours) = if narrow {
                pair(
                    character(screen, row, 2 * x, theme),
                    character(screen, row, 2 * x + 1, theme),
                )
            } else {
                let c = character(screen, row, x, theme);
                (c.glyph.map(stretch), c.fg << 4 | c.bg)
            };
            let cell = usize::from(row) * 40 + usize::from(x);
            frame[cell * 8..cell * 8 + 8].copy_from_slice(&pixels);
            frame[BITMAP + cell] = colours;
        }
    }
    frame
}

/// The font as the C64 has it: the left halves of cells, then the right halves.
struct Font([Glyph; 256]);

impl Font {
    fn new(columns: u16) -> Self {
        let mut halves = [[0; 8]; 256];
        for (code, c) in font::coded().enumerate() {
            let glyph = font::glyph(c);
            let (left, right) = if columns > 40 {
                (glyph.map(|bits| bits << 4), glyph)
            } else {
                let wide = glyph.map(stretch);
                (wide.map(|bits| bits & 0xf0), wide.map(|bits| bits & 0x0f))
            };
            halves[code] = left;
            halves[code + 128] = right;
        }
        Self(halves)
    }

    /// The records that store the font, a page for each row of pixels.
    fn records(&self) -> Vec<u8> {
        let bytes: Vec<u8> = (0..8).flat_map(|y| self.0.map(|half| half[y])).collect();
        let mut out = Vec::new();
        literals(&vec![!0; bytes.len()], &bytes, FONT_ADDRESS, &mut out);
        out
    }

    /// The codes that draw a cell, if there are any.
    fn codes(&self, cell: &[u8]) -> Option<[u8; 2]> {
        let find = |from: usize, mask: u8| {
            let same = |half: &Glyph| half.iter().zip(cell).all(|(a, b)| *a == b & mask);
            let at = self.0[from..from + 128].iter().position(same)?;
            Some((from + at) as u8)
        };
        Some([find(0, 0xf0)?, find(128, 0x0f)?])
    }
}

/// Adds the records with the bytes that differ. `address` is that of the first.
fn literals(old: &[u8], new: &[u8], address: u16, out: &mut Vec<u8>) {
    let mut i = 0;
    while i < new.len() {
        if old[i] == new[i] {
            i += 1;
            continue;
        }
        // Short unchanged gaps cost less than a new record header.
        let mut end = i + 1;
        let mut j = end;
        while j < new.len() && j - i < 255 && j - end < 3 {
            if old[j] != new[j] {
                end = j + 1;
            }
            j += 1;
        }
        out.push((end - i) as u8);
        out.extend_from_slice(&(address + i as u16).to_le_bytes());
        out.extend_from_slice(&new[i..end]);
        i = end;
    }
}

/// About how many cycles the C64 needs for records, counted from `term.s`.
fn cycles(mut records: &[u8]) -> usize {
    let mut sum = 0;
    while let [length, _, hi, rest @ ..] = records {
        let n = usize::from(*length);
        let (size, cost) = if hi & 0x80 != 0 {
            (2 * n, 140 + 184 * n)
        } else {
            (n, 100 + 24 * n)
        };
        sum += cost;
        records = &rest[size..];
    }
    sum
}

/// The records that turn `old` into `new`. Each run of changed cells goes as
/// character codes or as pixels, whichever is faster.
fn diff(font: &Font, old: &Frame, new: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    literals(&old[BITMAP..], &new[BITMAP..], COLOURS_ADDRESS, &mut out);

    let mut old = *old;
    let mut cell = 0;
    while cell < COLOURS {
        let mut codes = Vec::new();
        for i in (cell..COLOURS).take(255) {
            let at = i * 8..i * 8 + 8;
            if old[at.clone()] == new[at.clone()] {
                break;
            }
            let Some(pair) = font.codes(&new[at]) else {
                break;
            };
            codes.extend_from_slice(&pair);
        }
        let n = codes.len() / 2;
        if n > 0 {
            let at = cell * 8..(cell + n) * 8;
            let address = BITMAP_ADDRESS + at.start as u16;
            let mut text = vec![n as u8];
            text.extend_from_slice(&(address | TEXT).to_le_bytes());
            text.extend_from_slice(&codes);
            let mut pixels = Vec::new();
            literals(&old[at.clone()], &new[at.clone()], address, &mut pixels);
            if cycles(&text) < cycles(&pixels) {
                out.extend_from_slice(&text);
                old[at.clone()].copy_from_slice(&new[at]);
            }
        }
        cell += n.max(1);
    }
    literals(&old[..BITMAP], &new[..BITMAP], BITMAP_ADDRESS, &mut out);
    out
}

/// The old row to show in each row.
type Rows = [u8; ROWS as usize];

/// Records that blank the screen whatever it shows. The font must be stored.
fn clear(font: &Font, theme: Theme) -> Vec<u8> {
    let blank = blank_frame(theme);
    diff(font, &blank.map(|byte| !byte), &blank)
}

/// The bitmap and the colours of a row.
fn row(frame: &Frame, row: usize) -> (&[u8], &[u8]) {
    (
        &frame[row * 320..][..320],
        &frame[BITMAP + row * 40..][..40],
    )
}

/// For each row of `new` the most similar row of `old`, so that any part of the
/// screen can scroll in any direction.
fn similar_rows(old: &Frame, new: &Frame) -> Rows {
    let differences = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    std::array::from_fn(|to| {
        let (bitmap, colours) = row(new, to);
        (0..ROWS as u8)
            .min_by_key(|&from| {
                let (b, c) = row(old, usize::from(from));
                let count = differences(b, bitmap) + differences(c, colours);
                (count, usize::from(from) != to)
            })
            .unwrap_or(to as u8)
    })
}

/// What the C64 does with a scroll.
fn scroll(old: &Frame, rows: &Rows) -> Frame {
    let mut out = *old;
    for (to, &from) in rows.iter().enumerate() {
        let (bitmap, colours) = row(old, usize::from(from));
        out[to * 320..][..320].copy_from_slice(bitmap);
        out[BITMAP + to * 40..][..40].copy_from_slice(colours);
    }
    out
}

/// The scroll, if it is worth it, and then the records that turn `old` into
/// `new`.
fn update(font: &Font, old: &Frame, new: &Frame) -> (Option<Rows>, Vec<u8>) {
    let records = diff(font, old, new);
    if cycles(&records) > SCROLL_GAIN {
        let rows = similar_rows(old, new);
        let rest = diff(font, &scroll(old, &rows), new);
        if cycles(&rest) + SCROLL_GAIN < cycles(&records) {
            return (Some(rows), rest);
        }
    }
    (None, records)
}

const SHIFT: u8 = 1;
const COMMODORE: u8 = 2;
const CONTROL: u8 = 4;

/// The bytes a terminal would send for a C64 key.
fn key(modifiers: u8, petscii: u8, application_cursor: bool) -> Option<Vec<u8>> {
    // CTRL with a letter gives the control code itself. This comes first, as
    // some codes are shared with the cursor, HOME and DEL keys.
    if modifiers & CONTROL != 0 && (1..=0x1f).contains(&petscii) {
        return Some(vec![petscii]);
    }
    let arrow = |letter: u8| vec![0x1b, if application_cursor { b'O' } else { b'[' }, letter];
    let commodore = modifiers & COMMODORE != 0;
    let shift = modifiers & SHIFT != 0;
    let text: &[u8] = match petscii {
        0x03 | 0x5f => b"\x1b",
        0x0d => b"\r",
        // SHIFT+RETURN starts a new line without sending (Alt+Enter).
        0x8d if shift => b"\x1b\r",
        0x8d => b"\r",
        0x14 => b"\x7f",
        0x94 => b"\x1b[3~",
        0x11 => return Some(arrow(b'B')),
        0x91 => return Some(arrow(b'A')),
        0x1d => return Some(arrow(b'C')),
        0x9d => return Some(arrow(b'D')),
        0x13 => b"\x1b[H",
        0x93 => b"\x1b[F",
        0x85 => b"\t",
        0x86 => b"\x1b[Z",
        0x87 => b"\x1b[5~",
        0x88 => b"\x1b[6~",
        0x5b if commodore => b"{",
        0x5d if commodore => b"}",
        0xdc if commodore => b"_",
        0x5c => b"\\",
        0xdd => b"|",
        0xde => b"~",
        0xba => b"`",
        // The unshifted letters are lower case, the shifted ones upper case.
        0x41..=0x5a => return Some(vec![petscii + 0x20]),
        0xc1..=0xda => return Some(vec![petscii - 0x80]),
        0xa0 => b" ",
        0x20..=0x5e => return Some(vec![petscii]),
        _ => return None,
    };
    Some(text.to_vec())
}

/// SHIFT or C= and F1.
const HELP_KEY: u8 = 0x89;

/// Shows or hides the help that is part of the viewer.
fn help(show: bool, columns: u16, theme: Theme) -> [u8; 5] {
    let address = match (show, columns) {
        (false, _) => 4,
        (true, 40) => 3,
        (true, _) => 2,
    };
    [1, address, 0, theme.text << 4 | theme.background, 0]
}

/// Shows older lines with SHIFT or C= and F5, newer ones with F7. Any other key
/// returns to the present and still goes to the program.
fn look_back(screen: &mut vt100::Screen, petscii: u8) -> bool {
    // One line stays, to find the place again.
    let page = usize::from(ROWS) - 1;
    let now = screen.scrollback();
    let (position, used) = match petscii {
        0x8b => (now + page, true),
        0x8c => (now.saturating_sub(page), true),
        _ => (0, false),
    };
    screen.set_scrollback(position);
    used
}

/// Output that keeps coming is one change, up to this time.
const GATHER: Duration = Duration::from_millis(50);
/// A program that says it is drawing may take longer, but not forever.
const DRAWING: Duration = Duration::from_millis(200);

/// Answers to the questions programs ask their terminal.
#[derive(Default)]
struct Replies {
    answers: Vec<u8>,
    /// Since when the program is drawing (synchronized output, mode 2026).
    drawing: Option<Instant>,
}

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        intermediate: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        // Modes can come together, as in `?25;2026h`.
        let sync = params.iter().any(|p| p.first() == Some(&2026));
        match (intermediate, first, c) {
            (Some(b'?'), _, 'h') if sync => self.drawing = Some(Instant::now()),
            (Some(b'?'), _, 'l') if sync => self.drawing = None,
            (Some(b'?'), 2026, 'p') if second == Some(b'$') => {
                let state = if self.drawing.is_some() { 1 } else { 2 };
                let answer = format!("\x1b[?2026;{state}$y");
                self.answers.extend_from_slice(answer.as_bytes());
            }
            (None, 5, 'n') => self.answers.extend_from_slice(b"\x1b[0n"),
            (None, 6, 'n') => {
                let (row, col) = screen.cursor_position();
                let answer = format!("\x1b[{};{}R", row + 1, col + 1);
                self.answers.extend_from_slice(answer.as_bytes());
            }
            (None, 0, 'c') => self.answers.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

fn pty_error(e: impl std::fmt::Display) -> Error {
    Error::Io(format!("cannot start the command: {e}"))
}

/// Runs `command` with the C64 as its terminal, until it exits. The viewer
/// must have been started on the C64. An empty command starts the shell.
/// With `resume` the viewer may have served an earlier session.
pub fn run(
    port: &mut impl Port,
    command: &[String],
    columns: u16,
    theme: Theme,
    resume: bool,
    timeout: Duration,
) -> Result<()> {
    if resume {
        // Drop keys pressed since the last session. The viewer reports that it
        // is ready only once, so ask again with an empty frame.
        let mut old = [0; 64];
        while block_on(port.read(&mut old, Some(Duration::from_millis(100))))? > 0 {}
        block_on(port.write_all(&[0], Some(timeout)))?;
    }

    let size = PtySize {
        rows: ROWS,
        cols: columns,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pty = native_pty_system().openpty(size).map_err(pty_error)?;

    // SHELL on Windows comes from Unix-like tools and is not a Windows path.
    let (variable, fallback) = if cfg!(windows) {
        ("COMSPEC", "cmd.exe")
    } else {
        ("SHELL", "/bin/sh")
    };
    let shell = std::env::var(variable).unwrap_or_else(|_| fallback.into());
    let mut builder = CommandBuilder::new(command.first().unwrap_or(&shell));
    builder.args(command.iter().skip(1));
    builder.cwd(std::env::current_dir().map_err(pty_error)?);
    builder.env("TERM", "xterm-256color");
    builder.env_remove("COLUMNS");
    builder.env_remove("LINES");
    let mut child = pty.slave.spawn_command(builder).map_err(pty_error)?;
    drop(pty.slave);

    let mut reader = pty.master.try_clone_reader().map_err(pty_error)?;
    let mut writer = pty.master.take_writer().map_err(pty_error)?;
    // Bounded, so that endless output waits for us instead of filling memory.
    let (sender, output) = mpsc::sync_channel::<Vec<u8>>(16);
    std::thread::spawn(move || {
        let mut buf = [0; 1024];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || sender.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let mut parser =
        vt100::Parser::new_with_callbacks(ROWS, columns, SCROLLBACK, Replies::default());
    let font = Font::new(columns);
    let mut shown = blank_frame(theme);
    // The viewer reports 0 once it is ready, just like after a frame.
    let mut waiting = Some(Instant::now());
    // The rest of a frame that began with a scroll.
    let mut rest: Option<Vec<u8>> = None;
    let mut font_sent = false;
    let mut modifiers = None;
    let mut helping = false;
    let mut help_shown = false;
    let mut changed = true;
    // Since when there is output that is not on its way to the C64.
    let mut gathering: Option<Instant> = None;
    let mut ended = false;
    let mut last_output = Instant::now();
    let mut buf = [0; 64];

    loop {
        let mut closed = false;
        let mut quiet = true;
        for _ in 0..16 {
            match output.try_recv() {
                Ok(bytes) => {
                    parser.process(&bytes);
                    changed = true;
                    quiet = false;
                    last_output = Instant::now();
                    gathering.get_or_insert(last_output);
                }
                Err(e) => {
                    closed = e == TryRecvError::Disconnected;
                    break;
                }
            }
        }

        // Writing fails once the command is gone, which is noticed below.
        let replies = std::mem::take(&mut parser.callbacks_mut().answers);
        if !replies.is_empty() {
            let _ = writer.write_all(&replies);
        }

        let n = block_on(port.read(&mut buf, Some(Duration::from_millis(10))))?;
        for &byte in &buf[..n] {
            match modifiers.take() {
                Some(_) if helping || byte == HELP_KEY => {
                    helping = !helping;
                }
                Some(m) => {
                    let before = parser.screen().scrollback();
                    let used = look_back(parser.screen_mut(), byte);
                    changed |= parser.screen().scrollback() != before;
                    if used {
                        continue;
                    }
                    let application = parser.screen().application_cursor();
                    if let Some(bytes) = key(m, byte, application) {
                        let _ = writer.write_all(&bytes);
                    }
                }
                None if byte == 0 => waiting = None,
                None if byte & 0x80 != 0 => modifiers = Some(byte & 0x7f),
                None => {}
            }
        }

        // Keep reading output while a frame is on its way, but send nothing:
        // the next frame then holds everything that happened meanwhile.
        if let Some(since) = waiting {
            if since.elapsed() > timeout {
                let _ = child.kill();
                return Err(Error::Timeout(
                    "the C64 does not answer; is the viewer still running?".into(),
                ));
            }
            continue;
        }

        if !font_sent {
            font_sent = true;
            let mut records = font.records();
            if resume {
                // The last session may have ended with the help on the screen.
                records.extend(&help(false, columns, theme)[..4]);
            }
            if resume || theme != DARK {
                records.extend([1, BORDER_ADDRESS, 0, theme.border]);
                records.extend(clear(&font, theme));
            }
            records.push(0);
            block_on(port.write_all(&records, Some(timeout)))?;
            waiting = Some(Instant::now());
            continue;
        }

        if let Some(rest) = rest.take() {
            block_on(port.write_all(&rest, Some(timeout)))?;
            waiting = Some(Instant::now());
            continue;
        }

        // It covers the screen, so changes wait until it is gone.
        if helping != help_shown {
            help_shown = helping;
            block_on(port.write_all(&help(helping, columns, theme), Some(timeout)))?;
            waiting = Some(Instant::now());
            continue;
        }

        // Half a picture would only cost time.
        let drawing = parser.callbacks().drawing;
        if drawing.is_some_and(|since| since.elapsed() < DRAWING)
            || !quiet && gathering.is_some_and(|since| since.elapsed() < GATHER)
        {
            continue;
        }

        if changed && !helping {
            changed = false;
            gathering = None;
            let new = render(parser.screen(), theme);
            let (rows, mut frame) = update(&font, &shown, &new);
            if rows.is_some() || !frame.is_empty() {
                frame.push(0);
                if let Some(rows) = rows {
                    let mut record = vec![rows.len() as u8, 0, 0];
                    record.extend_from_slice(&rows);
                    rest = Some(std::mem::replace(&mut frame, record));
                }
                block_on(port.write_all(&frame, Some(timeout)))?;
                shown = new;
                waiting = Some(Instant::now());
            }
        } else if ended {
            return Ok(());
        }

        // A program left running in the background keeps the terminal open,
        // so silence after the exit ends the session too.
        if !ended
            && child.try_wait().map_err(pty_error)?.is_some()
            && (closed || last_output.elapsed() > Duration::from_millis(500))
        {
            helping = false;
            parser.screen_mut().set_scrollback(0);
            parser.process(b"\x1b[0m\x1b[?25l\r\n[session ended]");
            changed = true;
            ended = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(columns: u16, output: &str) -> Frame {
        themed(columns, output, DARK)
    }

    fn themed(columns: u16, output: &str, theme: Theme) -> Frame {
        let mut parser = vt100::Parser::new(ROWS, columns, 0);
        parser.process(b"\x1b[?25l");
        parser.process(output.as_bytes());
        render(parser.screen(), theme)
    }

    /// What `c64/term.s` does with the records.
    fn apply(font: &Font, frame: &mut Frame, mut records: &[u8]) {
        while let [length, lo, hi, rest @ ..] = records {
            let address = u16::from_le_bytes([*lo, *hi]);
            if address & TEXT != 0 {
                let (codes, rest) = rest.split_at(usize::from(*length) * 2);
                let at = usize::from((address & !TEXT) - BITMAP_ADDRESS);
                assert!(at % 8 == 0 && at + codes.len() * 4 <= BITMAP);
                for (cell, pair) in frame[at..].chunks_mut(8).zip(codes.chunks(2)) {
                    let [left, right] = [pair[0], pair[1]].map(|c| font.0[usize::from(c)]);
                    for y in 0..8 {
                        cell[y] = left[y] | right[y];
                    }
                }
                records = rest;
                continue;
            }
            let (data, rest) = rest.split_at(usize::from(*length));
            let at = if address >= BITMAP_ADDRESS {
                let at = usize::from(address - BITMAP_ADDRESS);
                assert!(at + data.len() <= BITMAP);
                at
            } else {
                let at = usize::from(address - COLOURS_ADDRESS);
                assert!(at + data.len() <= COLOURS);
                BITMAP + at
            };
            assert!(!data.is_empty());
            frame[at..at + data.len()].copy_from_slice(data);
            records = rest;
        }
        assert!(records.is_empty());
    }

    #[test]
    fn records_turn_one_frame_into_another() {
        let mut frame = blank_frame(DARK);
        for columns in [80, 40] {
            let font = Font::new(columns);
            let full = "Wide text ⣿ ".repeat(200);
            for text in ["hello", "\x1b[41mred\x1b[25;40Hx", &full, "\x1b[2J"] {
                let new = screen(columns, text);
                let records = diff(&font, &frame, &new);
                apply(&font, &mut frame, &records);
                assert!(frame == new);
            }
            assert!(diff(&font, &frame, &frame).is_empty());
        }
    }

    #[test]
    fn clearing_removes_an_earlier_session() {
        for columns in [40, 80] {
            let font = Font::new(columns);
            let mut frame = screen(columns, "\x1b[31;44mold\x1b[25;1H\x1b[7mtext");
            apply(&font, &mut frame, &clear(&font, CLASSIC));
            assert!(frame == blank_frame(CLASSIC));
        }
    }

    #[test]
    fn a_theme_only_changes_default_colours() {
        let frame = themed(40, "a\x1b[1mb\x1b[0;31mc\x1b[0;34md\x1b[0;42me", CLASSIC);
        assert_eq!(frame[BITMAP..][..6], [0xe6, 0x16, 0x26, 0x06, 0xe5, 0xe6]);
    }

    #[test]
    fn text_goes_as_character_codes() {
        for columns in [80, 40] {
            let new = screen(columns, &"#".repeat(usize::from(columns)));
            let records = diff(&Font::new(columns), &blank_frame(DARK), &new);
            assert_eq!(records.len(), 3 + 2 * 40);
        }
    }

    #[test]
    fn a_full_change_stays_within_the_c64_screen() {
        let new = [0x55; BITMAP + COLOURS];
        let mut frame = blank_frame(DARK);
        let font = Font::new(80);
        let records = diff(&font, &frame, &new);
        apply(&font, &mut frame, &records);
        assert!(frame == new);
    }

    #[test]
    fn scrolling_sends_only_what_is_new() {
        let line = |i: usize| format!("{:06} ", i * i * 7919 % 1_000_000).repeat(10);
        let lines = |from: usize| (from..from + 24).map(line).collect::<Vec<_>>().join("\r\n");
        // The last row is a status line that stays.
        let page = |from| screen(80, &format!("{}\x1b[25;1H\x1b[7mstatus", lines(from)));
        let font = Font::new(80);
        let old = page(10);
        for from in [9, 11, 13] {
            let new = page(from);
            let (rows, rest) = update(&font, &old, &new);
            let rows = rows.expect("a scroll");
            assert_eq!(rows[24], 24);
            assert_eq!(usize::from(rows[12]), 12 + from - 10);
            assert!(cycles(&rest) * 3 < cycles(&diff(&font, &old, &new)));
            let mut frame = scroll(&old, &rows);
            apply(&font, &mut frame, &rest);
            assert!(frame == new);
        }
    }

    #[test]
    fn small_changes_do_not_scroll() {
        let (rows, records) = update(&Font::new(80), &screen(80, "$ l"), &screen(80, "$ ls"));
        assert!(rows.is_none());
        assert!(!records.is_empty());
    }

    #[test]
    fn two_columns_share_a_cell() {
        let frame = screen(80, "AB");
        assert_eq!(frame[1], font::glyph('A')[1] << 4 | font::glyph('B')[1]);
        assert_eq!(frame[BITMAP], 0xf0);
    }

    #[test]
    fn a_visible_character_chooses_the_colours() {
        let frame = screen(80, " \x1b[31mB");
        assert_eq!(frame[BITMAP], 2 << 4);
    }

    #[test]
    fn highlighted_blank_beside_text_stays_visible() {
        // A character followed by an inverse space, as a drawn cursor.
        let frame = screen(80, "A\x1b[7m ");
        assert_eq!(frame[0], 0x0f);
        assert_eq!(frame[BITMAP], 0xf0);
        // Two blanks with different backgrounds.
        let frame = screen(80, "\x1b[41m \x1b[44m ");
        assert_eq!(frame[0], 0x0f);
        assert_eq!(frame[BITMAP], 6 << 4 | 2);
    }

    #[test]
    fn forty_columns_double_the_pixels() {
        assert_eq!(stretch(0b1010), 0b1100_1100);
        let frame = screen(40, "|");
        assert_eq!(frame[1], stretch(0x4));
    }

    #[test]
    fn keys() {
        let k = |m, c| key(m, c, false);
        assert_eq!(k(0, 0x41), Some(b"a".to_vec()));
        assert_eq!(k(SHIFT, 0xc1), Some(b"A".to_vec()));
        assert_eq!(k(0, 0x03), Some(b"\x1b".to_vec()));
        assert_eq!(k(CONTROL, 0x03), Some(vec![3]));
        assert_eq!(k(0, 0x11), Some(b"\x1b[B".to_vec()));
        assert_eq!(k(CONTROL, 0x11), Some(vec![0x11]));
        assert_eq!(k(CONTROL, 0x14), Some(vec![0x14]));
        assert_eq!(k(0, 0x14), Some(vec![0x7f]));
        assert_eq!(k(COMMODORE, 0x5b), Some(b"{".to_vec()));
        assert_eq!(k(SHIFT, 0x5b), Some(b"[".to_vec()));
        assert_eq!(key(0, 0x91, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(k(0, 0x90), None);
    }

    #[test]
    fn help_fits_and_is_in_the_viewers() {
        let text = include_str!("../c64/help.txt");
        assert!(text.lines().count() <= usize::from(ROWS));
        for line in text.lines() {
            assert!(line.len() <= 40 && line.bytes().all(|c| (b' '..=b'~').contains(&c)));
        }
        for viewer in [VIEWER, crate::vice::TERM] {
            assert!(viewer
                .windows(text.len())
                .any(|part| part == text.as_bytes()));
        }
    }

    #[test]
    fn looking_back_shows_older_lines() {
        let mut parser = vt100::Parser::new(ROWS, 80, SCROLLBACK);
        let lines: Vec<_> = (0..60).map(|i| format!("line {i}")).collect();
        parser.process(lines.join("\r\n").as_bytes());
        let top = |parser: &vt100::Parser| parser.screen().rows(0, 80).next().unwrap();
        let live = render(parser.screen(), DARK);

        assert!(look_back(parser.screen_mut(), 0x8b));
        assert_eq!(top(&parser), "line 11");
        // New output does not move the page, and the first line is the end.
        parser.process(b"\r\nmore");
        assert_eq!(top(&parser), "line 11");
        look_back(parser.screen_mut(), 0x8b);
        look_back(parser.screen_mut(), 0x8b);
        assert_eq!(top(&parser), "line 0");
        look_back(parser.screen_mut(), 0x8c);
        assert_eq!(top(&parser), "line 24");

        assert!(!look_back(parser.screen_mut(), b'A'));
        assert_eq!(top(&parser), "line 36");
        assert!(render(parser.screen(), DARK) != live);
    }

    #[test]
    fn looking_back_moves_the_cursor_with_its_line() {
        let cursor_cells = |back: usize| {
            let mut parser = vt100::Parser::new(ROWS, 40, SCROLLBACK);
            parser.process("\r\n".repeat(60).as_bytes());
            parser.process(b"\x1b[11;1H");
            parser.screen_mut().set_scrollback(back);
            let frame = render(parser.screen(), DARK);
            (0..25)
                .filter(|row| frame[row * 320] == 0xff)
                .collect::<Vec<_>>()
        };
        assert_eq!(cursor_cells(0), [10]);
        assert_eq!(cursor_cells(5), [15]);
        assert!(cursor_cells(20).is_empty());
    }

    #[test]
    fn knows_when_a_program_draws() {
        let mut parser = vt100::Parser::new_with_callbacks(ROWS, 80, 0, Replies::default());
        parser.process(b"\x1b[?2026$p\x1b[?25;2026h\x1b[?2026$p");
        assert_eq!(parser.callbacks().answers, b"\x1b[?2026;2$y\x1b[?2026;1$y");
        assert!(parser.callbacks().drawing.is_some());
        parser.process(b"x\x1b[?25h\x1b[?2026l");
        assert!(parser.callbacks().drawing.is_none());
    }

    #[test]
    fn answers_a_cursor_position_query() {
        let mut parser = vt100::Parser::new_with_callbacks(ROWS, 80, 0, Replies::default());
        parser.process(b"ab\x1b[6n");
        assert_eq!(parser.callbacks().answers, b"\x1b[1;3R");
    }
}
