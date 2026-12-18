// The programs: each has a lot in its district, with one tower for each of its
// processes. Ports they listen on stand on them as masts, and pipes and sockets
// between them run through the streets.

import * as THREE from './three.module.min.js';
import { app, scene, label, drop, bytes, userName } from './stage.js';

const DISTRICTS = {
  system: { title: 'System services', side: -1, front: -1, color: 0x4f7cff },
  apps: { title: 'Applications', side: -1, front: 1, color: 0x2fd6a0 },
  desktop: { title: 'Desktop session', side: 1, front: 1, color: 0x2fc4e8 },
  // Kernel threads are many and small, and get one large field.
  kernel: { title: 'Kernel threads', side: 1, front: -1, color: 0x9a7bff },
};
const SPACING = 3.7;
const LOT = 3.1;
const STARTX = 6.4;
const STARTZ = 14.5;
const KERNEL_CELL = 0.95;
// Applications stand in strips, one or more for each service that brought
// several of them, this many lots deep.
const DEPTH = 6;
const GROUP = 3;

// The places of a district, those nearest to the middle of the city first.
const PLACES = [];
for (let row = 0; row < 40; row++) {
  for (let column = 0; column < 11; column++) PLACES.push([column, row]);
}
PLACES.sort((a, b) => Math.hypot(a[0], a[1] * 1.6) - Math.hypot(b[0], b[1] * 1.6));

const flatten = geometry => geometry.rotateX(-Math.PI / 2);
const square = flatten(new THREE.PlaneGeometry(1, 1));
const outline = new THREE.EdgesGeometry(square);

function segments(color, opacity, additive = true) {
  const made = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial(
    { color, transparent: true, opacity, depthWrite: false, blending: additive ? THREE.AdditiveBlending : THREE.NormalBlending }));
  made.frustumCulled = false;
  scene.add(made);
  return made;
}

function setSegments(lines, points) {
  lines.geometry.dispose();
  lines.geometry = new THREE.BufferGeometry().setFromPoints(points);
}

for (const district of Object.values(DISTRICTS)) {
  district.used = new Set();
  district.floor = new THREE.Mesh(square, new THREE.MeshBasicMaterial(
    { color: district.color, transparent: true, opacity: 0.035, depthWrite: false }));
  district.border = new THREE.LineSegments(outline, new THREE.LineBasicMaterial(
    { color: district.color, transparent: true, opacity: 0.55 }));
  district.floor.visible = district.border.visible = false;
  scene.add(district.floor, district.border);
  district.label = label(district.title, 'zone', 88);
  district.extent = [3, 2];
}

function spread(district, width, depth) {
  const x = district.side * (STARTX - SPACING / 2 + width / 2);
  const z = district.front * (STARTZ - SPACING / 2 + depth / 2);
  district.placed = true;
  for (const part of [district.floor, district.border]) {
    part.visible = true;
    part.scale.set(width, 1, depth);
    part.position.set(x, 0.01, z);
  }
  // Below the names of the strips, where a district has them.
  district.label.at.set(x, 0.2, z + district.front * (depth / 2 + (district === DISTRICTS.apps ? 3.6 : 1.8)));
}

// Platforms grow with their district and never shrink, so nothing jumps.
function grow(district, column, row) {
  district.extent = [Math.max(district.extent[0], column + 1), Math.max(district.extent[1], row + 1)];
  spread(district, district.extent[0] * SPACING, district.extent[1] * SPACING);
}

// A free place, and how to give it back.
function takeSlot(district) {
  let slot = 0;
  while (district.used.has(slot) && slot < PLACES.length - 1) slot++;
  district.used.add(slot);
  const [column, row] = PLACES[slot];
  grow(district, column, row);
  return { column, row, release: () => district.used.delete(slot) };
}

// The strips of the applications: whose each is, and the rows taken.
const strips = [];

function takeInStrip(district, group) {
  let column = strips.findIndex(s => s.group === group && s.rows.size < DEPTH);
  if (column < 0) column = strips.findIndex(s => s.rows.size === 0);
  if (column < 0) column = strips.push({ group, rows: new Set() }) - 1;
  const strip = strips[column];
  strip.group = group;
  let row = 0;
  while (strip.rows.has(row)) row++;
  strip.rows.add(row);
  grow(district, column, row);
  return { column, row, release: () => strip.rows.delete(row) };
}

