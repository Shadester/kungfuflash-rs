//! NUFLI and NUFLIX pictures: the file has the picture and the program that shows it. That
//! program never ends, so the end becomes a loop that asks `idle` in `midi.s`.

const LOAD: u16 = 0x2000;
const LOOP: u16 = 0x0a00;

/// The parts to store, and then `fli::PROGRAM` starts it. None if the file is
/// something else.
pub fn open(file: &[u8]) -> Option<Vec<(u16, Vec<u8>)>> {
    const JMP: u8 = 0x4c;
    let mut data = file.strip_prefix(&LOAD.to_le_bytes())?.to_vec();
    if data.len() != 0x5a00 {
        return None;
    }
    // NUFLIX starts with the address of its loop. In NUFLI it is one JMP.
    let start = u16::from_le_bytes([data[0], data[1]]);
    let endless = data.windows(3).enumerate().position(|(i, bytes)| {
        let at = LOAD + i as u16;
        let target = u16::from_le_bytes([bytes[1], bytes[2]]);
        bytes[0] == JMP && (target == at || target == start && at.wrapping_sub(start) < 32)
    })?;
    let [low, high] = [data[endless + 1], data[endless + 2]];
    data[endless + 1..endless + 3].copy_from_slice(&LOOP.to_le_bytes());
    // Until `idle` sets the carry
    let mut end = vec![0x20, 0x10, 0x08, 0xb0, 0x03, JMP, low, high];
    end.extend([0x78, 0xa9, 0x00, 0x8d, 0x15, 0xd0, 0x8d, 0x1a, 0xd0]); // no sprites or IRQ
    end.extend([
        0xa9, 0xff, 0x8d, 0x19, 0xd0, 0xa9, 0x0b, 0x8d, 0x11, 0xd0, 0x60,
    ]);
    Some(vec![
        (LOAD, data),
        (LOOP, end),
        (crate::fli::PROGRAM, vec![JMP, 0x00, 0x30]),
    ])
}

#[test]
fn the_endless_loop_ends() {
    let mut file = vec![0; 23042];
    file[1] = 0x20;
    assert!(open(&file).is_none());
    file[0x1102..0x1105].copy_from_slice(&[0x4c, 0x00, 0x31]);
    let parts = open(&file).unwrap();
    assert_eq!(parts[0].1[0x1100..0x1103], [0x4c, 0x00, 0x0a]);
    assert_eq!(parts[1].1[5..8], [0x4c, 0x00, 0x31]);

    file[2..4].copy_from_slice(&[0xf0, 0x30]);
    file[0x1102..0x1105].copy_from_slice(&[0x4c, 0xf0, 0x30]);
    assert_eq!(open(&file).unwrap()[1].1[5..8], [0x4c, 0xf0, 0x30]);
    file[2] = 0;
    assert!(open(&file).is_none());
}
