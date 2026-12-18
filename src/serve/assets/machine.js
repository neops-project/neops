// The machine itself in the middle of the city: processor cores, memory,
// drives, network cards, the graphics processor, battery and temperatures.

import * as THREE from './three.module.min.js';
import { app, scene, label, bytes, count, FLOW } from './stage.js';
import { friendly } from './deep.js';

// One group for each thing that can be switched off.
const groups = Object.fromEntries(['plate', 'cores', 'memory', 'devices', 'filesystems', 'sensors', 'power']
  .map(name => [name, new THREE.Group()]));
scene.add(...Object.values(groups));
export const pickables = [];
const parts = [];

// A thing of the machine that can be pointed at.
function part(mesh, title, priority = 20) {
  const thing = { kind: 'part', name: title, lines: [title], label: label(title, 'part', priority), mesh };
  mesh.userData.thing = thing;
  pickables.push(mesh);
  parts.push(thing);
  return thing;
}

const glow = (color, intensity = 0.25) => new THREE.MeshStandardMaterial(
  { color, emissive: color, emissiveIntensity: intensity, roughness: 0.45 });
const heatColor = percent => new THREE.Color().setHSL(0.36 - 0.36 * Math.min(Math.max(percent, 0), 100) / 100, 0.85, 0.5);
// From cool at 30 degrees to hot at 95.
const degrees = t => heatColor((t - 30) / 65 * 100);

const box = new THREE.BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
const rod = new THREE.CylinderGeometry(1, 1, 1, 24).translate(0, 0.5, 0);

function ring(inner, outer, from, length, color, opacity = 0.85) {
  const mesh = new THREE.Mesh(new THREE.RingGeometry(inner, outer, 128, 1, from, length),
    new THREE.MeshBasicMaterial({ color, side: THREE.DoubleSide, transparent: true, opacity }));
  mesh.rotation.x = -Math.PI / 2;
  return mesh;
}

// The base plate with tick marks around it.
const base = new THREE.Mesh(new THREE.CircleGeometry(11.2, 96),
  new THREE.MeshBasicMaterial({ color: 0x0b1226, transparent: true, opacity: 0.85 }));
base.rotation.x = -Math.PI / 2;
base.position.y = 0.005;
groups.plate.add(base);
const ticks = [];
for (let i = 0; i < 120; i++) {
  const a = i / 120 * Math.PI * 2;
  const long = i % 10 ? 11.55 : 12;
  ticks.push(new THREE.Vector3(Math.cos(a) * 11.2, 0.03, Math.sin(a) * 11.2), new THREE.Vector3(Math.cos(a) * long, 0.03, Math.sin(a) * long));
}
groups.plate.add(new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(ticks),
  new THREE.LineBasicMaterial({ color: 0x2b4478 })));

// ------------------------------------------------------------- the processors

export const cores = [];

const SPLIT = [['programs', 0x44ff88], ['kernel', 0xffa033], ['waiting', 0xff4d6d], ['interrupts', 0xc07bff]];

