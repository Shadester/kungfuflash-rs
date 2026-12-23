# kungfuflash-rs

Rust tools for the Kung Fu Flash C64 cartridge over USB serial. See README.md.

## Driving a real cartridge

```sh
cargo build --release          # binary: target/release/kff
kff --json ports               # empty list: ask the user to connect it
kff reset                      # needed after a program was started
kff run prog.prg --monitor --petscii --duration 10
```

- Always give `monitor` and `run --monitor` a `--duration`, or they never end.
- `--json` puts `{"ok":…}` on stdout. Messages and progress go to stderr.
- A launcher timeout means the C64 is not showing the launcher: `kff reset`.
- `write-disk --yes` and `format --yes` destroy a real floppy. Ask the user first.
- `xfer`, `tap-write` and `tap-read` wait for the user to act on the C64.

## Working on the code

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo clippy -p kff-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --all
./build-web.sh                 # web/pkg, needed to open web/index.html
```

- Protocol logic lives once, in `kff-core`, as async over the `Port` trait. The
  CLI's futures are always ready (`port::block_on`); the browser's really wait.
- The wire format must match the C64 side: `ef3usb.tas` and `ef3usb.c` in the
  upstream repository on Codeberg (`KimJorgensen/KungFuFlash`,
  `3rd_party/ef3utils/Src`). Do not change bytes without checking there.
- Data from disk images and from the C64 is untrusted: check bounds, and keep
  file names through `petscii::safe_file_name`.
- `kff term`: rebuild `crates/kff-cli/c64/term.prg` after editing `term.s` (see
  README). `--asm-define ACIA` builds it for VICE, used with `term --no-load`.
- Release: set the version in `Cargo.toml`, then push a `vX.Y.Z` tag.
- Tests use a fake C64 (`crates/kff-core/tests/protocol.rs`). `--baud 0` lets the
  CLI talk to a pseudo terminal.