// Short names for services: `org.kde.konsole (flatpak)` is konsole.
function groupName(service) {
  const plain = service.replace(/ \(flatpak\)$/, '').replace(/^login session.*/, 'login session');
  return /^[a-z]+\.[^ ]+\.[^ .]+$/i.test(plain) ? plain.slice(plain.lastIndexOf('.') + 1) : plain;
}

export const programs = new Map();
const processes = new Map();

function settle(program, name, group = '') {
  program.slot?.release();
  program.district = name;
  program.group = group;
  const district = DISTRICTS[name];
  if (name === 'kernel') {
    program.slot = null;
    program.x = district.side * (STARTX + 9);
    program.z = district.front * (STARTZ + 8);
  } else {
    program.slot = name === 'apps' ? takeInStrip(district, group) : takeSlot(district);
    const { column, row } = program.slot;
    program.x = district.side * (STARTX + column * SPACING);
    program.z = district.front * (STARTZ + row * SPACING);
  }
  program.color = new THREE.Color(district.color);
  for (const part of [program.plate, program.rim]) {
    part.position.set(program.x, 0.03, program.z);
    part.material.color.copy(program.color);
  }
}

function createProgram(name, districtName, group) {
  const plate = new THREE.Mesh(square, new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.1, depthWrite: false }));
  const rim = new THREE.LineSegments(outline, new THREE.LineBasicMaterial({ transparent: true, opacity: 0.35 }));
  plate.scale.set(LOT, 1, LOT);
  rim.scale.set(LOT, 1, LOT);
  scene.add(plate, rim);
  const program = {
    kind: 'program', name, plate, rim, cpu: 0, rss: 0, count: 0, gpu: 0, threads: 0, service: '', core: 0,
    heat: 1, tall: 0.5, tallest: 0.5, whole: 0.5, uids: new Set(), open: true, seen: performance.now(), ghost: true, ports: [], processes: [], label: label(name, '', 1),
  };
  plate.userData.thing = program;
  settle(program, districtName, group);
  programs.set(name, program);
  return program;
}

export function removeProgram(program) {
  scene.remove(program.plate, program.rim);
  program.plate.material.dispose();
  program.rim.material.dispose();
  program.slot?.release();
  drop(program.label);
  if (program.mast) drop(program.mast);
  for (const one of program.processes) processes.delete(one.pid);
  programs.delete(program.name);
  if (app.selected === program) app.selected = null;
  if (app.followed === program) app.followed = null;
}

// A program that has not been listed yet, such as one that only runs briefly.
export function programOf(name) {
  let program = programs.get(name);
  if (!program) program = createProgram(name, name === 'kernel threads' ? 'kernel' : 'apps');
  program.seen = performance.now();
  return program;
}

export const top = program => new THREE.Vector3(program.x, program.tall + 0.3, program.z);

