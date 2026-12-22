//! Browser bindings. JavaScript owns the Web Serial port and hands it in as an
//! object with `read` and `write` methods; everything else is `kff_core`.

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use kff_core::helper::{self, ReadFormat, WriteOptions};
use kff_core::{formats, launcher, petscii, Error, Event, Port, Result};
use std::time::Duration;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    pub type JsPort;

    /// Resolves with at most `max` bytes, or none after `timeout_ms`
    /// (negative: never time out).
    #[wasm_bindgen(method, catch)]
    async fn read(
        this: &JsPort,
        max: u32,
        timeout_ms: f64,
    ) -> std::result::Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    async fn write(
        this: &JsPort,
        data: Uint8Array,
        timeout_ms: f64,
    ) -> std::result::Result<JsValue, JsValue>;
}

fn millis(timeout: Option<Duration>) -> f64 {
    timeout.map_or(-1.0, |t| t.as_millis() as f64)
}

fn js_error(e: JsValue) -> Error {
    let message = Reflect::get(&e, &"message".into())
        .ok()
        .and_then(|m| m.as_string())
        .unwrap_or_else(|| format!("{e:?}"));
    Error::Io(message)
}

struct WebPort(JsPort);

impl Port for WebPort {
    async fn read(&mut self, buf: &mut [u8], timeout: Option<Duration>) -> Result<usize> {
        let data = self
            .0
            .read(buf.len() as u32, millis(timeout))
            .await
            .map_err(js_error)?;
        let data = Uint8Array::from(data);
        let n = (data.length() as usize).min(buf.len());
        data.subarray(0, n as u32).copy_to(&mut buf[..n]);
        Ok(n)
    }

    async fn write_all(&mut self, data: &[u8], timeout: Option<Duration>) -> Result<()> {
        self.0
            .write(Uint8Array::from(data), millis(timeout))
            .await
            .map_err(js_error)?;
        Ok(())
    }
}

/// Forwards progress to `callback(kind, text, done, total)`.
fn reporter(callback: Function) -> impl FnMut(Event<'_>) {
    move |event| {
        let (kind, text, done, total) = match event {
            Event::Progress { done, total } => ("progress", "", done, total),
            Event::File(name) => ("file", name, 0, 0),
            Event::Waiting(what) => ("waiting", what, 0, 0),
        };
        let args = Array::of4(
            &kind.into(),
            &text.into(),
            &(done as u32).into(),
            &(total as u32).into(),
        );
        // A broken progress display must not abort a transfer.
        let _ = callback.apply(&JsValue::NULL, &args);
    }
}

fn object(fields: &[(&str, JsValue)]) -> JsValue {
    let object = Object::new();
    for (key, value) in fields {
        let _ = Reflect::set(&object, &(*key).into(), value);
    }
    object.into()
}

fn fail(e: Error) -> JsError {
    JsError::new(&e.to_string())
}

const TIMEOUT: Duration = Duration::from_secs(10);
const DISK_TIMEOUT: Duration = Duration::from_secs(30);

type JsResult<T> = std::result::Result<T, JsError>;

#[wasm_bindgen(js_name = listFiles)]
pub fn list_files(file_name: &str, data: &[u8]) -> JsResult<Array> {
    Ok(formats::list(file_name, data)
        .map_err(fail)?
        .iter()
        .map(|e| {
            object(&[
                ("name", e.name.as_str().into()),
                ("type", e.kind.into()),
                ("blocks", e.blocks.into()),
                ("runnable", e.runnable.into()),
            ])
        })
        .collect())
}

/// Runs a program through the launcher.
#[wasm_bindgen]
pub async fn run(
    port: JsPort,
    file_name: String,
    data: Vec<u8>,
    entry: Option<String>,
    on_event: Function,
) -> JsResult<()> {
    let program = formats::load_program(&file_name, &data, entry.as_deref()).map_err(fail)?;
    launcher::send_prg(
        &mut WebPort(port),
        &program,
        TIMEOUT,
        &mut reporter(on_event),
    )
    .await
    .map_err(fail)
}

