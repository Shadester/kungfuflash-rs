[← README](../README.md)

# Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

`crates/kff-core` holds the protocol, the file formats and what `kff` and the web
page share, with no I/O of its own.
`crates/kff-cli` adds the serial port and `crates/kff-web` the browser bindings.

The programs for the C64 are in [`crates/kff-cli/c64`](../crates/kff-cli/c64), as source
and built. After a change, rebuild them with [cc65](https://cc65.github.io); each
file has its command at the top. For `term.s` or `help.txt`, also rebuild the one for
`--vice`:

```sh
cd crates/kff-cli/c64
cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ term.s -o term.prg && rm term.o
cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ --asm-define ACIA term.s -o term-vice.prg && rm term.o
```
