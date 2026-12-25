//! `kff debug`: look into a running C64 program. The C64 side is in
//! `c64/debug.s`; everything beyond memory access happens here.

use crate::disasm::{self, Labels};
use crate::screenshot::{Picture, ALL_RAM};
use kff_core::block_on;
use kff_core::formats::Program;
use kff_core::serve::overlaps;
use kff_core::{petscii, Error, Port, Result};
use std::collections::BTreeSet;
use std::io::{BufRead, IsTerminal, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

pub const RESIDENT: &[u8] = include_bytes!("../c64/debug.prg");
/// Memory the C64 side needs for itself.
const RESERVED: Range<usize> = 0xce00..0xd000;
/// The saved registers, in the order of `Registers`, then $01 for access.
const REGISTERS: u16 = 0xce03;
const BANK: u16 = REGISTERS + 8;
const BRK: u8 = 0;

const NOT_STOPPING: &str = "the program does not stop. It has interrupts off or its own; \
     try the RESTORE key on the C64";

const HELP: &str = "\
Numbers are hexadecimal. ADDR can also be .LABEL or .LABEL+N, with --labels.
  stop              stop the program
  g [ADDR]          go on, or start at ADDR
  s [N]             run one instruction, or N (decimal); calls into ROM count as one
  n                 the same, but any call counts as one
  b [ADDR]          set a breakpoint, or list them
  del ADDR          remove a breakpoint
  wait [SECONDS]    wait until the program stops (seconds are decimal)
  r [REG=VALUE...]  show or change registers: a x y sp p pc
  d [ADDR [N]]      show N instructions (decimal), from the next one on
  m ADDR [END]      show memory
  w ADDR BYTE...    write memory
  type TEXT         type on the C64; \\n is RETURN
  text              show the text on the screen
  shot FILE.png     save a picture of the screen; replaces the file
  save FILE ADDR END   write memory to a PRG file
  q                 quit; the program goes on";

fn mistake<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Format(message.into()))
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Registers {
    a: u8,
    x: u8,
    y: u8,
    p: u8,
    pc: u16,
    sp: u8,
    /// $01
    port: u8,
}

impl Registers {
    fn from_bytes(b: &[u8]) -> Self {
        Registers {
            a: b[0],
            x: b[1],
            y: b[2],
            p: b[3],
            pc: u16::from_le_bytes([b[4], b[5]]),
            sp: b[6],
            port: b[7],
        }
    }

    fn to_bytes(self) -> [u8; 8] {
        let [low, high] = self.pc.to_le_bytes();
        [
            self.a, self.x, self.y, self.p, low, high, self.sp, self.port,
        ]
    }

    /// Whether the program sees ROM or I/O at an address, instead of RAM.
    fn hides_ram(&self, address: u16) -> bool {
        match address {
            0xa000..=0xbfff => self.port & 3 == 3,
            0xd000..=0xdfff => self.port & 3 != 0,
            0xe000..=0xffff => self.port & 2 != 0,
            _ => false,
        }
    }
}

pub struct Debugger<'a, P> {
    port: &'a mut P,
    timeout: Duration,
    stopped: bool,
    /// A request to stop is on its way.
    asked: bool,
    /// It hit a breakpoint, a BRK or RESTORE, and was not told to stop.
    by_itself: bool,
    pub labels: Labels,
    /// $01 for memory access, as the C64 has it now.
    bank: u8,
    registers: Registers,
    breakpoints: BTreeSet<u16>,
    /// The bytes that a BRK replaces while the program runs.
    replaced: Vec<(u16, u8)>,
    /// The start of a stop message.
    partial: Vec<u8>,
}

impl<'a, P: Port> Debugger<'a, P> {
    pub fn new(port: &'a mut P, timeout: Duration) -> Self {
        Debugger {
            port,
            timeout,
            stopped: false,
            asked: false,
            by_itself: false,
            labels: Labels::default(),
            bank: 0,
            registers: Registers::default(),
            breakpoints: BTreeSet::new(),
            replaced: Vec::new(),
            partial: Vec::new(),
        }
    }

