const $ = (id) => document.getElementById(id);
const VENDORS = [0x3837, 0x5253];
const L7 = [125, 500, 1000, 2000, 4000, 8000];
const G3 = [125, 250, 500, 1000];
let device = null;
let family = "l7";
let bridge = false;
let state = null;

function local() {
  return location.hostname === "127.0.0.1" || location.hostname === "localhost";
}

async function boot() {
  if (localStorage.getItem("mchose-light") === "1") document.body.classList.add("light");
  $("theme").textContent = document.body.classList.contains("light") ? "Dark" : "Light";
  $("theme").onclick = () => {
    document.body.classList.toggle("light");
    localStorage.setItem("mchose-light", document.body.classList.contains("light") ? "1" : "0");
    $("theme").textContent = document.body.classList.contains("light") ? "Dark" : "Light";
  };
  if (local()) {
    try {
      const res = await fetch("/api/state");
      if (res.ok) {
        bridge = true;
        $("connect").hidden = true;
        state = await res.json();
        render();
        return;
      }
    } catch (_) {}
  }
  if (!navigator.hid) {
    $("notice").textContent = "This browser has no WebHID. Open Chrome or Edge, or run mchose web and open http://127.0.0.1:9847. Firefox needs the local page.";
    $("connect").disabled = true;
    return;
  }
  $("notice").textContent = "Chrome, Edge, Opera and Brave talk to the mouse directly. Firefox: run mchose web.";
  $("connect").onclick = connect;
  const granted = await navigator.hid.getDevices();
  const hit = granted.find((d) => VENDORS.includes(d.vendorId));
  if (hit) {
    device = hit;
    await device.open();
    await refresh();
  }
}

async function connect() {
  const list = await navigator.hid.requestDevice({
    filters: VENDORS.map((vendorId) => ({ vendorId })),
  });
  device = list[0];
  if (!device) return;
  await device.open();
  await refresh();
}

function xor(bytes) {
  return bytes.map((b) => b ^ 0xff);
}

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function l7Request(report, payload, len) {
  const raw = new Uint8Array(len);
  raw.fill(0xff);
  payload.forEach((b, i) => { raw[i] = b; });
  const wire = xor(Array.from(raw));
  let last = null;
  for (let attempt = 0; attempt < 6; attempt++) {
    if (attempt) await sleep(30 * (attempt + 1));
    await device.sendFeatureReport(report, new Uint8Array(wire));
    await sleep(20);
    const reply = new Uint8Array(await device.receiveFeatureReport(report));
    const body = Array.from(reply).slice(1);
    const plain = xor(body);
    last = plain;
    if (plain[0] === payload[0] && plain.slice(1).some((b) => b !== 0)) return plain.slice(1);
  }
  throw new Error("no reply" + (last ? "" : ""));
}

function u16(b, i) {
  return b[i] | (b[i + 1] << 8);
}

async function hidState() {
  family = detect();
  if (family === "l7") return l7Hid();
  if (family === "g3") return g3Hid();
  return v3Hid();
}

function detect() {
  const cols = device.collections || [];
  const reports = cols.flatMap((c) => [...(c.featureReports || []), ...(c.inputReports || []), ...(c.outputReports || [])]);
  if (reports.some((r) => r.reportId === 0x11 || r.reportId === 0x12)) return "l7";
  if (reports.some((r) => r.reportId === 0x4d)) return "v3";
  return "g3";
}

async function l7Hid() {
  const id = await l7Request(0x11, [0x06], 20);
  const fw = await l7Request(0x11, [0x04], 20);
  const cfg = await l7Request(0x12, [0x67], 64);
  const wireless = id[0] === 1;
  const stage = (wireless ? cfg[1] : cfg[0]) & 0x0f;
  const rateI = (wireless ? cfg[1] : cfg[0]) >> 4;
  const sensor = cfg[16];
  let light = null;
  try {
    const lit = await l7Request(0x11, [0x1b], 20);
    light = {
      mode: lit[1] ? ["off", "battery", "breath", "trigger", "cycle", "twinkle", "steady", "flow"][lit[0]] || "steady" : "off",
      r: lit[8], g: lit[9], b: lit[10], brightness: lit[3],
    };
  } catch (_) {}
  return {
    present: true,
    model: device.productName || "MCHOSE",
    family: "l7",
    firmware: String((fw[0] << 8) | fw[1] || fw[0]),
    battery: id[2] ?? 0,
    charging: !!id[3],
    link: ["wired", "2.4 GHz", "bluetooth"][id[0]] || "unknown",
    online: true,
    dpi: u16(cfg, 3 + stage * 2),
    stage,
    rates: L7,
    rate: L7[rateI] || 0,
    sleep: cfg[18],
    debounce: cfg[17],
    lod: sensor & 3,
    ripple: !!(sensor & 4),
    angle: !!(sensor & 8),
    motion: !!(sensor & 16),
    profile: cfg[0] > 5 ? 0 : (cfg[0] & 7),
    profiles: 3,
    light,
  };
}

async function g3Exchange(frame) {
  const data = new Uint8Array(64);
  frame.forEach((b, i) => { data[i] = b; });
  await device.sendReport(0, data);
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("no G3 reply")), 800);
    const on = (event) => {
      const bytes = new Uint8Array(event.data.buffer);
      if (bytes[0] !== 0xaa) return;
      if (bytes[1] === 0xfa || bytes[1] === 0x30 || bytes[1] === 0xed) return;
      clearTimeout(timer);
      device.removeEventListener("inputreport", on);
      resolve(bytes);
    };
    device.addEventListener("inputreport", on);
  });
}

