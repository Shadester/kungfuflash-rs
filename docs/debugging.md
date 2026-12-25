[← README](../README.md)

# Debugging your own programs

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

[`examples/debug.s`](../examples/debug.s) is a complete program that prints a line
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

## Debugger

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

## Tests on the C64

`kff test` resets the C64, runs a program and shows what it sends. The program
ends with a 0 and its result: 0 is a pass, and anything else makes `kff` fail.
See [`examples/test.s`](../examples/test.s).

```sh
kff test test.prg
```

`--timeout` is the longest silence, 10 seconds by default.