function setCores(loads, details, sources) {
  if (cores.length < loads.length) {
    // The two threads of one core stand side by side.
    const order = loads.map((_, i) => i).sort((a, b) => (details[a]?.core ?? a) - (details[b]?.core ?? b) || a - b);
    const columns = Math.ceil(Math.sqrt(loads.length));
    const rows = Math.ceil(loads.length / columns);
    order.forEach((index, place) => {
      if (cores[index]) return;
      const tower = new THREE.Mesh(box, glow(0x44ff88));
      const cap = new THREE.Mesh(box, glow(0x44ff88, 0.22));
      const clock = new THREE.Mesh(box, new THREE.MeshBasicMaterial({ color: 0x5b86ff }));
      const x = (place % columns - (columns - 1) / 2) * 1.75;
      const z = (Math.floor(place / columns) - (rows - 1) / 2) * 1.75;
      tower.position.set(x, 0, z);
      cap.position.set(x, 0, z);
      clock.position.set(x + 0.68, 0, z);
      tower.scale.set(1.05, 1, 1.05);
      cap.scale.set(1.15, 0.18, 1.15);
      clock.scale.set(0.12, 1, 0.12);
      // Where the time goes, stacked, and how deeply it sleeps.
      const split = SPLIT.map(([, color]) => {
        const piece = new THREE.Mesh(box, glow(color, 0.12));
        piece.position.set(x, 0, z);
        return piece;
      });
      const sleep = new THREE.Mesh(box, new THREE.MeshBasicMaterial({ color: 0x3d7f99 }));
      sleep.position.set(x - 0.68, 0, z);
      groups.cores.add(tower, cap, clock, sleep, ...split);
      cores[index] = { tower, cap, clock, split, sleep, load: 0, target: 0, thing: part(tower, `cpu${index}`, 6) };
    });
  }
  loads.forEach((load, i) => {
    const one = cores[i];
    const detail = details[i] ?? { mhz: 0, max: 0, temp: 0, core: i, split: [0, 0, 0, 0], sleep: [] };
    one.target = load;
    one.detail = detail;
    one.thing.lines = [`cpu${i} (core ${detail.core})`, `${Math.round(load)}% busy`,
      `${(detail.mhz / 1000).toFixed(2)} of ${(detail.max / 1000).toFixed(2)} GHz`,
      ...(detail.temp ? [`${Math.round(detail.temp)} °C`] : []),
      SPLIT.map(([name], k) => `${name} ${Math.round(detail.split[k])}%`).join(' · '),
      ...(detail.sleep.length ? [`asleep: ${detail.sleep.map(([name, share]) => `${name} ${Math.round(share)}%`).join(' · ')}`] : []),
      ...sources.map(s => [s.rates[i], s.name]).filter(s => s[0] >= 1).sort((a, b) => b[0] - a[0]).slice(0, 4)
        .map(([rate, name]) => `${friendly(name)}: ${count(rate)} interrupts/s`)];
    one.thing.label.element.textContent = `cpu${i} ${Math.round(load)}%${detail.temp ? ` ${Math.round(detail.temp)}°` : ''}`;
  });
}

// The top of a core's tower, if cores are shown.
export const coreTop = i => app.show.cores && cores[i]
  ? new THREE.Vector3(cores[i].tower.position.x, cores[i].tower.scale.y, cores[i].tower.position.z)
  : null;

const cpuLabel = label('CPU', 'zone', 90);
cpuLabel.at.set(0, 6.5, 0);

// ----------------------------------------------------------------- the memory

const memory = new THREE.Group();
memory.position.y = 0.04;
groups.memory.add(memory);
const SHARES = [
  ['programs', 'programs', 0x4f7cff], ['shared', 'shared', 0x7b5cff], ['cache', 'file cache', 0x1f9aa8],
  ['kernel', 'kernel', 0x9a7bff], ['other', 'other', 0x55627f], ['free', 'free', 0x16203a],
];
const shareLabels = new Map(SHARES.map(([id]) => [id, label('', 'part', 12)]));

function setMemory(used) {
  for (const old of [...memory.children]) {
    old.geometry.dispose();
    old.material.dispose();
    memory.remove(old);
  }
  const turn = Math.PI * 2;
  const known = used.programs + used.shared + used.cache + used.kernel + used.free;
  const values = { ...used, other: Math.max(used.total - known, 0) };
  let from = 0;
  for (const [id, name, color] of SHARES) {
    const share = Math.min(values[id] / used.total, 1 - from);
    memory.add(ring(8.7, 10.4, from * turn, Math.max(share * turn - 0.012, 0.001), color));
    const middle = (from + share / 2) * turn;
    const text = shareLabels.get(id);
    text.element.textContent = `${name} ${bytes(values[id] * 1024)}`;
    text.wanted = share > 0.03;
    // The ring lies flat, so angles run the other way round seen from above.
    text.at.set(Math.cos(middle) * 9.6, 0.3, -Math.sin(middle) * 9.6);
    from += share;
  }
  if (used.swapTotal > 0) {
    const swap = used.swapUsed / used.swapTotal;
    memory.add(ring(10.65, 10.95, 0, Math.max(swap * turn, 0.001), 0xff9d3c),
      ring(10.65, 10.95, swap * turn, Math.max((1 - swap) * turn, 0.001), 0x1a2338));
  }
}

