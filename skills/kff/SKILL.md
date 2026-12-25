---
name: kff
description: Run, test and debug Commodore 64 programs on a real C64 over USB, with the `kff` tool and a Kung Fu Flash cartridge. Use when developing C64 software (6502 assembly, cc65, KickAssembler, BASIC PRGs) and the user wants it on real hardware instead of in VICE, or asks for breakpoints, registers, memory or a screenshot from the C64.
---

# Develop on a real C64 with kff

`kff` talks to the Kung Fu Flash cartridge in the C64. Install it with
`brew install shadester/tap/kff`; `kff COMMAND --help` lists the options.

## Before you start

```sh
kff ports        # empty: ask the user to connect the USB cable and turn on the C64
kff reset        # back to the launcher; needed each time a program has been started
```

"Timeout" from a command that loads a program means that the C64 does not show the
launcher. Run `kff reset`. If that fails too, ask the user to restart the C64.

You see the screen only through the debugger (`text`, `shot`), and can only type for
programs that read the keyboard through the KERNAL. Ask the user when a program needs a
joystick, or to judge sound and movement.

## Choose the way

| You want | Use |
|---|---|
| A pass or fail for code without a screen | `kff test` |
| Text that the program sends | `kff run --monitor --duration 10` |
| Registers, memory, breakpoints, a screenshot | `kff debug` |
| To let the user try it | `kff reset && kff run game.prg` |

Use VICE when speed matters more than real hardware, and the real C64 for timing, SID
sound, and what an emulator can hide.

Without a cartridge, `kff debug --vice` gives the same debugger in the VICE emulator. The
other commands here need the real C64.

## Debug

Send all commands of a session on stdin. It ends at the first error. Build with labels,
to use names in place of addresses:

```sh
cl65 -g -t c64 -C c64-asm.cfg -u __EXEHDR__ -Ln game.lbl game.s -o game.prg
kff reset
kff debug game.prg --labels game.lbl <<'END'
b .draw
g
wait 10
d
m .table .table+f
n
shot screen.png
END
```

Then look at `screen.png`. Without `-g`, cl65 writes no labels. KickAssembler
(`-vicesymbols`), ACME (`--vicelabels`) and 64tass (`--vice-labels -l`) write this format
too.

| Command | |
|---|---|
| `g [ADDR]`, `stop` | go on (or start there), stop |
| `s [N]`, `n` | N instructions; one, but over a call |
| `b [ADDR]`, `del ADDR` | set or list breakpoints, remove one |
| `wait [SECONDS]` | wait for a stop; an error if there is none |
| `r [REG=VALUE...]` | registers: a x y sp p pc |
| `d [ADDR [N]]` | disassemble, from the next instruction by default |
| `m ADDR [END]`, `w ADDR BYTE...` | show, write memory |
| `type TEXT` | type on the C64; `\n` is RETURN |
| `text` | the characters on the screen |
| `shot FILE.png` | the screen, with sprites, without raster effects |
| `save FILE ADDR END` | memory to a PRG file |
| `q` | quit; the program goes on, without breakpoints |

- Numbers are hexadecimal; `$` is optional. Counts and seconds are decimal.
- The program starts at `g`. After that, `wait` for a breakpoint before `s`, `n` or `d`.
  The commands that read memory pause a running program for a moment.
- Prefer `text` to `shot` for a text screen.
- `kff debug --no-load` connects again to the running program. Do not `kff reset` first.
- The debugger uses `$CE00-$CFFF` and the KERNAL's interrupt vectors. A program that
  needs those, or switches the KERNAL off, cannot use it: send messages instead.
- Breakpoints work in RAM only.
- In cl65 strings, use lowercase for letters: capitals become graphics characters.

## Test

The program sends any text, then a 0 and its result: 0 is a pass. `kff test` resets the
C64 itself, and exits with 1 after a failure.

```asm
finish: lda #0
        jsr usb_put
        tya             ; Y: 0, or the number of the check that failed
        jsr usb_put
        rts

usb_put:                ; send A over USB; keeps A, X and Y
        bit $de09
        bvc usb_put
        sta $de0a
        rts
```

```sh
kff test test.prg
```

The same `usb_put` prints messages for `kff run --monitor`. It waits forever without a
computer that listens, so leave it out of a release.

## Careful

- Give `monitor`, `run --monitor` and `run --watch` a `--duration`, or they never end.
- `serve`, `acid`, `term` and `midi` without files do not end by themselves.
- `write-disk` and `format` destroy the data on a real floppy. Ask the user first.
