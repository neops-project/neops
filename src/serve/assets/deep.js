// The finer things: threads of the selected program, process IDs, drive traffic
// and processor of each process, interrupts, USB devices and drivers.

import * as THREE from './three.module.min.js';
import { app, key, scene, camera, label, drop, bytes, count, FLOW } from './stage.js';
import { programs, top } from './city.js';
import { coreTop } from './machine.js';
import { send } from './traffic.js';

export const pickables = [];

function lines(color, opacity) {
  const made = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial(
    { color, transparent: true, opacity, depthWrite: false, blending: THREE.AdditiveBlending }));
  made.frustumCulled = false;
  scene.add(made);
  return made;
}

function setLines(made, points) {
  made.geometry.dispose();
  made.geometry = new THREE.BufferGeometry().setFromPoints(points);
}

const part = (name, mesh, priority) => ({ kind: 'part', name, lines: [name], mesh, label: label(name, 'part', priority) });

function remove(thing) {
  drop(thing.label);
  if (thing.mesh.isMesh) {
    scene.remove(thing.mesh);
    thing.mesh.material.dispose();
    const at = pickables.indexOf(thing.mesh);
    if (at >= 0) pickables.splice(at, 1);
  }
}

function solid(geometry, color, intensity = 0.3) {
  const mesh = new THREE.Mesh(geometry, new THREE.MeshStandardMaterial(
    { color, emissive: color, emissiveIntensity: intensity, roughness: 0.45 }));
  scene.add(mesh);
  return mesh;
}

// ------------------------------------------------- threads of the selection

const cube = new THREE.BoxGeometry(0.34, 0.34, 0.34);
const threads = new Map();
const threadStems = lines(0x9fb8ff, 0.22);
const threadCores = lines(0xfff0a0, 0.5);
let owner = null;
let measured = 0;
let spin = 0;

export function clearThreads() {
  for (const thread of threads.values()) remove(thread);
  threads.clear();
  owner = null;
}

// Takes over what the card has read about the selected program.
export function setThreads(program, found) {
  if (program !== owner) clearThreads();
  const now = performance.now();
  const since = owner ? (now - measured) / 1000 : 0;
  owner = program;
  measured = now;
  const alive = new Set();
  for (const one of found) {
    let thread = threads.get(one.id);
    if (!thread) {
      const mesh = solid(cube, 0x8fa8e8);
      thread = { ...part(one.name, mesh, 1), id: one.id, seconds: one.seconds, percent: 0 };
      mesh.userData.thing = thread;
      pickables.push(mesh);
      threads.set(one.id, thread);
    } else if (since > 0.5) {
      thread.percent = Math.max((one.seconds - thread.seconds) / since * 100, 0);
      thread.seconds = one.seconds;
    }
    Object.assign(thread, { name: one.name, state: one.state, core: one.core });
    thread.lines = [`thread ${one.name}`, `${one.id} of ${program.name}`,
      `${Math.round(thread.percent)}% CPU · ${one.seconds}s altogether · state ${one.state}`, `last ran on cpu${one.core}`];
    thread.label.element.textContent = one.name;
    const color = one.state === 'R' ? 0xfff0a0 : one.state === 'D' ? 0xffb020 : thread.percent >= 1 ? 0xff9d5c : 0x6f86c8;
    thread.mesh.material.color.setHex(color);
    thread.mesh.material.emissive.setHex(color);
    alive.add(one.id);
  }
  for (const [id, thread] of threads) {
    if (alive.has(id)) continue;
    remove(thread);
    threads.delete(id);
  }
}

// The busiest stand nearest to the middle, in rings above the program.
const RINGS = [[1.5, 8], [2.6, 16], [3.7, 24]];