// Takes over the programs and processes of one reading.
export function setCity(state, jump) {
  const now = performance.now();
  const names = state.programs.map(p => p.name);
  const sizes = new Map();
  for (const one of state.programs) {
    if (one.district === 'apps' && one.service) sizes.set(groupName(one.service), (sizes.get(groupName(one.service)) ?? 0) + 1);
  }
  const groupOf = one => {
    const name = one.district === 'apps' && one.service ? groupName(one.service) : '';
    return sizes.get(name) >= GROUP || strips.some(s => s.group === name && s.rows.size) ? name : '';
  };
  // The largest groups first, so that each gets strips side by side.
  const rank = one => (groupOf(one) ? sizes.get(groupOf(one)) : 0);
  const ordered = [...state.programs].sort((a, b) => rank(b) - rank(a) || groupOf(a).localeCompare(groupOf(b)));
  for (const one of ordered) {
    let program = programs.get(one.name);
    if (!program) program = createProgram(one.name, one.district, groupOf(one));
    // One first seen in an event gets its proper place once it is listed.
    else if (program.district !== one.district || program.ghost) settle(program, one.district, groupOf(one));
    Object.assign(program, {
      cpu: one.cpu, rss: one.rss, count: one.count, service: one.service, core: one.core,
      seen: now, ghost: false, processes: [], gpu: 0, threads: 0, ports: [], uids: new Set(), open: false,
    });
  }
  const alive = new Set();
  for (const [pid, index, cpu, rss, threads, status, gpu, core, read, written, age, uid, open] of state.processes) {
    const program = programs.get(names[index]);
    let one = processes.get(pid);
    if (!one || one.program !== program) {
      one = { kind: 'process', pid, program, h: jump ? null : 0.01 };
      processes.set(pid, one);
    }
    Object.assign(one, { cpu, rss, threads, state: status, gpu, core, read, written, age, uid, open: Boolean(open) });
    program.uids.add(uid);
    program.open ||= one.open;
    program.processes.push(one);
    program.gpu += gpu;
    program.threads += threads;
    alive.add(pid);
  }
  for (const pid of processes.keys()) {
    if (!alive.has(pid)) processes.delete(pid);
  }
  for (const program of programs.values()) {
    // Looking at another time, what is not there goes at once.
    if (jump && !names.includes(program.name)) removeProgram(program);
  }
  for (const [name, port] of state.listeners) programs.get(name)?.ports.push(port);
  for (const program of programs.values()) arrange(program);
  drawStrips();
  setRoads(state.links);
}

const stripLines = segments(0x7dffd0, 0.8);
const stripNames = new Map();

// A frame and a name around the strips of each group.
export function drawStrips() {
  const district = DISTRICTS.apps;
  const points = [];
  const named = new Set();
  stripBoxes.length = 0;
  for (let from = 0, to; from < strips.length; from = to) {
    const group = strips[from].rows.size ? strips[from].group : '';
    for (to = from + 1; to < strips.length && strips[to].rows.size && strips[to].group === group; to++);
    if (!group) continue;
    const rows = Math.max(...strips.slice(from, to).flatMap(s => [...s.rows])) + 1;
    const x = [from, to].map(c => district.side * (STARTX - SPACING / 2 + c * SPACING + (c === from ? 0.12 : -0.12)));
    const z = [0, rows].map(r => district.front * (STARTZ - SPACING / 2 + r * SPACING + (r ? -0.12 : 0.12)));
    stripBoxes.push({ group, x: (x[0] + x[1]) / 2, z: (z[0] + z[1]) / 2, w: Math.abs(x[1] - x[0]), d: Math.abs(z[1] - z[0]) });
    const corner = (i, j) => new THREE.Vector3(x[i], 0.05, z[j]);
    points.push(corner(0, 0), corner(1, 0), corner(1, 0), corner(1, 1), corner(1, 1), corner(0, 1), corner(0, 1), corner(0, 0));
    if (named.has(group)) continue;
    named.add(group);
    if (!stripNames.has(group)) stripNames.set(group, label(group, 'zone strip', 60));
    const members = [...programs.values()].filter(p => p.group === group);
    stripNames.get(group).element.textContent = app.show.totals
      ? `${group} · ${members.length} · ${bytes(members.reduce((sum, p) => sum + p.rss, 0) * 1024)}` : group;
    stripNames.get(group).at.set((x[0] + x[1]) / 2, 0.2, district.front * (STARTZ - SPACING / 2 + district.extent[1] * SPACING + 0.9));
  }
  for (const [group, text] of stripNames) {
    if (named.has(group)) continue;
    drop(text);
    stripNames.delete(group);
  }
  setSegments(stripLines, points);
}

