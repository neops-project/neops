// The machine as a city. Programs are buildings in their districts, the CPU
// cores stand in the middle with the memory as a ring around them, files lie to
// the west and other computers to the east. What happens travels as light.

import * as THREE from './three.module.min.js';
import { OrbitControls } from './OrbitControls.js';

const $ = id => document.getElementById(id);
const key = location.hash.slice(1);

const FLOW = {
  read: 0x35d7ff, write: 0xffa033, in: 0x4dff8c, out: 0xc07bff, talk: 0x5b86ff,
  cpu: 0xfff0a0, signal: 0xff2d4f, diskread: 0xd8b26a, diskwrite: 0xd8b26a,
  exec: 0xffffff,
};

// ---------------------------------------------------------------- the stage

const renderer = new THREE.WebGLRenderer({ canvas: $('scene'), antialias: true });
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
const scene = new THREE.Scene();
scene.background = new THREE.Color(0x05070d);
scene.fog = new THREE.FogExp2(0x05070d, 0.0042);

const camera = new THREE.PerspectiveCamera(45, 1, 0.5, 900);
const controls = new OrbitControls(camera, renderer.domElement);
controls.enableDamping = true;
controls.maxPolarAngle = 1.45;
controls.minDistance = 8;
controls.maxDistance = 260;
controls.screenSpacePanning = false;

// The directions the two standard views look from.
const HOME = new THREE.Vector3(0, 0.67, 0.74).normalize();
const ABOVE = new THREE.Vector3(0, 1, 0.03).normalize();
camera.position.copy(HOME).multiplyScalar(110);

scene.add(new THREE.HemisphereLight(0x9fb8ff, 0x0a0f1c, 1.5));
const sun = new THREE.DirectionalLight(0xffffff, 1.3);
sun.position.set(30, 60, 20);
scene.add(sun);
const grid = new THREE.GridHelper(320, 90, 0x17223a, 0x0d1424);
grid.position.y = -0.06;
scene.add(grid);

// An open card takes the right side, so the middle of the picture moves left.
function shift() {
  const card = $('card').hidden ? 0 : Math.min($('card').offsetWidth + 20, innerWidth / 2);
  camera.setViewOffset(innerWidth, innerHeight, card / 2, 0, innerWidth, innerHeight);
}

function resize() {
  renderer.setSize(innerWidth, innerHeight, false);
  camera.aspect = innerWidth / innerHeight;
  shift();
}
addEventListener('resize', resize);
resize();

// --------------------------------------------------------------- the labels

// Text on top of the picture, at a constant size. Where two would overlap, the
// more important one wins.
const labels = new Set();

function label(text, kind, priority) {
  const element = document.createElement('div');
  element.className = `label ${kind}`;
  element.textContent = text;
  $('labels').append(element);
  const made = { element, priority, at: new THREE.Vector3(), wanted: true };
  labels.add(made);
  return made;
}

function drop(made) {
  made.element.remove();
  labels.delete(made);
}

const projected = new THREE.Vector3();

function placeLabels() {
  const taken = [];
  const order = [...labels].sort((a, b) => b.priority - a.priority);
  for (const one of order) {
    projected.copy(one.at).project(camera);
    const x = (projected.x + 1) / 2 * innerWidth;
    const y = (1 - projected.y) / 2 * innerHeight;
    const width = one.element.textContent.length * 6.7 + 8;
    const box = [x - width / 2, y - 16, x + width / 2, y];
    const free = one.wanted && projected.z < 1 &&
      !taken.some(t => box[0] < t[2] && box[2] > t[0] && box[1] < t[3] && box[3] > t[1]);
    one.element.style.display = free ? '' : 'none';
    if (free) {
      taken.push(box);
      one.element.style.transform = `translate(${Math.round(box[0])}px, ${Math.round(box[1])}px)`;
    }
  }
}

// ----------------------------------------------------- the CPU and memory

const plaza = new THREE.Group();
scene.add(plaza);
const cores = [];
const coreShape = new THREE.BoxGeometry(1.15, 1, 1.15).translate(0, 0.5, 0);

function setCores(loads) {
  const columns = Math.ceil(Math.sqrt(loads.length));
  while (cores.length < loads.length) {
    const i = cores.length;
    const mesh = new THREE.Mesh(coreShape, new THREE.MeshStandardMaterial({ roughness: 0.4 }));
    const rows = Math.ceil(loads.length / columns);
    mesh.position.set((i % columns - (columns - 1) / 2) * 1.6, 0,
      (Math.floor(i / columns) - (rows - 1) / 2) * 1.6);
    plaza.add(mesh);
    cores.push({ mesh, load: 0, target: 0 });
  }
  loads.forEach((load, i) => { cores[i].target = load; });
}

const HOT = new THREE.Color(0xff6a3c);
const WHITE = new THREE.Color(0xffffff);
const load = percent => new THREE.Color().setHSL(0.36 - 0.36 * Math.min(percent, 100) / 100, 0.85, 0.52);