function animateThreads(seconds) {
  if (owner && (!app.show.threads || app.replaying || (app.selected !== owner && app.followed !== owner))) clearThreads();
  const stems = [];
  const cores = [];
  if (owner) {
    if (!app.paused) spin += seconds * 0.12;
    const from = top(owner);
    const order = [...threads.values()].sort((a, b) => b.percent - a.percent || b.seconds - a.seconds || a.id - b.id);
    let ring = 0;
    let used = 0;
    order.forEach((thread, i) => {
      if (used === RINGS[ring][1] && ring < RINGS.length - 1) { ring++; used = 0; }
      const [radius, places] = RINGS[ring];
      const angle = used++ / places * Math.PI * 2 + spin * (ring % 2 ? -1 : 1);
      const at = thread.mesh.position;
      at.set(from.x + Math.cos(angle) * radius, from.y + 2.2 + ring * 0.25, from.z + Math.sin(angle) * radius);
      thread.mesh.scale.setScalar(1 + Math.min(thread.percent / 60, 1.2));
      stems.push(from, at.clone());
      const core = thread.state === 'R' || thread.percent >= 5 ? coreTop(thread.core) : null;
      if (core) cores.push(at.clone(), core);
      thread.label.at.set(at.x, at.y + 0.3, at.z);
      const marked = thread === app.hovered || thread === app.selected;
      thread.label.priority = marked ? 1000 : 960 - i;
      thread.label.wanted = marked || i < 8;
      thread.label.element.classList.toggle('marked', marked);
    });
  }
  setLines(threadStems, stems);
  setLines(threadCores, cores);
}

// -------------------------------------------- processes: ID, drives, processor

const PIDS = 48;
const pids = Array.from({ length: PIDS }, () => label('', 'pid', 0));
const bar = new THREE.BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
const meters = new THREE.InstancedMesh(bar, new THREE.MeshBasicMaterial({ color: 0xffffff }), 600);
meters.frustumCulled = false;
scene.add(meters);
const pins = lines(0xfff0a0, 0.3);
const place = new THREE.Matrix4();
const tone = new THREE.Color();
const probe = new THREE.Vector3();
let named = 0;

function animateProcesses(now) {
  const towers = app.show.processes;
  let n = 0;
  const wires = [];
  const near = [];
  for (const program of programs.values()) {
    if (program.district === 'kernel' && !app.show.kernel) continue;
    for (const one of program.processes) {
      if (one.x === undefined) continue;
      if (app.show.processio && towers && one.read + one.written > 1024) {
        for (const [i, rate, color] of [[0, one.read, FLOW.read], [1, one.written, FLOW.write]]) {
          if (rate <= 1024 || n >= 600) continue;
          place.makeScale(0.14, Math.min(Math.log10(rate / 1024 + 1) * 1.5, 6), 0.14)
            .setPosition(one.x + one.w / 2 + 0.12, 0.03, one.z + (i ? 0.2 : -0.2));
          meters.setMatrixAt(n, place);
          meters.setColorAt(n++, tone.setHex(color));
        }
      }
      if (app.show.pinning && one.cpu >= 2 && !app.paused) {
        const core = coreTop(one.core);
        if (core) wires.push(core, new THREE.Vector3(one.x, towers ? one.h : program.tall, one.z));
      }
      if (app.show.pids && towers && now - named > 300) {
        const distance = camera.position.distanceTo(probe.set(one.x, one.h, one.z));
        if (distance < 34) near.push([distance, one]);
      }
    }
  }
  meters.count = n;
  meters.instanceMatrix.needsUpdate = true;
  if (meters.instanceColor) meters.instanceColor.needsUpdate = true;
  setLines(pins, wires);
  if (!app.show.pids || !towers) {
    for (const text of pids) text.wanted = false;
  } else if (now - named > 300) {
    named = now;
    near.sort((a, b) => a[0] - b[0]);
    pids.forEach((text, i) => {
      const one = near[i]?.[1];
      text.wanted = Boolean(one);
      if (!one) return;
      text.element.textContent = String(one.pid);
      text.at.set(one.x, one.h + 0.1, one.z);
    });
  }
}

// --------------------------------------------------------------- interrupts

const FRIENDLY = {
  i915: 'graphics', xe: 'graphics', iwlwifi: 'wireless', xhci_hcd: 'USB', i8042: 'keyboard', acpi: 'firmware',
  AudioDSP: 'sound', thunderbolt: 'thunderbolt', mei_me: 'management engine', intel_vpu: 'AI unit',
  mtk_t7xx: 'mobile modem', i801_smbus: 'sensor bus', i2c_designware: 'input bus', idma64: 'copy unit',
};
export const friendly = name => FRIENDLY[name] ?? (name.startsWith('SYNA') || name.startsWith('ELAN') ? 'touchpad'
  : name.startsWith('nvme') ? `drive ${name}` : name);

const chip = new THREE.BoxGeometry(1, 0.35, 1);
const chips = new Map();
const wiring = lines(0xff8a65, 0.22);