const memoryLabel = label('memory', 'zone', 89);
memoryLabel.at.set(0, 0.2, 13);

// ----------------------------------------------------- drives and network cards

const drives = new Map();
const cards = new Map();
const mounts = new Map();

// Places in a column: the middle one first.
const fromMiddle = i => (i % 2 ? 1 : -1) * Math.ceil(i / 2);

function setDrives(list) {
  list.slice(0, 5).forEach(drive => {
    let one = drives.get(drive.name);
    if (!one) {
      const mesh = new THREE.Mesh(rod, glow(0xd8b26a, 0.15));
      mesh.position.set(-13.6, 0, fromMiddle(drives.size) * 3.3);
      mesh.scale.set(1.05, 0.9, 1.05);
      groups.devices.add(mesh);
      one = { mesh, thing: part(mesh, drive.name, 25), rate: 0 };
      one.thing.label.at.set(-13.6, 2.4, mesh.position.z);
      drives.set(drive.name, one);
    }
    one.rate = drive.read + drive.written;
    one.read = drive.read;
    one.written = drive.written;
    one.thing.lines = [drive.name, `${bytes(drive.size * 1024)} device`, `reading ${bytes(drive.read)}/s`, `writing ${bytes(drive.written)}/s`];
    one.thing.label.element.textContent = one.rate > 0 ? `${drive.name} ${bytes(one.rate)}/s` : drive.name;
  });
}

const hoop = new THREE.TorusGeometry(1.15, 0.2, 12, 40);

function setCards(list) {
  list.slice(0, 5).forEach(card => {
    let one = cards.get(card.name);
    if (!one) {
      const mesh = new THREE.Mesh(hoop, glow(0x4dff8c, 0.1));
      mesh.position.set(13.8, 1.35, fromMiddle(cards.size) * 3.3);
      mesh.rotation.y = Math.PI / 2;
      groups.devices.add(mesh);
      one = { mesh, thing: part(mesh, card.name, 24), rate: 0 };
      one.thing.label.at.set(13.8, 3.2, mesh.position.z);
      cards.set(card.name, one);
    }
    Object.assign(one, { rate: card.received + card.sent, up: card.up, received: card.received, sent: card.sent });
    const color = card.up ? 0x4dff8c : 0x3a4660;
    one.mesh.material.color.setHex(color);
    one.mesh.material.emissive.setHex(color);
    one.thing.lines = [card.name, card.up ? 'connected' : 'not connected', `receiving ${bytes(card.received)}/s`, `sending ${bytes(card.sent)}/s`];
    one.thing.label.element.textContent = one.rate > 0 ? `${card.name} ${bytes(one.rate)}/s` : card.name;
  });
}

// The busiest connected card, through which traffic is shown to pass.
export function gateway() {
  if (!app.show.devices) return null;
  const up = [...cards.values()].filter(c => c.up);
  const best = up.sort((a, b) => b.rate - a.rate)[0];
  return best ? best.mesh.position.clone() : null;
}

export function driveTop() {
  if (!app.show.devices) return null;
  const best = [...drives.entries()].filter(([name]) => name.startsWith('nvme') || name.startsWith('sd'))[0];
  const one = best?.[1] ?? drives.values().next().value;
  return one ? new THREE.Vector3(one.mesh.position.x, 1.2, one.mesh.position.z) : null;
}

