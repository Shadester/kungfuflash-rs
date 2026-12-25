//! 6510 instructions as text, with the undocumented ones, and labels.

use kff_core::{Error, Result};
use std::collections::BTreeMap;

/// Three letters for each opcode.
const NAMES: &str = "\
     BRK ORA JAM SLO NOP ORA ASL SLO PHP ORA ASL ANC NOP ORA ASL SLO \
     BPL ORA JAM SLO NOP ORA ASL SLO CLC ORA NOP SLO NOP ORA ASL SLO \
     JSR AND JAM RLA BIT AND ROL RLA PLP AND ROL ANC BIT AND ROL RLA \
     BMI AND JAM RLA NOP AND ROL RLA SEC AND NOP RLA NOP AND ROL RLA \
     RTI EOR JAM SRE NOP EOR LSR SRE PHA EOR LSR ALR JMP EOR LSR SRE \
     BVC EOR JAM SRE NOP EOR LSR SRE CLI EOR NOP SRE NOP EOR LSR SRE \
     RTS ADC JAM RRA NOP ADC ROR RRA PLA ADC ROR ARR JMP ADC ROR RRA \
     BVS ADC JAM RRA NOP ADC ROR RRA SEI ADC NOP RRA NOP ADC ROR RRA \
     NOP STA NOP SAX STY STA STX SAX DEY NOP TXA XAA STY STA STX SAX \
     BCC STA JAM AHX STY STA STX SAX TYA STA TXS TAS SHY STA SHX AHX \
     LDY LDA LDX LAX LDY LDA LDX LAX TAY LDA TAX LAX LDY LDA LDX LAX \
     BCS LDA JAM LAX LDY LDA LDX LAX CLV LDA TSX LAS LDY LDA LDX LAX \
     CPY CMP NOP DCP CPY CMP DEC DCP INY CMP DEX AXS CPY CMP DEC DCP \
     BNE CMP JAM DCP NOP CMP DEC DCP CLD CMP NOP DCP NOP CMP DEC DCP \
     CPX SBC NOP ISC CPX SBC INC ISC INX SBC NOP SBC CPX SBC INC ISC \
     BEQ SBC JAM ISC NOP SBC INC ISC SED SBC NOP ISC NOP SBC INC ISC";

pub fn length(opcode: u8) -> u16 {
    match opcode {
        0x20 => 3,
        0x00 | 0x40 | 0x60 => 1,
        _ => match opcode & 0x1f {
            0x08 | 0x0a | 0x12 | 0x18 | 0x1a => 1,
            0x02 if opcode < 0x80 => 1,
            0x0c..=0x0f | 0x19 | 0x1b..=0x1f => 3,
            _ => 2,
        },
    }
}

/// The labels of a program, from a file in the format of VICE.
#[derive(Default)]
pub struct Labels {
    addresses: BTreeMap<String, u16>,
    names: BTreeMap<u16, String>,
}

