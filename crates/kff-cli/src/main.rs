//! `kff`: drive a Kung Fu Flash cartridge over USB.
//!
//! Data goes to stdout, progress and messages to stderr, and nothing prompts,
//! so scripts and agents can use every command.

mod debug;
mod disasm;
mod editor;
mod folder;
mod font;
mod inputs;
mod midi;
mod midifile;
mod port;
mod screenshot;
mod show;
mod sound;
mod synth;
mod term;
mod vice;
mod watch;

use clap::{Args, Parser, Subcommand};
use kff_core::helper::{self, ReadFormat, WriteOptions};
use kff_core::library::{Item, Library};
use kff_core::{
    acid, block_on, formats, grid, launcher, library, link, petscii, serve, sid, Error, Event,
    Port, Result,
};
use port::Serial;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use vice::{Vice, C64};
use watch::Watch;

#[derive(Parser)]
#[command(version, about = "Tools for the Kung Fu Flash USB port")]
struct Cli {
    /// Serial port [default: the connected cartridge]
    #[arg(long, global = true)]
    port: Option<String>,

    /// Seconds to wait for each answer from the C64
    #[arg(long, global = true, default_value_t = 10)]
    timeout: u64,

    /// Print results as JSON
    #[arg(long, global = true)]
    json: bool,

    /// Line rate; 0 leaves it unchanged (for pseudo terminals)
    #[arg(long, global = true, hide = true, default_value_t = 115200)]
    baud: u32,

    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct ViceOption {
    /// Use the VICE emulator instead of a cartridge; =PATH if its x64sc is
    /// not found
    #[arg(long = "vice", value_name = "PATH", num_args = 0..=1, require_equals = true,
          default_missing_value = "x64sc")]
    path: Option<PathBuf>,
}

#[derive(Args)]
struct MonitorOptions {
    /// Show received bytes as hex
    #[arg(long, conflicts_with = "petscii")]
    hex: bool,
    /// Convert between PETSCII and text
    #[arg(long)]
    petscii: bool,
    /// Also write the received bytes, unchanged, to this file
    #[arg(long)]
    log: Option<PathBuf>,
    /// Stop after this many seconds [default: run until Ctrl-C]
    #[arg(long)]
    duration: Option<u64>,
}