    /// Waits until the freshly loaded C64 side runs.
    pub fn greet(&mut self) -> Result<()> {
        match block_on(self.port.read_byte(Some(self.timeout), "answer"))? {
            b'H' => Ok(()),
            b => Err(Error::Protocol(format!(
                "unexpected answer {b:#04x} from the C64"
            ))),
        }
    }

    // Memory

    fn send(&mut self, data: &[u8]) -> Result<()> {
        block_on(self.port.write_all(data, Some(self.timeout)))
    }

    fn read_as_is(&mut self, address: u16, length: usize) -> Result<Vec<u8>> {
        let [low, high] = address.to_le_bytes();
        let [length_low, length_high] = (length as u16).to_le_bytes();
        self.send(&[b'R', low, high, length_low, length_high])?;
        let mut data = vec![0; length];
        block_on(
            self.port
                .read_exact(&mut data, Some(self.timeout), "memory"),
        )?;
        Ok(data)
    }

    fn write_as_is(&mut self, address: u16, data: &[u8]) -> Result<()> {
        let mut out = vec![b'W'];
        out.extend_from_slice(&address.to_le_bytes());
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(data);
        self.send(&out)?;
        match block_on(self.port.read_byte(Some(self.timeout), "answer"))? {
            b'W' => Ok(()),
            _ => Err(Error::Protocol("the C64 did not store the memory".into())),
        }
    }

    fn switch(&mut self, bank: u8) -> Result<()> {
        if self.bank != bank {
            self.write_as_is(BANK, &[bank])?;
            self.bank = bank;
        }
        Ok(())
    }

    fn read(&mut self, address: u16, length: usize, bank: u8) -> Result<Vec<u8>> {
        self.switch(bank)?;
        let mut data = self.read_as_is(address, length)?;
        // The C64 changes $01 to read it.
        if let Some(b) = 1usize
            .checked_sub(usize::from(address))
            .and_then(|i| data.get_mut(i))
        {
            *b = self.registers.port;
        }
        Ok(data)
    }

    fn write(&mut self, address: u16, data: &[u8], bank: u8) -> Result<()> {
        let range = usize::from(address)..usize::from(address) + data.len();
        if range.start < 2 || range.end > 0x10000 || overlaps(&range, &RESERVED) {
            return mistake("cannot write to $0000, $0001, $CE00-$CFFF or past $FFFF");
        }
        self.switch(bank)?;
        self.write_as_is(address, data)
    }

    fn set_registers(&mut self, registers: Registers) -> Result<()> {
        self.write_as_is(REGISTERS, &registers.to_bytes())?;
        self.registers = registers;
        Ok(())
    }

    // Stop and go

