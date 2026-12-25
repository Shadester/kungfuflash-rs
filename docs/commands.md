[← README](../README.md)

# Commands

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
| `term` | Use the C64 as a [terminal](terminal.md) |
| `serve [DIR]` | Use a folder as a [disk drive](disks.md#a-folder-as-a-disk-drive) |
| `debug [FILE]` | [Debug](debugging.md#debugger) a program: memory, registers, breakpoints, screenshots |
| `test FILE` | Run a [test program](debugging.md#tests-on-the-c64) and report its result |
| `sid FILE...` | Play [SID files](music.md#sid-files) |
| `show FILE...` | Show [pictures](pictures.md) |
| `acid` | Play an [acid bass line](music.md#acid-bass-line) |
| `midi [FILE...]` | Use the C64 as a [synthesizer](music.md#synthesizer), or play MIDI files |
| `send-raw`, `recv-raw` | Raw bytes to and from the C64 |

The commands for [disks and tapes](disks.md) have their own list. Global
options: `--port`, `--timeout SECONDS` and `--json`. `kff COMMAND --help` shows all
options of a command.

## Serial port

The cartridge shows up as an ordinary serial port, so no driver is needed.

Windows does not report the cartridge's name, so `kff` there takes any serial
port with its USB IDs (`0483:5740`), which other STM32 devices share. If it
picks the wrong one, or finds several, give `--port COM3`.

## Without a cartridge

`acid`, `debug`, `midi`, `serve`, `show`, `sid` and `term` also run in the
[VICE](https://vice-emu.sourceforge.io) emulator:

```sh
kff acid --vice
kff sid tune.sid --vice
kff serve ~/c64 --vice
kff show photo.jpg --vice=/path/to/x64sc     # if it is not in your PATH
```

The emulated serial port is slow: a picture takes about 5 to 15 seconds, and a full
screen of `term` 19. Closing the window ends `kff`.

## What is not possible

The firmware only accepts programs over USB. CRT files cannot be sent, and
nothing can be written to the SD card.