#[derive(Subcommand)]
enum Command {
    /// List connected cartridges
    Ports,
    /// Load and run a PRG or P00, or a program inside a D64/D71/D81/T64
    Run {
        file: PathBuf,
        /// Program inside an image [default: the first one]
        #[arg(long)]
        entry: Option<String>,
        /// Stay connected and show what the program sends
        #[arg(long)]
        monitor: bool,
        /// Reset the C64 and run the file again each time it changes
        #[arg(long)]
        watch: bool,
        #[command(flatten)]
        options: MonitorOptions,
    },
    /// List and check a disk or tape image (no cartridge needed)
    Dir { image: PathBuf },
    /// Restart the cartridge into its menu
    Reset,
    /// Use the C64 as a terminal for a command [default: your shell]
    Term {
        /// Screen width
        #[arg(long = "cols", default_value = "80", value_parser = ["40", "80"])]
        columns: String,
        /// Light blue on blue, like the C64 after power-on
        #[arg(long)]
        blue: bool,
        /// The viewer is already running on the C64, for example from the SD card
        #[arg(long, conflicts_with = "path")]
        no_load: bool,
        #[command(flatten)]
        vice: ViceOption,
        /// Command and arguments, after --
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Use a folder as a disk drive: LOAD and SAVE on the C64 (PRG and P00)
    Serve {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Device number on the C64
        #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u8).range(8..=30))]
        device: u8,
        /// The C64 side is already running, for example after a disconnect
        #[arg(long, conflicts_with_all = ["device", "path"])]
        no_load: bool,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Debug a program: memory, registers, breakpoints, screenshots.
    /// Commands come from stdin; `h` lists them
    Debug {
        /// Program to load [default: only BASIC]
        file: Option<PathBuf>,
        /// Program inside an image [default: the first one]
        #[arg(long)]
        entry: Option<String>,
        /// The C64 side is already running; keep the program that runs there
        #[arg(long, conflicts_with_all = ["file", "entry", "path"])]
        no_load: bool,
        /// Labels of the program, in the format of VICE (`cl65 -g -Ln FILE`)
        #[arg(long, value_name = "FILE")]
        labels: Option<PathBuf>,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Play SID files on the C64. Enter or n: next song, p: previous, a number:
    /// that song, q: quit, and the music plays on
    Sid {
        /// SID files, or M3U playlists that name them
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Song to start with, with one file [default: the one the file names]
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
        song: Option<u16>,
        /// With several files, go to the next one after this long
        #[arg(long, default_value_t = 180)]
        seconds: u64,
        /// Songlengths.md5 of the High Voltage SID Collection: play each song
        /// as long as it says, then the next one
        #[arg(long)]
        lengths: Option<PathBuf>,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Play the SID from MIDI inputs and the C64 keyboard, with an editor for
    /// the sound on the C64; or play MIDI files
    Midi {
        /// MIDI files to play [default: play live]
        files: Vec<PathBuf>,
        /// List the MIDI inputs (no cartridge needed)
        #[arg(long, conflicts_with_all = ["files", "input", "no_load"])]
        list: bool,
        /// Use only the inputs with this in their name [default: all]
        #[arg(long, conflicts_with = "files")]
        input: Option<String>,
        /// Sound to start with; with files, the sound for all parts
        #[arg(long)]
        sound: Option<String>,
        /// File with your own sounds
        #[arg(long, default_value = "kff-sounds.json")]
        sounds: PathBuf,
        /// The C64 side is already running
        #[arg(long, conflicts_with = "path")]
        no_load: bool,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Play an acid bass line on the C64, in the style of the TB-303, until Ctrl-C
    Acid {
        /// Pattern to start with [default: the first]
        #[arg(long)]
        pattern: Option<String>,
        /// File with your own patterns
        #[arg(long, default_value = "kff-patterns.json")]
        patterns: PathBuf,
        /// Use the knobs of only the MIDI inputs with this in their name
        /// [default: all]
        #[arg(long)]
        input: Option<String>,
        /// The C64 side is already running
        #[arg(long, conflicts_with = "path")]
        no_load: bool,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Show pictures on the C64: Koala, Art Studio, Doodle, FLI, NUFLI, PNG and
    /// JPEG. With several, N and P on the C64 change between them until Ctrl-C
    Show {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Convert PNG and JPEG to 320x200 with 2 colours in each 8x8 pixels,
        /// not 160x200 with 4
        #[arg(long)]
        hires: bool,
        /// Convert PNG and JPEG to FLI: 160x200 with 4 colours in each 4x1
        /// pixels, but a black edge at the left
        #[arg(long, conflicts_with = "hires")]
        fli: bool,
        /// With several pictures, change to the next one after this long
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        seconds: Option<u64>,
        /// Store the picture as .koa, .art (--hires) or .fli (--fli), and do not
        /// show it
        #[arg(long, conflicts_with_all = ["seconds", "no_load", "path"])]
        save: Option<PathBuf>,
        /// Replace the file of --save
        #[arg(long, requires = "save")]
        force: bool,
        /// The C64 side is already running, after an earlier `show`
        #[arg(long, conflicts_with = "path")]
        no_load: bool,
        #[command(flatten)]
        vice: ViceOption,
    },
    /// Two-way serial console: stdin to the C64, C64 to stdout
    Monitor {
        #[command(flatten)]
        options: MonitorOptions,
    },
    /// Send raw bytes to the C64
    SendRaw {
        /// File to send, or - for stdin
        file: PathBuf,
    },
    /// Receive raw bytes until --count, --duration or --timeout of silence
    RecvRaw {
        /// Output file [default: stdout]
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        count: Option<usize>,
        #[arg(long)]
        duration: Option<u64>,
        #[arg(long)]
        force: bool,
    },
    /// Start the ef3usb helper on the C64 (needed by the commands below)
    Helper { ef3usb_prg: PathBuf },
    /// [helper] Run a program
    Exec { file: PathBuf },
    /// [helper] Copy a file, or the files in an image, to the C64's drive
    Copy { file: PathBuf },
    /// [helper] Copy files from the C64's drive to this computer
    Xfer {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// Save as P00, which keeps the C64 file name
        #[arg(long)]
        p00: bool,
    },
    /// [helper] Write a D64 or D81 image to a floppy
    WriteDisk {
        image: PathBuf,
        /// Confirm that the floppy in the drive may be overwritten
        #[arg(long)]
        yes: bool,
        /// Slow KERNAL routines instead of the turbo loader
        #[arg(long)]
        kernal: bool,
        #[arg(long)]
        verify: bool,
        #[arg(long, default_value_t = 6, value_parser = clap::value_parser!(u8).range(1..=9))]
        interleave: u8,
    },
    /// [helper] Read a floppy into a D64 or D81 image
    ReadDisk {
        output: PathBuf,
        #[arg(long)]
        kernal: bool,
        /// Read 40 tracks
        #[arg(long)]
        forty: bool,
        #[arg(long)]
        force: bool,
    },
    /// [helper] Turbo format a 1541 floppy
    Format {
        /// Confirm that the floppy in the drive may be erased
        #[arg(long)]
        yes: bool,
        /// Format 40 tracks
        #[arg(long)]
        forty: bool,
    },
    /// [helper] Write a TAP file to tape
    TapWrite { file: PathBuf },
    /// [helper] Read a tape into a TAP file
    TapRead {
        output: PathBuf,
        #[arg(long)]
        force: bool,
    },
    /// Reset the C64, run a test program and report its result; see
    /// examples/test.s. [helper] Without a file, test the USB connection
    /// (restart the C64 afterwards)
    Test { file: Option<PathBuf> },
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| Error::Io(format!("cannot read {}: {e}", path.display())))
}

/// The sounds or patterns in a file. A missing one is empty.
fn open_library<T: Item>(path: &Path) -> Result<Library<T>> {
    let bad = |e: String| Error::Format(format!("{}: {e}", path.display()));
    let text = if path.exists() {
        Some(String::from_utf8(read_file(path)?).map_err(|e| bad(e.to_string()))?)
    } else {
        None
    };
    let file = path.to_path_buf();
    Library::new(text.as_deref(), move |text| {
        write_file(&file, text.as_bytes())
    })
    .map_err(|e| bad(e.to_string()))
}

fn write_file(path: &Path, data: &[u8]) -> Result<()> {
    fs::write(path, data).map_err(|e| Error::Io(format!("cannot write {}: {e}", path.display())))
}

fn refuse_overwrite(path: &Path, force: bool) -> Result<()> {
    if !force && path.exists() {
        return Err(Error::Format(format!(
            "{} exists; use --force to replace it",
            path.display()
        )));
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Replaces each M3U playlist by the files in it, found from its folder.
fn expand_playlists(files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for file in files {
        if matches!(
            formats::extension(&file_name(file)).as_str(),
            "m3u" | "m3u8"
        ) {
            let text = String::from_utf8_lossy(&read_file(file)?).into_owned();
            let folder = file.parent().unwrap_or(Path::new(""));
            out.extend(sid::playlist(&text).map(|line| folder.join(line)));
        } else {
            out.push(file.clone());
        }
    }
    Ok(out)
}

/// A path in `dir` that does not exist yet.
fn free_path(dir: &Path, name: &str, extension: &str) -> PathBuf {
    let mut path = dir.join(format!("{name}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name}-{n}.{extension}"));
        n += 1;
    }
    path
}

fn progress() -> impl FnMut(Event<'_>) {
    let terminal = std::io::stderr().is_terminal();
    let mut pending = false;
    move |event| match event {
        Event::Progress { done, total } if terminal => {
            if total > 0 {
                eprint!("\r  {done}/{total}");
                pending = done < total;
                if !pending {
                    eprintln!();
                }
            } else {
                eprint!("\r  {done}");
                pending = true;
            }
        }
        Event::Progress { .. } => {}
        Event::File(name) => {
            if std::mem::take(&mut pending) {
                eprintln!();
            }
            eprintln!("{name}");
        }
        Event::Waiting(what) => {
            if std::mem::take(&mut pending) {
                eprintln!();
            }
            eprintln!("{what}...");
        }
    }
}

/// The computer's side of the serial console. It outlives a connection, so
/// that `run --watch` can reconnect.
struct Console<'a> {
    options: &'a MonitorOptions,
    input: mpsc::Receiver<Vec<u8>>,
    log: Option<fs::File>,
    end: Option<Instant>,
}

impl<'a> Console<'a> {
    fn new(options: &'a MonitorOptions) -> Result<Self> {
        let log = match &options.log {
            Some(path) => Some(
                fs::File::create(path)
                    .map_err(|e| Error::Io(format!("cannot write {}: {e}", path.display())))?,
            ),
            None => None,
        };
        let (sender, input) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0; 256];
            while let Ok(n) = std::io::stdin().read(&mut buf) {
                if n == 0 || sender.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Console {
            options,
            input,
            log,
            end: deadline(options),
        })
    }

    /// Runs until the end of --duration, or until `stop` returns true.
    fn run(&mut self, port: &mut Serial, mut stop: impl FnMut() -> bool) -> Result<()> {
        let io = |e: std::io::Error| Error::Io(e.to_string());
        let mut out = std::io::stdout();
        let mut buf = [0; 1024];

        while !passed(self.end) && !stop() {
            while let Ok(mut bytes) = self.input.try_recv() {
                if self.options.petscii {
                    bytes.iter_mut().for_each(|b| *b = petscii::from_ascii(*b));
                }
                block_on(port.write_all(&bytes, Some(Duration::from_secs(5))))?;
            }
            let n = block_on(port.read(&mut buf, Some(Duration::from_millis(20))))?;
            if n == 0 {
                continue;
            }
            let data = &buf[..n];
            if let Some(log) = &mut self.log {
                log.write_all(data).map_err(io)?;
            }
            if self.options.hex {
                for b in data {
                    write!(out, "{b:02x} ").map_err(io)?;
                }
            } else if self.options.petscii {
                write!(out, "{}", petscii::to_text(data)).map_err(io)?;
            } else {
                out.write_all(data).map_err(io)?;
            }
            out.flush().map_err(io)?;
        }
        Ok(())
    }
}

fn deadline(options: &MonitorOptions) -> Option<Instant> {
    options
        .duration
        .map(|s| Instant::now() + Duration::from_secs(s))
}

fn passed(end: Option<Instant>) -> bool {
    end.is_some_and(|end| Instant::now() >= end)
}

/// Resets the C64 and runs `file`, again after each change to it. Errors do not
/// end this, since the next build may fix them. Returns the last run's result.
fn run_watched(
    cli: &Cli,
    file: &Path,
    entry: Option<&str>,
    stay: bool,
    options: &MonitorOptions,
    timeout: Duration,
) -> Result<()> {
    // Mistakes in the command line do end it.
    read_file(file)?;
    port::find(cli.port.as_deref())?;

    let end = deadline(options);
    let mut console = if stay {
        Some(Console::new(options)?)
    } else {
        None
    };
    let mut watch = Watch::new(file);
    let mut report = progress();
    loop {
        watch.mark_used();
        let result = (|| {
            let program = formats::load_program(&file_name(file), &read_file(file)?, entry)?;
            let mut port = open_reset(cli)?;
            block_on(launcher::send_prg(
                &mut port,
                &program,
                timeout,
                &mut report,
            ))?;
            eprintln!(
                "started {} ({} bytes), watching {}",
                petscii::name_to_string(&program.name),
                program.data.len(),
                file.display()
            );
            match &mut console {
                Some(console) => console.run(&mut port, || watch.changed()),
                None => Ok(()),
            }
        })();
        if let Err(e) = &result {
            eprintln!("error: {e}\nwaiting for {} to change", file.display());
        }
        while !watch.changed() {
            if passed(end) {
                return result;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if passed(end) {
            return result;
        }
        eprintln!("{} changed", file.display());
    }
}

/// Restarts the C64 into the launcher and connects again. A pseudo terminal
/// has no cartridge to restart.
fn open_reset(cli: &Cli) -> Result<Serial> {
    let path = port::find(cli.port.as_deref())?;
    if cli.baud != 0 {
        port::reset(&path)?;
    }
    Serial::open_retry(&path, cli.baud)
}

/// Shows what a test program sends, until 0 and its result. Returns the text.
fn test_result<P: Port>(port: &mut P, timeout: Duration, out: &mut dyn Write) -> Result<String> {
    let mut text = Vec::new();
    loop {
        match block_on(port.read_byte(Some(timeout), "result"))? {
            0 => break,
            b => {
                let b = if b == b'\r' { b'\n' } else { b };
                text.push(b);
                out.write_all(&[b])
                    .and_then(|()| out.flush())
                    .map_err(|e| Error::Io(e.to_string()))?;
            }
        }
    }
    match block_on(port.read_byte(Some(timeout), "result"))? {
        0 => Ok(String::from_utf8_lossy(&text).into_owned()),
        n => Err(Error::Protocol(format!("the test failed with result {n}"))),
    }
}

/// Opens the cartridge and sends it a program, unless that runs already, or
/// starts VICE with the one built for it.
fn start(
    cli: &Cli,
    vice: &ViceOption,
    (program, for_vice): (&[u8], &[u8]),
    no_load: bool,
) -> Result<C64> {
    if let Some(path) = &vice.path {
        if cli.port.is_some() {
            return Err(Error::Io("--vice does not use a --port".into()));
        }
        return Vice::start(path, for_vice).map(C64::Vice);
    }
    let mut port = Serial::open(&port::find(cli.port.as_deref())?, cli.baud)?;
    if !no_load {
        let program = formats::load_program("kff.prg", program, None)?;
        let timeout = Duration::from_secs(cli.timeout.max(1));
        block_on(launcher::send_prg(
            &mut port,
            &program,
            timeout,
            &mut progress(),
        ))?;
    }
    Ok(C64::Cartridge(port))
}

/// VICE has to start first, and its serial port is slow: a full screen of the
/// terminal takes 19 s.
fn slow(port: &C64, timeout: Duration) -> Duration {
    if port.is_vice() {
        timeout.max(Duration::from_secs(60))
    } else {
        timeout
    }
}

/// Plays tunes until `q`, or until nothing can change any more: stdin has ended
/// and the last file plays.
fn play(
    cli: &Cli,
    vice: &ViceOption,
    tunes: &[sid::Tune],
    song: u16,
    each: Duration,
    timeout: Duration,
) -> Result<()> {
    let (sender, input) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(|l| l.ok()) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    if std::io::stdin().is_terminal() {
        eprintln!("{}", sid::CONTROLS);
    }

    let mut at = (0, song);
    let mut first = true;
    loop {
        if !first && vice.path.is_none() {
            drop(open_reset(cli)?);
        }
        first = false;
        let mut port = start(cli, vice, (sid::PLAYER, vice::SID), false)?;
        let timeout = slow(&port, timeout);
        match play_until_reset(&mut port, tunes, at, each, &input, timeout) {
            Ok(Some(next)) => at = next,
            Ok(None) => return Ok(()),
            Err(e) => return port.end(Err(e)),
        }
    }
}

/// Plays until the end, or until a song that needs a new start of the C64.
fn play_until_reset(
    port: &mut C64,
    tunes: &[sid::Tune],
    mut at: (usize, u16),
    each: Duration,
    input: &mpsc::Receiver<String>,
    timeout: Duration,
) -> Result<Option<(usize, u16)>> {
    loop {
        let tune = &tunes[at.0];
        block_on(tune.send(port, at.1, timeout))?;
        let [title, author, released] = &tune.text;
        eprintln!(
            "{title} / {author} / {released} (song {} of {})",
            at.1, tune.songs
        );

        let started = Instant::now();
        let mut shown = None;
        let after = sid::after(tunes, at, each);
        let mut ended = false;
        at = loop {
            if let Some((_, next)) = after.filter(|a| started.elapsed() >= a.0) {
                break next;
            }
            // The music goes on without `kff`, but not in VICE.
            if ended && after.is_none() && !port.is_vice() {
                return Ok(None);
            }
            let time = started.elapsed();
            if std::io::stderr().is_terminal() && shown != Some(time.as_secs()) {
                shown = Some(time.as_secs());
                eprint!("\r{} ", midi::minutes(time));
            }
            let mut line = None;
            let mut key = [0];
            if block_on(port.read(&mut key, Some(Duration::from_millis(50))))? > 0 {
                line = match key[0] {
                    b'N' => Some("n".to_string()),
                    b'P' => Some("p".to_string()),
                    b'F' => Some("f".to_string()),
                    b'B' => Some("b".to_string()),
                    _ => None,
                };
            }
            if line.is_none() {
                match input.try_recv() {
                    Ok(typed) => line = Some(typed),
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => ended = true,
                }
            }
            match line {
                Some(line) if line.trim() == "q" => return Ok(None),
                Some(line) => match sid::choose(tunes, at, &line) {
                    Ok(next) => break next,
                    Err(why) => eprintln!("{why}"),
                },
                None => {}
            }
        };
        if shown.is_some() {
            eprintln!();
        }
        if !tune.returns() {
            return Ok(Some(at));
        }
        block_on(port.write_all(&[0], Some(timeout)))?;
    }
}

/// Runs one command. A returned value is the result to report.
fn run(cli: &Cli) -> Result<Option<Value>> {
    let timeout = Duration::from_secs(cli.timeout.max(1));
    let open = || Serial::open(&port::find(cli.port.as_deref())?, cli.baud);
    let mut report = progress();

    let result = match &cli.command {
        Command::Ports => {
            let found = port::detect()?;
            if !cli.json {
                for c in &found {
                    println!("{}  {}  {}", c.path, c.product, c.serial_number);
                }
                if found.is_empty() {
                    eprintln!("no Kung Fu Flash found");
                }
                return Ok(None);
            }
            Value::from(
                found
                    .iter()
                    .map(|c| json!({"port": c.path, "product": c.product, "serial": c.serial_number}))
                    .collect::<Vec<_>>(),
            )
        }
        Command::Run {
            file,
            entry,
            monitor: stay,
            watch,
            options,
        } => {
            if *watch {
                run_watched(cli, file, entry.as_deref(), *stay, options, timeout)?;
                return Ok(None);
            }
            let program =
                formats::load_program(&file_name(file), &read_file(file)?, entry.as_deref())?;
            let mut port = open()?;
            block_on(launcher::send_prg(
                &mut port,
                &program,
                timeout,
                &mut report,
            ))?;
            let name = petscii::name_to_string(&program.name);
            eprintln!("started {name} ({} bytes)", program.data.len());
            if *stay {
                Console::new(options)?.run(&mut port, || false)?;
                return Ok(None);
            }
            json!({"name": name, "bytes": program.data.len()})
        }
        Command::Helper { ef3usb_prg } => {
            let program =
                formats::load_program(&file_name(ef3usb_prg), &read_file(ef3usb_prg)?, None)?;
            block_on(launcher::send_prg(
                &mut open()?,
                &program,
                timeout,
                &mut report,
            ))?;
            eprintln!("helper started");
            json!({"bytes": program.data.len()})
        }
        Command::Dir { image } => {
            let data = read_file(image)?;
            let entries = formats::list(&file_name(image), &data)?;
            if !cli.json {
                for e in &entries {
                    println!(
                        "{:>4}  {:<18} {}",
                        e.blocks,
                        format!("\"{}\"", e.name),
                        e.kind
                    );
                }
                return Ok(None);
            }
            json!({"entries": entries
                .iter()
                .map(|e| json!({"name": e.name, "type": e.kind, "blocks": e.blocks, "runnable": e.runnable}))
                .collect::<Vec<_>>()})
        }
        Command::Reset => {
            let path = port::find(cli.port.as_deref())?;
            port::reset(&path)?;
            eprintln!("cartridge restarted");
            json!({"port": path})
        }
        Command::Term {
            columns,
            blue,
            no_load,
            vice,
            command,
        } => {
            let columns = if columns == "40" { 40 } else { 80 };
            let theme = if *blue { term::CLASSIC } else { term::DARK };
            eprintln!("SHIFT+F1 on the C64 shows its keys");
            let programs = (term::VIEWER, vice::TERM);
            let mut port = start(cli, vice, programs, *no_load)?;
            let timeout = slow(&port, timeout);
            let result = term::run(&mut port, command, columns, theme, *no_load, timeout);
            port.end(result)?;
            json!({})
        }
        Command::Serve {
            dir,
            device,
            no_load,
            vice,
        } => {
            let folder = folder::Dir::open(dir)?;
            let resident = serve::resident(serve::RESIDENT, *device);
            let for_vice = serve::resident(vice::SERVE, *device);
            let mut port = start(cli, vice, (&resident, &for_vice), *no_load)?;
            eprintln!("serving {}; Ctrl-C ends this", dir.display());
            if !no_load {
                eprintln!("on the C64: LOAD\"$\",{device} or LOAD\"NAME\",{device}");
            }
            let mut say = |text: String| eprintln!("{text}");
            let result = block_on(serve::run(&mut port, &folder, || true, &mut say));
            port.end(result)?;
            json!({})
        }
        Command::Debug {
            file,
            entry,
            no_load,
            labels,
            vice,
        } => {
            let program = file
                .as_ref()
                .map(|f| formats::load_program(&file_name(f), &read_file(f)?, entry.as_deref()))
                .transpose()?;
            let labels = labels
                .as_ref()
                .map(|f| disasm::Labels::parse(&String::from_utf8_lossy(&read_file(f)?)))
                .transpose()?;
            let mut port = start(cli, vice, (debug::RESIDENT, vice::DEBUG), *no_load)?;
            let timeout = slow(&port, timeout);
            let mut debugger = debug::Debugger::new(&mut port, timeout);
            debugger.labels = labels.unwrap_or_default();
            if !no_load {
                debugger.greet()?;
            }
            if let Some(program) = &program {
                debugger.load(program)?;
                eprintln!("loaded; `g` runs it, `h` lists the commands");
            } else {
                eprintln!("connected; `h` lists the commands");
            }
            let result = debugger.session();
            port.end(result)?;
            return Ok(None);
        }
        Command::Sid {
            files,
            song,
            seconds,
            lengths,
            vice,
        } => {
            let database = match lengths {
                Some(path) => String::from_utf8_lossy(&read_file(path)?).into_owned(),
                None => String::new(),
            };
            let files = expand_playlists(files)?;
            if files.is_empty() {
                return Err(Error::Format("the playlist is empty".into()));
            }
            if song.is_some() && files.len() > 1 {
                return Err(Error::Format("--song needs a single file".into()));
            }
            let mut tunes = files
                .iter()
                .map(|f| {
                    let data = read_file(f)?;
                    let mut tune = sid::Tune::parse(&data)
                        .map_err(|e| Error::Format(format!("{}: {e}", f.display())))?;
                    if lengths.is_some() {
                        tune.lengths = sid::lengths(&database, &data);
                        if tune.lengths.is_empty() {
                            eprintln!("{}: no length in the database", f.display());
                        }
                    }
                    match song {
                        Some(n) if *n > tune.songs => Err(Error::Format(format!(
                            "{} has {} songs",
                            f.display(),
                            tune.songs
                        ))),
                        _ => Ok(tune),
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            let count = tunes.len();
            if count > 1 {
                for (i, tune) in tunes.iter_mut().enumerate() {
                    tune.place = Some((i + 1, count));
                }
            }
            let first = song.unwrap_or(tunes[0].start);
            play(
                cli,
                vice,
                &tunes,
                first,
                Duration::from_secs(*seconds),
                timeout,
            )?;
            json!({"files": files.len()})
        }
        Command::Midi {
            files,
            list,
            input,
            sound,
            sounds,
            no_load,
            vice,
        } => {
            if *list {
                let names = inputs::list()?;
                if !cli.json {
                    names.iter().for_each(|name| println!("{name}"));
                    if names.is_empty() {
                        eprintln!("no MIDI input found");
                    }
                }
                return Ok(cli.json.then(|| json!({"inputs": names})));
            }
            let library = open_library(sounds)?;
            let chosen = sound
                .as_ref()
                .map(|name| library.choose(Some(name)))
                .transpose()?;
            let songs = files
                .iter()
                .map(|f| {
                    let song = midifile::Song::parse(&read_file(f)?)
                        .map_err(|e| Error::Format(format!("{}: {e}", f.display())))?;
                    Ok((file_name(f), song))
                })
                .collect::<Result<Vec<_>>>()?;
            let (events, input_events) = mpsc::channel();
            let opened = if files.is_empty() {
                Some(inputs::open(input.as_deref(), &events)?)
            } else {
                None
            };

            let programs = (link::PROGRAM, vice::MIDI);
            let mut port = start(cli, vice, programs, *no_load)?;
            let timeout = slow(&port, timeout);
            let result = if let Some((_inputs, names)) = opened {
                eprintln!("the C64 keyboard plays notes; Ctrl-C ends this");
                for name in names {
                    eprintln!("MIDI input: {name}");
                }
                let editor = editor::Editor::new(library, chosen.unwrap_or(0));
                midi::live(&mut port, editor, &input_events, timeout)
            } else {
                let sound = chosen.and_then(|at| library.get(at));
                midi::files(&mut port, &songs, sound, timeout)
            };
            port.end(result)?;
            json!({"files": files.len()})
        }
        Command::Acid {
            pattern,
            patterns,
            input,
            no_load,
            vice,
        } => {
            let library = open_library(patterns)?;
            let first = library.choose(pattern.as_deref())?;
            let (events, input_events) = mpsc::channel();
            let (_inputs, _) = inputs::open(input.as_deref(), &events)?;
            let programs = (link::PROGRAM, vice::MIDI);
            let mut port = start(cli, vice, programs, *no_load)?;
            let timeout = slow(&port, timeout);
            eprintln!("change the pattern on the C64; Ctrl-C ends this");
            let grid = RefCell::new(grid::Grid::new(library, first));
            let knobs = |grid: &mut grid::Grid| {
                input_events
                    .try_iter()
                    .for_each(|message| grid.midi(message));
                true
            };
            let result = block_on(acid::live(&mut port, &grid, knobs, timeout));
            port.end(result)?;
            return Ok(None);
        }
        Command::Show {
            files,
            hires,
            fli,
            seconds,
            save,
            force,
            no_load,
            vice,
        } => {
            let mode = match (hires, fli) {
                (true, _) => show::Mode::Hires,
                (_, true) => show::Mode::Fli,
                _ => show::Mode::Multicolour,
            };
            let pictures = files
                .iter()
                .map(|f| {
                    let picture = show::Image::open(&read_file(f)?, mode)
                        .map_err(|e| Error::Format(format!("{}: {e}", f.display())))?;
                    Ok((file_name(f), picture))
                })
                .collect::<Result<Vec<_>>>()?;
            if let Some(output) = save {
                let [(_, picture)] = &pictures[..] else {
                    return Err(Error::Format("--save needs a single picture".into()));
                };
                let (data, end) = picture.to_c64()?;
                if formats::extension(&file_name(output)) != end {
                    return Err(Error::Format(format!("the output must end in .{end}")));
                }
                refuse_overwrite(output, *force)?;
                write_file(output, &data)?;
                json!({"file": output.display().to_string(), "bytes": data.len()})
            } else {
                let programs = (link::PROGRAM, vice::MIDI);
                let mut port = start(cli, vice, programs, *no_load)?;
                let timeout = slow(&port, timeout);
                let each = seconds.map(Duration::from_secs);
                let result = show::run(&mut port, &pictures, each, *no_load, timeout);
                if result.is_ok() {
                    port.wait(); // the picture goes with it
                }
                port.end(result)?;
                json!({"files": files.len()})
            }
        }
        Command::Monitor { options } => {
            let mut port = open()?;
            Console::new(options)?.run(&mut port, || false)?;
            return Ok(None);
        }
        Command::SendRaw { file } => {
            let data = if file.as_os_str() == "-" {
                let mut data = Vec::new();
                std::io::stdin()
                    .read_to_end(&mut data)
                    .map_err(|e| Error::Io(e.to_string()))?;
                data
            } else {
                read_file(file)?
            };
            block_on(open()?.write_all(&data, Some(timeout)))?;
            json!({"bytes": data.len()})
        }
        Command::RecvRaw {
            output,
            count,
            duration,
            force,
        } => {
            if let Some(path) = output {
                refuse_overwrite(path, *force)?;
            }
            let mut port = open()?;
            let end = duration.map(|s| Instant::now() + Duration::from_secs(s));
            let mut data = Vec::new();
            let mut buf = [0; 1024];
            let mut last = Instant::now();
            loop {
                let left = count.map_or(buf.len(), |c| (c - data.len()).min(buf.len()));
                if left == 0 || end.is_some_and(|end| Instant::now() >= end) {
                    break;
                }
                let n = block_on(port.read(&mut buf[..left], Some(Duration::from_millis(100))))?;
                if n > 0 {
                    data.extend_from_slice(&buf[..n]);
                    last = Instant::now();
                } else if end.is_none() && last.elapsed() >= timeout {
                    if count.is_some() {
                        return Err(Error::Timeout(format!("only {} bytes arrived", data.len())));
                    }
                    break;
                }
            }
            match output {
                Some(path) => write_file(path, &data)?,
                None => {
                    std::io::stdout()
                        .write_all(&data)
                        .map_err(|e| Error::Io(e.to_string()))?;
                    return Ok(None);
                }
            }
            json!({"bytes": data.len()})
        }
        Command::Exec { file } => {
            let program = formats::load_program(&file_name(file), &read_file(file)?, None)?;
            block_on(helper::execute(
                &mut open()?,
                &program,
                timeout,
                &mut report,
            ))?;
            json!({"bytes": program.data.len()})
        }
        Command::Copy { file } => {
            let files = helper::files_to_copy(&file_name(file), &read_file(file)?)?;
            block_on(helper::copy(&mut open()?, &files, timeout, &mut report))?;
            json!({"files": files.len()})
        }
        Command::Xfer { dir, p00 } => {
            fs::create_dir_all(dir).map_err(|e| Error::Io(e.to_string()))?;
            let mut saved = Vec::new();
            block_on(helper::xfer(&mut open()?, timeout, &mut report, |file| {
                let extension = if *p00 { "p00" } else { "prg" };
                let path = free_path(dir, &petscii::safe_file_name(&file.name), extension);
                let mut data = Vec::new();
                if *p00 {
                    data.extend_from_slice(&formats::p00_header(&file.name));
                }
                data.extend_from_slice(&file.data);
                write_file(&path, &data)?;
                eprintln!("saved {}", path.display());
                saved.push(path.display().to_string());
                Ok(())
            }))?;
            json!({"files": saved})
        }
        Command::WriteDisk {
            image,
            yes,
            kernal,
            verify,
            interleave,
        } => {
            if !yes {
                return Err(Error::Format(
                    "this overwrites the floppy in the drive; add --yes to continue".into(),
                ));
            }
            let options = WriteOptions {
                kernal: *kernal,
                verify: *verify,
                interleave: *interleave,
            };
            let data = read_file(image)?;
            block_on(helper::write_disk(
                &mut open()?,
                &data,
                options,
                timeout.max(Duration::from_secs(30)),
                &mut report,
            ))?;
            json!({"bytes": data.len()})
        }
        Command::ReadDisk {
            output,
            kernal,
            forty,
            force,
        } => {
            refuse_overwrite(output, *force)?;
            let format = match formats::extension(&file_name(output)).as_str() {
                "d64" => ReadFormat::D64 { forty: *forty },
                "d81" if !*forty => ReadFormat::D81,
                _ => {
                    return Err(Error::Format(
                        "the output must end in .d64, or .d81 without --forty".into(),
                    ))
                }
            };
            let image = block_on(helper::read_disk(
                &mut open()?,
                format,
                *kernal,
                timeout.max(Duration::from_secs(30)),
                &mut report,
            ))?;
            write_file(output, &image)?;
            json!({"file": output.display().to_string(), "bytes": image.len()})
        }
        Command::Format { yes, forty } => {
            if !yes {
                return Err(Error::Format(
                    "this erases the floppy in the drive; add --yes to continue".into(),
                ));
            }
            block_on(helper::format(&mut open()?, *forty, timeout))?;
            json!({"tracks": if *forty { 40 } else { 35 }})
        }
        Command::TapWrite { file } => {
            let data = read_file(file)?;
            block_on(helper::tap_write(&mut open()?, &data, timeout, &mut report))?;
            json!({"bytes": data.len()})
        }
        Command::TapRead { output, force } => {
            refuse_overwrite(output, *force)?;
            let tap = block_on(helper::tap_read(&mut open()?, timeout, &mut report))?;
            write_file(output, &tap)?;
            json!({"file": output.display().to_string(), "bytes": tap.len()})
        }
        Command::Test { file: Some(file) } => {
            let program = formats::load_program(&file_name(file), &read_file(file)?, None)?;
            let mut port = open_reset(cli)?;
            block_on(launcher::send_prg(
                &mut port,
                &program,
                timeout,
                &mut report,
            ))?;
            let output = if cli.json {
                test_result(&mut port, timeout, &mut std::io::stderr())?
            } else {
                test_result(&mut port, timeout, &mut std::io::stdout())?
            };
            eprintln!("passed");
            json!({"output": output})
        }
        Command::Test { file: None } => {
            block_on(helper::test(&mut open()?, timeout, &mut report))?;
            eprintln!("the link works; restart the C64");
            json!({})
        }
    };
    Ok(cli.json.then_some(result))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(result) => {
            if let Some(result) = result {
                println!("{}", json!({"ok": true, "result": result}));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if cli.json {
                println!("{}", json!({"ok": false, "error": e.to_string()}));
            }
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
