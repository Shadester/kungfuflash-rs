//! The blocking serial port behind `kff_core::Port`.

use kff_core::{Error, Port, Result};
use serialport::{ClearBuffer, SerialPort, SerialPortType};
use std::future::Future;
use std::io::{ErrorKind, Read, Write};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread::sleep;
use std::time::{Duration, Instant};

const USB_VID: u16 = 0x0483;
const USB_PID: u16 = 0x5740;
/// Setting this line rate makes the cartridge restart into its menu.
const RESET_BAUD: u32 = 1200;

/// Runs a future that only does blocking I/O, so it is ready at once.
pub fn block_on<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("serial futures never wait"),
    }
}

pub struct Cartridge {
    pub path: String,
    pub product: String,
    pub serial_number: String,
}

/// Connected cartridges. The USB IDs are shared by many STM32 devices, so the
/// product name has to match too. Windows only reports the name of its serial
/// driver, so there the IDs have to do.
pub fn detect() -> Result<Vec<Cartridge>> {
    let ports = serialport::available_ports().map_err(io_error)?;
    Ok(ports
        .into_iter()
        // macOS lists each device twice; only the call-out device is usable.
        .filter(|p| !p.port_name.starts_with("/dev/tty."))
        .filter_map(|p| {
            let SerialPortType::UsbPort(usb) = p.port_type else {
                return None;
            };
            let product = usb.product.unwrap_or_default();
            let named = cfg!(windows)
                || product.replace('_', " ").starts_with("Kung Fu Flash")
                || usb.manufacturer.as_deref() == Some("KTH");
            (usb.vid == USB_VID && usb.pid == USB_PID && named).then(|| Cartridge {
                path: p.port_name,
                product,
                serial_number: usb.serial_number.unwrap_or_default(),
            })
        })
        .collect())
}

pub fn find(path: Option<&str>) -> Result<String> {
    if let Some(path) = path {
        return Ok(path.to_string());
    }
    let mut found = detect()?;
    match found.len() {
        1 => Ok(found.remove(0).path),
        0 => Err(Error::Io(
            "no Kung Fu Flash found. Connect the USB cable and power on the C64, \
             or give --port"
                .into(),
        )),
        _ => Err(Error::Io(
            "several cartridges found; choose one with --port (see `kff ports`)".into(),
        )),
    }
}

fn io_error(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

pub struct Serial(Box<dyn SerialPort>);

impl Serial {
    pub fn open(path: &str, baud: u32) -> Result<Self> {
        let port = serialport::new(path, baud)
            .open()
            .map_err(|e| Error::Io(format!("cannot open {path}: {e}")))?;
        port.clear(ClearBuffer::All).map_err(io_error)?;
        Ok(Serial(port))
    }

    /// Opens a port that has just come back; it can be refused at first, for
    /// example until udev has set its permissions.
    pub fn open_retry(path: &str, baud: u32) -> Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match Self::open(path, baud) {
                Err(_) if Instant::now() < deadline => sleep(Duration::from_millis(100)),
                result => return result,
            }
        }
    }

    fn set_timeout(&mut self, timeout: Option<Duration>) -> Result<()> {
        // Waiting forever is done by repeating a one second wait.
        self.0
            .set_timeout(timeout.unwrap_or(Duration::from_secs(1)))
            .map_err(io_error)
    }
}

impl Port for Serial {
    async fn read(&mut self, buf: &mut [u8], timeout: Option<Duration>) -> Result<usize> {
        self.set_timeout(timeout)?;
        loop {
            match self.0.read(buf) {
                Ok(0) if !buf.is_empty() => return Err(Error::Io("port closed".into())),
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::TimedOut => {
                    if timeout.is_some() {
                        return Ok(0);
                    }
                }
                Err(e) => return Err(io_error(e)),
            }
        }
    }

    async fn write_all(&mut self, mut data: &[u8], timeout: Option<Duration>) -> Result<()> {
        self.set_timeout(timeout)?;
        while !data.is_empty() {
            match self.0.write(data) {
                Ok(0) => return Err(Error::Io("port closed".into())),
                Ok(n) => data = &data[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::TimedOut => {
                    if timeout.is_some() {
                        return Err(Error::Timeout("the C64 stopped accepting data".into()));
                    }
                }
                Err(e) => return Err(io_error(e)),
            }
        }
        Ok(())
    }
}

/// A COM port is not a file, so it has to be found in the list of ports.
fn present(path: &str) -> bool {
    std::path::Path::new(path).exists()
        || serialport::available_ports()
            .is_ok_and(|ports| ports.iter().any(|p| p.port_name.eq_ignore_ascii_case(path)))
}

/// Restarts the cartridge into its menu and waits for the port to return.
pub fn reset(path: &str) -> Result<()> {
    let port = serialport::new(path, RESET_BAUD)
        .open()
        .map_err(|e| Error::Io(format!("cannot open {path}: {e}")))?;
    sleep(Duration::from_millis(300));
    drop(port);

    sleep(Duration::from_secs(1));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !present(path) {
        if Instant::now() > deadline {
            return Err(Error::Timeout(format!("{path} did not come back")));
        }
        sleep(Duration::from_millis(200));
    }
    Ok(())
}