function ring(inner, outer, from, length, color, opacity = 0.85) {
  const geometry = new THREE.RingGeometry(inner, outer, 96, 1, from, length);
  const mesh = new THREE.Mesh(geometry, new THREE.MeshBasicMaterial(
    { color, side: THREE.DoubleSide, transparent: true, opacity }));
  mesh.rotation.x = -Math.PI / 2;
  return mesh;
}

const memoryRing = new THREE.Group();
memoryRing.position.y = 0.02;
scene.add(memoryRing);

function setMemory(memory) {
  for (const old of [...memoryRing.children]) {
    old.geometry.dispose();
    old.material.dispose();
    memoryRing.remove(old);
  }
  const turn = Math.PI * 2;
  const used = memory.used / memory.total;
  const cache = Math.min(memory.cache / memory.total, 1 - used);
  memoryRing.add(ring(8.1, 9.4, 0, used * turn, 0x4f7cff),
    ring(8.1, 9.4, used * turn, cache * turn, 0x23808c),
    ring(8.1, 9.4, (used + cache) * turn, (1 - used - cache) * turn, 0x1a2338));
  if (memory.swapTotal > 0) {
    const swap = memory.swapUsed / memory.swapTotal;
    memoryRing.add(ring(9.7, 10, 0, swap * turn, 0xff9d3c), ring(9.7, 10, swap * turn, (1 - swap) * turn, 0x1a2338));
  }
}

const cpuLabel = label('CPU', 'zone', 90);
cpuLabel.at.set(0, 7.5, 0);
const memoryLabel = label('memory', 'zone', 89);
memoryLabel.at.set(0, 0.2, 11.2);

// ------------------------------------------------------------ the districts

const DISTRICTS = {
  system: { title: 'System services', side: -1, front: -1, color: 0x4f7cff },
  kernel: { title: 'Kernel', side: 1, front: -1, color: 0x9a7bff },
  apps: { title: 'Applications', side: -1, front: 1, color: 0x2fd6a0 },
  desktop: { title: 'Desktop session', side: 1, front: 1, color: 0x2fc4e8 },
};
const SPACING = 3.6;
// The places of a district, those nearest to the middle of the city first.
const PLACES = [];
for (let row = 0; row < 40; row++) {
  for (let column = 0; column < 12; column++) PLACES.push([column, row]);
}
PLACES.sort((a, b) => Math.hypot(a[0], a[1] * 1.7) - Math.hypot(b[0], b[1] * 1.7));

for (const district of Object.values(DISTRICTS)) {
  district.used = new Set();
  district.floor = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.MeshBasicMaterial(
    { color: district.color, transparent: true, opacity: 0.055, depthWrite: false }));
  district.floor.rotation.x = -Math.PI / 2;
  district.floor.visible = false;
  scene.add(district.floor);
  district.label = label(district.title, 'zone', 88);
  district.extent = [2, 2];
}

function placeOf(district, slot) {
  const [column, row] = PLACES[slot];
  return [district.side * (5 + column * SPACING), district.front * (13.5 + row * SPACING)];
}

// Platforms grow with their district and never shrink, so nothing jumps.
function grow(district, slot) {
  const [column, row] = PLACES[slot];
  district.extent = [Math.max(district.extent[0], column + 1), Math.max(district.extent[1], row + 1)];
  const width = district.extent[0] * SPACING;
  const depth = district.extent[1] * SPACING;
  const x = district.side * (5 - SPACING / 2 + width / 2);
  const z = district.front * (13.5 - SPACING / 2 + depth / 2);
  district.floor.visible = true;
  district.floor.scale.set(width, depth, 1);
  district.floor.position.set(x, 0.01, z);
  district.label.at.set(x, 0.2, z + district.front * (depth / 2 + 1.5));
}

// ------------------------------------------------------------- the programs

const programs = new Map();
const block = new THREE.BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
const edges = new THREE.EdgesGeometry(block);

function takeSlot(district) {
  let slot = 0;
  while (district.used.has(slot) && slot < PLACES.length - 1) slot++;
  district.used.add(slot);
  grow(district, slot);
  return slot;
}

function settle(program, name) {
  program.district = name;
  const district = DISTRICTS[name];
  program.slot = takeSlot(district);
  const [x, z] = placeOf(district, program.slot);
  program.mesh.position.set(x, 0, z);
  program.color = new THREE.Color(district.color);
  program.outline.material.color.copy(program.color);
}

function createProgram(name, district) {
  const mesh = new THREE.Mesh(block, new THREE.MeshStandardMaterial({ roughness: 0.55 }));
  const outline = new THREE.LineSegments(edges, new THREE.LineBasicMaterial({ transparent: true, opacity: 0.55 }));
  mesh.add(outline);
  mesh.scale.set(2.2, 0.05, 2.2);
  scene.add(mesh);
  const program = {
    kind: 'program', name, mesh, outline, height: 0.05, target: 0.6, cpu: 0, rss: 0,
    count: 1, service: '', heat: 1, seen: performance.now(), label: label(name, '', 1),
  };
  mesh.userData.thing = program;
  settle(program, district);
  programs.set(name, program);
  return program;
}

