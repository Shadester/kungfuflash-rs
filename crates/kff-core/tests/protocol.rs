use kff_core::helper::{self, CopyFile, ReadFormat, WriteOptions};
use kff_core::{disk, formats, launcher, Error, Event, Port, Result};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// A C64 whose answers are known in advance. Running out of them is a timeout.
#[derive(Default)]
struct Fake {
    replies: VecDeque<u8>,
    sent: Vec<u8>,
}

impl Fake {
    fn new(replies: &[u8]) -> Self {
        Fake {
            replies: replies.iter().copied().collect(),
            sent: Vec::new(),
        }
    }
}

impl Port for Fake {
    async fn read(&mut self, buf: &mut [u8], _: Option<Duration>) -> Result<usize> {
        let n = buf.len().min(self.replies.len());
        for (slot, b) in buf.iter_mut().zip(self.replies.drain(..n)) {
            *slot = b;
        }
        Ok(n)
    }

    async fn write_all(&mut self, data: &[u8], _: Option<Duration>) -> Result<()> {
        self.sent.extend_from_slice(data);
        Ok(())
    }
}

fn run<F: Future>(f: F) -> F::Output {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("fake port never waits"),
    }
}

const T: Duration = Duration::from_secs(1);

fn quiet() -> impl FnMut(Event<'_>) {
    |_| {}
}

fn program() -> formats::Program {
    formats::load_program("hi.prg", &[0x01, 0x08, 0xaa, 0xbb], None).unwrap()
}

#[test]
fn launcher_waits_then_sends_in_requested_chunks() {
    let mut c64 = Fake::new(b"WAIT\0LOAD\0\x03\x00\xff\xff\x00\x00");
    run(launcher::send_prg(&mut c64, &program(), T, &mut quiet())).unwrap();
    let mut expected = b"EFSTART:PRG\0EFSTART:PRG\0".to_vec();
    expected.extend_from_slice(&[3, 0, 0x01, 0x08, 0xaa, 1, 0, 0xbb]);
    assert_eq!(c64.sent, expected);
}

#[test]
fn launcher_failures() {
    let send = |replies: &[u8]| {
        run(launcher::send_prg(
            &mut Fake::new(replies),
            &program(),
            T,
            &mut quiet(),
        ))
    };
    assert!(matches!(send(b""), Err(Error::Timeout(_))));
    assert!(matches!(send(b"ETYP\0"), Err(Error::Protocol(_))));
    assert!(matches!(send(b"junk!"), Err(Error::Protocol(_))));
    // Closes the file before taking all of it.
    assert!(matches!(
        send(b"LOAD\0\x02\x00\x00\x00"),
        Err(Error::Protocol(_))
    ));
}

#[test]
fn helper_needs_the_right_acknowledge() {
    for replies in [&b""[..], &b"\x42"[..]] {
        let mut c64 = Fake::new(replies);
        assert!(run(helper::format(&mut c64, false, T)).is_err());
        assert_eq!(c64.sent, [0xb3, 0x68, 0x92, 0x06]);
    }
}

#[test]
fn execute_in_both_link_widths() {
    let mut c64 = Fake::new(&[0, 0x10]);
    run(helper::execute(&mut c64, &program(), T, &mut quiet())).unwrap();
    let sum = 0xaau8.wrapping_add(0xbb);
    assert_eq!(
        c64.sent,
        [0xb3, 0x68, 0x92, 0, 0xff, 0, sum, 4, 0, 0x01, 0x08, 0xaa, 0xbb]
    );

    let mut c64 = Fake::new(&[0, 0x00]);
    run(helper::execute(&mut c64, &program(), T, &mut quiet())).unwrap();
    assert_eq!(c64.sent.len(), 4 + 2 + 2 + 4 + 8);
}

#[test]
fn copy_reports_a_c64_error() {
    let file = || CopyFile {
        name: [b'A'; 16],
        file_type: 2,
        data: vec![1, 2, 3],
    };
    let mut c64 = Fake::new(&[0, 0xff]);
    run(helper::copy(&mut c64, &[file()], T, &mut quiet())).unwrap();
    assert_eq!(c64.sent[4], 2);
    assert_eq!(&c64.sent[21..], [3, 0, 0, 6, 1, 2, 3, 0]);

    let mut c64 = Fake::new(&[0, 0x00]);
    assert!(run(helper::copy(&mut c64, &[file()], T, &mut quiet())).is_err());
}

#[test]
fn xfer_reads_until_stop() {
    let mut c64 = Fake::new(&[0, 0, 2, b'H', b'I', 7, 0, 8, 0x40, 0xff]);
    let mut got = Vec::new();
    run(helper::xfer(&mut c64, T, &mut quiet(), |f| {
        got.push((f.name, f.data));
        Ok(())
    }))
    .unwrap();
    assert_eq!(got, [(b"HI".to_vec(), vec![7, 8])]);
}

