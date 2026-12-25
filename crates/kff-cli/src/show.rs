//! `kff show`: pictures on the C64. The program there is the one of `kff midi`,
//! which stores memory and reports keys.

use kff_core::block_on;
use kff_core::link::Link;
use kff_core::screen::{N, P, SPACE};
pub use kff_core::show::{blank, Image, Mode};
use kff_core::{Port, Result};
use std::time::{Duration, Instant};

/// Shows one picture and returns, or changes between several until the port
/// fails. `running` says that the C64 may show a picture already.
pub fn run<P: Port>(
    port: &mut P,
    pictures: &[(String, Image)],
    each: Option<Duration>,
    running: bool,
    timeout: Duration,
) -> Result<()> {
    let mut link = block_on(Link::connect(port, timeout))?;
    if running {
        block_on(blank(&mut link))?; // it is not known which place it uses
    }
    let count = pictures.len();
    let mut at = 0;
    // The first one leaves the text screen alone.
    let mut second = true;
    loop {
        let (name, picture) = &pictures[at];
        let mut keys = block_on(picture.show(&mut link, second))?;
        eprintln!("{name}");
        if count == 1 {
            return Ok(());
        }
        second = !second;
        let end = each.map(|each| Instant::now() + each);
        let next = loop {
            if let Some(next) = keys.iter().find_map(|&key| match key {
                N | SPACE => Some((at + 1) % count),
                P => Some((at + count - 1) % count),
                _ => None,
            }) {
                break next;
            }
            if end.is_some_and(|end| Instant::now() >= end) {
                break (at + 1) % count;
            }
            keys = block_on(link.keys(Duration::from_millis(50)))?;
        };
        if !matches!(picture, Image::Plain(_)) {
            block_on(link.settle())?; // ends its program
        }
        at = next;
    }
}