function removeProgram(program) {
  scene.remove(program.mesh);
  program.mesh.material.dispose();
  program.outline.material.dispose();
  DISTRICTS[program.district].used.delete(program.slot);
  drop(program.label);
  programs.delete(program.name);
  if (selected === program) select(null);
}

function setPrograms(list) {
  const now = performance.now();
  for (const one of list) {
    let program = programs.get(one.name);
    if (!program) program = createProgram(one.name, one.district);
    if (program.district !== one.district) {
      DISTRICTS[program.district].used.delete(program.slot);
      settle(program, one.district);
    }
    Object.assign(program, {
      cpu: one.cpu, rss: one.rss, count: one.count, service: one.service, core: one.core,
      seen: now, ghost: false,
    });
    // Height stands for memory; a root keeps the small ones visible.
    program.target = Math.min(0.6 + Math.sqrt(one.rss / 1024) * 0.33, 17);
  }
}

// -------------------------------------------------------- files and computers

const files = new Map();
const hosts = new Map();
const tile = new THREE.BoxGeometry(2, 0.35, 1.1);
const pylon = new THREE.OctahedronGeometry(0.85);

function freeSlot(map, count) {
  const used = new Set([...map.values()].map(t => t.slot));
  for (let i = 0; i < count; i++) if (!used.has(i)) return i;
  // All taken: the one that was quiet longest makes room.
  const oldest = [...map.values()].reduce((a, b) => (a.seen < b.seen ? a : b));
  removeThing(map, oldest);
  return oldest.slot;
}

// The i-th row counted from the middle outwards.
const fromMiddle = i => (i % 2 ? 1 : -1) * Math.ceil(i / 2);

function createThing(map, id, text, kind, slot, x, z, geometry, color) {
  const mesh = new THREE.Mesh(geometry, new THREE.MeshStandardMaterial(
    { color, emissive: color, emissiveIntensity: 0.25, transparent: true }));
  mesh.position.set(x, kind === 'host' ? 1.6 : 0.25, z);
  scene.add(mesh);
  const thing = { kind, name: id, mesh, slot, seen: performance.now(), heat: 1, label: label(text, kind, 2) };
  mesh.userData.thing = thing;
  map.set(id, thing);
  return thing;
}

function removeThing(map, thing) {
  scene.remove(thing.mesh);
  thing.mesh.material.dispose();
  drop(thing.label);
  map.delete(thing.name);
}

function fileThing(path) {
  let file = files.get(path);
  if (!file) {
    const slot = freeSlot(files, 54);
    const column = slot % 6;
    const z = fromMiddle(Math.floor(slot / 6)) * 2.1;
    const name = path.slice(path.lastIndexOf('/') + 1) || path;
    file = createThing(files, path, name.slice(0, 28), 'file', slot, -(16.5 + column * 3.6), z, tile, 0x35d7ff);
  }
  file.seen = performance.now();
  file.heat = 1;
  return file;
}

function hostThing(address) {
  let host = hosts.get(address);
  if (!host) {
    const slot = freeSlot(hosts, 36);
    const column = slot % 6;
    const z = fromMiddle(Math.floor(slot / 6)) * 3.1;
    host = createThing(hosts, address, address, 'host', slot, 17 + column * 4.4, z, pylon, 0x4dff8c);
  }
  host.seen = performance.now();
  return host;
}

const filesLabel = label('Files', 'zone', 87);
filesLabel.at.set(-22, 0.2, -10);
const networkLabel = label('Network', 'zone', 86);
networkLabel.at.set(26, 0.2, -10);

// The disks, filled as far as they are used.
const disks = new Map();
const tank = new THREE.CylinderGeometry(1.5, 1.5, 1, 28).translate(0, 0.5, 0);

function setMounts(mounts) {
  mounts.slice(0, 4).forEach((mount, i) => {
    let disk = disks.get(mount.path);
    if (!disk) {
      const shell = new THREE.Mesh(tank, new THREE.MeshBasicMaterial(
        { color: 0xd8b26a, wireframe: true, transparent: true, opacity: 0.13 }));
      const filled = new THREE.Mesh(tank, new THREE.MeshStandardMaterial(
        { color: 0x8a6f3c, emissive: 0x8a6f3c, emissiveIntensity: 0.2 }));
      const z = fromMiddle(disks.size) * 6.5;
      shell.position.set(-41, 0, z);
      filled.position.set(-41, 0, z);
      shell.scale.y = 5;
      scene.add(shell, filled);
      disk = { filled, label: label('', 'zone', 60) };
      disk.label.at.set(-41, 6, z);
      disks.set(mount.path, disk);
    }
    disk.filled.scale.y = Math.max(mount.used / 100 * 5, 0.05);
    disk.label.element.textContent = `${mount.path} ${Math.round(mount.used)}%`;
  });
}

