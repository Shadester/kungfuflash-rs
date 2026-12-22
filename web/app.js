import init, * as kff from "./pkg/kff_web.js";
import { Serial } from "./serial.js";

const $ = (id) => document.getElementById(id);
const LOG_LIMIT = 1 << 20;
// The helper is downloaded from upstream, not shipped here. The pinned commit
// and hash make sure that the C64 only ever gets this exact file.
const HELPER_URL =
  "https://codeberg.org/api/v1/repos/KimJorgensen/KungFuFlash/raw/3rd_party/ef3utils/ef3usb.prg" +
  "?ref=c531db3779295cda2582294aabb6c3ff654b1e48";
const HELPER_SHA256 = "521370467c1b6dd31a6cf5845e93c15946eb3593135e8056d6d3f8b6cb2ad391";

let file = null; // { name, data }
let working = false;
let log = [];
let logSize = 0;

const serial = new Serial({
  onData: receive,
  onClose: () => {
    status("Disconnected");
    update();
  },
});

function status(text, isError = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", isError);
}

function update() {
  const connected = Boolean(serial.port);
  for (const el of document.querySelectorAll("[data-needs]")) {
    el.disabled = working || !connected || (el.dataset.needs === "file" && !file);
  }
  $("connect").textContent = connected ? "Disconnect" : "Connect";
  $("connect").disabled = working || !("serial" in navigator);
  $("cancel").hidden = !working;
}

// ---- monitor ----

function render(bytes) {
  switch ($("view").value) {
    case "hex":
      return Array.from(bytes, (b) => b.toString(16).padStart(2, "0") + " ").join("");
    case "petscii":
      return kff.petsciiToText(bytes);
    default:
      return new TextDecoder().decode(bytes);
  }
}

function append(text) {
  const out = $("output");
  const atEnd = out.scrollTop + out.clientHeight >= out.scrollHeight - 4;
  out.append(text);
  while (out.textContent.length > 100_000 && out.childNodes.length > 1) out.firstChild.remove();
  if (atEnd) out.scrollTop = out.scrollHeight;
}

function receive(bytes) {
  log.push(bytes);
  logSize += bytes.length;
  while (logSize > LOG_LIMIT && log.length > 1) logSize -= log.shift().length;
  append(render(bytes));
}

// ---- transfers ----

function onEvent(kind, text, done, total) {
  const bar = $("progress");
  if (kind === "progress") {
    bar.hidden = false;
    if (total) {
      bar.max = total;
      bar.value = done;
    } else {
      bar.removeAttribute("value");
      status(`${done} bytes received`);
    }
  } else {
    status(kind === "waiting" ? `Waiting: ${text}` : text);
  }
}

async function transfer(label, action) {
  if (working) return;
  working = true;
  update();
  status(`${label}...`);
  serial.begin();
  try {
    await action();
    status(`${label}: done`);
  } catch (error) {
    status(`${label}: ${error.message}`, true);
    // A cancelled write leaves the stream unusable.
    if (error.message.includes("cancelled")) await serial.close();
  } finally {
    serial.end();
    working = false;
    $("progress").hidden = true;
    update();
  }
}

function download(name, bytes) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([bytes]));
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
}

async function readFile(source) {
  return { name: source.name, data: new Uint8Array(await source.arrayBuffer()) };
}

async function downloadHelper() {
  const response = await fetch(HELPER_URL, { signal: AbortSignal.timeout(20_000) });
  if (!response.ok) throw new Error(`download failed (HTTP ${response.status})`);
  const data = new Uint8Array(await response.arrayBuffer());
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  const hex = Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join("");
  if (hex !== HELPER_SHA256) throw new Error("the downloaded helper is not the expected file");
  return data;
}

/** Calls `use` with a chosen file, then clears the picker so it can be reused. */
function onPick(id, use) {
  $(id).addEventListener("change", async (event) => {
    const chosen = event.target.files[0];
    event.target.value = "";
    if (chosen) await use(await readFile(chosen));
  });
}

const run = (entry) =>
  transfer(`Run ${entry ?? file.name}`, () => kff.run(serial, file.name, file.data, entry, onEvent));

