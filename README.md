# kungfuflash-rs

Connect your Commodore 64 to your computer with the USB port of a
[Kung Fu Flash](https://codeberg.org/KimJorgensen/KungFuFlash) or
[Kung Fu Flash 2](https://codeberg.org/KimJorgensen/KungFuFlash2) cartridge, and

- [start programs](#run-programs-remotely) on it remotely,
- use it as a [terminal](#use-the-c64-as-a-terminal) for your computer,
- [play music](docs/music.md): SID files, MIDI and acid bass lines,
- [show pictures](docs/pictures.md), from photos to demo scene formats,
- use a folder as its [disk drive](docs/disks.md), and copy floppies and tapes,
- [debug and test](docs/debugging.md) your own programs.

**[Try it in your browser](https://www.shinynewthings.net/kungfuflash-rs/)**, with nothing to install, or use the
`kff` command:

```sh
kff run game.prg                # load and run
kff term -- claude              # Claude Code, or any command, on the C64
kff acid                        # a bass line to play with
kff show photo.jpg              # a photo in C64 colours
```

| Claude Code on a C64 | vim on a C64 |
|---|---|
| ![Claude Code asking whether to trust a folder](docs/term-claude.png) | ![Rust source open in vim](docs/term-vim.png) |

*Screenshots from the VICE emulator.*

No cartridge? `kff term --vice` does the same [in an emulator](docs/commands.md#without-a-cartridge).

## Run programs remotely

Send a program from your computer and it starts on the C64, with no SD card to carry
back and forth:

```sh
kff run disk.d64 --entry GAME   # one program from a disk image
kff run build.prg --watch       # again each time you build it
kff reset                       # back to the launcher
```

It takes PRG and P00 files, and programs inside D64, D71, D81 and T64 images. Writing
your own? There is a [debugger](docs/debugging.md) with breakpoints and screenshots, and
a way to run tests on the C64. A [skill](docs/debugging.md#with-claude-code) lets Claude
Code do that for you.

## Use the C64 as a terminal

`kff term` gives you 80 columns, 16 colours and the C64 keyboard for any program on
your computer: a shell, an editor, `ssh` or
[Claude Code](https://claude.com/claude-code). `--cols 40` has bigger letters.
[More about the terminal](docs/terminal.md)

Print a cardboard overlay that shows the keys, in
[A4](docs/keycard-a4.pdf) or [US Letter](docs/keycard-letter.pdf):

![Keyboard overlay for kff term](docs/keycard.png)

## Music, pictures and disks

| | |
|---|---|
| `kff acid` | Play an [acid bass line](docs/music.md#acid-bass-line) in the style of the TB-303 |
| `kff sid tune.sid` | Play [SID files](docs/music.md#sid-files) |
| `kff midi` | Make the C64 a [synthesizer](docs/music.md#synthesizer), or play MIDI files |
| `kff show photo.jpg` | Show [pictures](docs/pictures.md): photos, Koala, FLI, NUFLI and more |
| `kff serve ~/c64` | Use a folder as a [disk drive](docs/disks.md#a-folder-as-a-disk-drive) of the C64 |
| `kff write-disk`, `tap-read`, ... | Copy [floppies, tapes and files](docs/disks.md#floppies-tapes-and-files) |

| Pictures | Acid bass line | SID player |
|---|---|---|
| ![A lighthouse in a storm at night, with a shooting star](docs/picture.png) | ![The steps and knobs of a bass line on the C64](docs/acid.png) | ![A SID file with 19 songs playing on the C64](docs/sid.png) |

*The picture is "Stargazing" by Leon, a NUFLI file shown with `kff show`. It is not under
the license of this project. Screenshots from the VICE emulator.*

See [all commands](docs/commands.md).

## In the browser

The [web page](https://www.shinynewthings.net/kungfuflash-rs/) runs programs, shows
pictures, plays SID files and the bass line, and copies disks and tapes, with nothing to
install. It needs Chrome, Edge or Opera on a computer. [More](docs/web.md)

<a href="docs/screenshot.png"><img src="docs/screenshot.png" width="600" alt="The web page, connected to a cartridge"></a>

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

Then connect the cartridge with USB, turn on the C64 so that the cartridge launcher
shows, and check with `kff ports`. No driver is needed.
[Problems with the port?](docs/commands.md#serial-port)

> **Status:** not yet tested on a real cartridge. The bytes sent to the C64
> match the original `ef3usb` client for every command that both have, checked
> against a simulated C64. The C64 programs were tested in the VICE emulator.

## Credits

The protocol comes from [Kung Fu Flash](https://codeberg.org/KimJorgensen/KungFuFlash)
by Kim Jørgensen, EasyFlash 3 by Thomas Giesel (skoe) and EasyFlash 3 USB
Utilities by Tom-Cat. This is an independent implementation, not a copy of their
code.

To change the code, see [Development](docs/development.md).

## License

Copyright (c) 2026 Erik Lindberg. Licensed under the [zlib license](LICENSE): you
may use, change and share it, also commercially. Do not claim that you wrote the
original, mark changed versions as changed, and keep the license text with the
source. There is no warranty.