function setInterrupts(sources, moving) {
  const devices = app.show.interrupts ? sources.filter(s => s.device) : [];
  const now = performance.now();
  // Each source keeps its place on the crown while it is heard of.
  for (const source of devices) {
    let one = chips.get(source.name);
    if (!one) {
      const used = new Set([...chips.values()].map(c => c.slot));
      let slot = 0;
      while (used.has(slot)) slot++;
      if (slot >= 18) continue;
      const mesh = solid(chip, 0xff8a65);
      // Places spread around the middle, each new one far from the others.
      const angle = slot * 2.39996;
      mesh.position.set(Math.cos(angle) * 8.6, 8.5, Math.sin(angle) * 8.6);
      one = { ...part(friendly(source.name), mesh, 22), slot };
      mesh.userData.thing = one;
      pickables.push(mesh);
      one.label.at.set(mesh.position.x, mesh.position.y + 0.5, mesh.position.z);
      chips.set(source.name, one);
    }
    one.seen = now;
    one.rates = source.rates;
    one.total = source.rates.reduce((a, b) => a + b, 0);
    const most = source.rates.map((r, i) => [r, i]).sort((a, b) => b[0] - a[0]).filter(c => c[0] > 0).slice(0, 4);
    one.most = most;
    one.lines = [`interrupts of ${friendly(source.name)}`, `${source.name} · ${count(one.total)} a second`,
      ...most.map(([rate, i]) => `cpu${i}: ${count(rate)}/s`)];
    one.label.element.textContent = `${friendly(source.name)} ${count(one.total)}/s`;
    if (moving) {
      for (const [rate, i] of most) {
        const core = coreTop(i);
        if (!core) continue;
        for (let k = 0; k < Math.min(Math.ceil(Math.log10(rate + 1)), 3); k++) {
          send(one.mesh.position, core, 0xff8a65, 0.55, k * 0.14, 0.9);
        }
      }
    }
  }
  for (const [name, one] of chips) {
    if (app.show.interrupts && now - one.seen < 20000) continue;
    remove(one);
    chips.delete(name);
  }
}

function animateInterrupts() {
  const wires = [];
  for (const one of chips.values()) {
    for (const [, i] of one.most ?? []) {
      const core = coreTop(i);
      if (core) wires.push(one.mesh.position.clone(), core);
    }
    const marked = one === app.hovered || one === app.selected;
    one.mesh.material.emissiveIntensity = 0.15 + Math.min(Math.log10((one.total ?? 0) + 1) / 5, 0.7) + (marked ? 0.6 : 0);
    one.label.wanted = app.show.names || marked;
    one.label.element.classList.toggle('marked', marked);
  }
  setLines(wiring, wires);
}

// -------------------------------------------------- USB devices and drivers

const plug = new THREE.CylinderGeometry(0.55, 0.55, 1.1, 6).translate(0, 0.55, 0);
let usb = [];
let drivers = [];
const usbTitle = label('USB devices', 'zone', 84);
usbTitle.at.set(0, 0.2, 27.5);
const driverTitle = label('drivers in the kernel', 'zone', 83);
const CELL = 1.15;
const COLUMNS = 16;
const slab = new THREE.InstancedMesh(bar, new THREE.MeshStandardMaterial(
  { color: 0xffffff, emissive: 0x2a2060, roughness: 0.5 }), 600);
slab.frustumCulled = false;
slab.count = 0;
scene.add(slab);
slab.userData.pick = i => drivers[i] ?? null;
pickables.push(slab);
const depends = lines(0xffffff, 0.8);
// The name of the driver that is pointed at, and the colour it had.
const pointed = label('', 'part marked', 1000);
pointed.wanted = false;
let lit = [];

export const driverField = { x: 27, z: -15 };

function setUsb(found) {
  for (const one of usb) remove(one);
  usb = found.map((device, i) => {
    const mesh = solid(plug, 0x4aa8d8);
    mesh.position.set((i % 2 ? 1 : -1) * 1.8, 0, 30 + Math.floor(i / 2) * 2.8);
    const thing = part(device.name, mesh, 21);
    thing.lines = [device.name, device.maker || 'USB device', `${device.speed} Mbit/s`];
    thing.label.at.set(mesh.position.x, 1.6, mesh.position.z);
    mesh.userData.thing = thing;
    pickables.push(mesh);
    return thing;
  });
}

