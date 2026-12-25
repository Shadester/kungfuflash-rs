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
let picture = null;
let sid = null; // { tune, song }
let sidStarted = null; // when the song that plays began
let acid = null;
// Which of our programs the C64 runs: "show", "sid" or "acid". "unknown" is
// something that only a reset ends; null may be the launcher.
let running = null;
let working = false;
let log = [];
let logSize = 0;

const serial = new Serial({
  onData: receive,
  onClose: () => {
    status("Disconnected");
    running = null;
    update();
  },
});

function status(text, isError = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", isError);
}

function update() {
  if (running === null) sidStarted = null;
  showTime();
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
  if (running === "sid") {
    // Keys on the C64, not text.
    const key = String.fromCharCode(bytes.at(-1));
    if (key === "N") changeSong(1);
    if (key === "P") changeSong(-1);
    return;
  }
  if (!log.length) $("monitor").open = true;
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
    if (error.message.includes("cancelled")) {
      await serial.close();
      running = null;
    }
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
  transfer(`Run ${entry ?? file.name}`, async () => {
    sidStarted = null;
    running = "unknown";
    await kff.run(serial, file.name, file.data, entry, onEvent);
  });

// ---- pictures, SID files and the bass line ----

/** Calls `action(again)`. `again` says that the C64 runs `program` already. */
async function play(program, action, returns = true) {
  const again = running === program;
  sidStarted = null;
  if (running && !again) await serial.reset();
  running = "unknown"; // also if this fails
  await action(again);
  if (returns) running = program;
  if (program === "sid") sidStarted = Date.now();
}

function showTime() {
  const seconds = Math.floor((Date.now() - sidStarted) / 1000);
  const time = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  $("sid-time").textContent = sidStarted === null ? "" : time;
}

function convert() {
  picture?.free();
  picture = null;
  picture = new kff.Picture(file.data, $("mode").value);
  const pixels = picture.preview();
  $("preview").hidden = !pixels;
  $("no-preview").hidden = Boolean(pixels);
  if (pixels) {
    const image = new ImageData(new Uint8ClampedArray(pixels), 320, 200);
    $("preview").getContext("2d").putImageData(image, 0, 0);
  }
}

function showSong() {
  $("sid-song").textContent = `Song ${sid.song} of ${sid.tune.songs}`;
}

const playSong = () =>
  transfer(`Song ${sid.song} of ${sid.tune.songs}`, () =>
    play("sid", (again) => sid.tune.play(serial, sid.song, again, onEvent), sid.tune.returns));

function changeSong(by) {
  if (working || !sid) return;
  const song = sid.song + by;
  if (song < 1 || song > sid.tune.songs) return;
  sid.song = song;
  showSong();
  playSong();
}

/** Shows the part of the page for this kind of file. */
async function choose(source) {
  const chosen = await readFile(source);
  const program = /\.(prg|p00|d64|d71|d81|t64)$/i.test(chosen.name);
  const tune = /\.sid$/i.test(chosen.name);
  if (working && !program) return; // it may be in use
  for (const id of ["loaded", "picture", "sid"]) $(id).hidden = true;
  file = null;
  try {
    if (program) {
      listProgram(chosen);
    } else if (tune) {
      const next = new kff.Sid(chosen.data);
      sid?.tune.free();
      sid = { tune: next, song: next.first };
      const [title, author, released] = next.text;
      $("sid-title").textContent = title || chosen.name;
      $("sid-author").textContent = [author, released].filter(Boolean).join(", ");
      showSong();
      $("sid").hidden = false;
    } else {
      file = chosen;
      convert();
      $("picture-name").textContent = chosen.name;
      $("convert").hidden = !isPhoto(chosen.data);
      $("picture").hidden = false;
    }
  } catch (error) {
    file = null;
    status(error.message, true);
  }
  update();
}

/** PNG or JPEG, which can become several things. */
const isPhoto = (data) => (data[0] === 0x89 && data[1] === 0x50) || (data[0] === 0xff && data[1] === 0xd8);

const NOTES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const STORAGE = "kff-patterns";
let shownAcid = "";

function openAcid() {
  try {
    acid = new kff.Acid(localStorage.getItem(STORAGE) ?? undefined, (text) =>
      localStorage.setItem(STORAGE, text));
  } catch (error) {
    // Saving must not destroy what is there.
    status(`Your saved patterns cannot be used: ${error.message}`, true);
    acid = new kff.Acid(undefined, () => {
      throw new Error("the saved patterns in this browser are damaged");
    });
  }

  for (let i = 0; i < 16; i++) {
    const step = document.createElement("div");
    const note = document.createElement("select");
    note.append(new Option("-", ""));
    for (let n = 12; n < 108; n++) note.append(new Option(NOTES[n % 12] + (Math.floor(n / 12) - 1), n));
    note.ariaLabel = `Note of step ${i + 1}`;
    const [accent, slide] = ["Accent", "Slide"].map((name) => {
      const box = document.createElement("input");
      box.type = "checkbox";
      box.ariaLabel = box.title = `${name}, step ${i + 1}`;
      return box;
    });
    step.append(i + 1, note, accent, slide);
    step.addEventListener("change", () => {
      const value = note.value === "" ? undefined : Number(note.value);
      acid.setStep(i, value, accent.checked, slide.checked);
      drawAcid();
    });
    $("acid-steps").append(step);
  }
  kff.Acid.knobs().forEach(([key, min, max], i) => {
    const label = document.createElement("label");
    const name = document.createElement("span");
    name.textContent = key;
    const range = document.createElement("input");
    Object.assign(range, { type: "range", min, max });
    range.addEventListener("input", () => {
      acid.set(i, Number(range.value));
      drawAcid();
    });
    label.append(name, range, document.createElement("output"));
    $("acid-knobs").append(label);
  });
  drawAcid();
}

function drawAcid() {
  const text = acid.state();
  if (text === shownAcid) return;
  shownAcid = text;
  const state = JSON.parse(text);
  const pattern = $("acid-pattern");
  if (pattern.length !== state.names.length) {
    pattern.replaceChildren(...state.names.map((name, i) => new Option(name, i)));
  }
  pattern.value = state.next ?? state.at;
  $("acid-state").textContent =
    state.next !== null ? "after this one" : state.changed ? "changed" : "";
  Array.from($("acid-steps").children).slice(1).forEach((el, i) => {
    el.hidden = i >= state.steps.length;
    el.classList.toggle("playing", state.playing === i);
    if (el.hidden) return;
    const [note, accent, slide] = el.children;
    const step = state.steps[i];
    note.value = step[0] ?? "";
    accent.checked = step[1];
    slide.checked = step[2];
  });
  Array.from($("acid-knobs").children).forEach((label, i) => {
    label.children[1].value = state.knobs[i];
    label.children[2].textContent = state.values[i].toLowerCase();
  });
}

async function startAcid() {
  const draw = () => {
    if ($("acid-stop").hidden) return;
    if (JSON.parse(acid.state()).playing !== null) $("progress").hidden = true;
    drawAcid();
    requestAnimationFrame(draw);
  };
  await transfer("Bass line", () =>
    play("acid", (again) => {
      $("acid-stop").hidden = false;
      draw();
      return acid.live(serial, again, onEvent);
    }));
  $("acid-stop").hidden = true;
  drawAcid();
}

function saveAcid() {
  const { names, builtIn, at, name } = JSON.parse(acid.state());
  const wanted = prompt("Name of the pattern, at most 16 letters and digits:", at < builtIn ? "" : name);
  if (wanted === null) return;
  const old = names.indexOf(wanted.trim().toUpperCase());
  if (old >= builtIn && !confirm(`Replace ${names[old]}?`)) return;
  try {
    acid.save(wanted);
    status(`Saved ${wanted.trim().toUpperCase()}`);
  } catch (error) {
    status(error.message, true);
  }
  drawAcid();
}

/** The folder for `kff.serve`, from a directory handle of the browser. */
const folder = (handle) => ({
  name: handle.name,
  async list() {
    const files = [];
    for await (const [name, file] of handle.entries()) {
      if (file.kind === "file" && /\.(prg|p\d\d)$/i.test(name)) files.push(file);
    }
    const sizes = files.map(async (f) => [f.name, (await f.getFile()).size]);
    return (await Promise.all(sizes)).flat();
  },
  async read(name) {
    const file = await (await handle.getFileHandle(name)).getFile();
    return new Uint8Array(await file.arrayBuffer());
  },
  async write(name, data) {
    const file = await handle.getFileHandle(name, { create: true });
    const out = await file.createWritable();
    await out.write(data);
    await out.close(); // only this changes the file
  },
});

async function startServe() {
  let handle;
  try {
    handle = await showDirectoryPicker({ mode: "readwrite" });
  } catch (error) {
    if (error.name !== "AbortError") status(error.message, true);
    return;
  }
  const stop = $("serve-stop");
  const device = Number($("serve-device").value);
  $("serve-device").disabled = true;
  await transfer(`Disk drive ${device}`, () =>
    play(`serve ${device}`, async (again) => {
      stop.hidden = false;
      const goesOn = () => {
        $("progress").hidden = true;
        return !stop.hidden;
      };
      await kff.serve(serial, folder(handle), device, again, goesOn, onEvent);
    }));
  stop.hidden = true;
  $("serve-device").disabled = false;
}

function listProgram(chosen) {
  file = chosen;
  $("file-name").textContent = file.name;
  const table = $("entries");
  table.replaceChildren();
  if (/\.(d64|d71|d81|t64)$/i.test(file.name)) {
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
  }
  $("loaded").hidden = false;
}

// ---- wiring ----

async function connect() {
  if (serial.port) {
    await serial.close();
    running = null;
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
  $("reset").addEventListener("click", () => transfer("Reset", async () => {
    await serial.reset();
    running = null;
  }));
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
  $("mode").addEventListener("change", convert);
  $("show").addEventListener("click", () =>
    transfer(`Show ${file.name}`, () => play("show", (again) => picture.show(serial, again, onEvent))));
  $("sid-play").addEventListener("click", playSong);
  $("sid-previous").addEventListener("click", () => changeSong(-1));
  $("sid-next").addEventListener("click", () => changeSong(1));
  $("serve-start").addEventListener("click", startServe);
  $("serve-stop").addEventListener("click", () => ($("serve-stop").hidden = true));
  $("serve-device").addEventListener("change", (e) => {
    for (const el of document.querySelectorAll(".device")) el.textContent = e.target.value;
  });
  const folders = "showDirectoryPicker" in window;
  $("serve-start").hidden = !folders;
  $("serve-unsupported").hidden = folders;
  $("acid-start").addEventListener("click", startAcid);
  $("acid-stop").addEventListener("click", () => acid.stop());
  $("acid-save").addEventListener("click", saveAcid);
  $("acid-pattern").addEventListener("change", (e) => {
    acid.choose(Number(e.target.value));
    drawAcid();
  });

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
openAcid();
setInterval(showTime, 250);
if (!("serial" in navigator)) $("unsupported").hidden = false;
update();
