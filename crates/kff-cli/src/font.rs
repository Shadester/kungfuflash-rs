//! A 4x8 font for the C64 screen. Each row is a nibble, bit 3 leftmost.
//! Letters are three pixels wide, which leaves a blank column between them.

pub type Glyph = [u8; 8];

/// One `u32` per character, eight nibbles from the top row down.
const ASCII: [u32; 95] = [
    0x00000000, 0x04440400, 0x0AA00000, 0x0AEAEA00, 0x046C6C40, 0x0A248A00, 0x04A4A600, 0x04400000,
    0x02444200, 0x08444800, 0x00A4A000, 0x0004E400, 0x00000480, 0x000E0000, 0x00000400, 0x02248800,
    // 0-9 : ; < = > ?
    0x0EAAAE00, 0x04C44E00, 0x0E2E8E00, 0x0E262E00, 0x0AAE2200, 0x0E8E2E00, 0x0E8EAE00, 0x0E224400,
    0x0EAEAE00, 0x0EAE2E00, 0x00404000, 0x00404800, 0x02484200, 0x00E0E000, 0x08424800, 0x0C240400,
    // @ A-O
    0x04AE8600, 0x04AEAA00, 0x0CACAC00, 0x06888600, 0x0CAAAC00, 0x0E8C8E00, 0x0E8C8800, 0x068AA600,
    0x0AAEAA00, 0x0E444E00, 0x0222A400, 0x0AACAA00, 0x08888E00, 0x0AEEAA00, 0x0CAAAA00, 0x04AAA400,
    // P-Z [ \ ] ^ _
    0x0CAC8800, 0x04AAE600, 0x0CACAA00, 0x06842C00, 0x0E444400, 0x0AAAAE00, 0x0AAAA400, 0x0AAEEA00,
    0x0AA4AA00, 0x0AA44400, 0x0E248E00, 0x06444600, 0x08842200, 0x0C444C00, 0x04A00000, 0x000000E0,
    // ` a-o
    0x08400000, 0x00C6AE00, 0x08CAAC00, 0x00688600, 0x026AA600, 0x004AC600, 0x024E4400, 0x006AA62C,
    0x08CAAA00, 0x040C4E00, 0x020222A4, 0x08ACCA00, 0x0C444E00, 0x00AEEA00, 0x00CAAA00, 0x004AA400,
    // p-z { | } ~
    0x00CAAC88, 0x006AA622, 0x00AC8800, 0x006C2C00, 0x04E44200, 0x00AAA600, 0x00AAA400, 0x00AAEE00,
    0x00A44A00, 0x00AAA62C, 0x00E6CE00, 0x06484600, 0x04444440, 0x0C424C00, 0x0006C000,
];

const EXTRA: &[(&str, u32)] = &[
    ("å", 0x40C6AE00),
    ("ä", 0xA0C6AE00),
    ("ö", 0xA04AA400),
    ("Å", 0x404AEA00),
    ("Ä", 0xA4AEAA00),
    ("Ö", 0xA4AAA400),
    ("é", 0x204AC600),
    ("ü", 0xA0AAA600),
    ("●⏺•⬤", 0x000EEE00),
    ("○◯◦", 0x000EAE00),
    ("◐◑◒◓", 0x000ECE00),
    ("·∙", 0x00004000),
    ("…", 0x00000A00),
    ("⎿└", 0x44447000),
    ("❯›▶⏵", 0x08CEC800),
    ("❮‹◀", 0x026E6200),
    ("✢✣✤✥✦✧✱✲✳✴✵✶✷✸✹✺✻✼✽✾✿❇❈❉❊❋*", 0x00A4E4A0),
    ("✓✔", 0x0022A400),
    ("✗✘✕✖×", 0x00AA4AA0),
    ("→➜", 0x004E4000),
    ("←", 0x004E4000),
    ("↑⬆", 0x04E44400),
    ("↓⬇", 0x0444E400),
    ("■◼▪⏹", 0x00EEEE00),
    ("□◻☐", 0x00EAAE00),
    ("☒☑", 0x00EEAE00),
    ("⏸", 0x00AAAA00),
    ("—―", 0x000F0000),
    ("–−", 0x000E0000),
    ("‘’", 0x04400000),
    ("“”", 0x0AA00000),
    ("⚠", 0x044EEF00),
    ("↯⚡", 0x0248E240),
    ("※", 0x00A4A000),
    ("⧉", 0x06EAC000),
    ("°", 0x04A40000),
    ("±", 0x044E40E0),
    ("≤", 0x024840E0),
    ("≥", 0x084280E0),
    ("€", 0x06CAC600),
    ("£", 0x064E4E00),
];

/// Box drawing as arms from the centre: 1 up, 2 down, 4 left, 8 right.
/// Heavy, double and dashed lines are drawn as light ones.
const BOXES: &[(&str, u8)] = &[
    ("─━═┄┅┈┉╌╍╴╶╸╺╼╾", 4 | 8),
    ("│┃║┆┇┊┋╎╏╵╷╹╻╽╿", 1 | 2),
    ("┌┍┎┏╒╓╔", 2 | 8),
    ("┐┑┒┓╕╖╗", 2 | 4),
    ("└┕┖┗╘╙╚", 1 | 8),
    ("┘┙┚┛╛╜╝", 1 | 4),
    ("├┝┞┟┠┡┢┣╞╟╠", 1 | 2 | 8),
    ("┤┥┦┧┨┩┪┫╡╢╣", 1 | 2 | 4),
    ("┬┭┮┯┰┱┲┳╤╥╦", 2 | 4 | 8),
    ("┴┵┶┷┸┹┺┻╧╨╩", 1 | 4 | 8),
    ("┼┽┾┿╀╁╂╃╄╅╆╇╈╉╊╋╪╫╬", 1 | 2 | 4 | 8),
];

