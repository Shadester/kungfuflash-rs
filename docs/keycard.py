#!/usr/bin/env python3
"""Draws the keyboard overlays for `kff term`, and one for `kff acid` and `kff midi`: for each
an A4 and a US Letter PDF (two pages, taped together) and a PNG. Needs rsvg-convert
(librsvg). Keep the labels the same as `key()` in crates/kff-cli/src/term.rs and
editor.rs, grid.rs in crates/kff-core and `piano()` in screen.rs."""
import pathlib, subprocess, tempfile
from xml.sax.saxutils import escape

# Key positions in mm; u is one key. The hole follows the MicroProse Gunship overlay.
u, x0, y0 = 19.05, 27.0, 38.0
W, H, split = 409.0, 146.0, x0 + 8 * u
ink, card = "#1f3a6e", "#f4ecd6"
art = []

def col(i): return x0 + i * u
def row(i): return y0 + i * u
def text(x, y, s, size=3.2, bold=False, anchor="middle", colour=None):
    w = ' font-weight="bold"' if bold else ''
    if colour: w += f' fill="{colour}"'
    art.append(f'<text x="{x:.2f}" y="{y:.2f}" font-size="{size}" text-anchor="{anchor}"{w}>{escape(s)}</text>')
def box(x, y, w, h, fill="none"):
    art.append(f'<rect x="{x:.2f}" y="{y:.2f}" width="{w:.2f}" height="{h:.2f}" fill="{fill}" stroke="{ink}" stroke-width="0.3"/>')
def lines(x, y, items, size=3.4, step=4.4, bold=False):
    for n, s in enumerate(items):
        text(x, y + n * step, s, size, bold)

def column(i, label, key, width=1):
    x, w = col(i) + 0.6, width * u - 1.2
    box(x, 11, w, 23)
    lines(x + w / 2, 21 - 2.2 * (len(label) - 1), label)
    text(x + w / 2, 36.5, key, 2.5)
def group(i, n, title):
    box(col(i) + 0.6, 4, n * u - 1.2, 7)
    text(col(i) + n * u / 2, 9, title, 3.8, True)

def side(x, r, w, label, key):
    box(x, row(r) + 1, w, u - 2)
    lines(x + w / 2, row(r) + 9.5 - 2 * (len(label) - 1), label, 3.2, 4)
    text(x + w / 2, row(r) + u - 2.5, key, 2.3)
def below(a, b, label, key):
    x, w = col(a) + 0.6, (b - a) * u - 1.2
    box(x, row(4) + 2, w, 24)
    lines(x + w / 2, row(4) + 11, label, 3.2, 4.2)
    text(x + w / 2, row(4) + 23.5, key, 2.5)

def piano(x, whites, blacks, title):
    """A piano keyboard with the C64 key on each of its keys. `blacks` has a
    space where there is no black key after a white one."""
    w = 9.0
    text(x + len(whites) * w / 2, 8.5, title, 3.4, True)
    for n, key in enumerate(whites):
        box(x + n * w, 11, w, 23)
        text(x + (n + 0.5) * w, 31, key, 4, True)
        if "CDEFGAB"[n % 7] == "C":
            text(x + (n + 0.5) * w, 26.5, "C", 2.4)
    for n, key in enumerate(blacks):
        if key != " ":
            box(x + (n + 1) * w - 3, 11, 6, 13, ink)
            text(x + (n + 1) * w, 21, key, 3.4, True, colour=card)