const shell = new THREE.CylinderGeometry(1.6, 1.6, 6, 28, 6, true).translate(0, 3, 0);

function setMounts(list) {
  list.slice(0, 5).forEach(mount => {
    let one = mounts.get(mount.path);
    if (!one) {
      const z = fromMiddle(mounts.size) * 5.4;
      const glass = new THREE.Mesh(shell, new THREE.MeshBasicMaterial(
        { color: 0xd8b26a, wireframe: true, transparent: true, opacity: 0.12 }));
      const filled = new THREE.Mesh(rod, glow(0x8a6f3c, 0.25));
      glass.position.set(-36, 0, z);
      filled.position.set(-36, 0, z);
      filled.scale.set(1.5, 0.1, 1.5);
      groups.filesystems.add(glass, filled);
      one = { filled, thing: part(filled, mount.path, 55) };
      one.thing.label.at.set(-36, 7, z);
      mounts.set(mount.path, one);
    }
    one.filled.scale.y = Math.max(mount.used / 100 * 6, 0.05);
    one.filled.material.color.setHex(mount.used > 90 ? 0xc0513a : 0x8a6f3c);
    one.filled.material.emissive.copy(one.filled.material.color);
    one.thing.lines = [mount.path, `${Math.round(mount.used)}% of ${bytes(mount.size * 1024)} used`];
    one.thing.label.element.textContent = `${mount.path} ${Math.round(mount.used)}%`;
  });
}

// -------------------------------------------- graphics, battery, temperatures

let graphics = null;
let battery = null;

function setGraphics(gpu, busy) {
  if (!gpu) return;
  if (!graphics) {
    const body = new THREE.Mesh(box, glow(0x7a2f68, 0.3));
    body.position.set(0, 0, 19);
    body.scale.set(4, 0.7, 2.6);
    const meter = new THREE.Mesh(box, glow(0xff5fd2, 0.5));
    meter.position.set(0, 0.7, 19);
    groups.power.add(body, meter);
    graphics = { meter, thing: part(body, 'graphics', 45) };
    graphics.thing.label.at.set(0, 3.6, 19);
  }
  graphics.meter.scale.set(3.4, 0.1 + gpu.mhz / gpu.max * 2.4, 0.5);
  graphics.thing.lines = ['graphics processor', `${gpu.mhz} of ${gpu.max} MHz`, `${busy.toFixed(1)}% used by your programs`];
  graphics.thing.label.element.textContent = `GPU ${gpu.mhz} MHz`;
}

function setBattery(found) {
  if (!found) return;
  if (!battery) {
    const glass = new THREE.Mesh(rod, new THREE.MeshBasicMaterial({ color: 0x4dff8c, wireframe: true, transparent: true, opacity: 0.15 }));
    const filled = new THREE.Mesh(rod, glow(0x2f8f5a, 0.35));
    glass.position.set(0, 0, 24.5);
    glass.scale.set(1.1, 3, 1.1);
    filled.position.set(0, 0, 24.5);
    filled.scale.set(1, 1, 1);
    groups.power.add(glass, filled);
    battery = { filled, thing: part(filled, 'battery', 30) };
    battery.thing.label.at.set(0, 3.8, 24.5);
  }
  battery.filled.scale.y = Math.max(found.percent / 100 * 3, 0.05);
  const power = found.watts >= 0.5 ? `${found.watts.toFixed(1)} W` : '';
  battery.thing.lines = ['battery', `${found.percent}% · ${found.status.toLowerCase()}`,
    ...(power ? [`${found.status === 'Charging' ? 'charging with' : 'the machine draws'} ${power}`] : [])];
  battery.thing.label.element.textContent = `battery ${found.percent}%${power ? ' · ' + power : ''}`;
}

const thermometers = new Map();

