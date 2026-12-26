[← README](../README.md)

# Music

The C64 can play [SID files](#sid-files), an [acid bass line](#acid-bass-line) that you
change while it plays, and music from [MIDI](#synthesizer).

Print the keyboard overlay for `kff acid` and `kff midi`
([A4](keycard-music-a4.pdf) or [US Letter](keycard-music-letter.pdf)) at 100 %,
cut out the keys and tape the two parts together.

![Keyboard overlay for acid and MIDI](keycard-music.png)

## SID files

```sh
kff sid tune.sid --song 2
kff sid *.sid --seconds 120     # each for two minutes; the last one plays on
kff sid favourites.m3u          # a playlist
kff sid tune.sid --lengths Songlengths.md5
```

A playlist is a text file with one SID file to a line, found from the folder of
the playlist. Lines that start with `#` are comments. You can mix playlists and
SID files on the command line.

![A SID file with 19 songs playing on the C64](sid.png)

*Screenshot from the VICE emulator.*

While it plays, type a command and press Enter:

A SID file does not say how long its songs are, and most repeat for ever. The
[High Voltage SID Collection](https://www.hvsc.c64.org) has the times in
`DOCUMENTS/Songlengths.md5`. With `--lengths`, each song plays that long and then
the next one starts, through all songs and files. Files that are not in the
database get `--seconds`.

| Command | What it does |
|---|---|
| Enter or `n` | Next song in the file, then the next file |
| `p` | Previous song |
| a number | That song |
| `f` | Next file |
| `b` | Previous file |
| `q` | Quit; the music plays on |

The played time shows on the C64 and in the terminal. RSID files and tunes that use
the screen memory show none on the C64.

On the C64, the N and P keys step through the songs, and F7 and F5 go to the next
and previous file. These keys do not work in tunes that take over the interrupts
(RSID); type the command on the computer then.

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

![The steps and knobs of a bass line on the C64](acid.png)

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

![The sound editor on the C64](midi.png)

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