def frame(name, f_title, f_keys):
    """The parts that all overlays have."""
    art.clear()
    art.append(f'<rect width="{W}" height="{H}" fill="{card}"/>')
    lines(13, 10, ["C64", "KFF", name], 6.5, 6.5, True)
    text(13, 31, "CONTROLS", 3.6, True)
    text((col(2.35) + col(12.4)) / 2, H - 4, "SPACE BAR", 2.8)

    fx = col(17.05)
    box(fx - 1, 22, 53.5, 10)
    text(fx + 25.7, 29, f_title, 4, True)
    for n, (key, a, b) in enumerate(f_keys):
        x, y = fx + 31.5, row(n) + 0.5
        box(x, y, 21.5, u - 1)
        text(x + 1, y + 3, key, 2.3, anchor="start")
        text(x + 10.75, y + 9.5, a, 3.6, True)
        if b: text(x + 10.75, y + 14.5, b, 3)
    text(fx + 25.7, row(4) + 14, "kff", 9, True)

    # Cut lines. The hole is stepped like the keyboard.
    pts = [(0, 0), (16, 0), (16, 2), (15.82, 2), (15.82, 4), (12.4, 4), (12.4, 5), (2.35, 5), (2.35, 4), (-0.25, 4), (-0.25, 2), (0, 2)]
    dash = 'stroke="#000" stroke-width="0.35" stroke-dasharray="2.5 1.2"'
    art.append(f'<polygon fill="#fff" {dash} points="' + " ".join(f"{col(a):.2f},{row(b):.2f}" for a, b in pts) + '"/>')
    art.append(f'<rect x="{fx:.2f}" y="{y0}" width="30.5" height="{4 * u - 0.5:.2f}" fill="#fff" {dash}/>')
    text(col(8), row(2) + 3, "cut out", 8)
    text(fx + 15, row(2), "cut out", 5)
    art.append(f'<rect x="0.2" y="0.2" width="{W - 0.4}" height="{H - 0.4}" fill="none" {dash}/>')

