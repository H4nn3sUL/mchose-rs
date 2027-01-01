const $ = (id) => document.getElementById(id);
const FILTERS = [
  { vendorId: 0x3837, usagePage: 0xff01 },
  { vendorId: 0x5253, usagePage: 0xff01 },
  { vendorId: 0x3837, usagePage: 0xff00 },
  { vendorId: 0x5253, usagePage: 0xff00 },
];
const L7 = [125, 500, 1000, 2000, 4000, 8000];
let device = null;
let family = "l7";
let state = null;
const sizeOf = new Map();

function boot() {
  if (localStorage.getItem("mchose-light") === "1") document.body.classList.add("light");
  $("theme").textContent = document.body.classList.contains("light") ? "Dark" : "Light";
  $("theme").onclick = () => {
    document.body.classList.toggle("light");
    localStorage.setItem("mchose-light", document.body.classList.contains("light") ? "1" : "0");
    $("theme").textContent = document.body.classList.contains("light") ? "Dark" : "Light";
  };
  if (!navigator.hid) {
    $("notice").textContent = "Open this page in Chrome or Edge. This browser has no WebHID.";
    $("connect").disabled = true;
    return;
  }
  $("notice").textContent = "Connect, then pick the vendor interface. Not the paired mouse (“gekoppelt”). Close the mchose window first.";
  $("connect").onclick = connect;
  navigator.hid.getDevices().then(async (list) => {
    const hit = pick(list);
    if (!hit) return;
    device = hit;
    try {
      await ensureOpen(device);
      await refresh();
    } catch (e) {
      $("notice").textContent = explain(e);
    }
  });
}

function reports(dev, kind) {
  return (dev.collections || []).flatMap((c) => c[kind] || []);
}

function isConfig(dev) {
  if (!dev || (dev.vendorId !== 0x3837 && dev.vendorId !== 0x5253)) return false;
  const cols = dev.collections || [];
  const vendor = cols.some((c) => c.usagePage === 0xff01 || c.usagePage === 0xff00);
  if (!vendor) return false;
  const ids = reports(dev, "featureReports").concat(reports(dev, "outputReports")).map((r) => r.reportId);
  return ids.includes(0x11) || ids.includes(0x12) || ids.includes(0x4d);
}

function pick(list) {
  return (list || []).filter(isConfig).sort((a, b) => rank(a) - rank(b))[0] || null;
}

function rank(dev) {
  const pages = (dev.collections || []).map((c) => c.usagePage);
  const feature = reports(dev, "featureReports").some((r) => r.reportId === 0x11);
  if (pages.includes(0xff01) && feature) return 0;
  if (pages.includes(0xff01)) return 1;
  return 2;
}

function explain(err) {
  const msg = String((err && err.message) || err || "");
  if (/already open/i.test(msg)) return "The page already has the mouse. Reload once.";
  if (/failed to (write|open) the (report|device)|notallowed|access denied/i.test(msg)) {
    return "The browser could not use that interface. Close the mchose window, replug the receiver, and pick the vendor interface, not “gekoppelt”.";
  }
  return msg;
}

async function ensureOpen(dev) {
  if (dev.opened) return;
  try {
    await dev.open();
  } catch (e) {
    if (dev.opened || /already open/i.test(String((e && e.message) || e))) return;
    throw e;
  }
}

async function connect() {
  $("notice").textContent = "";
  let list = [];
  try {
    list = await navigator.hid.requestDevice({ filters: FILTERS });
  } catch (e) {
    $("notice").textContent = explain(e);
    return;
  }
  const hit = pick(list);
  if (!hit) {
    $("notice").textContent = "That entry is not the configuration interface. Pick the vendor one (FF01), not the paired mouse.";
    return;
  }
  device = hit;
  sizeOf.clear();
  try {
    await ensureOpen(device);
    await refresh();
  } catch (e) {
    $("notice").textContent = explain(e);
  }
}