// ---------------------------------------------------------------- the light

const PARTICLES = 3000;
const TAIL = 5;
const particles = [];
const positions = new Float32Array(PARTICLES * TAIL * 3);
const colors = new Float32Array(PARTICLES * TAIL * 3);
const sizes = new Float32Array(PARTICLES * TAIL);
const cloud = new THREE.BufferGeometry();
cloud.setAttribute('position', new THREE.BufferAttribute(positions, 3));
cloud.setAttribute('color', new THREE.BufferAttribute(colors, 3));
cloud.setAttribute('size', new THREE.BufferAttribute(sizes, 1));
const glow = new THREE.Points(cloud, new THREE.ShaderMaterial({
  transparent: true,
  depthWrite: false,
  blending: THREE.AdditiveBlending,
  vertexShader: `
    attribute float size;
    attribute vec3 color;
    varying vec3 tint;
    void main() {
      tint = color;
      vec4 seen = modelViewMatrix * vec4(position, 1.0);
      gl_PointSize = size * clamp(420.0 / -seen.z, 2.0, 40.0);
      gl_Position = projectionMatrix * seen;
    }`,
  fragmentShader: `
    varying vec3 tint;
    void main() {
      float away = length(gl_PointCoord - 0.5) * 2.0;
      if (away > 1.0) discard;
      gl_FragColor = vec4(tint, (1.0 - away * away));
    }`,
}));
glow.frustumCulled = false;
scene.add(glow);

const top = thing => new THREE.Vector3(thing.mesh.position.x,
  thing.kind === 'program' ? thing.height : thing.mesh.position.y, thing.mesh.position.z);

// `delay` in seconds lets several dots follow each other.
function send(from, to, color, size = 1, delay = 0, seconds = 1.3) {
  if (particles.length >= PARTICLES) return null;
  const particle = {
    from, to, color: new THREE.Color(color), size, seconds, t: -delay / seconds,
    lift: from.distanceTo(to) * 0.22 + 1,
  };
  particles.push(particle);
  return particle;
}

function along(particle, t, target) {
  target.lerpVectors(particle.from, particle.to, t);
  target.y += Math.sin(Math.PI * t) * particle.lift;
  return target;
}

const point = new THREE.Vector3();

function moveLight(seconds) {
  let n = 0;
  for (let i = particles.length - 1; i >= 0; i--) {
    const particle = particles[i];
    particle.t += seconds / particle.seconds;
    if (particle.label) {
      along(particle, THREE.MathUtils.clamp(particle.t, 0, 1), particle.label.at);
    }
    if (particle.t >= 1.15) {
      if (particle.label) drop(particle.label);
      particles.splice(i, 1);
      continue;
    }
    for (let tail = 0; tail < TAIL; tail++) {
      const t = particle.t - tail * 0.028;
      if (t < 0 || t > 1) continue;
      along(particle, t, point);
      positions.set([point.x, point.y, point.z], n * 3);
      const fade = 1 - tail / TAIL;
      colors.set([particle.color.r * fade, particle.color.g * fade, particle.color.b * fade], n * 3);
      sizes[n] = particle.size * (0.45 + 0.55 * fade);
      n++;
    }
  }
  cloud.setDrawRange(0, n);
  for (const name of ['position', 'color', 'size']) cloud.attributes[name].needsUpdate = true;
}

// Rings that spread on the ground where something starts or ends.
const pulses = [];
function pulse(at, color) {
  if (pulses.length > 60) return;
  const mesh = ring(0.9, 1.15, 0, Math.PI * 2, color);
  mesh.position.set(at.x, 0.08, at.z);
  scene.add(mesh);
  pulses.push({ mesh, age: 0 });
}

// ------------------------------------------------------------ what happens

const SHORT = new Intl.NumberFormat('en', { maximumFractionDigits: 1 });

function bytes(n) {
  const units = ['B', 'K', 'M', 'G', 'T'];
  let unit = 0;
  while (n >= 1024 && unit < units.length - 1) { n /= 1024; unit++; }
  return `${SHORT.format(n)} ${units[unit]}`;
}

function note(kind, text) {
  const list = $('log');
  const last = [...list.children].slice(-7).find(item => item.dataset.text === text);
  if (last) {
    last.dataset.count = Number(last.dataset.count) + 1;
    last.lastChild.textContent = `${text}  ×${last.dataset.count}`;
    return;
  }
  const item = document.createElement('li');
  item.dataset.text = text;
  item.dataset.count = 1;
  const dot = document.createElement('i');
  dot.className = { diskread: 'disk', diskwrite: 'disk', exec: 'start', exit: 'start' }[kind] ?? kind;
  item.append(dot, document.createTextNode(text));
  list.append(item);
  while (list.children.length > 8) list.firstChild.remove();
}