// Where each tower of a program stands.
function arrange(program) {
  program.processes.sort((a, b) => a.pid - b.pid);
  const n = program.processes.length;
  const columns = Math.ceil(Math.sqrt(n)) || 1;
  const kernel = program.district === 'kernel';
  const cell = kernel ? KERNEL_CELL : LOT * 0.94 / columns;
  let tallest = 0.3;
  program.processes.forEach((one, i) => {
    one.x = program.x + (i % columns - (columns - 1) / 2) * cell;
    one.z = program.z + (Math.floor(i / columns) - (Math.ceil(n / columns) - 1) / 2) * cell;
    one.w = kernel ? cell * 0.6 : Math.min(cell * 0.82, 2.3);
    // Height stands for memory; kernel threads have none and rise with work.
    one.goal = kernel ? 0.25 + Math.min(one.cpu * 0.12, 3) : Math.min(0.35 + Math.sqrt(one.rss / 1024) * 0.36, 18);
    one.h ??= one.goal;
    tallest = Math.max(tallest, one.goal);
  });
  program.tallest = tallest;
  // As one building, it stands for all of them together.
  program.whole = kernel ? 0.4 + Math.min(program.cpu * 0.05, 3) : Math.min(0.35 + Math.sqrt(program.rss / 1024) * 0.36, 18);
  program.one ??= program.whole;
  if (kernel) {
    const side = Math.max(columns * KERNEL_CELL + 1, 6);
    program.plate.scale.set(side, 1, side);
    program.rim.scale.set(side, 1, side);
    // The field grows from the corner nearest to the middle.
    const district = DISTRICTS.kernel;
    program.x = district.side * (STARTX - SPACING / 2 + side / 2);
    program.z = district.front * (STARTZ - SPACING / 2 + side / 2);
    for (const part of [program.plate, program.rim]) part.position.set(program.x, 0.03, program.z);
    spread(district, side, side);
    program.label.at.set(program.x, 1, program.z);
  }
}

// ---------------------------------------------------------------- the towers

const CAPACITY = 6000;
const block = new THREE.BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
const tint = new THREE.InstancedBufferAttribute(new Float32Array(CAPACITY * 3), 3);
const info = new THREE.InstancedBufferAttribute(new Float32Array(CAPACITY * 4), 4);
const seed = new THREE.InstancedBufferAttribute(new Float32Array(CAPACITY), 1);
block.setAttribute('tint', tint);
block.setAttribute('info', info);
block.setAttribute('seed', seed);

// Walls with windows: the more a process works, the more of them are lit.
const walls = new THREE.ShaderMaterial({
  uniforms: { time: { value: 0 }, thermal: { value: 0 } },
  vertexShader: `
    attribute vec3 tint; attribute vec4 info; attribute float seed;
    varying vec3 color; varying vec4 about; varying float id; varying vec3 local; varying vec3 size; varying vec3 facing;
    void main() {
      color = tint; about = info; id = seed; facing = normal;
      size = vec3(length(instanceMatrix[0].xyz), length(instanceMatrix[1].xyz), length(instanceMatrix[2].xyz));
      local = position * size;
      gl_Position = projectionMatrix * modelViewMatrix * instanceMatrix * vec4(position, 1.0);
    }`,
  fragmentShader: `
    uniform float time; uniform float thermal;
    varying vec3 color; varying vec4 about; varying float id; varying vec3 local; varying vec3 size; varying vec3 facing;
    float chance(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
    void main() {
      bool roof = facing.y > 0.5;
      bool side = abs(facing.x) > 0.5;
      vec2 at = roof ? local.xz + size.xz * 0.5 : vec2((side ? local.z + size.z * 0.5 : local.x + size.x * 0.5), local.y);
      vec2 extent = roof ? size.xz : vec2(side ? size.z : size.x, size.y);
      vec2 away = min(at, extent - at) / max(fwidth(at), vec2(1e-5));
      float rim = 1.0 - clamp(min(away.x, away.y) - 0.4, 0.0, 1.0);
      float cpu = about.x, lit = about.y, mark = about.z, heat = about.w;
      vec3 c = color * (roof ? 0.34 : side ? 0.12 : 0.2);
      if (!roof) {
        vec2 grid = at / vec2(0.24, 0.32);
        vec2 f = fract(grid), cell = floor(grid) + id;
        float window = step(0.2, f.x) * step(f.x, 0.8) * step(0.28, f.y) * step(f.y, 0.78);
        float on = step(chance(cell), lit);
        // Busy ones flicker.
        on *= 1.0 - step(0.25, cpu) * step(0.65, chance(cell + floor(time * 4.0))) * 0.8;
        // Too small to tell apart, the windows become an even glow.
        float fine = 1.0 - smoothstep(0.3, 0.7, fwidth(grid.x));
        vec3 lamp = mix(vec3(0.55, 0.8, 1.0), vec3(1.0, 0.75, 0.35), clamp(cpu * 2.0, 0.0, 1.0));
        c = mix(c, lamp * (0.45 + cpu), window * on * fine);
        c += color * lit * 0.22 * (1.0 - fine);
      }
      c += color * (cpu * 0.6 + heat * 0.18);
      c = mix(c, color * (roof ? 1.25 : 0.8) + 0.02, rim * 0.75);
      if (thermal > 0.5) c = vec3(0.022 + pow(cpu, 0.55) * 0.9 + heat * 0.02 + rim * 0.045);
      if (mark > 0.5) c = c * 1.5 + 0.09 + rim * 0.5;
      if (mark < -0.5) c *= 0.12;
      gl_FragColor = vec4(c, 1.0);
    }`,
});