/// A 35 track image with one two-sector PRG, "HELLO".
fn image() -> Vec<u8> {
    let mut d = vec![0; 174_848];
    let at = |t, s| disk::offset(disk::Kind::D64, 35, t, s).unwrap();
    d[at(18, 0) + 0x90..at(18, 0) + 0xa0]
        .copy_from_slice(b"DISK\xa0\xa0\xa0\xa0\xa0\xa0\xa0\xa0\xa0\xa0\xa0\xa0");
    let dir = at(18, 1);
    d[dir + 1] = 0xff;
    d[dir + 2] = 0x82;
    d[dir + 3] = 1;
    d[dir + 4] = 0;
    d[dir + 5..dir + 21].fill(0xa0);
    d[dir + 5..dir + 10].copy_from_slice(b"HELLO");
    d[dir + 30] = 2;
    let first = at(1, 0);
    d[first] = 1;
    d[first + 1] = 1;
    d[first + 2] = 0x01;
    d[first + 3] = 0x08;
    let second = at(1, 1);
    d[second + 1] = 3; // bytes 2 and 3 are used
    d[second + 2] = 0x11;
    d[second + 3] = 0x22;
    d
}

#[test]
fn disk_images() {
    let data = image();
    let list = formats::list("x.d64", &data).unwrap();
    assert_eq!(
        (list[0].name.as_str(), list[0].kind, list[0].blocks),
        ("HELLO", "PRG", 2)
    );
    let p = formats::load_program("x.d64", &data, Some("hello")).unwrap();
    assert_eq!(p.data.len(), 256);
    assert_eq!(&p.data[..2], [0x01, 0x08]);
    assert_eq!(&p.data[254..], [0x11, 0x22]);
    assert!(formats::load_program("x.d64", &data, Some("nope")).is_err());
}

#[test]
fn broken_images_are_errors_not_hangs() {
    let at = |t, s| disk::offset(disk::Kind::D64, 35, t, s).unwrap();
    let mut file_loop = image();
    file_loop[at(1, 1)] = 1;
    file_loop[at(1, 1) + 1] = 0;
    assert!(formats::load_program("x.d64", &file_loop, None).is_err());

    let mut dir_loop = image();
    dir_loop[at(18, 1)] = 18;
    assert!(formats::list("x.d64", &dir_loop).is_err());

    let mut bad_track = image();
    bad_track[at(18, 1) + 3] = 99;
    assert!(formats::load_program("x.d64", &bad_track, None).is_err());

    assert!(formats::list("x.d64", &[0; 100]).is_err());
    assert!(formats::list("x.t64", &[0; 10]).is_err());
}

#[test]
fn p00_t64_and_crt() {
    let mut p00 = formats::p00_header(b"NAME").to_vec();
    p00.extend_from_slice(&[0x01, 0x08, 9]);
    let p = formats::load_program("x.p00", &p00, None).unwrap();
    assert_eq!(&p.name[..5], b"NAME\xa0");
    assert_eq!(p.data, [0x01, 0x08, 9]);

    let mut t64 = b"C64 tape image file".to_vec();
    t64.resize(0x60, 0);
    t64[0x22] = 1;
    t64[0x24] = 1;
    t64[0x40] = 1;
    t64[0x42..0x44].copy_from_slice(&0x0801u16.to_le_bytes());
    t64[0x44..0x46].copy_from_slice(&0xc3c6u16.to_le_bytes()); // common bad end
    t64[0x48] = 0x60;
    t64[0x50..0x60].copy_from_slice(b"TAPE            ");
    t64.extend_from_slice(&[5, 6]);
    let p = formats::load_program("x.t64", &t64, Some("tape")).unwrap();
    assert_eq!(p.data, [0x01, 0x08, 5, 6]);

    assert!(formats::load_program("x.crt", &p00, None).is_err());
}

#[test]
fn tap_conversion() {
    let tap = formats::build_tap(&[10, 0, 0, 200, 100]);
    assert_eq!(&tap[..16], b"C64-TAPE-RAW\x01\0\0\0");
    let pause = (3 * 2900u32).to_le_bytes(); // 200 overflows and counts as pause
    assert_eq!(&tap[20..], [13, 0, pause[0], pause[1], pause[2], 135]);
    assert_eq!(tap[16] as usize, tap.len() - 20);
}

#[test]
fn tap_read_strips_the_end_marker() {
    let mut replies = vec![0];
    replies.extend_from_slice(&[10, 20, 30, 0, 1, 2, 3, 4]);
    let tap = run(helper::tap_read(&mut Fake::new(&replies), T, &mut quiet())).unwrap();
    assert_eq!(&tap[20..], [13, 27, 40]);
}

#[test]
fn disk_write_then_read_covers_every_sector() {
    let data = image();
    for kernal in [false, true] {
        let mut replies = vec![0];
        replies.extend(std::iter::repeat_n(0xff, 683));
        let options = WriteOptions {
            kernal,
            ..Default::default()
        };
        let mut c64 = Fake::new(&replies);
        run(helper::write_disk(
            &mut c64,
            &data,
            options,
            T,
            &mut quiet(),
        ))
        .unwrap();
        // FF + data + label (and checksum) + indicator, per sector.
        let per_sector = if kernal {
            1 + 5 + 1 + 256 + 3
        } else {
            1 + 256 + 2 + 3
        };
        assert_eq!(c64.sent.len(), 6 + 683 * per_sector + 1);
    }

    let mut replies = vec![0];
    for _ in 0..683 {
        replies.extend([7; 256]);
        replies.push(0xff);
    }
    let out = run(helper::read_disk(
        &mut Fake::new(&replies),
        ReadFormat::D64 { forty: false },
        false,
        T,
        &mut quiet(),
    ))
    .unwrap();
    assert_eq!(out, vec![7; 174_848]);
}