const dots = b => Math.min(Math.max(Math.floor(Math.log10(b + 1)) - 1, 1), 5);

// A program that has not been listed yet, such as one that only runs briefly.
function programOf(name) {
  let program = programs.get(name);
  if (!program) {
    program = createProgram(name, 'apps');
    program.ghost = true;
  }
  program.seen = performance.now();
  return program;
}

function happen(event) {
  const program = programOf(event.p);
  program.heat = Math.min(program.heat + 0.5, 1.5);
  const burst = (from, to, size = 1) => {
    for (let i = 0; i < dots(event.b); i++) send(from, to, FLOW[event.k], size, i * 0.11);
  };
  switch (event.k) {
    case 'read':
    case 'write': {
      const file = fileThing(event.t);
      const color = FLOW[event.k];
      file.mesh.material.color.setHex(color);
      file.mesh.material.emissive.setHex(color);
      const name = file.label.element.textContent;
      if (event.k === 'read') burst(top(file), top(program));
      else burst(top(program), top(file));
      note(event.k, `${event.p} ${event.k}s ${name}${event.b ? '  ' + bytes(event.b) : ''}`);
      break;
    }
    case 'in':
    case 'out': {
      const host = hostThing(event.t);
      host.heat = 1;
      if (event.k === 'in') burst(top(host), top(program), 1.15);
      else burst(top(program), top(host), 1.15);
      const verb = event.k === 'in' ? 'receives from' : 'sends to';
      note(event.k, `${event.p} ${verb} ${event.t}:${event.port}  ${bytes(event.b)}`);
      break;
    }
    case 'talk':
      burst(top(program), top(programOf(event.q)), 0.85);
      break;
    case 'diskread':
    case 'diskwrite': {
      const disk = (disks.get('/') ?? disks.values().next().value)?.filled.position;
      if (!disk) break;
      const at = new THREE.Vector3(disk.x, 5, disk.z);
      if (event.k === 'diskread') burst(at, top(program));
      else burst(top(program), at);
      break;
    }
    case 'signal': {
      const target = programOf(event.q);
      const particle = send(top(program), top(target), FLOW.signal, 2.4, 0, 2.2);
      if (particle) particle.label = label(event.s, 'signal', 100);
      pulse(target.mesh.position, FLOW.signal);
      target.heat = 1.5;
      note('signal', `${event.p} sends ${event.s} to ${event.q}`);
      break;
    }
    case 'fork':
      pulse(program.mesh.position, 0xffffff);
      break;
    case 'exec':
      if (event.q && event.q !== event.p) {
        send(top(programOf(event.q)), top(program), FLOW.exec, 1.4);
        note('exec', `${event.q} starts ${event.p}`);
      }
      pulse(program.mesh.position, FLOW.exec);
      break;
    case 'exit':
      pulse(program.mesh.position, 0x7a8499);
      break;
  }
}

// Faint arcs for the connections that are open, bright ones for the selection.
function arcs(color, opacity) {
  const lines = new THREE.LineSegments(new THREE.BufferGeometry(),
    new THREE.LineBasicMaterial({ color, transparent: true, opacity, depthWrite: false }));
  lines.frustumCulled = false;
  scene.add(lines);
  return lines;
}

const openArcs = arcs(0x3fbf77, 0.17);
const chosenArcs = arcs(0xffffff, 0.75);
let peers = [];
let links = [];

function setArcs(lines, pairs) {
  const points = [];
  for (const [a, b] of pairs) {
    const curve = { from: top(a), to: top(b) };
    curve.lift = curve.from.distanceTo(curve.to) * 0.22 + 1;
    for (let i = 0; i < 20; i++) {
      points.push(along(curve, i / 20, new THREE.Vector3()), along(curve, (i + 1) / 20, new THREE.Vector3()));
    }
  }
  lines.geometry.dispose();
  lines.geometry = new THREE.BufferGeometry().setFromPoints(points);
}

function drawConnections() {
  const open = [];
  const chosen = [];
  for (const [name, address] of peers) {
    const program = programs.get(name);
    const host = hosts.get(address);
    if (!program || !host) continue;
    (program === selected || host === selected ? chosen : open).push([program, host]);
  }
  for (const [a, b] of links) {
    const one = programs.get(a);
    const other = programs.get(b);
    if (one && other && (one === selected || other === selected)) chosen.push([one, other]);
  }
  setArcs(openArcs, open);
  setArcs(chosenArcs, chosen);
}

// ------------------------------------------------- hovering, choosing, flying

let selected = null;
let hovered = null;
let flight = null;
const ray = new THREE.Raycaster();
const pointer = new THREE.Vector2();
let pressed = null;