export const towers = new THREE.InstancedMesh(block, walls, CAPACITY);
towers.frustumCulled = false;
towers.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
scene.add(towers);
// Which process each instance stands for.
let drawn = [];
towers.userData.pick = instance => drawn[instance];

const HOT = new THREE.Color(0xff5a2a);
// What runs as root, and what we may not look into.
const ROOT = new THREE.Color(0xff3b4d);
const CLOSED = new THREE.Color(0x3b4152);
const BAD = new THREE.Color(0xff2d4f);
const HALTED = new THREE.Color(0x8890a0);
const WAITING = new THREE.Color(0xffb020);
const paint = new THREE.Color();
const place = new THREE.Matrix4();

// ---------------------------------------------------------------- the masts

const mastLines = segments(0xffd76a, 0.6);
const beacons = new THREE.InstancedMesh(new THREE.OctahedronGeometry(0.22),
  new THREE.MeshBasicMaterial({ color: 0xffd76a }), 400);
beacons.frustumCulled = false;
scene.add(beacons);

// Violet rings over programs that use the graphics processor.
const halos = new THREE.InstancedMesh(flatten(new THREE.RingGeometry(1.5, 1.72, 40)),
  new THREE.MeshBasicMaterial({ color: 0xff5fd2, transparent: true, opacity: 0.85, side: THREE.DoubleSide }), 100);
halos.frustumCulled = false;
scene.add(halos);