function setDrivers(modules) {
  modules.sort((a, b) => a[0].localeCompare(b[0]));
  const before = new Map(drivers.map(d => [d.name, d]));
  drivers = modules.slice(0, 600).map(([name, size, users], i) => {
    const x = driverField.x + (i % COLUMNS) * CELL;
    const z = driverField.z - Math.floor(i / COLUMNS) * CELL;
    const height = 0.15 + Math.log2(size + 1) * 0.16;
    const thing = before.get(name) ?? { kind: 'part', name, mesh: { position: new THREE.Vector3() } };
    before.delete(name);
    Object.assign(thing, { users, height, index: i });
    thing.mesh.position.set(x, height, z);
    thing.lines = [`driver ${name}`, `${bytes(size * 1024)} in the kernel`,
      users.length ? `used by ${users.slice(0, 8).join(', ')}${users.length > 8 ? ' …' : ''}` : 'used by no other driver'];
    place.makeScale(CELL * 0.72, height, CELL * 0.72).setPosition(x, 0.03, z);
    slab.setMatrixAt(i, place);
    thing.color = new THREE.Color().setHSL(0.72 - Math.min(users.length, 8) * 0.035, 0.6, 0.35 + Math.min(users.length, 8) * 0.04);
    slab.setColorAt(i, thing.color);
    return thing;
  });
  slab.count = drivers.length;
  slab.instanceMatrix.needsUpdate = true;
  if (slab.instanceColor) slab.instanceColor.needsUpdate = true;
  slab.boundingSphere = null;
  driverTitle.at.set(driverField.x + COLUMNS * CELL / 2, 0.2, driverField.z + 2);
}

let asked = 0;

// What the inventory has found so far: how many USB devices and drivers, how
// many interrupt sources stand on the crown, and how far the drivers reach.
export function inventory() {
  return { usb: usb.length, drivers: drivers.length, sources: chips.size, rows: Math.ceil(drivers.length / COLUMNS) };
}

export const loadInventory = () => askInventory();

async function askInventory() {
  asked = performance.now();
  try {
    const answer = await fetch(`/inventory?k=${encodeURIComponent(key)}`);
    if (!answer.ok) return;
    const found = await answer.json();
    setUsb(found.usb);
    setDrivers(found.modules);
  } catch { /* A lost connection is shown elsewhere. */ }
}

export const findable = () => [
  ...(app.show.usb ? usb.map(thing => [thing, 'USB device']) : []),
  ...(app.show.drivers ? drivers.map(thing => [thing, 'driver']) : []),
  ...(app.show.interrupts ? [...chips.values()].map(thing => [thing, 'interrupts']) : []),
];

function animateInventory(now) {
  if ((app.show.usb || app.show.drivers) && now - asked > (usb.length || drivers.length ? 30000 : 3000)) askInventory();
  usbTitle.wanted = app.show.usb && usb.length > 0;
  for (const one of usb) {
    one.mesh.visible = app.show.usb;
    const marked = one === app.hovered || one === app.selected;
    one.label.wanted = app.show.usb && (app.show.names || marked);
    one.label.element.classList.toggle('marked', marked);
  }
  slab.visible = app.show.drivers;
  driverTitle.wanted = app.show.drivers && drivers.length > 0;
  // The driver pointed at or chosen is bright, with lines to those needing it.
  const marked = app.show.drivers ? [app.hovered, app.selected].filter(thing => drivers.includes(thing)) : [];
  if (marked.length !== lit.length || marked.some((thing, i) => thing !== lit[i])) {
    for (const thing of lit) if (drivers.includes(thing)) slab.setColorAt(thing.index, thing.color);
    for (const thing of marked) slab.setColorAt(thing.index, tone.setHex(0xffffff));
    if (slab.instanceColor) slab.instanceColor.needsUpdate = true;
    lit = marked;
  }
  const wires = [];
  for (const thing of marked) {
    for (const name of thing.users) {
      const user = drivers.find(d => d.name === name);
      if (user) wires.push(thing.mesh.position.clone(), user.mesh.position.clone());
    }
  }
  setLines(depends, wires);
  pointed.wanted = marked.length > 0;
  if (marked[0]) {
    pointed.element.textContent = marked[0].name;
    pointed.at.copy(marked[0].mesh.position).y += 0.4;
  }
}

// -------------------------------------------------------------------- all

export function setDeep(state, moving) {
  setInterrupts(state.hw.interrupts, moving);
}

export function animateDeep(now, seconds) {
  animateThreads(seconds);
  animateProcesses(now);
  animateInterrupts();
  animateInventory(now);
}
