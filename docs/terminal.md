[← README](../README.md)

# Terminal on the C64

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

With [`--vice`](commands.md#without-a-cartridge), a full screen takes a few seconds.

On Windows the shell is the one in `COMSPEC`, usually `cmd.exe`. If a command
installed as a script does not start, run it through the shell:
`kff term -- cmd /c claude`.

**80 columns**

![Colour and character test in 80 columns](term-80.png)

**40 columns**

![The same test in 40 columns](term-40.png)

**Claude Code**

![Claude Code asking whether to trust a folder](term-claude.png)

**vim**

![Rust source open in vim](term-vim.png)

*Screenshots from the VICE emulator.*

The command runs on your computer, which draws the screen and sends what
changed; the C64 shows it and sends key presses back. 80 columns (the default)
uses a 4 pixel wide font, and each pair of characters shares its two colours.
It is easiest to read on a sharp picture; over composite video, try
`--cols 40`.

Anyone at the C64 keyboard can use your account while a session runs. When the
command exits, run `kff reset` to get the launcher back.

## Start it from the SD card

The cartridge starts the last selected program again at power-on. Copy
[`term.prg`](../crates/kff-cli/c64/term.prg) to the SD card, press SHIFT+RETURN on
it in the launcher and choose *Load*. Then let the computer wait for the C64:

```sh
while true; do kff term --no-load; sleep 2; done
```

`--no-load` connects to the viewer that already runs, also after an earlier
session. After you update `kff`, copy `term.prg` again. Stop the loop before you use
the launcher, because the byte it sends makes the launcher wait for a program from
USB. Do not run `kff reset` between
sessions; it opens the launcher.

## Keys

![Cardboard overlay that goes around the C64 keyboard](keycard.png)

Print the overlay ([A4](keycard-a4.pdf) or [US Letter](keycard-letter.pdf)) at
100 % on two sheets, cut out the keys and
tape the parts together. [`keycard.py`](keycard.py) draws it.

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