export function animateCity(now, seconds, camera) {
  const ease = 1 - Math.exp(-seconds * 6);
  walls.uniforms.time.value = (now / 1000) % 1000;
  walls.uniforms.thermal.value = app.look === 'thermal' ? 1 : 0;
  const focus = app.followed;
  const selected = app.selected?.kind === 'process' ? app.selected.program : app.selected;
  const hovered = app.hovered?.kind === 'process' ? app.hovered.program : app.hovered;

  const each = app.show.processes;
  const windows = app.show.windows;
  const { floor, border, label: title } = DISTRICTS.kernel;
  floor.visible = border.visible = title.wanted = app.show.kernel && DISTRICTS.kernel.extent[0] > 3;
  stripLines.visible = app.show.strips;
  for (const text of stripNames.values()) text.wanted = app.show.strips;

  let n = 0;
  let masts = 0;
  let rings = 0;
  const mastPoints = [];
  drawn = [];
  for (const program of programs.values()) {
    // Ended programs disappear after a moment. Time stands still while paused.
    if (app.paused) program.seen = now;
    if (now - program.seen > (program.ghost ? 3500 : 2500)) {
      removeProgram(program);
      continue;
    }
    if (!app.paused) program.heat *= Math.exp(-seconds * 1.6);
    const hidden = program.district === 'kernel' && !app.show.kernel;
    program.tall = each ? program.tallest : program.whole;
    const ours = program.district !== 'kernel';
    const asRoot = ours && app.show.owners && program.uids.has(0);
    const closed = ours && app.show.closed && !program.open;
    program.plate.material.color.copy(asRoot ? ROOT : closed ? CLOSED : program.color);
    program.rim.material.color.copy(program.plate.material.color);
    program.plate.visible = program.rim.visible = !hidden;
    const marked = program === selected || program === hovered || program === focus;
    const dim = focus && program !== focus;
    program.plate.material.opacity = marked ? 0.32 : 0.07 + Math.min(program.cpu / 200, 0.25) + program.heat * 0.08;
    program.rim.material.opacity = marked ? 1 : dim ? 0.08 : (asRoot ? 0.95 : 0.3) + program.heat * 0.25;
    if (asRoot && !marked) program.plate.material.opacity = Math.max(program.plate.material.opacity, 0.16);
    if (!hidden && !each && n < CAPACITY) {
      // One building for the whole program.
      program.one += (program.whole - program.one) * ease;
      const wide = program.district === 'kernel' ? program.plate.scale.x * 0.9 : LOT * 0.74;
      place.makeScale(wide, Math.max(program.one, 0.02), wide).setPosition(program.x, 0.03, program.z);
      towers.setMatrixAt(n, place);
      const cpu = Math.min(program.cpu / 100, 1);
      paint.copy(closed ? CLOSED : program.color).lerp(HOT, Math.min(cpu * 1.6, 1));
      tint.setXYZ(n, paint.r, paint.g, paint.b);
      const lit = windows && !closed ? Math.min(0.05 + cpu * 0.9 + Math.log2(program.threads + 1) * 0.022, 0.95) : 0;
      info.setXYZW(n, cpu, lit, marked ? 1 : dim ? -1 : 0, program.heat);
      seed.setX(n, (program.slot?.column ?? 0) * 17 + (program.slot?.row ?? 0));
      drawn[n++] = program;
    }
    if (!hidden && each) {
      for (const one of program.processes) {
        if (n >= CAPACITY) break;
        one.h += (one.goal - one.h) * ease;
        place.makeScale(one.w, Math.max(one.h, 0.02), one.w).setPosition(one.x, 0.03, one.z);
        towers.setMatrixAt(n, place);
        const cpu = Math.min(one.cpu / 100, 1);
        const locked = ours && app.show.closed && !one.open;
        paint.copy(locked ? CLOSED : program.color).lerp(HOT, Math.min(cpu * 1.6, 1));
        if (one.state === 'Z') paint.copy(BAD);
        if (one.state === 'T' || one.state === 't') paint.copy(HALTED);
        if (one.state === 'D') paint.copy(WAITING);
        tint.setXYZ(n, paint.r, paint.g, paint.b);
        const lit = Math.min(0.05 + cpu * 0.9 + Math.log2(one.threads + 1) * 0.022 + (one.state === 'R' ? 0.25 : 0), 0.95);
        const picked = one === app.hovered || one === app.selected;
        info.setXYZW(n, cpu, windows && !locked ? lit : 0, picked || (marked && !app.selected?.pid) ? 1 : dim ? -1 : 0, program.heat);
        seed.setX(n, (one.pid % 997) * 1.37);
        drawn[n++] = one;
      }
    }
    if (app.show.graphics && !hidden && program.gpu > 0.2 && rings < 100) {
      place.makeRotationY(now / 900).setPosition(program.x, program.tall + 0.7, program.z);
      halos.setMatrixAt(rings++, place);
    }
    const near = camera.position.distanceTo(top(program)) < 46;
    if (program.ports.length && !hidden && app.show.ports && masts < 400) {
      const height = program.tall + 2.2;
      const x = program.x - LOT / 2 + 0.25;
      const z = program.z - LOT / 2 + 0.25;
      mastPoints.push(new THREE.Vector3(x, 0, z), new THREE.Vector3(x, height, z));
      place.makeRotationY(now / 600).setPosition(x, height, z);
      beacons.setMatrixAt(masts++, place);
      const text = program.ports.slice(0, 3).map(p => `:${p}`).join(' ') + (program.ports.length > 3 ? ' …' : '');
      program.mast ??= label('', 'port', 2);
      program.mast.element.textContent = text;
      program.mast.at.set(x, height + 0.4, z);
      program.mast.wanted = marked || near;
      program.mast.priority = marked ? 990 : 4;
    } else if (program.mast) {
      program.mast.wanted = false;
    }
    if (program.district !== 'kernel') program.label.at.set(program.x, program.tall + 0.5, program.z);
    const weight = program.heat * 8 + program.cpu / 3 + Math.sqrt(program.rss) / 60;
    program.label.priority = (marked ? 1000 : 0) + weight;
    program.label.wanted = !hidden && !dim && (marked || near || weight > 6);
    program.label.element.classList.toggle('marked', marked);
  }
  towers.count = n;
  towers.instanceMatrix.needsUpdate = true;
  tint.needsUpdate = info.needsUpdate = seed.needsUpdate = true;
  // Found anew when the pointer next looks for a tower.
  towers.boundingSphere = null;
  beacons.count = masts;
  beacons.instanceMatrix.needsUpdate = true;
  halos.count = rings;
  halos.instanceMatrix.needsUpdate = true;
  setSegments(mastLines, mastPoints);
}