function setTemperatures(sensors, fans) {
  // The board reports many of its own; only the warmest is shown.
  const shown = new Map();
  for (const sensor of sensors) {
    // A drive's temperature is the combined one. The single sensors behind it
    // can jump wildly on some drives.
    if (sensor.name === 'nvme' && sensor.label !== 'Composite') continue;
    const name = sensor.name.startsWith('acpitz') ? 'board'
      : sensor.name === 'coretemp' ? 'processor'
      : sensor.name.startsWith('iwlwifi') ? 'wireless'
      : sensor.name.startsWith('spd') ? 'memory chips' : sensor.name;
    shown.set(name, Math.max(shown.get(name) ?? 0, sensor.temp));
  }
  for (const [name, temp] of shown) {
    let one = thermometers.get(name);
    if (!one && thermometers.size < 8) {
      const mesh = new THREE.Mesh(rod, glow(0x44ff88, 0.5));
      const i = thermometers.size;
      mesh.position.set(i % 2 ? 1.8 : -1.8, 0, -15.5 - Math.floor(i / 2) * 4.2);
      mesh.scale.set(0.45, 1, 0.45);
      groups.sensors.add(mesh);
      one = { mesh, thing: part(mesh, name, 18) };
      thermometers.set(name, one);
    }
    if (!one) continue;
    one.mesh.scale.y = Math.max((temp - 20) / 12, 0.2);
    one.mesh.material.color.copy(degrees(temp));
    one.mesh.material.emissive.copy(degrees(temp));
    one.thing.lines = [`${name} temperature`, `${Math.round(temp)} °C`, ...(fans.length ? [`fans ${fans.join(', ')} rpm`] : [])];
    one.thing.label.element.textContent = `${name} ${Math.round(temp)}°`;
    one.thing.label.at.set(one.mesh.position.x, one.mesh.scale.y + 0.4, one.mesh.position.z);
  }
}

let last = null;

// The latest reading, for the tour to quote.
export const reading = () => last;

// Where the parts of the machine stand, and which of them this computer has.
export function layout() {
  const where = (map, part = 'mesh') => [...map.values()].map(one => one[part].position.clone());
  return {
    cores: cores.filter(Boolean).length,
    drives: where(drives),
    cards: where(cards),
    mounts: where(mounts, 'filled'),
    sensors: where(thermometers),
    gpu: graphics ? new THREE.Vector3(0, 0, 19) : null,
    battery: battery ? new THREE.Vector3(0, 0, 24.5) : null,
  };
}

export function setMachine(state, send) {
  last = state;
  const hw = state.hw;
  setCores(state.cores, hw.cores, hw.interrupts);
  setMemory({ ...hw.memory, swapTotal: state.memory.swapTotal, swapUsed: state.memory.swapUsed });
  setDrives(hw.disks);
  setCards(hw.network);
  setMounts(state.mounts);
  setGraphics(hw.gpu, state.processes.reduce((sum, p) => sum + p[6], 0));
  setBattery(hw.battery);
  setTemperatures(hw.sensors, hw.fans);
  const drawn = app.show.cpupower && new Map(hw.power).get('package-0');
  cpuLabel.element.textContent = `CPU ${Math.round(state.cpu)}% · ${count(hw.kernel.switches)} switches/s` +
    (drawn ? ` · ${drawn.toFixed(1)} W` : '');
  memoryLabel.element.textContent = `memory ${Math.round(state.memory.used / state.memory.total * 100)}%`;
  if (!send || !app.show.devices) return;
  // Data moving between the devices and the processors, as much as is counted.
  const amount = rate => Math.min(Math.ceil(Math.log10(rate / 1024 + 1)), 4);
  const middle = new THREE.Vector3(0, 0.6, 0);
  for (const drive of drives.values()) {
    const at = new THREE.Vector3(drive.mesh.position.x, 1.1, drive.mesh.position.z);
    if (!app.show.drive) continue;
    for (let i = 0; i < amount(drive.read ?? 0); i++) send(at, middle, FLOW.diskread, 0.8, i * 0.12);
    for (let i = 0; i < amount(drive.written ?? 0); i++) send(middle, at, FLOW.diskwrite, 0.8, i * 0.12 + 0.3);
  }
  for (const card of cards.values()) {
    const at = card.mesh.position.clone();
    if (!app.show.network) continue;
    for (let i = 0; i < amount(card.received ?? 0); i++) send(at, middle, FLOW.in, 0.8, i * 0.12);
    for (let i = 0; i < amount(card.sent ?? 0); i++) send(middle, at, FLOW.out, 0.8, i * 0.12 + 0.3);
  }
}