function under(event) {
  pointer.set(event.clientX / innerWidth * 2 - 1, -(event.clientY / innerHeight) * 2 + 1);
  ray.setFromCamera(pointer, camera);
  const meshes = [...programs.values(), ...files.values(), ...hosts.values()].map(t => t.mesh);
  return ray.intersectObjects(meshes, false)[0]?.object.userData.thing ?? null;
}

// Where to stand, looking from `direction`, so that the whole city is seen.
function fit(direction) {
  const corners = [[-43, -10], [-43, 10], [40, -10], [40, 10], [-10, -10], [10, 10]];
  for (const { floor } of Object.values(DISTRICTS)) {
    if (!floor.visible) continue;
    for (const x of [-0.5, 0.5]) {
      for (const y of [-0.5, 0.5]) {
        corners.push([floor.position.x + x * floor.scale.x, floor.position.z + y * floor.scale.y]);
      }
    }
  }
  const trial = camera.clone();
  trial.clearViewOffset();
  const target = new THREE.Vector3(0, 0, 0);
  const seen = new THREE.Vector3();
  // The bars at the top and bottom cover part of the picture.
  const highest = 1 - 130 / innerHeight;
  const lowest = -1 + 90 / innerHeight;
  let distance = 100;
  for (let round = 0; round < 10; round++) {
    let near = 20;
    let far = 400;
    let box;
    for (let step = 0; step < 20; step++) {
      distance = (near + far) / 2;
      trial.position.copy(direction).multiplyScalar(distance).add(target);
      trial.lookAt(target);
      trial.updateMatrixWorld();
      box = [1e9, -1e9, 1e9, -1e9];
      for (const [x, z] of corners) {
        seen.set(x, 1, z).project(trial);
        box = [Math.min(box[0], seen.x), Math.max(box[1], seen.x), Math.min(box[2], seen.y), Math.max(box[3], seen.y)];
      }
      if (box[1] - box[0] < 1.94 && box[3] - box[2] < highest - lowest) far = distance;
      else near = distance;
    }
    // Move towards the middle of what is there.
    const half = Math.tan(camera.fov * Math.PI / 360) * distance;
    target.x += (box[0] + box[1]) / 2 * half * camera.aspect;
    target.z -= ((box[2] + box[3]) / 2 - (highest + lowest) / 2) * half / Math.max(direction.y, 0.3);
  }
  return { position: direction.clone().multiplyScalar(distance).add(target), target };
}

function view(direction) {
  const { position, target } = fit(direction);
  flyTo(position, target);
}

function flyTo(position, target) {
  flight = { from: camera.position.clone(), at: controls.target.clone(), position, target, t: 0 };
}

renderer.domElement.addEventListener('pointerdown', event => {
  pressed = [event.clientX, event.clientY];
  flight = null;
});
renderer.domElement.addEventListener('pointerup', event => {
  if (event.button === 0 && pressed && Math.hypot(event.clientX - pressed[0], event.clientY - pressed[1]) < 5) {
    select(under(event));
  }
  pressed = null;
});
renderer.domElement.addEventListener('pointermove', event => {
  hovered = pressed ? null : under(event);
  renderer.domElement.style.cursor = hovered ? 'pointer' : 'default';
});
renderer.domElement.addEventListener('dblclick', event => {
  const thing = under(event);
  if (!thing) return;
  const at = top(thing);
  const away = camera.position.clone().sub(controls.target).setLength(24);
  flyTo(at.clone().add(away), at);
});

function select(thing) {
  selected = thing;
  $('card').hidden = !thing;
  if (thing) showCard(thing);
  shift();
  drawConnections();
}

function element(tag, text, className) {
  const made = document.createElement(tag);
  if (text !== undefined) made.textContent = text;
  if (className) made.className = className;
  return made;
}

function row(left, what, right, title, after) {
  const made = element('div', undefined, 'row');
  if (left !== '') made.append(element('span', left, 'muted'));
  const middle = element('span', what, 'what');
  if (after) middle.append(element('span', after, 'dir'));
  middle.title = title ?? what;
  made.append(middle);
  if (right !== '') made.append(element('span', right, 'muted'));
  return made;
}

let detail = null;