// ---------------------------------------------------------------- the streets

const streets = segments(0x3461c8, 0.13);
const route = segments(0xffffff, 0.8);
let links = [];

// The way through the streets from one lot to another.
export function street(a, b, height = 0.06) {
  const lane = SPACING / 2;
  const points = [[a.x, a.z], [a.x + lane, a.z], [a.x + lane, b.z + lane], [b.x, b.z + lane], [b.x, b.z]];
  return points.map(([x, z]) => new THREE.Vector3(x, height, z));
}

function setRoads(found) {
  links = found;
  drawRoads();
}

export function drawRoads() {
  const faint = [];
  const bright = [];
  const chosen = app.followed ?? (app.selected?.kind === 'process' ? app.selected.program : app.selected);
  for (const [a, b] of links) {
    const one = programs.get(a);
    const other = programs.get(b);
    if (!one || !other) continue;
    const path = street(one, other);
    const into = one === chosen || other === chosen ? bright : faint;
    if (into === faint && (!app.show.streets || app.followed)) continue;
    for (let i = 1; i < path.length; i++) into.push(path[i - 1], path[i]);
  }
  setSegments(streets, faint);
  setSegments(route, bright);
}

export const connected = program => links.filter(l => l.includes(program.name)).map(l => (l[0] === program.name ? l[1] : l[0]));

// Whose a program is, in words.
export function owners(program) {
  if (!program.uids.size) return '';
  if (program.uids.size === 1) {
    const [uid] = program.uids;
    return uid === app.uid ? 'yours' : uid === 0 ? 'runs as root' : `belongs to ${userName(uid)}`;
  }
  return `run by ${[...program.uids].map(userName).join(', ')}`;
}

export const describe = program => [
  program.name,
  `${DISTRICTS[program.district].title}${program.service ? ' · ' + program.service : ''}`,
  owners(program),
  `${Math.round(program.cpu)}% CPU · ${bytes(program.rss * 1024)} · ${program.count} process${program.count === 1 ? '' : 'es'} · ${program.threads} threads`,
];

export const districtTitle = program => DISTRICTS[program.district].title;

// Where a district lies, for the tour; `placed` tells whether anything stands there.
export function districtBox(name) {
  const district = DISTRICTS[name];
  const { floor } = district;
  const count = [...programs.values()].filter(p => p.district === name).length;
  return {
    title: district.title, color: district.color, placed: Boolean(district.placed), count,
    x: floor.position.x, z: floor.position.z, w: floor.scale.x, d: floor.scale.z,
  };
}

// The frames around the strips of the applications, as last drawn.
export const stripBoxes = [];

// Two programs that talk to each other through the streets, if there are any.
export function aLink() {
  for (const [a, b] of links) {
    const one = programs.get(a);
    const other = programs.get(b);
    if (one && other && one.district !== 'kernel' && other.district !== 'kernel' && one !== other) return [one, other];
  }
  return null;
}

// The corners of everything, for fitting the view.
export function corners() {
  const found = [];
  for (const district of Object.values(DISTRICTS)) {
    const floor = district.floor;
    if (!floor.visible || (district === DISTRICTS.kernel && !app.show.kernel)) continue;
    for (const x of [-0.5, 0.5]) {
      for (const z of [-0.5, 0.5]) found.push([floor.position.x + x * floor.scale.x, floor.position.z + z * floor.scale.z]);
    }
  }
  return found;
}