impl Labels {
    /// Lines like `al 00081A .loop` or `al C:081a .loop`.
    pub fn parse(text: &str) -> Result<Self> {
        let mut labels = Labels::default();
        for line in text.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            let ["al" | "add_label", address, name, ..] = words[..] else {
                continue;
            };
            let digits = address.rsplit(':').next().unwrap_or(address);
            // Not the constants of the linker, which are no places in memory.
            let name = name.trim_start_matches('.');
            let Ok(Ok(address)) = u32::from_str_radix(digits, 16).map(u16::try_from) else {
                continue;
            };
            if !name.starts_with("__") {
                labels.addresses.insert(name.into(), address);
                labels.names.entry(address).or_insert(name.into());
            }
        }
        if labels.addresses.is_empty() {
            return Err(Error::Format(
                "no labels in the file. For cl65 use -g -Ln FILE".into(),
            ));
        }
        Ok(labels)
    }

    /// A hexadecimal address, or `.label`, or `.label+N`.
    pub fn address(&self, text: &str) -> Result<u16> {
        let hex = |t: &str| {
            u16::from_str_radix(t.trim_start_matches('$'), 16).map_err(|_| {
                Error::Format(format!(
                    "{text:?} is not a hexadecimal address; a label starts with a dot"
                ))
            })
        };
        let Some(label) = text.strip_prefix('.') else {
            return hex(text);
        };
        let (name, offset) = label.split_once('+').unwrap_or((label, "0"));
        let start = self.addresses.get(name).ok_or_else(|| {
            Error::Format(format!("no label {name:?}; give the file with --labels"))
        })?;
        Ok(start.wrapping_add(hex(offset)?))
    }

    pub fn name(&self, address: u16) -> Option<&str> {
        self.names.get(&address).map(String::as_str)
    }

    /// The instruction at the start of `code`, which has all its bytes.
    pub fn instruction(&self, at: u16, code: &[u8]) -> String {
        let opcode = code[0];
        let name = &NAMES[usize::from(opcode) * 4..][..3];
        let byte = |i: usize| code.get(i).copied().unwrap_or(0);
        let word = u16::from_le_bytes([byte(1), byte(2)]);
        let (operand, target) = match (length(opcode), opcode & 0x1f) {
            (1, 0x0a) if opcode < 0x80 => ("A".into(), None),
            (1, _) => (String::new(), None),
            (3, column) => {
                let index = match column {
                    _ if matches!(opcode, 0x9e | 0x9f | 0xbe | 0xbf) => ",Y",
                    0x19 | 0x1b => ",Y",
                    0x1c..=0x1f => ",X",
                    _ => "",
                };
                let operand = match opcode {
                    0x6c => format!("(${word:04X})"),
                    _ => format!("${word:04X}{index}"),
                };
                (operand, Some(word))
            }
            (_, 0x10) => {
                let to = at
                    .wrapping_add(2)
                    .wrapping_add_signed((byte(1) as i8).into());
                (format!("${to:04X}"), Some(to))
            }
            (_, column) => {
                let b = byte(1);
                let operand = match column {
                    0x00 | 0x02 | 0x09 | 0x0b => return format!("{name} #${b:02X}"),
                    0x01 | 0x03 => format!("(${b:02X},X)"),
                    0x11 | 0x13 => format!("(${b:02X}),Y"),
                    0x14..=0x17 if matches!(opcode, 0x96 | 0x97 | 0xb6 | 0xb7) => {
                        format!("${b:02X},Y")
                    }
                    0x14..=0x17 => format!("${b:02X},X"),
                    _ => format!("${b:02X}"),
                };
                (operand, Some(b.into()))
            }
        };
        let label = target.and_then(|t| self.name(t));
        let label = label.map_or(String::new(), |l| format!(" .{l}"));
        format!("{name} {operand}{label}").trim_end().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions() {
        let labels =
            Labels::parse("al 000820 .loop\nal C:d020 .border\nal 000001 .__SIZE__\n").unwrap();
        for (code, text) in [
            (&[0xa9, 0x05][..], "LDA #$05"),
            (&[0xa2, 0x05], "LDX #$05"),
            (&[0x0a], "ASL A"),
            (&[0x60], "RTS"),
            (&[0xaa], "TAX"),
            (&[0xd0, 0xfe], "BNE $0810"),
            (&[0xd0, 0x0e], "BNE $0820 .loop"),
            (&[0x20, 0x20, 0x08], "JSR $0820 .loop"),
            (&[0x8d, 0x20, 0xd0], "STA $D020 .border"),
            (&[0x9d, 0x00, 0x04], "STA $0400,X"),
            (&[0xbe, 0x00, 0x04], "LDX $0400,Y"),
            (&[0x99, 0x00, 0x04], "STA $0400,Y"),
            (&[0xb1, 0xfb], "LDA ($FB),Y"),
            (&[0xa1, 0xfb], "LDA ($FB,X)"),
            (&[0xb6, 0xfb], "LDX $FB,Y"),
            (&[0xb5, 0xfb], "LDA $FB,X"),
            (&[0x6c, 0x14, 0x03], "JMP ($0314)"),
            (&[0xa7, 0xfb], "LAX $FB"),
        ] {
            assert_eq!(labels.instruction(0x0810, code), text);
            assert_eq!(usize::from(length(code[0])), code.len(), "{text}");
        }
        assert_eq!(labels.address(".loop+2").unwrap(), 0x0822);
        assert_eq!(labels.address("$c000").unwrap(), 0xc000);
        assert!(labels.address("loop").is_err());
        assert!(labels.address(".none").is_err());
        assert!(Labels::parse("al 000001 .__SIZE__").is_err());
    }
}
