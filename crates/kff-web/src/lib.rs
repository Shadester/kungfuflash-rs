//! Browser bindings. JavaScript owns the Web Serial port and hands it in as an
//! object with `read` and `write` methods; everything else is `kff_core`.

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use kff_core::grid::Grid;
use kff_core::helper::{self, ReadFormat, WriteOptions};
use kff_core::library::Library;
use kff_core::link::{self, Link};
use kff_core::pattern::{Step, SETTINGS};
use kff_core::serve::{self, Folder};
use kff_core::show::{self, Image, Mode};
use kff_core::sid::{self, Tune};
use kff_core::{acid, formats, launcher, petscii, Error, Event, Port, Result};
use std::cell::{Cell, RefCell};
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

#[wasm_bindgen]
extern "C" {
    /// A folder that the user has chosen.
    pub type JsFolder;

    #[wasm_bindgen(method, getter)]
    fn name(this: &JsFolder) -> String;

    /// Resolves with a list of names and sizes, one after the other.
    #[wasm_bindgen(method, catch)]
    async fn list(this: &JsFolder) -> std::result::Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    async fn read(this: &JsFolder, name: &str) -> std::result::Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    async fn write(
        this: &JsFolder,
        name: &str,
        data: Uint8Array,
    ) -> std::result::Result<JsValue, JsValue>;
}

impl Folder for JsFolder {
    fn title(&self) -> String {
        self.name()
    }