function byteLength(report) {
  let bits = 0;
  for (const item of report.items || []) bits += (item.reportSize || 0) * (item.reportCount || 0);
  return Math.ceil(bits / 8);
}

function lengths(reportId) {
  const out = [];
  for (const kind of ["featureReports", "outputReports"]) {
    for (const report of reports(device, kind)) {
      if (report.reportId !== reportId) continue;
      const n = byteLength(report);
      if (n > 0) out.push([kind === "featureReports" ? "feature" : "output", n]);
    }
  }
  const known = sizeOf.get(reportId);
  if (known) out.unshift(known);
  const fallback = reportId === 0x12 ? 64 : 20;
  for (const n of [fallback, fallback - 1, 32, 63, 64]) {
    if (n > 0 && !out.some((row) => row[1] === n)) out.push(["feature", n]);
  }
  return out;
}

function bytesOf(view) {
  if (!view) return new Uint8Array(0);
  if (view instanceof DataView || ArrayBuffer.isView(view)) {
    return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  }
  if (view instanceof ArrayBuffer) return new Uint8Array(view);
  return new Uint8Array(0);
}

// Same framing as proto::send: report body is 0xFF, only the command bytes are inverted.
function encode(payload, len) {
  const raw = new Uint8Array(len);
  raw.fill(0xff);
  payload.forEach((b, i) => {
    if (i < len) raw[i] = b ^ 0xff;
  });
  return raw;
}

async function writeHid(report, payload) {
  let last = new Error("Failed to write the report.");
  for (const [kind, len] of lengths(report)) {
    const wire = encode(payload, len);
    try {
      if (kind === "feature") await device.sendFeatureReport(report, wire);
      else await device.sendReport(report, wire);
      sizeOf.set(report, [kind, len]);
      return;
    } catch (e) {
      last = e;
    }
  }
  throw last;
}

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function readHid(report) {
  const picked = sizeOf.get(report);
  if (!picked || picked[0] === "feature") {
    return bytesOf(await device.receiveFeatureReport(report));
  }
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      device.removeEventListener("inputreport", on);
      reject(new Error("no reply"));
    }, 500);
    const on = (event) => {
      if (event.reportId !== report) return;
      clearTimeout(timer);
      device.removeEventListener("inputreport", on);
      const body = bytesOf(event.data);
      const out = new Uint8Array(body.length + 1);
      out[0] = event.reportId;
      out.set(body, 1);
      resolve(out);
    };
    device.addEventListener("inputreport", on);
  });
}

function hex(bytes) {
  return Array.from(bytes || []).slice(0, 16).map((b) => b.toString(16).padStart(2, "0")).join(" ");
}

function decodeReply(reply, report, command) {
  if (!reply || reply.length < 2) return null;
  const start = reply[0] === report ? 1 : 0;
  if ((reply[start] ^ 0xff) !== command) return null;
  const rest = reply.subarray(start + 1);
  if (!Array.from(rest).some((b) => b !== 0)) return null;
  return Array.from(rest, (b) => b ^ 0xff);
}

async function l7Request(report, payload) {
  let last = new Uint8Array(0);
  for (let attempt = 0; attempt < 6; attempt++) {
    if (attempt) await sleep(30 * (attempt + 1));
    await writeHid(report, payload);
    await sleep(30);
    const reply = await readHid(report);
    last = reply;
    const plain = decodeReply(reply, report, payload[0]);
    if (plain) return plain;
  }
  throw new Error("no reply (" + hex(last) + ")");
}

function u16(b, i) {
  return b[i] | (b[i + 1] << 8);
}

function detect() {
  const ids = reports(device, "featureReports").concat(reports(device, "outputReports")).map((r) => r.reportId);
  if (ids.includes(0x11) || ids.includes(0x12)) return "l7";
  if (ids.includes(0x4d)) return "v3";
  return "g3";
}