    /// The reason if the program stops within `timeout`. What the program
    /// itself sends goes to stdout.
    fn next_stop(&mut self, timeout: Duration) -> Result<Option<u8>> {
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let mut byte = [0];
            if block_on(self.port.read(&mut byte, Some(left)))? == 0 {
                continue;
            }
            self.partial.push(byte[0]);
            match self.partial[..] {
                [27] | [27, 0] => {}
                [27, 0, reason] => {
                    self.partial.clear();
                    return Ok(Some(reason));
                }
                _ => {
                    let text = String::from_utf8_lossy(&self.partial).replace('\r', "\n");
                    self.partial.clear();
                    print!("{text}");
                    let _ = std::io::stdout().flush();
                }
            }
        }
    }

    /// Takes over after a stop: puts the replaced bytes back.
    fn take_over(&mut self, reason: u8) -> Result<()> {
        // If the program stopped by itself meanwhile, the C64 still answers
        // the request.
        if self.asked && (reason == 1 || reason == 2) {
            while self.next_stop(self.timeout)? != Some(3) {}
        }
        self.asked = false;
        self.by_itself = reason == 1 || reason == 2;
        self.stopped = true;
        let mut registers = Registers::from_bytes(&self.read_as_is(REGISTERS, 8)?);
        self.registers = registers;
        self.bank = registers.port;
        for (address, byte) in std::mem::take(&mut self.replaced) {
            // Unless the program has stored something else there.
            if self.read(address, 1, ALL_RAM)?[0] == BRK {
                self.write(address, &[byte], ALL_RAM)?;
            }
        }
        if reason == 1 {
            registers.pc = registers.pc.wrapping_sub(2);
            self.set_registers(registers)?;
        }
        Ok(())
    }

    /// Checks whether the program has stopped by itself.
    fn poll(&mut self, timeout: Duration) -> Result<bool> {
        if self.stopped {
            return Ok(true);
        }
        match self.next_stop(timeout)? {
            Some(reason) => self.take_over(reason).map(|()| true),
            None => Ok(false),
        }
    }

    pub fn stop(&mut self) -> Result<()> {
        if self.stopped {
            return Ok(());
        }
        if !self.asked {
            self.send(b"H")?;
            self.asked = true;
        }
        if self.poll(self.timeout)? {
            Ok(())
        } else {
            Err(Error::Timeout(NOT_STOPPING.into()))
        }
    }

    fn resume(&mut self, breakpoints: &[u16]) -> Result<()> {
        for &address in breakpoints {
            let byte = self.read(address, 1, ALL_RAM)?[0];
            self.write(address, &[BRK], ALL_RAM)?;
            self.replaced.push((address, byte));
        }
        self.send(b"G")?;
        self.stopped = false;
        Ok(())
    }

    /// Runs `f` with the program stopped, and lets it go on if it was running.
    fn paused<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.stopped {
            return f(self);
        }
        self.stop()?;
        let result = f(self);
        if self.by_itself {
            // At a breakpoint just now: not to be missed.
            self.show_registers()?;
        } else {
            self.go()?;
        }
        result
    }

    /// Where the program will be after the instruction at PC.
    fn following(&mut self) -> Result<u16> {
        let Registers {
            pc, p, sp, port, ..
        } = self.registers;
        let code = self.read(pc, 3.min(0x10000 - usize::from(pc)), port)?;
        let byte = |i: usize| code.get(i).copied().unwrap_or(0);
        let operand = u16::from_le_bytes([byte(1), byte(2)]);
        let opcode = byte(0);
        let next = pc.wrapping_add(disasm::length(opcode));
        let pull = |debugger: &mut Self, skip: u8| -> Result<u16> {
            let mut at = |n: u8| -> Result<u8> {
                let address = 0x100 | u16::from(sp.wrapping_add(skip + n));
                Ok(debugger.read(address, 1, port)?[0])
            };
            Ok(u16::from_le_bytes([at(1)?, at(2)?]))
        };
        let target = match opcode {
            0x20 if self.registers.hides_ram(operand) => next,
            0x20 | 0x4c => operand,
            0x60 => pull(self, 0)?.wrapping_add(1),
            0x40 => pull(self, 1)?,
            0x6c => {
                // The 6502 does not carry into the high byte.
                let high = operand & 0xff00 | operand.wrapping_add(1) & 0xff;
                u16::from_le_bytes([
                    self.read(operand, 1, port)?[0],
                    self.read(high, 1, port)?[0],
                ])
            }
            _ if opcode & 0x1f == 0x10 => {
                let flag = [0x80, 0x40, 0x01, 0x02][usize::from(opcode >> 6)];
                if (p & flag != 0) == (opcode & 0x20 != 0) {
                    next.wrapping_add_signed(i16::from(byte(1) as i8))
                } else {
                    next
                }
            }
            _ => next,
        };
        if self.registers.hides_ram(target) {
            return mistake(format!("cannot step into the ROM at ${target:04X}"));
        }
        Ok(target)
    }

    fn step(&mut self) -> Result<()> {
        let mut registers = self.registers;
        if self.read(registers.pc, 1, registers.port)?[0] == BRK {
            // Like the return from a BRK.
            registers.pc = registers.pc.wrapping_add(2);
            return self.set_registers(registers);
        }
        let target = self.following()?;
        self.resume(&[target])?;
        if self.poll(self.timeout)? {
            Ok(())
        } else {
            Err(Error::Timeout("the instruction does not end".into()))
        }
    }

    /// Like `step`, but a call into RAM also counts as one.
    fn next(&mut self) -> Result<()> {
        let Registers { pc, port, .. } = self.registers;
        if self.read(pc, 1, port)?[0] != 0x20 {
            return self.step();
        }
        let mut stops = self.breakpoints.clone();
        stops.remove(&pc);
        stops.insert(pc.wrapping_add(3));
        self.resume(&stops.into_iter().collect::<Vec<_>>())?;
        if self.poll(self.timeout)? {
            Ok(())
        } else {
            Err(Error::Timeout(
                "the call does not end; it still runs".into(),
            ))
        }
    }

    fn go(&mut self) -> Result<()> {
        let Registers { pc, port, .. } = self.registers;
        // A BRK at PC would stop it again at once.
        if self.breakpoints.contains(&pc) || self.read(pc, 1, port)?[0] == BRK {
            self.step()?;
        }
        let breakpoints: Vec<u16> = self.breakpoints.iter().copied().collect();
        self.resume(&breakpoints)
    }

    /// Lets the program go on, without breakpoints.
    fn leave(&mut self) -> Result<()> {
        if !self.stopped && self.replaced.is_empty() {
            return Ok(());
        }
        self.stop()?;
        self.breakpoints.clear();
        self.go()
    }

    /// Stores a program and types the command that starts it.
    pub fn load(&mut self, program: &Program) -> Result<()> {
        self.stop()?;
        let start = u16::from_le_bytes([program.data[0], program.data[1]]);
        let data = &program.data[2..];
        // In parts: each has its own timeout, and VICE is slow.
        for (i, part) in data.chunks(4096).enumerate() {
            self.write(start.wrapping_add((4096 * i) as u16), part, ALL_RAM)?;
        }
        let command = if start == 0x0801 {
            // The end of the program, for BASIC.
            let end = (usize::from(start) + data.len()) as u16;
            self.write(0x2d, &end.to_le_bytes(), ALL_RAM)?;
            "RUN\r".to_string()
        } else {
            format!("SYS{start}\r")
        };
        self.write(0x0277, command.as_bytes(), ALL_RAM)?;
        self.write(0xc6, &[command.len() as u8], ALL_RAM)
    }

    // Commands

    fn show_registers(&mut self) -> Result<()> {
        let r = self.registers;
        let flags: String = "NV-BDIZC"
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if r.p << i & 0x80 != 0 {
                    c
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        let length = (0x10000 - usize::from(r.pc)).min(3);
        let code = self.read(r.pc, length, r.port)?;
        let place = self.labels.name(r.pc);
        let place = place.map_or(String::new(), |l| format!(".{l}: "));
        println!(
            "PC {:04X}  A {:02X}  X {:02X}  Y {:02X}  SP {:02X}  P {flags}  $01 {:02X}  next: {place}{}",
            r.pc,
            r.a,
            r.x,
            r.y,
            r.sp,
            r.port,
            self.labels.instruction(r.pc, &code)
        );
        Ok(())
    }

    fn change_registers(&mut self, changes: &[&str]) -> Result<()> {
        let mut r = self.registers;
        for change in changes {
            let Some((name, value)) = change.split_once('=') else {
                return mistake("give registers as NAME=VALUE");
            };
            if name.eq_ignore_ascii_case("pc") {
                r.pc = self.labels.address(value)?;
                continue;
            }
            let value = byte(value)?;
            match name.to_ascii_lowercase().as_str() {
                "a" => r.a = value,
                "x" => r.x = value,
                "y" => r.y = value,
                "p" => r.p = value,
                "sp" => r.sp = value,
                _ => return mistake(format!("no register {name:?}")),
            }
        }
        self.set_registers(r)
    }

    fn show_code(&mut self, start: Option<u16>, count: usize) -> Result<()> {
        let (start, code) = self.paused(|d| {
            let start = start.unwrap_or(d.registers.pc);
            let length = (3 * count).min(0x10000 - usize::from(start));
            Ok((start, d.read(start, length, d.registers.port)?))
        })?;
        let mut at = 0;
        for _ in 0..count {
            let Some(&opcode) = code.get(at) else { break };
            let end = (at + usize::from(disasm::length(opcode))).min(code.len());
            let address = start.wrapping_add(at as u16);
            if let Some(label) = self.labels.name(address) {
                println!(".{label}:");
            }
            let hex: Vec<String> = code[at..end].iter().map(|b| format!("{b:02X}")).collect();
            let text = self.labels.instruction(address, &code[at..end]);
            println!("{address:04X}  {:<8}  {text}", hex.join(" "));
            at = end;
        }
        Ok(())
    }

    /// Puts text in the keyboard buffer of the KERNAL, which has 10 places.
    fn type_text(&mut self, text: &str) -> Result<()> {
        let keys: Vec<u8> = text.replace("\\n", "\n").bytes().collect();
        if !text.is_ascii() {
            return mistake("only ASCII text");
        }
        for part in keys.chunks(10) {
            let part: Vec<u8> = part.iter().map(|&b| petscii::from_ascii(b)).collect();
            let end = Instant::now() + self.timeout;
            loop {
                let typed = self.paused(|d| {
                    let empty = d.read(0xc6, 1, ALL_RAM)?[0] == 0;
                    if empty {
                        d.write(0x0277, &part, ALL_RAM)?;
                        d.write(0xc6, &[part.len() as u8], ALL_RAM)?;
                    }
                    Ok(empty)
                })?;
                if typed {
                    break;
                }
                if self.stopped {
                    return mistake("the program is stopped, and earlier keys still wait for it");
                }
                if Instant::now() > end {
                    return Err(Error::Timeout(
                        "the program does not read the keyboard".into(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Ok(())
    }

    fn show_memory(&mut self, start: u16, end: u16) -> Result<()> {
        let length = length(start, end)?;
        let data = self.paused(|d| d.read(start, length, d.registers.port))?;
        for (row, bytes) in data.chunks(16).enumerate() {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
            let text: String = bytes
                .iter()
                .map(|&b| match petscii::to_char(b) {
                    '?' if b != b'?' => '.',
                    c => c,
                })
                .collect();
            println!(
                "{:04X}  {:<47}  {text}",
                usize::from(start) + 16 * row,
                hex.join(" ")
            );
        }
        Ok(())
    }

    /// Runs a command. False ends the session.
    fn execute(&mut self, line: &str) -> Result<bool> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((command, arguments)) = words.split_first() else {
            return Ok(true);
        };
        match (command.to_ascii_lowercase().as_str(), arguments) {
            ("q" | "quit", []) => return Ok(false),
            ("h" | "help" | "?", []) => println!("{HELP}"),
            ("stop", []) => {
                self.stop()?;
                self.show_registers()?;
            }
            ("g", at @ ([] | [_])) => {
                if let [at] = at {
                    let pc = self.labels.address(at)?;
                    self.stop()?;
                    self.set_registers(Registers {
                        pc,
                        ..self.registers
                    })?;
                }
                if !self.stopped {
                    return mistake("the program is running");
                }
                self.go()?;
            }
            ("s" | "n", count @ ([] | [_])) => {
                if !self.stopped {
                    return mistake("the program is running; stop it first");
                }
                for _ in 0..decimal(count, 1)? {
                    if command.eq_ignore_ascii_case("n") {
                        self.next()?;
                    } else {
                        self.step()?;
                    }
                    self.show_registers()?;
                }
            }
            ("d", []) => self.show_code(None, 16)?,
            ("d", [start, count @ ..]) if count.len() < 2 => {
                let start = self.labels.address(start)?;
                self.show_code(Some(start), decimal(count, 16)?)?;
            }
            ("type", [_, ..]) => {
                let text = line.trim_start()[command.len()..].trim_end_matches(['\r', '\n']);
                self.type_text(&text[1..])?;
            }
            ("text", []) => {
                let picture =
                    self.paused(|d| Picture::take(|at, length, bank| d.read(at, length, bank)))?;
                match picture.text() {
                    Some(text) => println!("{text}"),
                    None => return mistake("the screen shows a bitmap; use `shot`"),
                }
            }
            ("b", []) => {
                for address in &self.breakpoints {
                    println!("{address:04X}");
                }
            }
            ("b", [at]) => {
                let at = self.labels.address(at)?;
                if at < 2 || overlaps(&(at.into()..usize::from(at) + 1), &RESERVED) {
                    return mistake("cannot stop there");
                }
                self.paused(|d| {
                    d.breakpoints.insert(at);
                    if d.registers.hides_ram(at) {
                        eprintln!("the program sees ROM or I/O there now; only RAM can stop it");
                    }
                    Ok(())
                })?;
            }
            ("del", [at]) => {
                let at = self.labels.address(at)?;
                if !self.breakpoints.contains(&at) {
                    return mistake("no breakpoint there");
                }
                self.paused(|d| {
                    d.breakpoints.remove(&at);
                    Ok(())
                })?;
            }
            ("wait", seconds @ ([] | [_])) => {
                let limit = match seconds {
                    [s] => Duration::from_secs(
                        s.parse::<u32>()
                            .map_err(|_| Error::Format(format!("{s:?} is not a number")))?
                            .into(),
                    ),
                    _ => self.timeout,
                };
                if !self.poll(limit)? {
                    return Err(Error::Timeout("the program did not stop".into()));
                }
                self.show_registers()?;
            }
            ("r", changes) => {
                if changes.is_empty() {
                    self.paused(Self::show_registers)?;
                } else {
                    self.paused(|d| d.change_registers(changes))?;
                }
            }
            ("m", [start]) => {
                let start = self.labels.address(start)?;
                self.show_memory(start, start.saturating_add(0x7f))?;
            }
            ("m", [start, end]) => {
                self.show_memory(self.labels.address(start)?, self.labels.address(end)?)?
            }
            ("w", [start, bytes @ ..]) if !bytes.is_empty() => {
                let start = self.labels.address(start)?;
                let bytes = bytes.iter().map(|b| byte(b)).collect::<Result<Vec<_>>>()?;
                self.paused(|d| d.write(start, &bytes, d.registers.port))?;
            }
            ("save", [file, start, end]) => {
                let (start, end) = (self.labels.address(start)?, self.labels.address(end)?);
                let length = length(start, end)?;
                crate::refuse_overwrite(Path::new(file), false)?;
                let mut data = start.to_le_bytes().to_vec();
                data.extend(self.paused(|d| d.read(start, length, d.registers.port))?);
                crate::write_file(Path::new(file), &data)?;
            }
            ("shot", [file]) => {
                if !file.to_ascii_lowercase().ends_with(".png") {
                    return mistake("the name has to end with .png");
                }
                let picture =
                    self.paused(|d| Picture::take(|at, length, bank| d.read(at, length, bank)))?;
                crate::write_file(Path::new(file), &picture.png())?;
            }
            _ => return mistake(format!("cannot do {line:?}; `h` lists the commands")),
        }
        Ok(true)
    }

    /// Runs commands from stdin until `q` or its end. In a script, the first
    /// error ends the session too.
    pub fn session(&mut self) -> Result<()> {
        let script = !std::io::stdin().is_terminal();
        let (sender, input) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(|l| l.ok()) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let result = loop {
            if !self.stopped && self.poll(Duration::from_millis(20))? {
                self.show_registers()?;
            }
            let line = match input.try_recv() {
                Ok(line) => line,
                Err(TryRecvError::Disconnected) => break Ok(()),
                Err(TryRecvError::Empty) => {
                    if self.stopped {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    continue;
                }
            };
            match self.execute(&line) {
                Ok(true) => {}
                Ok(false) => break Ok(()),
                Err(e) if script => break Err(e),
                Err(e) => eprintln!("error: {e}"),
            }
        };
        let left = self.leave();
        result.and(left)
    }
}

/// The count in the first argument, if there is one.
fn decimal(arguments: &[&str], default: usize) -> Result<usize> {
    match arguments {
        [text] => match text.parse() {
            Ok(n @ 1..=10_000) => Ok(n),
            _ => mistake(format!("{text:?} is not a number from 1 to 10000")),
        },
        _ => Ok(default),
    }
}

fn byte(text: &str) -> Result<u8> {
    u8::from_str_radix(text.trim_start_matches('$'), 16)
        .map_err(|_| Error::Format(format!("{text:?} is not a hexadecimal byte")))
}

/// Bytes from `start` to `end`, both included.
fn length(start: u16, end: u16) -> Result<usize> {
    if end < start {
        return mistake("the end is before the start");
    }
    Ok(usize::from(end - start) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The C64 side, with memory but without a processor: the program stops
    /// at the first BRK from `pc` on.
    struct Fake {
        memory: Vec<u8>,
        out: std::collections::VecDeque<u8>,
        /// Bytes of a write that are still to come.
        running: bool,
    }

    impl Port for Fake {
        async fn read(&mut self, buf: &mut [u8], _: Option<Duration>) -> Result<usize> {
            let n = buf.len().min(self.out.len());
            for (slot, b) in buf.iter_mut().zip(self.out.drain(..n)) {
                *slot = b;
            }
            Ok(n)
        }

        async fn write_all(&mut self, data: &[u8], _: Option<Duration>) -> Result<()> {
            let word = |i: usize| usize::from(u16::from_le_bytes([data[i], data[i + 1]]));
            match data[0] {
                b'H' if self.running => {
                    self.running = false;
                    self.out.extend([27, 0, 0]);
                }
                b'H' => self.out.extend([27, 0, 3]),
                b'R' => self.out.extend(&self.memory[word(1)..word(1) + word(3)]),
                b'W' => {
                    self.memory[word(1)..word(1) + word(3)].copy_from_slice(&data[5..]);
                    self.out.push_back(b'W');
                }
                b'G' => {
                    let at = usize::from(REGISTERS) + 4;
                    let pc =
                        usize::from(u16::from_le_bytes([self.memory[at], self.memory[at + 1]]));
                    self.running = true;
                    if let Some(n) = self.memory[pc..0x2000].iter().position(|&b| b == BRK) {
                        let after = ((pc + n + 2) as u16).to_le_bytes();
                        self.memory[at..at + 2].copy_from_slice(&after);
                        self.running = false;
                        self.out.extend(b"hi");
                        self.out.extend([27, 0, 1]);
                    }
                }
                _ => panic!("unknown command"),
            }
            Ok(())
        }
    }

    fn fake() -> Fake {
        let mut memory = vec![0xea; 0x10000];
        let registers = Registers {
            pc: 0x1000,
            sp: 0xf0,
            port: 0x37,
            ..Registers::default()
        };
        memory[usize::from(REGISTERS)..][..8].copy_from_slice(&registers.to_bytes());
        Fake {
            memory,
            out: Default::default(),
            running: true,
        }
    }

    const T: Duration = Duration::from_millis(50);

    #[test]
    fn breakpoints_stop_and_leave_no_trace() {
        let mut c64 = fake();
        let mut d = Debugger::new(&mut c64, T);
        d.stop().unwrap();
        for line in ["b 1010", "b 1020", "g", "wait"] {
            assert!(d.execute(line).unwrap());
        }
        assert_eq!(d.registers.pc, 0x1010);
        // Goes on past the breakpoint it is at.
        d.execute("g").unwrap();
        d.execute("wait").unwrap();
        assert_eq!(d.registers.pc, 0x1020);
        d.execute("s").unwrap();
        assert_eq!(d.registers.pc, 0x1021);
        d.leave().unwrap();
        assert!(c64.running);
        assert!(!c64.memory[0x1000..0x2000].contains(&BRK));
    }

    #[test]
    fn a_pause_does_not_miss_a_breakpoint() {
        let mut c64 = fake();
        let mut d = Debugger::new(&mut c64, T);
        d.stop().unwrap();
        d.execute("b 1010").unwrap();
        d.execute("g").unwrap(); // stops at once, before anyone looks
        d.execute("m 1000").unwrap();
        assert!(d.stopped);
        d.execute("wait").unwrap();
        assert_eq!(d.registers.pc, 0x1010);
    }

    #[test]
    fn typing_uses_the_keyboard_buffer() {
        let mut c64 = fake();
        c64.memory[0xc6] = 0;
        let mut d = Debugger::new(&mut c64, T);
        d.execute("type  list\\n").unwrap();
        assert!(!d.stopped);
        assert_eq!(c64.memory[0xc6], 6);
        assert_eq!(&c64.memory[0x0277..0x027d], b" LIST\r");
        let mut d = Debugger::new(&mut c64, T);
        assert!(d.execute("type x").is_err()); // nobody reads the first keys
    }

    #[test]
    fn next_instruction() {
        let mut c64 = fake();
        let mut d = Debugger::new(&mut c64, T);
        d.stop().unwrap();
        let mut follow = |code: &[u8], p: u8| {
            d.write(0x1000, code, 0x37).unwrap();
            d.registers.p = p;
            d.following().ok()
        };
        assert_eq!(follow(&[0xa9, 0], 0), Some(0x1002)); // LDA #
        assert_eq!(follow(&[0xd0, 0xfe], 0), Some(0x1000)); // BNE
        assert_eq!(follow(&[0xd0, 0xfe], 2), Some(0x1002));
        assert_eq!(follow(&[0xb0, 0x10], 1), Some(0x1012)); // BCS
        assert_eq!(follow(&[0x10, 0x10], 0x80), Some(0x1002)); // BPL
        assert_eq!(follow(&[0x70, 0x10], 0x40), Some(0x1012)); // BVS
        assert_eq!(follow(&[0x20, 0x00, 0x12], 0), Some(0x1200)); // JSR
        assert_eq!(follow(&[0x20, 0xd2, 0xff], 0), Some(0x1003)); // into ROM
        assert_eq!(follow(&[0x4c, 0x31, 0xea], 0), None);
        d.write(0x01f1, &[0x33, 0x12, 0x15], 0x37).unwrap();
        let mut follow = |code: &[u8]| {
            d.write(0x1000, code, 0x37).unwrap();
            d.following().unwrap()
        };
        assert_eq!(follow(&[0x60]), 0x1234); // RTS
        assert_eq!(follow(&[0x40]), 0x1512); // RTI
        assert_eq!(follow(&[0x6c, 0xf1, 0x01]), 0x1233); // JMP ()
    }

    #[test]
    fn lengths() {
        let of = |n: u16| (0..=255u8).filter(|&o| disasm::length(o) == n).count();
        assert_eq!((of(1), of(2), of(3)), (47, 128, 81));
        for (opcode, n) in [
            (0xa2, 2),
            (0xb9, 3),
            (0x99, 3),
            (0xb1, 2),
            (0x0a, 1),
            (0x6c, 3),
        ] {
            assert_eq!(disasm::length(opcode), n, "{opcode:02x}");
        }
    }

    #[test]
    fn protects_itself_and_types_the_start() {
        let mut c64 = fake();
        let mut d = Debugger::new(&mut c64, T);
        d.stop().unwrap();
        assert!(d.execute("w cdff 1 2").is_err());
        assert!(d.execute("w ffff 1 2").is_err());
        assert!(d.execute("b ce10").is_err());
        d.load(&Program {
            name: [0xa0; 16],
            data: vec![0x01, 0x08, 1, 2, 3],
        })
        .unwrap();
        assert_eq!(c64.memory[0x2d..0x2f], [0x04, 0x08]);
        assert_eq!(c64.memory[0x277..0x27b], *b"RUN\r");
        assert_eq!(c64.memory[0xc6], 4);
    }
}