/// Runs a program through the helper.
#[wasm_bindgen]
pub async fn execute(
    port: JsPort,
    file_name: String,
    data: Vec<u8>,
    on_event: Function,
) -> JsResult<()> {
    let program = formats::load_program(&file_name, &data, None).map_err(fail)?;
    helper::execute(
        &mut WebPort(port),
        &program,
        TIMEOUT,
        &mut reporter(on_event),
    )
    .await
    .map_err(fail)
}

#[wasm_bindgen]
pub async fn copy(
    port: JsPort,
    file_name: String,
    data: Vec<u8>,
    on_event: Function,
) -> JsResult<()> {
    let files = helper::files_to_copy(&file_name, &data).map_err(fail)?;
    helper::copy(&mut WebPort(port), &files, TIMEOUT, &mut reporter(on_event))
        .await
        .map_err(fail)
}

/// Calls `on_file(name, bytes)` for every file the C64 sends.
#[wasm_bindgen]
pub async fn xfer(port: JsPort, p00: bool, on_file: Function, on_event: Function) -> JsResult<()> {
    helper::xfer(
        &mut WebPort(port),
        TIMEOUT,
        &mut reporter(on_event),
        |file| {
            let extension = if p00 { "p00" } else { "prg" };
            let name = format!("{}.{extension}", petscii::safe_file_name(&file.name));
            let mut data = Vec::new();
            if p00 {
                data.extend_from_slice(&formats::p00_header(&file.name));
            }
            data.extend_from_slice(&file.data);
            on_file
                .call2(&JsValue::NULL, &name.into(), &Uint8Array::from(&data[..]))
                .map_err(js_error)?;
            Ok(())
        },
    )
    .await
    .map_err(fail)
}

#[wasm_bindgen(js_name = writeDisk)]
pub async fn write_disk(
    port: JsPort,
    data: Vec<u8>,
    kernal: bool,
    verify: bool,
    on_event: Function,
) -> JsResult<()> {
    let options = WriteOptions {
        kernal,
        verify,
        ..Default::default()
    };
    helper::write_disk(
        &mut WebPort(port),
        &data,
        options,
        DISK_TIMEOUT,
        &mut reporter(on_event),
    )
    .await
    .map_err(fail)
}

/// `format` is "d64", "d64-40" or "d81".
#[wasm_bindgen(js_name = readDisk)]
pub async fn read_disk(
    port: JsPort,
    format: String,
    kernal: bool,
    on_event: Function,
) -> JsResult<Vec<u8>> {
    let format = match format.as_str() {
        "d64" => ReadFormat::D64 { forty: false },
        "d64-40" => ReadFormat::D64 { forty: true },
        "d81" => ReadFormat::D81,
        other => return Err(JsError::new(&format!("unknown format {other}"))),
    };
    helper::read_disk(
        &mut WebPort(port),
        format,
        kernal,
        DISK_TIMEOUT,
        &mut reporter(on_event),
    )
    .await
    .map_err(fail)
}

#[wasm_bindgen(js_name = formatDisk)]
pub async fn format_disk(port: JsPort, forty: bool) -> JsResult<()> {
    helper::format(&mut WebPort(port), forty, TIMEOUT)
        .await
        .map_err(fail)
}

#[wasm_bindgen(js_name = tapWrite)]
pub async fn tap_write(port: JsPort, data: Vec<u8>, on_event: Function) -> JsResult<()> {
    helper::tap_write(&mut WebPort(port), &data, TIMEOUT, &mut reporter(on_event))
        .await
        .map_err(fail)
}

#[wasm_bindgen(js_name = tapRead)]
pub async fn tap_read(port: JsPort, on_event: Function) -> JsResult<Vec<u8>> {
    helper::tap_read(&mut WebPort(port), TIMEOUT, &mut reporter(on_event))
        .await
        .map_err(fail)
}

#[wasm_bindgen(js_name = testLink)]
pub async fn test_link(port: JsPort, on_event: Function) -> JsResult<()> {
    helper::test(&mut WebPort(port), TIMEOUT, &mut reporter(on_event))
        .await
        .map_err(fail)
}

#[wasm_bindgen(js_name = petsciiToText)]
pub fn petscii_to_text(data: &[u8]) -> String {
    petscii::to_text(data)
}

#[wasm_bindgen(js_name = textToPetscii)]
pub fn text_to_petscii(text: &str) -> Vec<u8> {
    text.bytes().map(petscii::from_ascii).collect()
}