async function hidState() {
  family = detect();
  if (family !== "l7") {
    return {
      present: true,
      family,
      model: device.productName || "MCHOSE",
      note: "This browser page writes the L7 family. G3 and V3 need the desktop program.",
    };
  }
  let id = await l7Request(0x11, [0x06]);
  for (let i = 0; i < 3 && u16(id, 0) === 0; i++) {
    await sleep(120);
    id = await l7Request(0x11, [0x06]);
  }
  if (u16(id, 0) === 0) {
    throw new Error("The mouse answered empty. Close the mchose window and replug the receiver.");
  }
  let firmware = "";
  try {
    const fw = await l7Request(0x11, [0x04, 0x00]);
    const n = Math.min(fw[0] || 0, Math.max(0, fw.length - 1));
    firmware = String.fromCharCode(...fw.slice(1, 1 + n)).replace(/\0+$/g, "");
  } catch (_) {}
  const cfg = await l7Request(0x12, [0x67]);
  const mode = id[8] & 7;
  const wireless = mode === 1;
  const packed = wireless ? cfg[2] : cfg[1];
  const stage = packed & 0x0f;
  const rateI = packed >> 4;
  let light = { mode: "off", r: 0, g: 0, b: 0, brightness: 0 };
  try {
    const lit = await l7Request(0x11, [0x1b]);
    const modes = { 1: "battery", 2: "breath", 4: "cycle", 5: "twinkle", 7: "flow", 6: "steady" };
    light = {
      mode: lit[1] ? modes[lit[0]] || "steady" : "off",
      r: lit[8] || 0,
      g: lit[9] || 0,
      b: lit[10] || 0,
      brightness: lit[3] || 0,
    };
  } catch (_) {}
  return {
    present: true,
    model: device.productName || "MCHOSE",
    family: "l7",
    firmware,
    battery: id[9] || 0,
    link: mode === 0 ? "wired" : mode === 1 ? "2.4 GHz" : "bluetooth",
    dpi: u16(cfg, 4 + stage * 2),
    stage,
    rates: L7,
    rate: L7[rateI] || 0,
    sleep: cfg[19] || 0,
    lod: cfg[17] || 0,
    ripple: (cfg[17] & 0) === 1,
    angle: false,
    motion: false,
    profile: cfg[0] || 0,
    profiles: 3,
    light,
  };
}

async function refresh() {
  $("notice").textContent = "";
  try {
    state = await hidState();
  } catch (e) {
    $("notice").textContent = explain(e);
    state = { present: false, error: explain(e) };
  }
  render();
}

async function apply(patch) {
  $("notice").textContent = "";
  try {
    await hidApply(patch);
    await refresh();
  } catch (e) {
    $("notice").textContent = explain(e);
    render();
  }
}

async function hidApply(patch) {
  if (family !== "l7") throw new Error("This page writes the L7 family.");
  if (patch.dpi != null) {
    const cfg = await l7Request(0x12, [0x67]);
    const stage = ((state && state.link === "2.4 GHz" ? cfg[2] : cfg[1]) & 0x0f);
    const count = Math.min(6, Math.max(1, cfg[16] || 6));
    const body = [0x40, stage, stage, 0];
    for (let i = 0; i < 6; i++) {
      const v = i === stage ? patch.dpi : u16(cfg, 4 + i * 2);
      body.push(v & 0xff, v >> 8);
    }
    body.push(count, 0xff);
    for (let i = 0; i < 6; i++) {
      const y = u16(cfg, 51 + i * 2) || u16(cfg, 4 + i * 2);
      const v = i === stage ? patch.dpi : y;
      body.push(v & 0xff, v >> 8);
    }
    await l7Request(0x12, body);
  }
  if (patch.rate != null) {
    const idx = L7.indexOf(patch.rate);
    if (idx < 0) throw new Error("unsupported rate");
    await l7Request(0x11, [0x41, idx, idx]);
  }
  if (patch.sleep != null) await l7Request(0x11, [0x0a, patch.sleep > 0 ? 1 : 0, patch.sleep]);
  if (patch.lod != null) await l7Request(0x11, [0x42, patch.lod, 0, 0, 0, 0, 0, 0, 0, 0]);
  if (patch.profile != null) await l7Request(0x11, [0x58, patch.profile]);
  if (patch.light) {
    const cur = await l7Request(0x11, [0x1b]);
    const modes = { off: 6, battery: 1, breath: 2, cycle: 4, twinkle: 5, steady: 6, flow: 7 };
    const id = modes[patch.light.mode] ?? cur[0];
    const enable = patch.light.mode === "off" ? 0 : 1;
    const next = cur.slice(0, 15);
    next[0] = id;
    next[1] = enable;
    if (patch.light.brightness != null) next[3] = patch.light.brightness;
    if (patch.light.r != null) next[8] = patch.light.r;
    if (patch.light.g != null) next[9] = patch.light.g;
    if (patch.light.b != null) next[10] = patch.light.b;
    await l7Request(0x11, [0x2b, ...next]);
  }
}