async function choose(source) {
  file = await readFile(source);
  $("file-name").textContent = file.name;
  $("loaded").hidden = false;
  const table = $("entries");
  table.replaceChildren();
  if (/\.(d64|d71|d81|t64)$/i.test(file.name)) {
    try {
      for (const entry of kff.listFiles(file.name, file.data)) {
        const row = table.insertRow();
        row.insertCell().textContent = entry.blocks;
        row.insertCell().textContent = entry.name;
        row.insertCell().textContent = entry.type;
        const cell = row.insertCell();
        if (entry.runnable) {
          const button = document.createElement("button");
          button.textContent = "Run";
          button.dataset.needs = "port";
          button.addEventListener("click", () => run(entry.name));
          cell.append(button);
        }
      }
    } catch (error) {
      file = null;
      $("loaded").hidden = true;
      status(error.message, true);
    }
  }
  update();
}

// ---- wiring ----

async function connect() {
  if (serial.port) {
    await serial.close();
    status("Disconnected");
  } else {
    try {
      await serial.open(await Serial.request());
      status("Connected");
    } catch (error) {
      if (error.name !== "NotFoundError") status(error.message, true);
    }
  }
  update();
}

function wire() {
  $("connect").addEventListener("click", connect);
  $("reset").addEventListener("click", () => transfer("Reset", () => serial.reset()));
  $("cancel").addEventListener("click", () => serial.cancel());

  $("file").addEventListener("change", (e) => e.target.files[0] && choose(e.target.files[0]));
  const drop = $("drop");
  drop.addEventListener("dragover", (e) => {
    e.preventDefault();
    drop.classList.add("over");
  });
  drop.addEventListener("dragleave", () => drop.classList.remove("over"));
  drop.addEventListener("drop", (e) => {
    e.preventDefault();
    drop.classList.remove("over");
    if (e.dataTransfer.files[0]) choose(e.dataTransfer.files[0]);
  });
  $("run").addEventListener("click", () => run(undefined));

  $("send").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (working || !serial.port) return;
    const text = $("input").value + "\n";
    const petscii = $("view").value === "petscii";
    const bytes = petscii ? kff.textToPetscii(text) : new TextEncoder().encode(text);
    try {
      await serial.write(bytes, 5000);
      $("input").value = "";
    } catch (error) {
      status(error.message, true);
    }
  });
  $("view").addEventListener("change", () => {
    $("output").textContent = log.map(render).join("");
  });
  $("save-log").addEventListener("click", () => download("kff-log.bin", new Blob(log)));
  $("clear").addEventListener("click", () => {
    log = [];
    logSize = 0;
    $("output").textContent = "";
  });

  $("start-helper").addEventListener("click", () =>
    transfer("Start helper", async () =>
      kff.run(serial, "ef3usb.prg", await downloadHelper(), undefined, onEvent)));
  onPick("helper", (f) =>
    transfer("Start helper", () => kff.run(serial, f.name, f.data, undefined, onEvent)));
  $("execute").addEventListener("click", () =>
    transfer("Run through helper", () => kff.execute(serial, file.name, file.data, onEvent)));
  $("copy").addEventListener("click", () =>
    transfer("Copy to drive", () => kff.copy(serial, file.name, file.data, onEvent)));
  $("xfer").addEventListener("click", () =>
    transfer("Receive files", () => kff.xfer(serial, $("p00").checked, download, onEvent)));
  onPick("disk-file", (f) => {
    if (!confirm(`Overwrite the floppy in the C64 drive with ${f.name}?`)) return;
    return transfer("Write disk", () =>
      kff.writeDisk(serial, f.data, $("kernal").checked, $("verify").checked, onEvent));
  });
  $("read-disk").addEventListener("click", () =>
    transfer("Read disk", async () => {
      const format = $("disk-format").value;
      const image = await kff.readDisk(serial, format, $("kernal").checked, onEvent);
      download(format === "d81" ? "disk.d81" : "disk.d64", image);
    }));
  $("format").addEventListener("click", () => {
    if (!confirm("Erase the floppy in the C64 drive?")) return;
    transfer("Format", () => kff.formatDisk(serial, $("disk-format").value === "d64-40"));
  });
  onPick("tap-file", (f) => transfer("Write tape", () => kff.tapWrite(serial, f.data, onEvent)));
  $("tap-read").addEventListener("click", () =>
    transfer("Read tape", async () => download("tape.tap", await kff.tapRead(serial, onEvent))));
  $("test").addEventListener("click", () =>
    transfer("Test link (restart the C64 afterwards)", () => kff.testLink(serial, onEvent)));
}

await init();
wire();
if (!("serial" in navigator)) $("unsupported").hidden = false;
update();
