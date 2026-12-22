//! Protocol of the launcher built into the cartridge (EasyFlash 3 style).

use crate::formats::Program;
use crate::{Error, Event, Port, Report, Result};
use std::time::Duration;

const MAX_WAITS: usize = 100;

const NOT_ANSWERING: &str = "no reply from the launcher. USB is only active while the launcher \
     shows on the C64 (or after `Load`/F7); try `kff reset`";

/// Sends a program to the launcher, which loads and runs it.
pub async fn send_prg<P: Port>(
    port: &mut P,
    program: &Program,
    timeout: Duration,
    report: &mut Report<'_>,
) -> Result<()> {
    let timeout = Some(timeout);
    let mut waits = 0;
    loop {
        port.write_all(b"EFSTART:PRG\0", timeout).await?;
        let mut reply = [0; 5];
        port.read_exact(&mut reply, timeout, "reply")
            .await
            .map_err(|e| match e {
                Error::Timeout(_) => Error::Timeout(NOT_ANSWERING.into()),
                e => e,
            })?;
        match &reply[..4] {
            b"LOAD" => break,
            b"WAIT" if waits < MAX_WAITS => {
                waits += 1;
                report(Event::Waiting("launcher is busy"));
            }
            b"ETYP" => {
                return Err(Error::Protocol(
                    "the launcher rejected the file type".into(),
                ))
            }
            _ => {
                return Err(Error::Protocol(format!(
                    "unexpected launcher reply {:?}",
                    String::from_utf8_lossy(&reply)
                )))
            }
        }
    }

    // The C64 asks for chunks; a request for 0 bytes closes the file.
    let data = &program.data;
    let mut sent = 0;
    loop {
        let mut request = [0; 2];
        port.read_exact(&mut request, timeout, "data request")
            .await?;
        let request = u16::from_le_bytes(request) as usize;
        if request == 0 {
            break;
        }
        let n = request.min(data.len() - sent);
        port.write_all(&(n as u16).to_le_bytes(), timeout).await?;
        port.write_all(&data[sent..sent + n], timeout).await?;
        sent += n;
        report(Event::Progress {
            done: sent,
            total: data.len(),
        });
        if n == 0 {
            break;
        }
    }
    if sent < data.len() {
        return Err(Error::Protocol(format!(
            "the C64 stopped after {sent} of {} bytes",
            data.len()
        )));
    }
    Ok(())
}