function showCard(thing) {
  const card = $('card');
  const close = element('button', 'close', 'close');
  close.onclick = () => select(null);
  const parts = [close, element('h1', thing.name)];
  if (thing.kind === 'program') {
    const district = DISTRICTS[thing.district].title;
    parts.push(element('div', [district, thing.service].filter(Boolean).join(' · '), 'muted'));
    parts.push(element('div', `${Math.round(thing.cpu)}% CPU · ${bytes(thing.rss * 1024)} memory · ` +
      `${thing.count} process${thing.count === 1 ? '' : 'es'}`));
    if (detail?.name === thing.name) {
      parts.push(element('h2', 'Processes'));
      for (const p of detail.processes) {
        parts.push(row(`${p.pid} ${p.user}`, p.command, bytes(p.memory * 1024)));
      }
      if (detail.more) parts.push(element('div', `and ${detail.more} more`, 'muted'));
      if (detail.files.length) parts.push(element('h2', 'Open files'));
      for (const f of detail.files) {
        // The name first, as the end of a long path would be cut off.
        const cut = f.path.lastIndexOf('/');
        parts.push(row(f.writes ? 'write' : 'read', f.path.slice(cut + 1), bytes(f.size * 1024),
          f.path, f.path.slice(0, cut)));
      }
      if (detail.connections.length) parts.push(element('h2', 'Connections'));
      for (const c of detail.connections) {
        const listening = c.state === 'listening';
        parts.push(row(c.protocol, listening ? c.local : c.remote, c.state, `${c.local} → ${c.remote}`));
      }
      if (detail.hidden) {
        parts.push(element('h2', 'Not visible'));
        parts.push(element('div', 'Files and connections of other users’ processes need sudo.', 'muted'));
      }
    } else {
      parts.push(element('div', 'reading…', 'muted'));
    }
  } else {
    parts.push(element('div', thing.kind === 'file' ? 'a file' : 'another computer', 'muted'));
  }
  const scrolled = card.scrollTop;
  card.replaceChildren(...parts);
  card.scrollTop = scrolled;
}

async function refreshCard() {
  const thing = selected;
  if (!thing || thing.kind !== 'program' || frozen) return;
  try {
    const answer = await fetch(`/program?k=${encodeURIComponent(key)}&name=${encodeURIComponent(thing.name)}`);
    if (!answer.ok) return;
    detail = await answer.json();
    if (selected === thing) showCard(thing);
  } catch { /* The connection is shown as lost elsewhere. */ }
}
setInterval(refreshCard, 2000);
// The selection whose details were last asked for.
let asked = null;

let frozen = false;
function freeze() {
  frozen = !frozen;
  $('freeze').classList.toggle('on', frozen);
}
$('freeze').onclick = freeze;
$('reset').onclick = () => view(HOME);
$('top').onclick = () => view(ABOVE);
addEventListener('keydown', event => {
  if (event.key === '0') view(HOME);
  else if (event.key === 't') view(ABOVE);
  else if (event.key === 'Escape') select(null);
  else if (event.key === ' ') { event.preventDefault(); freeze(); }
});

// ---------------------------------------------------------------- readings

function setState(state) {
  $('host').textContent = state.host;
  $('cpu').textContent = `${Math.round(state.cpu)}%`;
  $('memory').textContent = `${bytes(state.memory.used * 1024)} of ${bytes(state.memory.total * 1024)}`;
  $('network').textContent = `↓${bytes(state.rates.received)}/s ↑${bytes(state.rates.sent)}/s`;
  $('disk').textContent = `r ${bytes(state.rates.read)}/s w ${bytes(state.rates.written)}/s`;
  cpuLabel.element.textContent = `CPU ${Math.round(state.cpu)}%`;
  memoryLabel.element.textContent = `memory ${Math.round(state.memory.used / state.memory.total * 100)}%`;
  setCores(state.cores);
  setMemory(state.memory);
  setMounts(state.mounts);
  setPrograms(state.programs);
  peers = state.peers;
  links = state.links;
  for (const [, address] of peers) hostThing(address);
  // Cores working for programs.
  for (const program of programs.values()) {
    const core = cores[program.core]?.mesh;
    if (!core || program.cpu < 2) continue;
    const from = new THREE.Vector3(core.position.x, core.scale.y, core.position.z);
    const count = Math.min(Math.ceil(program.cpu / 40), 4);
    for (let i = 0; i < count; i++) send(from, top(program), FLOW.cpu, 0.7, i * 0.12, 1);
  }
  drawConnections();
  // Once the city is built, stand where all of it can be seen.
  if (!framed) {
    framed = true;
    view(HOME);
  }
}

let framed = false;

function status(id, name, problem) {
  const chip = $(id);
  chip.textContent = problem ? `${name}: ${problem === 'needs sudo' ? 'needs sudo' : 'off'}` : `${name}: all`;
  chip.title = problem ?? '';
  chip.className = `chip ${problem ? 'warn' : 'good'}`;
}

function notice(text) {
  $('notice').textContent = text;
  $('notice').hidden = !text;
}

function connect() {
  if (!key) {
    notice('The key is missing. Open the address that neops printed in the terminal.');
    return;
  }
  const source = new EventSource(`/events?k=${encodeURIComponent(key)}`);
  const linked = (text, good) => {
    $('link').textContent = text;
    $('link').className = `chip ${good ? 'good' : 'warn'}`;
  };
  source.onopen = () => { linked('live', true); notice(''); };
  source.onerror = () => {
    linked('disconnected', false);
    if (source.readyState === EventSource.CLOSED) {
      notice('neops refused this key. Open the address it printed when it last started.');
    }
  };
  source.addEventListener('hello', message => {
    const hello = JSON.parse(message.data);
    status('files-status', 'file access', hello.files);
    status('signals-status', 'signals', hello.signals);
  });
  source.addEventListener('state', message => {
    if (!frozen) setState(JSON.parse(message.data));
  });
  source.addEventListener('events', message => {
    // A hidden page does not draw, so nothing may pile up.
    if (!frozen && !document.hidden) JSON.parse(message.data).events.forEach(happen);
  });
}

