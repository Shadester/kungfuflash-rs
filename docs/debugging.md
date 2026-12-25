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
| `s [N]` | Run one instruction, or N; calls into ROM count as one |
| `n` | The same, but any call counts as one |
| `b [ADDR]`, `del ADDR` | Set or list breakpoints, remove one |
| `wait [SECONDS]` | Wait until the program stops |
| `r [REG=VALUE...]` | Show or change registers |
| `d [ADDR [N]]` | Disassemble, from the next instruction by default |
| `m ADDR [END]`, `w ADDR BYTE...` | Show and write memory |
| `type TEXT` | Type on the C64; `\n` is RETURN |
| `text` | Show the text on the screen |
| `save FILE ADDR END` | Write memory to a PRG file |
| `shot FILE.png` | Save a picture of the screen; replaces the file |
| `q` | Quit; the program goes on |

Addresses and bytes are hexadecimal, counts and seconds decimal. Commands come from stdin, so a script works
too, and ends at the first error:

```sh
printf 'b 0810\ng\nwait\nshot screen.png\n' | kff debug game.prg
```

With a label file in the format of VICE, `.name` works in place of an address:

```sh
cl65 -g -t c64 -C c64-asm.cfg -u __EXEHDR__ -Ln game.lbl game.s -o game.prg
kff debug game.prg --labels game.lbl      # then: b .loop
```

`kff debug game.prg --vice` runs all this [in an emulator](commands.md#without-a-cartridge),
except that the program cannot use `$DE09` there.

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

## With Claude Code

[`skills/kff`](../skills/kff/SKILL.md) is a skill that teaches Claude Code to run, test
and debug your programs on the C64. To have it in all your projects:

```sh
mkdir -p ~/.claude/skills/kff
curl -fsSL -o ~/.claude/skills/kff/SKILL.md \
    https://raw.githubusercontent.com/Shadester/kungfuflash-rs/main/skills/kff/SKILL.md
```