/// The characters after ASCII that the C64 can draw by code. Any others are sent
/// as pixels, so these are only the common ones.
const COMMON: &str = "─│┌┐└┘├┤┬┴┼╭╮╰╯█▀▄▌▐░▒▓●·…⎿❯✓→↑↓■";

/// Up to 128 characters with codes.
pub fn coded() -> impl Iterator<Item = char> {
    (' '..='~').chain(COMMON.chars())
}

fn unpack(bits: u32) -> Glyph {
    std::array::from_fn(|row| (bits >> (28 - 4 * row) & 0xf) as u8)
}

fn arms(a: u8) -> Glyph {
    let across = if a & 4 != 0 { 0xc } else { 0 } | if a & 8 != 0 { 0x7 } else { 0 };
    std::array::from_fn(|row| {
        let vertical = (row <= 3 && a & 1 != 0) || (row >= 3 && a & 2 != 0);
        let mut bits = if vertical { 0x4 } else { 0 };
        if row == 3 {
            bits |= across;
        }
        bits
    })
}

/// Rounded corners are the square ones without the corner pixel.
fn rounded(a: u8) -> Glyph {
    let mut glyph = arms(a);
    glyph[3] &= !0x4;
    glyph
}

fn blocks(c: char) -> Option<Glyph> {
    let fill = |rows: std::ops::Range<usize>, bits: u8| -> Glyph {
        std::array::from_fn(|row| if rows.contains(&row) { bits } else { 0 })
    };
    // Quadrants: 1 upper left, 2 upper right, 4 lower left, 8 lower right.
    let quadrants = |q: u8| -> Glyph {
        std::array::from_fn(|row| {
            let q = if row < 4 { q } else { q >> 2 };
            (if q & 1 != 0 { 0xc } else { 0 }) | (if q & 2 != 0 { 0x3 } else { 0 })
        })
    };
    Some(match c {
        '▀' => fill(0..4, 0xf),
        '▔' => fill(0..1, 0xf),
        // Lower eighths, ▁ to █.
        '▁'..='█' => fill(8 - (c as usize - 0x2580)..8, 0xf),
        '▉' | '▊' => fill(0..8, 0xe),
        '▋' | '▌' => fill(0..8, 0xc),
        '▍' | '▎' | '▏' => fill(0..8, 0x8),
        '▐' => fill(0..8, 0x3),
        '▕' => fill(0..8, 0x1),
        '░' => std::array::from_fn(|row| [0x8, 0x2][row % 2]),
        '▒' => std::array::from_fn(|row| [0xa, 0x5][row % 2]),
        '▓' => std::array::from_fn(|row| [0x7, 0xd][row % 2]),
        '▖' => quadrants(4),
        '▗' => quadrants(8),
        '▘' => quadrants(1),
        '▙' => quadrants(1 | 4 | 8),
        '▚' => quadrants(1 | 8),
        '▛' => quadrants(1 | 2 | 4),
        '▜' => quadrants(1 | 2 | 8),
        '▝' => quadrants(2),
        '▞' => quadrants(2 | 4),
        '▟' => quadrants(2 | 4 | 8),
        _ => return None,
    })
}

/// Braille dots, used by many progress spinners.
fn braille(dots: u8) -> Glyph {
    // Bit order in Unicode: three dots down each column, then the bottom row.
    const DOTS: [(usize, u8); 8] = [
        (0, 0x8),
        (2, 0x8),
        (4, 0x8),
        (0, 0x2),
        (2, 0x2),
        (4, 0x2),
        (6, 0x8),
        (6, 0x2),
    ];
    let mut glyph = [0; 8];
    for (bit, (row, pixel)) in DOTS.into_iter().enumerate() {
        if dots & (1 << bit) != 0 {
            glyph[row] |= pixel;
        }
    }
    glyph
}

/// The glyph for a character. Unknown ones show as a small box.
pub fn glyph(c: char) -> Glyph {
    match c {
        ' '..='~' => unpack(ASCII[c as usize - 0x20]),
        '\u{a0}' => [0; 8],
        '╭' => rounded(2 | 8),
        '╮' => rounded(2 | 4),
        '╰' => rounded(1 | 8),
        '╯' => rounded(1 | 4),
        '\u{2800}'..='\u{28ff}' => braille(c as u32 as u8),
        _ => {
            if let Some((_, bits)) = EXTRA.iter().find(|(chars, _)| chars.contains(c)) {
                unpack(*bits)
            } else if let Some((_, a)) = BOXES.iter().find(|(chars, _)| chars.contains(c)) {
                arms(*a)
            } else {
                blocks(c).unwrap_or(unpack(0x0EAAAAE0))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_ascii_is_distinct() {
        let all: std::collections::HashSet<Glyph> = (' '..='~').map(glyph).collect();
        assert_eq!(all.len(), 95);
    }

    #[test]
    fn codes_fit() {
        assert!(coded().count() <= 128);
    }

    #[test]
    fn drawn_shapes() {
        assert_eq!(glyph('─'), [0, 0, 0, 0xf, 0, 0, 0, 0]);
        assert_eq!(glyph('┌'), [0, 0, 0, 0x7, 4, 4, 4, 4]);
        assert_eq!(glyph('▄'), [0, 0, 0, 0, 0xf, 0xf, 0xf, 0xf]);
        assert_eq!(glyph('█'), [0xf; 8]);
        assert_eq!(glyph('▐')[0], 0x3);
    }
}
