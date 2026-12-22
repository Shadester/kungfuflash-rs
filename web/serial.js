// Web Serial wrapper with the read/write methods the WASM code expects.

const FILTER = { usbVendorId: 0x0483, usbProductId: 0x5740 };
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

function withTimeout(promise, ms, message) {
  if (ms < 0) return promise;
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(message)), ms);
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

export class Serial {
  constructor({ onData, onClose }) {
    this.onData = onData;
    this.onClose = onClose;
    this.port = null;
    this.queue = [];
    this.wake = null;
    this.busy = false;
    this.failure = null;
  }

  static request() {
    return navigator.serial.requestPort({ filters: [FILTER] });
  }

  async open(port) {
    await port.open({ baudRate: 115200, bufferSize: 65536 });
    this.port = port;
    this.queue = [];
    this.failure = null;
    this.writer = port.writable.getWriter();
    this.reader = port.readable.getReader();
    this.pumping = this.pump(this.reader);
  }

  // Data goes to the running transfer, or to the monitor when idle.
  async pump(reader) {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        if (this.busy) {
          this.queue.push(value);
          this.wake?.();
        } else {
          this.onData(value);
        }
      }
    } catch (error) {
      this.failure = error;
    } finally {
      reader.releaseLock();
    }
    if (this.reader === reader) {
      // The device went away without us closing it.
      this.failure ??= new Error("the port closed");
      this.wake?.();
      await this.close();
      this.onClose();
    }
  }

  async read(max, timeoutMs) {
    if (!this.queue.length && !this.failure) {
      let timer;
      await new Promise((resolve) => {
        this.wake = resolve;
        if (timeoutMs >= 0) timer = setTimeout(resolve, timeoutMs);
      });
      this.wake = null;
      clearTimeout(timer);
    }
    if (this.failure) throw this.failure;
    const chunk = this.queue.shift();
    if (!chunk) return new Uint8Array(0);
    if (chunk.length <= max) return chunk;
    this.queue.unshift(chunk.subarray(max));
    return chunk.subarray(0, max);
  }

  async write(data, timeoutMs) {
    if (this.failure) throw this.failure;
    // In pieces, so the timeout measures stalls and Cancel is noticed.
    for (let at = 0; at < data.length; at += 512) {
      await withTimeout(
        this.writer.write(data.slice(at, at + 512)),
        timeoutMs,
        "the C64 stopped accepting data",
      );
      if (this.failure) throw this.failure;
    }
  }

  begin() {
    this.queue = [];
    this.failure = null;
    this.busy = true;
  }

  end() {
    this.busy = false;
    this.queue.splice(0).forEach(this.onData);
  }

  cancel() {
    this.failure = new Error("cancelled");
    this.writer?.abort().catch(() => {});
    this.wake?.();
  }

  async close() {
    const { port, reader, writer } = this;
    if (!port) return;
    this.port = this.reader = this.writer = null;
    await reader.cancel().catch(() => {});
    await this.pumping?.catch(() => {});
    await writer.abort().catch(() => {});
    writer.releaseLock();
    await port.close().catch(() => {});
  }

  // Setting 1200 baud restarts the cartridge, which re-enumerates the port.
  async reset() {
    const info = this.port.getInfo();
    const old = this.port;
    await this.close();
    await old.open({ baudRate: 1200 });
    await sleep(300);
    await old.close().catch(() => {});
    for (let attempt = 0; attempt < 30; attempt++) {
      await sleep(400);
      const ports = await navigator.serial.getPorts();
      for (const port of ports) {
        const found = port.getInfo();
        if (found.usbVendorId !== info.usbVendorId) continue;
        try {
          await this.open(port);
          return;
        } catch {
          // Still restarting.
        }
      }
    }
    throw new Error("the cartridge did not come back; press Connect");
  }
}