    async fn list(&self) -> Result<Vec<(String, u64)>> {
        let list = Array::from(&JsFolder::list(self).await.map_err(js_error)?).to_vec();
        let file = |f: &[JsValue; 2]| Some((f[0].as_string()?, f[1].as_f64()? as u64));
        Ok(list.as_chunks::<2>().0.iter().filter_map(file).collect())
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>> {
        let data = JsFolder::read(self, name).await.map_err(js_error)?;
        Ok(Uint8Array::from(data).to_vec())
    }

    async fn write(&self, name: &str, data: &[u8]) -> Result<()> {
        let done = JsFolder::write(self, name, Uint8Array::from(data)).await;
        done.map(|_| ()).map_err(js_error)
    }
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

/// Sends one of our own programs, unless it runs already.
async fn start(port: &mut WebPort, file: &[u8], running: bool, on_event: Function) -> Result<()> {
    if running {
        return Ok(());
    }
    let program = formats::load_program("kff.prg", file, None)?;
    launcher::send_prg(port, &program, TIMEOUT, &mut reporter(on_event)).await
}

#[wasm_bindgen]
pub struct Picture(Image);

#[wasm_bindgen]
impl Picture {
    /// `mode` is what PNG and JPEG become: "multicolour", "hires" or "fli".
    #[wasm_bindgen(constructor)]
    pub fn new(data: &[u8], mode: &str) -> JsResult<Picture> {
        let mode = match mode {
            "hires" => Mode::Hires,
            "fli" => Mode::Fli,
            _ => Mode::Multicolour,
        };
        Image::open(data, mode).map(Picture).map_err(fail)
    }

    /// 320x200 pixels as RGBA, if there is a preview.
    pub fn preview(&self) -> Option<Vec<u8>> {
        self.0.preview()
    }

    /// `running` says that the C64 shows a picture already.
    pub async fn show(&self, port: JsPort, running: bool, on_event: Function) -> JsResult<()> {
        let mut port = WebPort(port);
        let work = async {
            start(&mut port, link::PROGRAM, running, on_event).await?;
            let mut link = Link::connect(&mut port, TIMEOUT).await?;
            if running {
                show::blank(&mut link).await?;
            }
            self.0.show(&mut link, true).await
        };
        work.await.map(|_| ()).map_err(fail)
    }
}

/// The SID files to play, in order.
#[wasm_bindgen]
#[derive(Default)]
pub struct Sids {
    tunes: Vec<Tune>,
    /// Kept to find their lengths.
    files: Vec<Vec<u8>>,
}

#[wasm_bindgen]
impl Sids {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Sids {
        Sids::default()
    }

    pub fn add(&mut self, data: Vec<u8>) -> JsResult<()> {
        self.tunes.push(Tune::parse(&data).map_err(fail)?);
        self.files.push(data);
        let count = self.tunes.len();
        if count > 1 {
            for (i, tune) in self.tunes.iter_mut().enumerate() {
                tune.place = Some((i + 1, count));
            }
        }
        Ok(())
    }

    #[wasm_bindgen(getter)]
    pub fn count(&self) -> usize {
        self.tunes.len()
    }

    /// Title, author and release.
    pub fn text(&self, file: usize) -> Vec<String> {
        self.tunes[file].text.to_vec()
    }

    pub fn songs(&self, file: usize) -> u16 {
        self.tunes[file].songs
    }

    /// The song to start with, counted from 1.
    pub fn first(&self, file: usize) -> u16 {
        self.tunes[file].start
    }

    /// Whether another song can follow without a reset.
    pub fn returns(&self, file: usize) -> bool {
        self.tunes[file].returns()
    }

    /// Takes the song lengths from a `Songlengths.md5`. Returns how many of
    /// the files it has.
    pub fn read_lengths(&mut self, database: &[u8]) -> usize {
        let database = String::from_utf8_lossy(database);
        for (tune, file) in self.tunes.iter_mut().zip(&self.files) {
            tune.lengths = sid::lengths(&database, file);
        }
        self.tunes.iter().filter(|t| !t.lengths.is_empty()).count()
    }

    /// The `[file, song]` that a command of `kff sid` goes to, if there is one.
    pub fn choose(&self, file: usize, song: u16, command: &str) -> Option<Vec<u32>> {
        let (file, song) = sid::choose(&self.tunes, (file, song), command).ok()?;
        Some(vec![file as u32, song.into()])
    }

    /// `[seconds, file, song]`: what plays when this song has had its time.
    pub fn after(&self, file: usize, song: u16, each: u32) -> Option<Vec<f64>> {
        let each = Duration::from_secs(each.into());
        let (time, (file, song)) = sid::after(&self.tunes, (file, song), each)?;
        Some(vec![time.as_secs_f64(), file as f64, song.into()])
    }

    /// `running` says that the C64 plays a tune that returns.
    pub async fn play(
        &self,
        port: JsPort,
        file: usize,
        song: u16,
        running: bool,
        on_event: Function,
    ) -> JsResult<()> {
        let tune = &self.tunes[file];
        let mut port = WebPort(port);
        let work = async {
            start(&mut port, sid::PLAYER, running, on_event).await?;
            if running {
                port.write_all(&[0], Some(TIMEOUT)).await?;
            }
            tune.send(&mut port, song.clamp(1, tune.songs), TIMEOUT)
                .await
        };
        work.await.map_err(fail)
    }
}

/// Makes a folder a disk drive of the C64 until `goes_on()` is false.
#[wasm_bindgen(js_name = serve)]
pub async fn serve_folder(
    port: JsPort,
    folder: JsFolder,
    device: u8,
    running: bool,
    goes_on: Function,
    on_event: Function,
) -> JsResult<()> {
    let mut port = WebPort(port);
    let work = async {
        let resident = serve::resident(serve::RESIDENT, device);
        start(&mut port, &resident, running, on_event.clone()).await?;
        let goes_on = || goes_on.call0(&JsValue::NULL).is_ok_and(|v| v.is_truthy());
        let mut report = reporter(on_event);
        let mut say = |text: String| report(Event::File(&text));
        serve::run(&mut port, &folder, goes_on, &mut say).await
    };
    work.await.map_err(fail)
}

/// The bass line. It can change while `live` runs.
#[wasm_bindgen]
pub struct Acid {
    grid: RefCell<Grid>,
    stop: Cell<bool>,
}

#[wasm_bindgen]
impl Acid {
    /// `store` gets the user's patterns as text; `text` is what it got the last
    /// time.
    #[wasm_bindgen(constructor)]
    pub fn new(text: Option<String>, store: Function) -> JsResult<Acid> {
        let store = move |text: &str| {
            let done = store.call1(&JsValue::NULL, &text.into());
            done.map(|_| ()).map_err(js_error)
        };
        let library = Library::new(text.as_deref(), store).map_err(fail)?;
        let mut grid = Grid::new(library, 0);
        grid.play(false);
        Ok(Acid {
            grid: RefCell::new(grid),
            stop: Cell::new(false),
        })
    }

    /// Key, smallest and largest value of each knob.
    pub fn knobs() -> Array {
        let knob = |s: &kff_core::pattern::Setting| {
            Array::of3(&s.key.into(), &s.min.into(), &s.max.into())
        };
        SETTINGS.iter().map(knob).collect()
    }

    /// See `Grid::state`: JSON.
    pub fn state(&self) -> String {
        self.grid.borrow().state().to_string()
    }

    pub fn set(&self, knob: usize, value: u8) {
        self.grid.borrow_mut().set(knob, value);
    }

    #[wasm_bindgen(js_name = setStep)]
    pub fn set_step(&self, at: usize, note: Option<u8>, accent: bool, slide: bool) {
        let step = Step {
            note: note.filter(|&n| n < 128),
            accent,
            slide,
        };
        self.grid.borrow_mut().set_step(at, step);
    }

    pub fn choose(&self, at: usize) {
        self.grid.borrow_mut().choose(at);
    }

    pub fn save(&self, name: &str) -> JsResult<()> {
        self.grid.borrow_mut().store(name).map_err(fail)
    }

    pub fn stop(&self) {
        self.stop.set(true);
    }

    /// Plays until `stop`.
    pub async fn live(&self, port: JsPort, running: bool, on_event: Function) -> JsResult<()> {
        let mut port = WebPort(port);
        self.stop.set(false);
        let work = async {
            start(&mut port, link::PROGRAM, running, on_event).await?;
            self.grid.borrow_mut().play(true);
            acid::live(&mut port, &self.grid, |_| !self.stop.get(), TIMEOUT).await
        };
        let result = work.await;
        self.grid.borrow_mut().play(false);
        result.map_err(fail)
    }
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
