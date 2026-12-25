[← README](../README.md)

# Disks and tapes

`kff` can make a folder the disk drive of the C64, and copy real floppies and tapes.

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
- `kff serve ~/c64 --vice` does the same [in an emulator](commands.md#without-a-cartridge).
- The [web page](web.md) can do it too, in Chrome and Edge. Brave needs
  `brave://flags/#file-system-access-api`.

## Floppies, tapes and files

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