export const graphicsTop = () => app.show.power && graphics ? new THREE.Vector3(0, 2.6, 19) : null;

export function animateMachine(now, seconds, camera) {
  const ease = 1 - Math.exp(-seconds * 6);
  for (const [name, group] of Object.entries(groups)) group.visible = name === 'plate' ? app.show.cores || app.show.memory : app.show[name];
  for (const core of cores) {
    if (!core) continue;
    core.load += (core.target - core.load) * ease;
    const height = 0.35 + core.load * 0.07;
    core.tower.scale.y = height;
    // Split up, the tower itself only remains as a shadow to point at.
    const splitting = app.show.coretime;
    core.tower.material.transparent = splitting;
    core.tower.material.opacity = splitting ? 0.14 : 1;
    core.tower.material.depthWrite = !splitting;
    let floor = 0;
    core.split.forEach((piece, k) => {
      const tall = (core.detail?.split[k] ?? 0) * 0.07;
      piece.visible = splitting && tall > 0.02;
      piece.scale.set(1.05, Math.max(tall, 0.02), 1.05);
      piece.position.y = floor;
      floor += tall;
    });
    // The temperature cap sits on whatever stands there.
    if (splitting) core.cap.position.y = floor + 0.04;
    core.cap.scale.y = splitting ? 0.07 : 0.18;
    const asleep = Math.max(0, ...(core.detail?.sleep ?? []).slice(-1).map(s => s[1]));
    core.sleep.visible = app.show.sleep;
    core.sleep.scale.set(0.12, 0.05 + asleep * 0.025, 0.12);
    core.cap.position.y = height + 0.06;
    core.clock.scale.y = 0.2 + (core.detail?.max ? core.detail.mhz / core.detail.max : 0) * 4;
    const color = heatColor(core.load);
    core.tower.material.color.copy(color);
    core.tower.material.emissive.copy(color);
    core.cap.material.color.copy(degrees(core.detail?.temp ?? 30));
    core.cap.material.emissive.copy(core.cap.material.color);
    core.thing.label.at.set(core.tower.position.x, height + 0.6, core.tower.position.z);
  }
  for (const card of cards.values()) card.mesh.material.emissiveIntensity = 0.15 + Math.min(Math.log10(card.rate + 1) / 7, 0.7);
  for (const drive of drives.values()) drive.mesh.material.emissiveIntensity = 0.12 + Math.min(Math.log10(drive.rate + 1) / 7, 0.8);
  for (const thing of parts) {
    const marked = thing === app.hovered || thing === app.selected;
    // There are many cores; they are only named from close by.
    const named = !thing.name.startsWith('cpu') || camera.position.distanceTo(thing.label.at) < 40;
    thing.label.wanted = thing.mesh.parent.visible && (marked || named);
    thing.label.element.classList.toggle('marked', marked);
  }
  cpuLabel.wanted = app.show.cores;
  memoryLabel.wanted = app.show.memory;
  for (const text of shareLabels.values()) {
    if (!app.show.shares || !app.show.memory || camera.position.distanceTo(text.at) > 80) text.wanted = false;
    else if (text.element.textContent) text.wanted = true;
  }
}