function chip(label, on, click) {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = label;
  if (on) b.className = "on";
  b.onclick = click;
  return b;
}

function render() {
  const app = $("app");
  app.replaceChildren();
  if (!state || !state.present) {
    $("title").textContent = "mchose";
    $("sub").textContent = state && state.error ? state.error : "No mouse yet.";
    return;
  }
  $("title").textContent = state.model || "mchose";
  $("sub").textContent = `${state.link || ""}  ${state.battery ? state.battery + "%" : ""}  ${state.firmware || ""}`.trim();
  if (state.note) {
    const p = document.createElement("p");
    p.className = "muted";
    p.textContent = state.note;
    return;
  }
  const card = document.createElement("div");
  card.className = "card";
  const dpi = document.createElement("label");
  dpi.className = "block";
  dpi.textContent = "DPI  " + state.dpi;
  const range = document.createElement("input");
  range.type = "range";
  range.min = "50";
  range.max = "42000";
  range.step = "50";
  range.value = state.dpi || 1600;
  range.onchange = () => apply({ dpi: Number(range.value) });
  card.append(dpi, range);
  const rates = document.createElement("div");
  rates.className = "row";
  (state.rates || []).forEach((hz) => {
    rates.append(chip(hz >= 1000 ? hz / 1000 + "k" : String(hz), hz === state.rate, () => apply({ rate: hz })));
  });
  card.append(rates);
  app.append(card);
  const sensor = document.createElement("div");
  sensor.className = "card";
  const row = document.createElement("div");
  row.className = "row";
  [1, 2].forEach((lod) => row.append(chip("LOD " + lod, state.lod === lod, () => apply({ lod }))));
  sensor.append(row);
  const sleep = document.createElement("div");
  sleep.className = "row";
  sleep.append(chip("Sleep off", state.sleep === 0, () => apply({ sleep: 0 })));
  [1, 3, 5, 10].forEach((m) => sleep.append(chip(m + " min", state.sleep === m, () => apply({ sleep: m }))));
  sensor.append(sleep);
  app.append(sensor);
  if (state.profiles) {
    const profiles = document.createElement("div");
    profiles.className = "row";
    for (let i = 0; i < state.profiles; i++) {
      profiles.append(chip("Profile " + (i + 1), state.profile === i, () => apply({ profile: i })));
    }
    app.append(profiles);
  }
  if (state.light) {
    const light = document.createElement("div");
    light.className = "card";
    const modes = document.createElement("div");
    modes.className = "row";
    ["off", "steady", "breath", "cycle", "twinkle", "flow"].forEach((mode) => {
      modes.append(chip(mode, state.light.mode === mode, () => apply({ light: { ...state.light, mode } })));
    });
    const color = document.createElement("input");
    color.type = "color";
    const hex = (n) => Number(n || 0).toString(16).padStart(2, "0");
    color.value = "#" + hex(state.light.r) + hex(state.light.g) + hex(state.light.b);
    color.onchange = () => {
      const n = parseInt(color.value.slice(1), 16);
      apply({ light: { ...state.light, r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 } });
    };
    light.append(modes, color);
    app.append(light);
  }
}

boot();