async function g3Hid() {
  const reply = await g3Exchange([0x55, 0x0e, 0xa5, 0x0b, 0x30, 0x01, 0x01, 0x01, 0x00, 0x00]);
  const p = reply;
  const stage = Math.max(0, (p[12] || 1) - 1);
  return {
    present: true, model: device.productName || "MCHOSE", family: "g3",
    firmware: "", battery: 0, charging: false, link: "g3", online: true,
    dpi: u16(p, 13 + stage * 2), stage, rates: G3, rate: G3[(p[10] || 1) - 1] || 0,
    sleep: p[52], debounce: p[51], lod: p[49], ripple: false, angle: !!(p[50] & 1), motion: false,
    profile: 0, profiles: 0, light: null, note: "G3 lighting stays in the desktop window.",
  };
}

function v3Frame(cmd, data) {
  const frame = new Uint8Array(64);
  frame[0] = 0x4d;
  frame[1] = 0x01;
  frame[2] = 0x01;
  frame[3] = data.length;
  frame[4] = cmd & 0xff;
  frame[5] = cmd >> 8;
  data.forEach((b, i) => { frame[8 + i] = b; });
  let sum = 0;
  for (let i = 2; i < 8 + data.length; i++) sum ^= frame[i];
  frame[8 + data.length] = sum;
  return frame;
}

async function v3Exchange(cmd, data) {
  const frame = v3Frame(cmd, data);
  await device.sendReport(0x4d, frame.slice(1));
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("no V3 reply")), 800);
    const on = (event) => {
      if (event.reportId !== 0x4d) return;
      clearTimeout(timer);
      device.removeEventListener("inputreport", on);
      resolve(new Uint8Array(event.data.buffer));
    };
    device.addEventListener("inputreport", on);
  });
}

async function v3Hid() {
  const info = await v3Exchange(0x0901, []);
  return {
    present: true, model: device.productName || "MCHOSE", family: "v3",
    firmware: Array.from(info.slice(0, 8)).join("."), battery: 0, charging: false,
    link: "v3", online: true, dpi: 1600, stage: 0, rates: L7, rate: 1000,
    sleep: 0, debounce: 8, lod: 1, ripple: false, angle: false, motion: false,
    profile: 0, profiles: 3, light: null,
    note: "V3 frames are recovered from the vendor bundle and not yet confirmed on a physical V3 mouse. Use mchose web for the full V3 path.",
  };
}

async function refresh() {
  $("notice").textContent = "";
  try {
    state = bridge ? await (await fetch("/api/state")).json() : await hidState();
  } catch (e) {
    $("notice").textContent = String(e.message || e);
    state = { present: false, error: String(e.message || e) };
  }
  render();
}

async function apply(patch) {
  $("notice").textContent = "";
  try {
    if (bridge) {
      const res = await fetch("/api/apply", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(patch) });
      state = await res.json();
      if (state.error) $("notice").textContent = state.error;
    } else {
      await hidApply(patch);
      await refresh();
      return;
    }
  } catch (e) {
    $("notice").textContent = String(e.message || e);
  }
  render();
}

async function hidApply(patch) {
  if (family !== "l7") {
    throw new Error("This control needs mchose web for " + family.toUpperCase() + ". Chromium WebHID writes are verified for the L7 family.");
  }
  if (patch.dpi != null) {
    const cfg = await l7Request(0x12, [0x67], 64);
    const stage = cfg[0] & 0x0f;
    const body = [0x40, stage, stage, 0];
    for (let i = 0; i < 6; i++) {
      const v = i === stage ? patch.dpi : u16(cfg, 3 + i * 2);
      body.push(v & 0xff, v >> 8);
    }
    let sum = 0;
    for (let i = 4; i < body.length; i += 2) sum = (sum + (body[i] | (body[i + 1] << 8))) & 0xffff;
    body.push(sum & 0xff, sum >> 8);
    await l7Request(0x11, body, 20);
  }
  if (patch.rate != null) {
    const idx = L7.indexOf(patch.rate);
    if (idx < 0) throw new Error("unsupported rate");
    await l7Request(0x11, [0x41, idx, idx], 20);
  }
  if (patch.sleep != null) await l7Request(0x11, [0x0a, patch.sleep], 20);
  if (patch.debounce != null) await l7Request(0x11, [0x43, patch.debounce], 20);
  if (patch.profile != null) await l7Request(0x11, [0x58, patch.profile], 20);
  if (patch.light) {
    const cur = await l7Request(0x11, [0x1b], 20);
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
    await l7Request(0x11, [0x2b, ...next], 20);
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
    app.append(p);
  }
  const card = document.createElement("div");
  card.className = "card";
  const dpi = document.createElement("label");
  dpi.className = "block";
  dpi.textContent = "DPI  " + state.dpi;
  const range = document.createElement("input");
  range.type = "range";
  range.min = "50";
  range.max = state.family === "g3" ? "26000" : "42000";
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
  [["ripple", "Ripple"], ["angle", "Angle"], ["motion", "Motion"]].forEach(([key, label]) => {
    if (state.family === "g3" && key !== "angle") return;
    row.append(chip(label, !!state[key], () => apply({ [key]: !state[key] })));
  });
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
    color.oninput = () => {
      const n = parseInt(color.value.slice(1), 16);
      apply({ light: { ...state.light, r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 } });
    };
    light.append(modes, color);
    app.append(light);
  }
}

boot();