def term():
    frame("TERM", "TABS & SCREEN", [("F1", "Tab", "⇧ help"), ("F3", "Shift+Tab", ""), ("F5", "Page Up", "⇧ older"), ("F7", "Page Down", "⇧ newer")])
    column(0, ["Esc"], "←")
    group(1, 7, "CTRL + LETTER")
    column(1, [], "hold CTRL", 7)
    for c, items in enumerate([["C  interrupt", "D  end of input", "Z  suspend", "L  clear screen", "R  search history"],
                               ["A  start of line", "E  end of line", "U  delete line", "W  delete word", "K  delete to end"]]):
        for n, s in enumerate(items):
            text(col(1.4 + c * 3.5), 15.5 + n * 4.1, s, 3.2, anchor="start")
    group(8, 6, "SYMBOLS")
    column(8, [], "", 6)
    symbols = [("\\", "£"), ("^", "↑"), ("~", "⇧ ↑"), ("`", "⇧ @"), ("|", "⇧ −"),
               ("_", "C= −"), ("[", "⇧ :"), ("]", "⇧ ;"), ("{", "C= :"), ("}", "C= ;")]
    for n, (sym, key) in enumerate(symbols):
        x, y = col(8) + (n % 5 + 0.5) * 6 * u / 5, 17 + (n // 5) * 11
        text(x, y, sym, 5.5, True)
        text(x, y + 4.5, key, 2.8)
    group(14, 2, "EDIT")
    column(14, ["Home", "⇧ End"], "CLR HOME")
    column(15, ["Back-", "space", "⇧ Del"], "INST DEL")

    side(2, 2, 17, ["Esc"], "RUN STOP")
    side(2, 3, 17, ["{ } _"], "C=")
    side(col(16) + 1, 1, 11.5, ["not", "used"], "RESTORE")
    side(col(16) + 1, 2, 11.5, ["⇧ new", "line"], "RETURN")
    below(-0.25, 2.25, ["⇧ or C= with", "a function key:", "second meaning"], "")
    below(12.5, 13.75, ["capitals", "symbols"], "SHIFT")
    below(13.75, 14.75, ["Down", "⇧ Up"], "CRSR")
    below(14.75, 15.85, ["Right", "⇧ Left"], "CRSR")

def music():
    """`kff acid` and the sound editor of `kff midi`, which share most keys."""
    frame("MUSIC", "ACID & MIDI", [("F1", "Octave −", ""), ("F3", "Octave +", ""),
                                   ("F5", "Previous", "pattern/sound"), ("F7", "Next", "pattern/sound")])
    column(0, ["Keys", "play", "notes"], "←")
    piano(col(1) + 1, "ZXCVBNM,./", "SD GHJ L:", "LOW NOTES")
    piano(col(1) + 101, "QWERTYUIOP@*", "23 567 90 -", "HIGH NOTES")
    group(12, 3, "ACID  |  MIDI FILES")
    column(12, [], "", 3)
    for x, items in [(col(12) + 14, ["A  accent", "F  slide", "SPACE  play"]),
                     (col(13.5) + 14, ["SPACE  pause", "N  next file", "P  previous"])]:
        lines(x, 17, items, 3.2, 5.5)
    group(15, 1, "ACID")
    column(15, ["Rest"], "INST DEL")
    side(2, 2, 17, ["Stop"], "RUN STOP")
    side(col(16) + 1, 1, 11.5, ["not", "used"], "RESTORE")
    side(col(16) + 1, 2, 11.5, ["Save"], "RETURN")
    below(12.5, 13.75, ["other", "way"], "SHIFT")
    below(13.75, 14.75, ["Choose", "⇧ up"], "CRSR")
    below(14.75, 15.85, ["Change", "⇧ left"], "CRSR")

def page(name, size, n, start, width, note):
    pw, ph = size
    head = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{pw}mm" height="{ph}mm" viewBox="0 0 {pw} {ph}" '
            'font-family="Helvetica, Arial, sans-serif">')
    dx, dy = (pw - width) / 2, 32
    return "\n".join([head, f'<rect width="{pw}" height="{ph}" fill="#fff"/>',
        f'<text x="10" y="12" font-size="4.5" font-weight="bold">kff {name} keyboard overlay, part {n} of 2</text>',
        f'<text x="10" y="19" font-size="3.4">{escape(note)}</text>',
        '<path d="M10 195v-4M10 193h100M110 195v-4" stroke="#000" stroke-width="0.4" fill="none"/>',
        '<text x="10" y="201" font-size="3.4">Print at 100 % (no scaling). This bar must measure 100 mm.</text>',
        f'<svg x="{dx:.2f}" y="{dy}" width="{width:.2f}" height="{H}" viewBox="{start:.2f} 0 {width:.2f} {H}">',
        f'<g fill="{ink}">', *art, '</g></svg></svg>']) + "\n"

def convert(svgs, *options):
    with tempfile.TemporaryDirectory() as tmp:
        files = [pathlib.Path(tmp, f"{n}.svg") for n in range(len(svgs))]
        for file, svg in zip(files, svgs):
            file.write_text(svg)
        subprocess.run(["rsvg-convert", *options, *files], check=True)

notes = ["Cut along the dashed lines. Keep the 10 mm extra at the right edge: part 2 goes on top of it.",
         "Cut the left edge exactly, lay it on part 1 so that the hole and the lines meet, and tape."]
parts = [(0, split + 10), (split, W - split)]
docs = pathlib.Path(__file__).parent

for name, draw in {"term": term, "music": music}.items():
    draw()
    stem = "keycard" if name == "term" else f"keycard-{name}"
    whole = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" '
             f'font-family="Helvetica, Arial, sans-serif"><g fill="{ink}">' + "".join(art) + "</g></svg>")
    # Landscape paper, width and height in mm.
    for paper, size in {"a4": (297, 210), "letter": (279.4, 215.9)}.items():
        pages = [page(name, size, n + 1, *part, note) for n, (part, note) in enumerate(zip(parts, notes))]
        convert(pages, "-f", "pdf", "-o", docs / f"{stem}-{paper}.pdf")
    convert([whole], "-w", "1600", "-o", docs / f"{stem}.png")
