# kungfuflash-rs

USB tools for the [Kung Fu Flash](https://codeberg.org/KimJorgensen/KungFuFlash)
and [Kung Fu Flash 2](https://codeberg.org/KimJorgensen/KungFuFlash2) cartridges
for the Commodore 64, written in Rust. There are two:

- `kff`, a command line tool that also works well in scripts,
- a [web page](https://www.shinynewthings.net/kungfuflash-rs/) for Chrome, Edge and
  Opera, with nothing to install.

| | `kff` | Web page |
|---|---|---|
| Run programs, copy [disks and tapes](#disks-and-tapes) | yes | yes |
| Show [pictures](#pictures) on the C64 | yes | yes |
| Play [SID files](#sid-files) | yes | yes |
| Play an [acid bass line](#acid-bass-line) in the style of the TB-303 | yes | yes |
| Make the C64 a [synthesizer](#synthesizer) for MIDI | yes | |
| Use the C64 as a [terminal](#terminal-on-the-c64) | yes | |
| Use a folder as a [disk drive](#a-folder-as-a-disk-drive) of the C64 | yes | |
| [Debug and test](#debugging-your-own-programs) your own programs | yes | |

No cartridge? Try it [in an emulator](#without-a-cartridge). Free to use and change,
under the [zlib license](#license).

![The web page with a picture and a bass line that plays](docs/screenshot.png)

*The web version, connected to the VICE emulator.*

> **Status:** not yet tested on a real cartridge. The bytes sent to the C64
> match the original `ef3usb` client for every command that both have, checked
> against a simulated C64. The C64 programs were tested in the VICE emulator.

## Install

With [Homebrew](https://brew.sh) (macOS and Linux):

```sh
brew install Shadester/tap/kff
```

With [mise](https://mise.jdx.dev):

```sh
mise use -g github:Shadester/kungfuflash-rs
```

On Windows, use mise or download the zip from the
[releases page](https://github.com/Shadester/kungfuflash-rs/releases/latest),
which also has the macOS and Linux archives.
To build it yourself, with [Rust](https://rustup.rs) 1.88 or newer:

```sh
cargo install --git https://github.com/Shadester/kungfuflash-rs kff-cli
```

The cartridge shows up as an ordinary serial port, so no driver is needed.

Windows does not report the cartridge's name, so `kff` there takes any serial
port with its USB IDs (`0483:5740`), which other STM32 devices share. If it
picks the wrong one, or finds several, give `--port COM3`.

## Without a cartridge

`acid`, `midi`, `show`, `sid` and `term` also run in the
[VICE](https://vice-emu.sourceforge.io) emulator:

```sh
kff acid --vice
kff sid tune.sid --vice
kff show photo.jpg --vice=/path/to/x64sc     # if it is not in your PATH
```

The emulated serial port is slow: a picture takes about 20 seconds, and a SID file
often more than 10. Closing the window ends `kff`.

## Use

Connect the cartridge to the computer with USB and turn on the C64 so that the
cartridge launcher shows.

```sh
kff ports                       # is the cartridge found?
kff run game.prg                # load and run
kff run disk.d64 --entry GAME   # run one program from an image
kff dir disk.d64                # list an image, no cartridge needed
kff reset                       # back to the launcher
```

USB is active while the launcher shows, after a program was started with *Load*,
and in BASIC started with F7 (on Kung Fu Flash 2 only with the REU off). It is
off while a CRT or a mounted disk image runs.

| Command | What it does |
|---|---|
| `ports` | List connected cartridges |
| `run FILE` | Run a PRG or P00, or a program inside a D64, D71, D81 or T64 |
| `dir IMAGE` | List and check an image |
| `reset` | Restart the cartridge into its launcher |
| `monitor` | Two-way serial console (`--hex`, `--petscii`, `--log`, `--duration`) |
| `term` | Use the C64 as a [terminal](#terminal-on-the-c64) |
| `serve [DIR]` | Use a folder as a [disk drive](#a-folder-as-a-disk-drive) |
| `debug [FILE]` | [Debug](#debugger) a program: memory, registers, breakpoints, screenshots |
| `test FILE` | Run a [test program](#tests-on-the-c64) and report its result |
| `sid FILE...` | Play [SID files](#sid-files) |
| `show FILE...` | Show [pictures](#pictures) |
| `acid` | Play an [acid bass line](#acid-bass-line) |
| `midi [FILE...]` | Use the C64 as a [synthesizer](#synthesizer), or play MIDI files |
| `send-raw`, `recv-raw` | Raw bytes to and from the C64 |

The commands for [disks and tapes](#disks-and-tapes) have their own list. Global
options: `--port`, `--timeout SECONDS` and `--json`. `kff COMMAND --help` shows all
options of a command.

## Web version

Open <https://www.shinynewthings.net/kungfuflash-rs/>.

Choose a program, a disk or tape image, a [picture](#pictures) or a
[SID file](#sid-files), and the page shows what it can do with it. Pictures have a
preview, except NUFLI. The [bass line](#acid-bass-line) has its steps and knobs on
the page, and the keys on the C64 work too. Your patterns stay in the browser.
`serve`, `term`, `debug`, `test FILE` and `midi` are only in `kff`.

It uses [Web Serial](https://developer.mozilla.org/docs/Web/API/Web_Serial_API):
Chrome, Edge or Opera on a computer. Safari does not support it. Your files stay
in the browser.

Web Serial rather than WebUSB, because macOS already uses its serial driver for
the cartridge, which keeps WebUSB out.

To run it locally:

```sh
cargo install wasm-bindgen-cli --version 0.2.130   # must match Cargo.lock
./build-web.sh
python3 -m http.server -d web                      # http://localhost:8000
```

## Disks and tapes

These need the `ef3usb.prg` helper on the C64. It is not included here; get it
from the
[Kung Fu Flash repository](https://codeberg.org/KimJorgensen/KungFuFlash/src/branch/master/3rd_party/ef3utils).

```sh
kff helper ef3usb.prg           # start it from the launcher, then:
```

The web page has a button that downloads the helper from that repository and
starts it.

| Command | What it does |
|---|---|
| `exec FILE` | Run a program |
| `copy FILE` | Copy a file, or the files in an image, to the C64's drive |
| `xfer [--dir D] [--p00]` | Copy files you pick on the C64 to the computer |
| `write-disk IMAGE --yes` | Write a D64 or D81 to a floppy |
| `read-disk OUT.d64` | Read a floppy into an image |
| `format --yes` | Turbo format a 1541 floppy |
| `tap-write FILE`, `tap-read OUT` | Write and read tapes |
| `test` | Test the USB link (without a file) |

`--yes` is required where a floppy gets erased. Existing files are only replaced
with `--force`.

## Pictures

```sh
kff show picture.koa
kff show photo.jpg              # converted to C64 colours
kff show *.koa --seconds 10     # slide show, until Ctrl-C
kff show photo.jpg --fli        # finer colours, black edge at the left
kff show photo.jpg --save photo.koa     # no cartridge needed
```

It shows Koala, Art Studio, Doodle, FLI, IFLI, NUFLI, PNG and JPEG files.
With several, N or SPACE on the C64 shows the next one and P the previous one, while
`kff` runs. A single picture stays on the screen when `kff` ends.

PNG and JPEG become 160x200 pixels with four colours in each 4x8. `--hires`
gives 320x200 pixels, but only two colours in each 8x8. `--fli` gives four colours
in each 4x1. `--save` writes a Koala file (`.koa`), with `--hires` an Art Studio
file (`.art`), or with `--fli` a FLI Designer file (`.fli`).

FLI and IFLI pictures have new colours on every line. Files from FLI Designer,
FLI Graph (not packed), Funpaint and Gunpaint work. The video chip cannot show the
first three characters of each line in this mode, and IFLI flickers a little.
NUFLI files must have 23042 bytes, as the NUFLI editor saves them.

Many pictures from the demo scene are programs. Start those with `kff run`.

Run `kff reset` to get the launcher back, or `kff show --no-load` for more
pictures.

## SID files

```sh
kff sid tune.sid --song 2
kff sid *.sid --seconds 120     # each for two minutes; the last one plays on
```

![A SID file with 19 songs playing on the C64](docs/sid.png)

*Screenshot from the VICE emulator.*

While it plays, type a command and press Enter:

| Command | What it does |
|---|---|
| Enter or `n` | Next song in the file, then the next file |
| `p` | Previous song |
| a number | That song |
| `q` | Quit; the music plays on |

The played time shows on the C64 and in the terminal. RSID files and tunes that use
the screen memory show none on the C64.

On the C64, the N and P keys do the same, except in tunes that take over the
interrupts (RSID).

The C64 runs the tune itself, so it sounds as it should. Tunes in BASIC or for
Compute's Sidplayer do not work, nor do tunes that load below `$0400`. Run
`kff reset` to get the launcher back.

## Acid bass line

```sh
kff acid
kff acid --pattern "NIGHT BUS"
```

`kff acid` plays a bass line of 16 steps in the style of the TB-303, on one voice
of the SID and its filter. You change it on the C64 while it plays. Ctrl-C ends it.

![The steps and knobs of a bass line on the C64](docs/acid.png)

*Screenshot from the VICE emulator.*

| C64 key | What it does |
|---|---|
| Cursor up, down | Choose the steps or a knob |
| Cursor left, right | Go to another step, or turn the knob |
| `Z` to `/`, `Q` to `*` | Set the note of the step, as on a piano, and go to the next one |
| F1, F3 | Octave down, up for the next notes |
| `A` | Accent: louder, brighter and shorter |
| `F` | Slide: hold the note and glide to the next one |
| DEL | Rest |
| SPACE | Stop, play |
| F5, F7 | Previous, next pattern, from the end of this one |
| RETURN | Save the pattern under a new name |

The built-in patterns:

| Pattern | Wave | Tempo | Character |
|---|---|---|---|
| `SQUELCH` | Saw | 126 | Full resonance |
| `RUBBER` | Square | 122 | Short notes with some swing |
| `NIGHT BUS` | Saw | 130 | Dark, with deep filter sweeps |
| `ROLLER` | Saw | 135 | Fast, almost one note |
| `WET FLOOR` | Square | 118 | Many slides, the most swing |
| `SLOW BURN` | Saw | 105 | Slow, with long sweeps |

MIDI controllers 74, 71, 16, 75 and 17 turn cutoff, resonance, envelope, decay and
accent. `--input NAME` uses only the inputs with that in their name.

Your patterns are in `kff-patterns.json` in the current folder, or in `--patterns
FILE`. The built-in ones never change. In the file, `steps` is a text such as
`A1 A1! A2~ -`: a note with its octave, `!` for an accent, `~` for a slide, and `-`
for a rest.

The SID filter is not that of a TB-303, and it differs between the 6581 and the
8580, so the same pattern sounds different on another C64.

## Synthesizer

```sh
kff midi                        # play live
kff midi song.mid               # play MIDI files
kff midi --list                 # MIDI inputs, no cartridge needed
```

`kff midi` plays the SID from all MIDI inputs of the computer at once, and from
the C64 keyboard. `--input NAME` uses only the inputs with that in their name.
Connect a MIDI keyboard before you start it. Ctrl-C ends it.

For a music program:

- macOS: choose `kff` as the MIDI output of the program.
- Windows: install a virtual MIDI cable such as
  [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html).
- Linux: load `snd-virmidi`, and connect the program to it.

### Sounds

![The sound editor on the C64](docs/midi.png)

*Screenshot from the VICE emulator.*

| C64 key | What it does |
|---|---|
| Cursor up, down | Choose a setting |
| Cursor left, right | Change it; you hear it at once |
| `Z` to `/`, `Q` to `*` | Play notes; the keys between, such as `S` and `2`, are the black ones |
| F1, F3 | Octave down, up |
| F5, F7 | Previous, next sound |
| RETURN | Save the sound under a new name |
| RUN/STOP | Silence |

From MIDI: program change selects a sound. Controllers 73, 75, 72, 74 and 71 set
attack, decay, release, cutoff and resonance, and 7 the volume. Pitch bend, the
modulation wheel and the sustain pedal work too.

- The SID has three voices, so a fourth note replaces the oldest one. It has one
  filter for all of them, and no volume for each voice, so all keys are equally
  loud.
- `voices` set to `FAT` plays one note with all three voices. Use it for `ring` and
  `sync`; `ring` also needs the triangle wave.
- Your sounds are in `kff-sounds.json` in the current folder, or in `--sounds
  FILE`. You can edit and share the file. The built-in sounds never change.
- `--sound NAME` chooses the first sound.

### MIDI files

Most files have more parts than the SID has voices. The highest part and the
lowest part go first, then the other parts and last the drums. Files with few
parts sound best. Each part gets the built-in sound closest to its instrument,
or the one of `--sound NAME`. On the C64, SPACE pauses, and N and P change the
file.

## Terminal on the C64

`kff term` turns the C64 into the screen and keyboard of a terminal on your
computer, for example to use [Claude Code](https://claude.com/claude-code)
from it. Start with the launcher showing on the C64:

```sh
kff term                        # your shell
kff term -- claude              # any command
kff term --cols 40 -- ssh host  # bigger letters
kff term --blue                 # light blue on blue, like C64 BASIC
kff term --vice                 # in the VICE emulator, no cartridge needed
```

With [`--vice`](#without-a-cartridge), a full screen takes a few seconds.

On Windows the shell is the one in `COMSPEC`, usually `cmd.exe`. If a command
installed as a script does not start, run it through the shell:
`kff term -- cmd /c claude`.

**80 columns**

![Colour and character test in 80 columns](docs/term-80.png)

**40 columns**

![The same test in 40 columns](docs/term-40.png)

**Claude Code**

![Claude Code asking whether to trust a folder](docs/term-claude.png)

**vim**

![Rust source open in vim](docs/term-vim.png)

*Screenshots from the VICE emulator.*

The command runs on your computer, which draws the screen and sends what
changed; the C64 shows it and sends key presses back. 80 columns (the default)
uses a 4 pixel wide font, and each pair of characters shares its two colours.
It is easiest to read on a sharp picture; over composite video, try
`--cols 40`.

Anyone at the C64 keyboard can use your account while a session runs. When the
command exits, run `kff reset` to get the launcher back.

### Start it from the SD card

The cartridge starts the last selected program again at power-on. Copy
[`term.prg`](crates/kff-cli/c64/term.prg) to the SD card, press SHIFT+RETURN on
it in the launcher and choose *Load*. Then let the computer wait for the C64:

```sh
while true; do kff term --no-load; sleep 2; done
```

`--no-load` connects to the viewer that already runs, also after an earlier
session. After you update `kff`, copy `term.prg` again. Stop the loop before you use
the launcher, because the byte it sends makes the launcher wait for a program from
USB. Do not run `kff reset` between
sessions; it opens the launcher.

### Keys

| C64 | Sends |
|---|---|
| RUN/STOP or ← | Esc |
| CTRL + letter | Ctrl + letter (CTRL+C interrupts) |
| F1, F3 | Tab, Shift+Tab |
| F5, F7 | Page Up, Page Down |
| SHIFT or C= with F5, F7 | nothing: shows older or newer lines |
| SHIFT or C= with F1 | nothing: shows these keys on the C64 |
| SHIFT + RETURN | Alt+Enter (new line in Claude Code) |
| DEL, INST, cursor keys, HOME, CLR | Backspace, Delete, arrows, Home, End |
| £, ↑ | `\`, `^` |
| C= with `:` `;` `-` | `{` `}` `_` |
| SHIFT with `-` `↑` `@` | `\|` `~` `` ` `` |

## A folder as a disk drive

```sh
kff serve ~/c64                 # with the launcher showing
```

The C64 then shows BASIC, and `LOAD` and `SAVE` on device 8 use the folder:

```basic
LOAD"$",8
LOAD"GAME",8
SAVE"MY PROGRAM",8
SAVE"@:MY PROGRAM",8
```

The last line replaces a file; without `@:` an existing file is kept. The folder
shows its PRG and P00 files. `--device 9` leaves device 8 to a real drive.

- Only `LOAD`, `SAVE` and `VERIFY` work, not `OPEN` or drive commands. Programs
  with their own fast loader do not see the folder.
- It uses `$CD00-$CFFF`. `SYS 52480` turns it on again after RUN/STOP+RESTORE.
- After you restart `kff`, use `kff serve --no-load` to keep the C64 as it is.

## Debugging your own programs

A C64 program can talk to the computer through two registers while USB is
active:

| Address | Meaning |
|---|---|
| `$DE09` | bit 7: a byte has arrived; bit 6: ready to send |
| `$DE0A` | the data |

```asm
usb_put:                ; send A
        bit $de09
        bvc usb_put
        sta $de0a
        rts
```

[`examples/debug.s`](examples/debug.s) is a complete program that prints a line
and echoes what you type:

```sh
cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ examples/debug.s -o debug.prg
kff run debug.prg --monitor --petscii
```

`run --monitor` keeps the port open, so output from the first instruction on is
not lost.

Add `--watch` to run each new build at once:

```sh
kff run debug.prg --watch --monitor --petscii
```

It resets the C64 first, and again each time the file changes. After an error it
waits for the next change. `--duration` limits the whole session. USB must be
active, so it cannot restart a C64 that runs a CRT or a mounted disk image.

### Debugger

```sh
kff debug game.prg              # loads it; `g` runs it
```

| Command | What it does |
|---|---|
| `g [ADDR]`, `stop` | Go on (or start at an address), stop |
| `s` | Run one instruction; calls into ROM count as one |
| `b [ADDR]`, `del ADDR` | Set or list breakpoints, remove one |
| `wait [SECONDS]` | Wait until the program stops |
| `r [REG=VALUE...]` | Show or change registers |
| `m ADDR [END]`, `w ADDR BYTE...` | Show and write memory |
| `save FILE ADDR END` | Write memory to a PRG file |
| `shot FILE.png` | Save a picture of the screen |
| `q` | Quit; the program goes on |

Addresses and bytes are hexadecimal. Commands come from stdin, so a script works
too, and ends at the first error:

```sh
printf 'b 0810\ng\nwait\nshot screen.png\n' | kff debug game.prg
```

A `BRK` in the program and the RESTORE key also stop it. `--no-load` connects
again to a C64 that already runs the debugger.

- It uses `$CE00-$CFFF` and the KERNAL's interrupt vectors. A program that
  replaces those, or switches the KERNAL off, can only be stopped if it leaves
  the BRK or RESTORE vector alone.
- Breakpoints work in RAM only.
- Bytes from the computer go to the debugger, not to the program.
- Pictures show sprites and all display modes, but no raster effects.

### Tests on the C64

`kff test` resets the C64, runs a program and shows what it sends. The program
ends with a 0 and its result: 0 is a pass, and anything else makes `kff` fail.
See [`examples/test.s`](examples/test.s).

```sh
kff test test.prg
```

`--timeout` is the longest silence, 10 seconds by default.

## What is not possible

The firmware only accepts programs over USB. CRT files cannot be sent, and
nothing can be written to the SD card.

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

`crates/kff-core` holds the protocol, the file formats and what `kff` and the web
page share, with no I/O of its own.
`crates/kff-cli` adds the serial port and `crates/kff-web` the browser bindings.

The programs for the C64 are in [`crates/kff-cli/c64`](crates/kff-cli/c64), as source
and built. After a change, rebuild them with [cc65](https://cc65.github.io); each
file has its command at the top. For `term.s` or `help.txt`, also rebuild the one for
`--vice`:

```sh
cd crates/kff-cli/c64
cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ term.s -o term.prg && rm term.o
cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA term.s -o term-vice.prg && rm term.o
```

## Credits

The protocol comes from [Kung Fu Flash](https://codeberg.org/KimJorgensen/KungFuFlash)
by Kim Jørgensen, EasyFlash 3 by Thomas Giesel (skoe) and EasyFlash 3 USB
Utilities by Tom-Cat. This is an independent implementation, not a copy of their
code.

## License

Copyright (c) 2026 Erik Lindberg. Licensed under the [zlib license](LICENSE): you
may use, change and share it, also commercially. Do not claim that you wrote the
original, mark changed versions as changed, and keep the license text with the
source. There is no warranty.