// ----------------------------------------------------------------- pictures

let before = performance.now();
let decluttered = 0;

function animate(now) {
  const seconds = Math.min((now - before) / 1000, 0.1);
  before = now;
  const ease = 1 - Math.exp(-seconds * 6);

  if (flight) {
    flight.t = Math.min(flight.t + seconds * 1.6, 1);
    const s = flight.t * flight.t * (3 - 2 * flight.t);
    camera.position.lerpVectors(flight.from, flight.position, s);
    controls.target.lerpVectors(flight.at, flight.target, s);
    if (flight.t === 1) flight = null;
  }
  controls.update();

  for (const core of cores) {
    core.load += (core.target - core.load) * ease;
    core.mesh.scale.y = 0.3 + core.load * 0.065;
    core.mesh.material.color.copy(load(core.load));
    core.mesh.material.emissive.copy(load(core.load)).multiplyScalar(0.35);
  }

  for (const program of programs.values()) {
    const idle = now - program.seen;
    // Ended programs sink into the ground.
    const gone = idle > (program.ghost ? 3500 : 2500) && !frozen;
    program.height += ((gone ? 0 : program.target) - program.height) * ease;
    if (gone && program.height < 0.1) {
      removeProgram(program);
      continue;
    }
    if (!frozen) program.heat *= Math.exp(-seconds * 1.6);
    const width = 2 + Math.min(Math.log2(program.count) * 0.18, 0.8);
    program.mesh.scale.set(width, Math.max(program.height, 0.05), width);
    const busy = Math.min(program.cpu / 100, 1);
    const marked = program === selected || program === hovered;
    const material = program.mesh.material;
    material.color.copy(program.color).multiplyScalar(0.32);
    material.emissive.copy(program.color).lerp(HOT, busy)
      .multiplyScalar(0.07 + busy * 0.7 + program.heat * 0.3 + (marked ? 0.45 : 0));
    program.outline.material.opacity = marked ? 1 : 0.5;
    program.outline.material.color.copy(marked ? WHITE : program.color);
    program.label.at.set(program.mesh.position.x, program.height + 0.3, program.mesh.position.z);
    program.label.priority = (marked ? 1000 : 0) + program.heat * 8 + program.cpu / 3 + Math.sqrt(program.rss) / 60;
    // Far away only what matters is named.
    const near = camera.position.distanceTo(program.mesh.position) < 48;
    program.label.wanted = marked || near || program.label.priority > 6;
    program.label.element.classList.toggle('marked', marked);
  }

  for (const [map, lifetime] of [[files, 9000], [hosts, 20000]]) {
    for (const thing of map.values()) {
      const idle = now - thing.seen;
      if (idle > lifetime && thing !== selected && !frozen) {
        removeThing(map, thing);
        continue;
      }
      if (!frozen) thing.heat *= Math.exp(-seconds * 1.2);
      const marked = thing === selected || thing === hovered;
      thing.mesh.material.emissiveIntensity = 0.2 + thing.heat * 0.8 + (marked ? 0.6 : 0);
      thing.mesh.material.opacity = Math.max(1 - idle / lifetime, 0.25);
      if (map === hosts) thing.mesh.rotation.y += seconds * 0.7;
      thing.label.at.set(thing.mesh.position.x, thing.mesh.position.y + 0.9, thing.mesh.position.z);
      thing.label.priority = (marked ? 1000 : 0) + thing.heat * 9;
      thing.label.wanted = marked || thing.heat > 0.12 || camera.position.distanceTo(thing.mesh.position) < 48;
      thing.label.element.classList.toggle('marked', marked);
    }
  }

  for (let i = pulses.length - 1; i >= 0; i--) {
    const one = pulses[i];
    if (!frozen) one.age += seconds;
    one.mesh.scale.setScalar(1 + one.age * 3);
    one.mesh.material.opacity = Math.max(0.8 - one.age, 0);
    if (one.age > 0.8) {
      scene.remove(one.mesh);
      one.mesh.geometry.dispose();
      one.mesh.material.dispose();
      pulses.splice(i, 1);
    }
  }

  if (!frozen) moveLight(seconds);
  renderer.render(scene, camera);
  if (now - decluttered > 60) {
    decluttered = now;
    placeLabels();
  }
  if (selected && selected !== asked) {
    asked = selected;
    refreshCard();
  }
  if (!selected) asked = null;
  requestAnimationFrame(animate);
}

connect();
requestAnimationFrame(animate);
