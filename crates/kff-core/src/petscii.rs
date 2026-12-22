//! PETSCII conversion, limited to the default upper-case character set.

/// PETSCII to a displayable character.
pub fn to_char(b: u8) -> char {
    match b {
        0x20..=0x5f => b as char,
        0xa0 => ' ',
        0xc1..=0xda => (b - 0x80) as char,
        _ => '?',
    }
}

/// A file name stored in PETSCII, without its `$A0` or zero padding.
pub fn name_to_string(name: &[u8]) -> String {
    let end = name
        .iter()
        .rposition(|&b| b != 0xa0 && b != 0)
        .map_or(0, |i| i + 1);
    name[..end].iter().map(|&b| to_char(b)).collect()
}

/// ASCII to PETSCII: lower case becomes C64 upper case.
pub fn from_ascii(b: u8) -> u8 {
    match b {
        b'\n' => 0x0d,
        b'a'..=b'z' => b - 0x20,
        _ => b,
    }
}

/// PETSCII output from a C64 program as text, keeping line breaks.
pub fn to_text(data: &[u8]) -> String {
    data.iter()
        .map(|&b| match b {
            0x0d => '\n',
            _ => to_char(b),
        })
        .collect()
}

/// A host file name that is safe to create from a name sent by the C64.
pub fn safe_file_name(name: &[u8]) -> String {
    let cleaned: String = name_to_string(name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " _-+.()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.');
    if cleaned.is_empty() {
        "UNNAMED".into()
    } else {
        cleaned.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_cannot_escape_the_directory() {
        assert_eq!(safe_file_name(b"../../ETC/PASSWD"), "_.._ETC_PASSWD");
        assert_eq!(safe_file_name(b"..\xa0\xa0"), "UNNAMED");
        assert_eq!(safe_file_name(b"GAME V1.0\xa0\xa0"), "GAME V1.0");
    }

    #[test]
    fn ascii_round_trip() {
        assert_eq!(from_ascii(b'a'), b'A');
        assert_eq!(to_text(b"HI\x0d"), "HI\n");
    }
}
