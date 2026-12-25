[← README](../README.md)

# Pictures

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
