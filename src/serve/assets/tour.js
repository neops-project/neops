// The tour: a guided flight over every part of the city. Each stop turns on
// what it needs, flies the camera there, lights the place up and says what it
// is. Nothing here changes the machine, and what the user had chosen to see is
// given back at the end.

import * as THREE from './three.module.min.js';
import { app, $, element, scene, camera, controls, label, flyTo, flying, view, shift, HOME, bytes, count, FLOW } from './stage.js';
import { programs, districtBox, stripBoxes, aLink, describe, street } from './city.js';
import { reading, layout } from './machine.js';
import { inventory, loadInventory } from './deep.js';
import { files, hosts, send, drive } from './traffic.js';
import { lend, toggleMenu } from './details.js';
import { select, follow, allCorners } from './hud.js';
import { setLearning } from './learn.js';
import { closeInspector } from './inspect.js';

const SEEN = 'neops.toured';
const GOLD = 0xffd45e;
const V = (x, y, z) => new THREE.Vector3(x, y, z);
const rad = degrees => degrees * Math.PI / 180;
const sleep = ms => new Promise(done => setTimeout(done, ms));

// ------------------------------------------------------------- the lights

// What lights a place up: rings, frames, beams and ribbons of gold that
// breathe, with a ring that spreads from the middle.
const marks = new THREE.Group();
scene.add(marks);
let fades = [];
let beams = [];
let pings = [];
// How much the lights shine, and how much they should: they fade rather than
// switch.
let level = 0;
let goal = 1;
let lastGlow = 0;

function flat(geometry, base) {
  const material = new THREE.MeshBasicMaterial({
    color: GOLD, transparent: true, opacity: 0, depthWrite: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide,
  });
  const mesh = new THREE.Mesh(geometry, material);
  fades.push({ material, base });
  marks.add(mesh);
  return mesh;
}

function beam(x, z, radius, height) {
  const material = new THREE.ShaderMaterial({
    uniforms: { strength: { value: 0 }, color: { value: new THREE.Color(GOLD) } },
    transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide,
    vertexShader: 'varying float up; void main() { up = position.y; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }',
    fragmentShader: 'uniform float strength; uniform vec3 color; varying float up; void main() { gl_FragColor = vec4(color * pow(clamp(1.0 - up, 0.0, 1.0), 1.5) * strength, 1.0); }',
  });
  const mesh = new THREE.Mesh(new THREE.CylinderGeometry(radius, radius, 1, 24, 1, true).translate(0, 0.5, 0), material);
  mesh.position.set(x, 0, z);
  mesh.scale.y = height;
  beams.push(material);
  marks.add(mesh);
}

function ring(x, z, inner, outer, y = 0.14) {
  const geometry = new THREE.RingGeometry(inner, outer, 96).rotateX(-Math.PI / 2);
  flat(geometry, 0.75).position.set(x, y, z);
  const ping = flat(geometry, 0.5);
  ping.position.set(x, y, z);
  pings.push(ping);
}

// A frame on the ground with a post at each corner.
function frame(x, z, width, depth) {
  const thick = 0.3;
  for (const [w, d, dx, dz] of [[width, thick, 0, depth / 2], [width, thick, 0, -depth / 2], [thick, depth, width / 2, 0], [thick, depth, -width / 2, 0]]) {
    flat(new THREE.BoxGeometry(w, 0.08, d), 0.9).position.set(x + dx, 0.12, z + dz);
  }
  flat(new THREE.PlaneGeometry(width, depth).rotateX(-Math.PI / 2), 0.07).position.set(x, 0.1, z);
  for (const [dx, dz] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) beam(x + dx * width / 2, z + dz * depth / 2, 0.16, 7);
}

// A ribbon along a path of points that run along the axes.
function ribbon(points) {
  for (let i = 1; i < points.length; i++) {
    const [a, b] = [points[i - 1], points[i]];
    const [width, depth] = [Math.abs(b.x - a.x) + 0.4, Math.abs(b.z - a.z) + 0.4];
    flat(new THREE.BoxGeometry(width, 0.06, depth), 0.95).position.set((a.x + b.x) / 2, 0.14, (a.z + b.z) / 2);
  }
}

function light(shapes) {
  for (const old of [...marks.children]) {
    old.geometry.dispose();
    old.material.dispose();
    marks.remove(old);
  }
  [fades, beams, pings] = [[], [], []];
  for (const [kind, ...numbers] of shapes) {
    if (kind === 'ring') ring(...numbers);
    else if (kind === 'frame') frame(...numbers);
    else if (kind === 'beam') beam(...numbers);
    else if (kind === 'ribbon') ribbon(numbers[0]);
  }
  level = 0;
  goal = 1;
}

// Brings the lights up slowly and lets them breathe.
function glow(now) {
  const seconds = Math.min(Math.max(now - lastGlow, 0) / 1000, 0.1);
  lastGlow = now;
  level += (goal - level) * Math.min(seconds * (goal ? 3.5 : 10), 1);
  const rise = level;
  const breath = 0.72 + 0.28 * Math.sin(now / 280);
  for (const { material, base } of fades) material.opacity = base * rise * breath;
  for (const material of beams) material.uniforms.strength.value = 0.5 * rise * breath;
  const round = (now / 1700) % 1;
  for (const ping of pings) {
    ping.scale.setScalar(1 + round * 0.45);
    ping.material.opacity = 0.55 * rise * (1 - round);
  }
}

// ------------------------------------------------------------- the camera

// Where to stand: `dist` away from the point `at`, turned `az` degrees round
// from the usual view and looking down at `el` degrees.
function stand({ at: [x, y, z], dist, az = 0, el = 40 }) {
  const target = V(x, y, z);
  const away = V(Math.sin(rad(az)) * Math.cos(rad(el)), Math.sin(rad(el)), Math.cos(rad(az)) * Math.cos(rad(el)));
  return { position: target.clone().add(away.multiplyScalar(dist)), target };
}

// A box of ground, as the camera should see it.
const over = ({ x, z, w, d }, az = 0, el = 52, extra = 14) => ({ at: [x, 0, z], dist: Math.max(w, d) * 0.95 + extra, az, el });
const spread = points => {
  const zs = points.map(p => p.z);
  return [Math.min(...zs), Math.max(...zs)];
};

// ------------------------------------------------------------------- facts

const gb = kib => bytes(kib * 1024);
const percent = value => `${Math.round(value)}%`;

function busiestCore(state) {
  return state.cores.reduce((best, load, i) => load > best[1] ? [i, load] : best, [0, -1]);
}

function sources(state) {
  return state.hw.interrupts.filter(s => s.device)
    .map(s => [s.name, s.rates.reduce((a, b) => a + b, 0)]).sort((a, b) => b[1] - a[1]);
}

const hot = state => [...state.hw.sensors].sort((a, b) => b.temp - a.temp)[0];

// A stop picks the program it talks about once, so that the camera, the lights
// and the numbers all speak of the same one. The choice is made again at the
// next stop.
let picked = new Map();
const once = (name, find) => {
  if (!picked.has(name)) picked.set(name, find());
  return picked.get(name);
};

const everyone = () => [...programs.values()].filter(p => p.district !== 'kernel' && !p.ghost && p.processes.length);
const driveTraffic = p => p.processes.reduce((n, one) => n + one.read + one.written, 0);

// The program shown close up: the one that holds the most memory.
const chosenProgram = () => once('chosen', () => everyone().sort((a, b) => b.rss - a.rss)[0] ?? null);

// The one that reads and writes the most just now. The bars stand out better
// where there are few towers, so those come first; failing any, the biggest.
const busiestOnDrives = () => once('drives', () => {
  const busy = everyone().filter(p => driveTraffic(p) > 2048).sort((a, b) => driveTraffic(b) - driveTraffic(a));
  return busy.find(p => p.processes.length <= 8) ?? busy[0] ?? chosenProgram();
});
const busiestOnProcessor = () => once('processor', () => everyone().sort((a, b) => b.cpu - a.cpu)[0] ?? null);
// A program that is not yours to look into, and one that runs as root.
const closedOne = () => once('closed', () => everyone().find(p => !p.open && !p.uids.has(app.uid)) ?? null);
const rootOne = () => once('root', () => everyone().find(p => p.uids.has(0)) ?? null);
const withPorts = () => once('ports', () => [...programs.values()].filter(p => p.ports.length && p.district !== 'kernel')
  .sort((a, b) => b.rss - a.rss)[0] ?? null);
const withGraphics = () => once('graphics', () => [...programs.values()].filter(p => p.gpu > 0.2).sort((a, b) => b.gpu - a.gpu)[0] ?? null);
const link = () => once('link', aLink);
const root = () => app.mode === 'root';

// -------------------------------------------------------------- the stops

// Each stop: where it belongs, what it needs shown, where the camera goes
// (`cam`, or 'home' for the whole city), what is lit (`lit`), which part of
// the page is pointed at (`ui`), what is said, what is read out (`facts`),
// and what moves as a demonstration (`demo`).
const STEPS = [
  {
    id: 'welcome', part: 'welcome', title: 'Your computer, as a city',
    cam: 'home', text: [
      'This is your own machine, drawn live. **Buildings are programs**, the **hardware stands in the middle**, and **light moves wherever data moves**.',
      'The tour flies past every part and lights it up. Go on with the arrow keys or the button, and leave whenever you like.',
    ],
  },

  {
    id: 'cores', part: 'the machine', title: 'Processor cores', show: ['cores'],
    cam: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return { at: [0, 1.5, 0], dist: 17 + c * 2.6, az: 18, el: 42 }; },
    lit: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return [['frame', 0, 0, c * 1.75 + 1.5, Math.ceil(n / c) * 1.75 + 1.5]]; },
    tag: [0, 8.5, 0],
    text: [
      'The processors do all the computing. **Each tower is one logical processor**: the taller and redder it is, the busier it is right now.',
      'The cap on top shows the **temperature**, and the thin blue bar beside it the **clock speed**.',
    ],
    hint: 'Point at a tower to read its numbers.',
    facts: state => [['processors', `${state.cores.length}`], ['busy now', percent(state.cpu)],
      ['busiest', `cpu${busiestCore(state)[0]} at ${percent(busiestCore(state)[1])}`],
      ['clock', state.hw.cores.length ? `${(state.hw.cores.reduce((a, c) => a + c.mhz, 0) / state.hw.cores.length / 1000).toFixed(2)} GHz` : '–']],
  },
  {
    id: 'coretime', part: 'the machine', title: 'Where the time goes', show: ['cores', 'coretime', 'sleep'],
    cam: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return { at: [0, 1.5, 0], dist: 15 + c * 2.2, az: -22, el: 34 }; },
    lit: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return [['frame', 0, 0, c * 1.75 + 1.5, Math.ceil(n / c) * 1.75 + 1.5]]; },
    tag: [0, 8.5, 0],
    text: [
      'Now each tower is split into pieces: **green** is your programs, **orange** the kernel, **red** time spent waiting for a drive, **purple** the handling of interrupts.',
      'The teal bar on the other side shows how deeply a core sleeps when it has nothing to do.',
    ],
    facts: state => [['task switches', `${count(state.hw.kernel.switches)} a second`]],
  },
  {
    id: 'cpupower', part: 'the machine', title: 'Processor power', show: ['cores', 'cpupower'],
    exists: () => root() && (reading()?.hw.power ?? []).length > 0,
    cam: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return { at: [0, 1.5, 0], dist: 17 + c * 2.6, az: -14, el: 40 }; },
    lit: () => { const n = layout().cores; const c = Math.ceil(Math.sqrt(n)); return [['frame', 0, 0, c * 1.75 + 1.5, Math.ceil(n / c) * 1.75 + 1.5]]; },
    tag: [0, 8.5, 0],
    text: [
      'In root mode neops can read how much **electric power** the processor draws, as the processor counts it itself.',
      'The label above the cores now ends in **watts**, and the machine panel on the left gives the processor, its cores and its graphics part, and the whole machine where it is reported.',
    ],
    facts: state => {
      const watts = new Map(state.hw.power);
      const of = name => (watts.has(name) ? `${watts.get(name).toFixed(1)} W` : '–');
      return [['processor', of('package-0')], ['cores', of('core')], ['graphics part', of('uncore')], ...(watts.has('psys') ? [['whole machine', of('psys')]] : [])];
    },
  },
  {
    id: 'interrupts', part: 'the machine', title: 'Interrupts', show: ['cores', 'interrupts'],
    exists: () => (reading()?.hw.interrupts ?? []).some(s => s.device),
    cam: () => ({ at: [0, 5, 0], dist: 32, az: 28, el: 20 }),
    lit: () => [['ring', 0, 0, 8.1, 9.1, 8.5], ['beam', 0, 0, 0.5, 8.5]],
    tag: [0, 11.5, 0],
    text: [
      'Devices cannot wait politely. When a key is pressed or a packet arrives, they tap the processor on the shoulder: an **interrupt**.',
      'Each chip floating above the processors is **one source** of them, such as the touchpad, the network card or a drive. Orange lines show which cores answer.',
    ],
    facts: state => { const found = sources(state); return [['sources', `${found.length}`], ...(found[0] ? [['busiest', `${found[0][0]} · ${count(found[0][1])}/s`]] : [])]; },
  },
  {
    id: 'memory', part: 'the machine', title: 'Memory', show: ['memory', 'shares'],
    cam: () => ({ at: [0, 0, 0], dist: 33, az: 0, el: 56 }),
    lit: () => [['ring', 0, 0, 8.5, 11.2]],
    tag: [0, 1.5, -11.8],
    text: [
      'The ring around the processors is your **RAM**. Its arcs are the programs, shared memory, the file cache, the kernel and what is still free.',
      'The thin ring outside it is **swap**: memory parked on the drive when RAM runs short. A lot of orange there means the machine is struggling.',
    ],
    facts: state => { const m = state.hw.memory; return [['in use', `${gb(state.memory.used)} of ${gb(state.memory.total)}`],
      ['file cache', gb(m.cache)], ['free', gb(m.free)],
      ...(state.memory.swapTotal ? [['swap', `${gb(state.memory.swapUsed)} of ${gb(state.memory.swapTotal)}`]] : [])]; },
  },
  {
    id: 'sensors', part: 'the machine', title: 'Temperatures', show: ['sensors'],
    exists: () => layout().sensors.length > 0,
    cam: () => { const [a, b] = spread(layout().sensors); return { at: [0, 1, (a + b) / 2], dist: 17 + (b - a), az: 0, el: 52 }; },
    lit: () => { const [a, b] = spread(layout().sensors); return [['frame', 0, (a + b) / 2, 8, b - a + 4]]; },
    tag: () => { const [a, b] = spread(layout().sensors); return [0, 5, (a + b) / 2]; },
    text: [
      'Each bar is a **thermometer**: the processor, the board, the drive, the wireless card and whatever else reports one. **Green is cool, red is hot.**',
      'The note at a bar also gives the fan speeds, where the machine has fans.',
    ],
    facts: state => state.hw.sensors.length ? [['warmest', `${hot(state).name} · ${Math.round(hot(state).temp)} °C`], ...(state.hw.fans.length ? [['fans', `${state.hw.fans.join(', ')} rpm`]] : [])] : [],
  },
  {
    id: 'gpu', part: 'the machine', title: 'Graphics processor', show: ['power'],
    exists: () => layout().gpu !== null,
    cam: () => ({ at: [0, 1, 19], dist: 16, az: -28, el: 34 }),
    lit: () => [['frame', 0, 19, 7, 5]],
    tag: [0, 4.5, 19],
    text: [
      'The pink block is the **graphics processor**. Its bar rises with its clock speed.',
      'Programs that draw on it get a ring above their building, and light flies between them and this block.',
    ],
    facts: state => state.hw.gpu ? [['clock', `${state.hw.gpu.mhz} of ${state.hw.gpu.max} MHz`]] : [],
  },
  {
    id: 'battery', part: 'the machine', title: 'Battery', show: ['power'],
    exists: () => layout().battery !== null,
    cam: () => ({ at: [0, 1.5, 24.5], dist: 14, az: -25, el: 30 }),
    lit: () => [['ring', 0, 24.5, 1.9, 2.5], ['beam', 0, 24.5, 1.2, 6]],
    tag: [0, 5.5, 24.5],
    text: [
      'The green tube is the **battery**. It fills as the battery does.',
      'The note at it says whether it is charging, and how much power the machine draws.',
    ],
    facts: state => state.hw.battery ? [['charge', `${state.hw.battery.percent}% · ${state.hw.battery.status.toLowerCase()}`]] : [],
  },
  {
    id: 'drives', part: 'the machine', title: 'Drives', show: ['devices', 'drive'],
    exists: () => layout().drives.length > 0,
    cam: () => { const [a, b] = spread(layout().drives); return { at: [-13.6, 1, (a + b) / 2], dist: 17 + (b - a), az: 52, el: 40 }; },
    lit: () => { const [a, b] = spread(layout().drives); return [['frame', -13.6, (a + b) / 2, 4, b - a + 4]]; },
    tag: () => { const [a, b] = spread(layout().drives); return [-13.6, 4.2, (a + b) / 2]; },
    text: [
      '**Golden cylinders are drives.** They glow when they read or write.',
      'When a program reads from a drive, light flies from it to the program; when it writes, light flies back. The dots you see here are a demonstration.',
    ],
    facts: state => state.hw.disks.slice(0, 3).map(d => [d.name, `read ${bytes(d.read)}/s · write ${bytes(d.written)}/s`]),
    demo: () => layout().drives.forEach(at => {
      send(V(at.x, 1.1, at.z), V(0, 0.6, 0), FLOW.diskread, 0.9, 0, 1.2);
      send(V(0, 0.6, 0), V(at.x, 1.1, at.z), FLOW.diskwrite, 0.9, 0.5, 1.2);
    }),
  },
  {
    id: 'cards', part: 'the machine', title: 'Network cards', show: ['devices', 'network'],
    exists: () => layout().cards.length > 0,
    cam: () => { const [a, b] = spread(layout().cards); return { at: [13.8, 1.4, (a + b) / 2], dist: 17 + (b - a), az: -52, el: 40 }; },
    lit: () => { const [a, b] = spread(layout().cards); return [['frame', 13.8, (a + b) / 2, 4, b - a + 4]]; },
    tag: () => { const [a, b] = spread(layout().cards); return [13.8, 4.4, (a + b) / 2]; },
    text: [
      '**Green hoops are network cards**; grey means not connected. Everything that comes in or goes out passes through one of them.',
      'Light flies in **green** and out **purple**. The dots you see here are a demonstration.',
    ],
    facts: state => state.hw.network.slice(0, 3).map(n => [n.name, n.up ? `↓${bytes(n.received)}/s ↑${bytes(n.sent)}/s` : 'not connected']),
    demo: () => layout().cards.forEach(at => {
      send(V(at.x + 9, 1.8, at.z), at, FLOW.in, 1, 0, 1.1);
      send(at, V(0, 0.6, 0), FLOW.in, 1, 0.55, 1.1);
      send(V(0, 0.6, 0), at, FLOW.out, 1, 0.9, 1.1);
      send(at, V(at.x + 9, 1.8, at.z), FLOW.out, 1, 1.45, 1.1);
    }),
  },
  {
    id: 'mounts', part: 'the machine', title: 'File systems', show: ['filesystems'],
    exists: () => layout().mounts.length > 0,
    cam: () => { const [a, b] = spread(layout().mounts); return { at: [-36, 2, (a + b) / 2], dist: 34 + (b - a) * 1.2, az: 40, el: 56 }; },
    lit: () => { const [a, b] = spread(layout().mounts); return [['frame', -36, (a + b) / 2, 5, b - a + 5]]; },
    tag: () => { const [a, b] = spread(layout().mounts); return [-36, 8, (a + b) / 2]; },
    text: [
      'A **glass tube is a file system**: a place where a drive is attached to the folder tree, such as the one for your home folder.',
      'The amber fill shows **how full** it is. Above 90% it turns red.',
    ],
    facts: state => state.mounts.slice(0, 4).map(m => [m.path, `${Math.round(m.used)}% of ${gb(m.size)}`]),
  },
  {
    id: 'files', part: 'the machine', title: 'Files in use', show: ['files'],
    cam: () => ({ at: [-23.5, 0, 0], dist: 60, az: 36, el: 55 }),
    lit: () => [['frame', -23.5, 0, 15, 25]],
    tag: [-23.5, 6, 0],
    text: [
      'Every file a program opens appears here as a **tile**: **blue** while it is read, **orange** while it is written. Tiles fade after about half a minute.',
      'Point at a tile to see which programs use it; select it and lines lead to them.',
    ],
    facts: () => [['tiles now', `${files.size}`]],
    demo: () => {
      send(V(-20, 0.5, -4), V(0, 0.6, 0), FLOW.read, 1, 0, 1.4);
      send(V(0, 0.6, 0), V(-24, 0.5, 5), FLOW.write, 1, 0.7, 1.4);
    },
  },
  {
    id: 'hosts', part: 'the machine', title: 'Other computers', show: ['hosts', 'connections', 'services', 'network'],
    cam: () => ({ at: [27.5, 1, 0], dist: 62, az: -36, el: 55 }),
    lit: () => [['frame', 27.5, 0, 23, 26]],
    tag: [27.5, 6, 0],
    text: [
      'Each **green gem is another computer** your programs talk to, named by its address. Where the port tells what it is for, such as secure web on 443, the label says so.',
      'Arcs link a gem to the programs that use it. Select a program and only its arcs stay.',
    ],
    facts: () => [['computers now', `${hosts.size}`]],
  },
  {
    id: 'usb', part: 'the machine', title: 'USB devices', show: ['usb'],
    exists: () => inventory().usb > 0,
    cam: () => { const rows = Math.ceil(inventory().usb / 2); return { at: [0, 0.5, 30 + (rows - 1) * 1.4], dist: 15 + rows * 2, az: 0, el: 44 }; },
    lit: () => { const rows = Math.ceil(inventory().usb / 2); return [['frame', 0, 30 + (rows - 1) * 1.4, 7, rows * 2.8 + 2.5]]; },
    tag: () => { const rows = Math.ceil(inventory().usb / 2); return [0, 3, 30 + (rows - 1) * 1.4]; },
    text: [
      'The small blue plugs are the **USB devices** that are connected: the keyboard, a camera, a memory stick.',
      'Point at one for its maker and its speed.',
    ],
    facts: () => [['devices', `${inventory().usb}`]],
  },
  {
    id: 'drivers', part: 'the machine', title: 'Drivers in the kernel', show: ['drivers'],
    exists: () => inventory().drivers > 0,
    cam: () => { const rows = inventory().rows; return { at: [36.2, 0, -15 - rows * 0.575], dist: 34 + rows * 0.9, az: -30, el: 52 }; },
    lit: () => { const rows = inventory().rows; return [['frame', 36.2, -15 - rows * 0.575, 19.5, rows * 1.15 + 2]]; },
    tag: () => [36.2, 4, -15 - inventory().rows * 0.575],
    text: [
      'Each slab is a **driver**, a piece of the kernel that knows how to talk to one kind of hardware. The taller it is, the larger it is.',
      'Brighter colours mean that more other drivers depend on it. Point at one and white lines lead to those that use it.',
    ],
    facts: () => [['drivers loaded', `${inventory().drivers}`]],
  },

  {
    id: 'system', part: 'the districts', title: 'System services', show: [],
    exists: () => districtBox('system').placed,
    cam: () => over(districtBox('system')),
    lit: () => { const b = districtBox('system'); return [['frame', b.x, b.z, b.w, b.d]]; },
    tag: () => { const b = districtBox('system'); return [b.x, 4, b.z]; },
    text: [
      'The **blue district** holds the programs the system itself started: the ones that run in the background, such as the network manager, the clock and the login service.',
      'Every program has a **lot** on the ground. The lot is bright where it works hard.',
    ],
    facts: () => [['programs', `${districtBox('system').count}`]],
  },
  {
    id: 'apps', part: 'the districts', title: 'Applications', show: ['strips'],
    exists: () => districtBox('apps').placed,
    cam: () => over(districtBox('apps')),
    lit: () => { const b = districtBox('apps'); return [['frame', b.x, b.z, b.w, b.d]]; },
    tag: () => { const b = districtBox('apps'); return [b.x, 4, b.z]; },
    text: [
      'The **green district** is for the programs you started: a browser, a terminal, an editor.',
      'Programs that belong together, such as the many parts of one browser, stand in a strip of their own.',
    ],
    facts: () => [['programs', `${districtBox('apps').count}`]],
  },
  {
    id: 'desktop', part: 'the districts', title: 'Desktop session', show: [],
    exists: () => districtBox('desktop').placed,
    cam: () => over(districtBox('desktop')),
    lit: () => { const b = districtBox('desktop'); return [['frame', b.x, b.z, b.w, b.d]]; },
    tag: () => { const b = districtBox('desktop'); return [b.x, 4, b.z]; },
    text: [
      'The **cyan district** is the desktop itself: the window manager, the panel, the notifications and the other helpers that make the screen work.',
    ],
    facts: () => [['programs', `${districtBox('desktop').count}`]],
  },
  {
    id: 'kernel', part: 'the districts', title: 'Kernel threads', show: ['kernel'],
    exists: () => districtBox('kernel').placed && districtBox('kernel').count > 0,
    cam: () => over(districtBox('kernel')),
    lit: () => { const b = districtBox('kernel'); return [['frame', b.x, b.z, b.w, b.d]]; },
    tag: () => { const b = districtBox('kernel'); return [b.x, 4, b.z]; },
    text: [
      'The **violet field** is the kernel itself. It has no programs, only many small **threads** of its own that do its housekeeping.',
      'They use no memory of their own, so their towers grow with the work they do.',
    ],
    facts: () => [['threads', `${[...programs.values()].filter(p => p.district === 'kernel').reduce((n, p) => n + p.count, 0)}`]],
  },
  {
    id: 'building', part: 'the districts', title: 'A building up close', show: ['processes', 'windows'],
    exists: () => chosenProgram() !== null,
    cam: () => { const p = chosenProgram(); return { at: [p.x, Math.min(p.tallest / 2, 6), p.z], dist: 17 + p.tallest * 1.1, az: 24, el: 30 }; },
    lit: () => { const p = chosenProgram(); return [['ring', p.x, p.z, 2.2, 2.7], ['beam', p.x, p.z, 0.45, p.tallest + 6]]; },
    tag: () => { const p = chosenProgram(); return [p.x, p.tallest + 4, p.z]; },
    text: [
      'This is the program that holds the most memory. It has **one tower for each process**. **Height is memory**; lit windows and a warmer colour mean more **processor work**, and busy ones flicker.',
      'A red edge on the lot marks what runs as root; in user mode, grey marks what is closed to you.',
    ],
    hint: 'Click a building for its card, double-click to fly there, press I to look inside.',
    facts: () => { const p = chosenProgram(); return p ? describe(p).map((line, i) => [['program', 'district', 'whose', 'now'][i], line]) : []; },
  },
  {
    id: 'names', part: 'the districts', title: 'Names', show: ['names'],
    cam: 'home', lit: () => [],
    text: [
      'Every building and every part of the machine carries its **name**: the program, the drive, the network card. Where two names would cover each other, the more important one stays.',
      'Come closer and more of them appear. Turn names off under **details** for a quieter picture.',
    ],
    facts: () => [['programs', `${everyone().length}`]],
  },
  {
    id: 'pids', part: 'the districts', title: 'Process numbers', show: ['processes', 'pids'],
    exists: () => chosenProgram() !== null,
    cam: () => { const p = chosenProgram(); return { at: [p.x, 2, p.z], dist: 17 + Math.min(p.tallest * 0.5, 8), az: -20, el: 36 }; },
    lit: () => { const p = chosenProgram(); return [['ring', p.x, p.z, 2.2, 2.7]]; },
    tag: () => { const p = chosenProgram(); return [p.x, p.tallest + 3.5, p.z]; },
    text: [
      'Close up, each tower carries a small number: the **process ID**, or PID. It is how the system and every command, such as `kill` or `top`, tell processes apart.',
      'Only the towers nearest to the camera are numbered, so that the numbers stay readable.',
    ],
    facts: () => { const p = chosenProgram(); return p ? [['program', p.name], ['processes', `${p.processes.length}`]] : []; },
  },
  {
    id: 'processio', part: 'the districts', title: 'Drive traffic of each process', show: ['processes', 'processio'],
    exists: () => busiestOnDrives() !== null,
    cam: () => { const p = busiestOnDrives(); return { at: [p.x, 1, p.z], dist: 12 + Math.min(p.tallest * 0.5, 8), az: 24, el: 45 }; },
    lit: () => { const p = busiestOnDrives(); return [['ring', p.x, p.z, 2.2, 2.7]]; },
    tag: () => { const p = busiestOnDrives(); return [p.x, p.tallest + 3.5, p.z]; },
    text: [
      'Beside a tower, a thin bar on the ground shows what that process **reads from drives** (**blue**) and **writes to them** (**orange**) every second. The longer the bar, the more.',
      'The scale is logarithmic, so that a little and a lot are both visible. Below 1 KiB a second nothing is drawn.',
    ],
    facts: () => { const p = busiestOnDrives(); return p ? [['program', p.name], ['drive traffic', `${bytes(driveTraffic(p))}/s`]] : []; },
  },
  {
    id: 'pinning', part: 'the districts', title: 'Which core runs what', show: ['processes', 'pinning', 'cores'],
    exists: () => (busiestOnProcessor()?.cpu ?? 0) >= 2,
    cam: () => { const p = busiestOnProcessor(); return { at: [p.x / 2, 0, p.z / 2], dist: 24 + Math.hypot(p.x, p.z) * 0.95, az: 0, el: 48 }; },
    lit: () => { const p = busiestOnProcessor(); return [['ring', p.x, p.z, 2.2, 2.7]]; },
    tag: () => { const p = busiestOnProcessor(); return [p.x, p.tallest + 3.5, p.z]; },
    text: [
      'A thin **yellow line** joins a busy process to the **processor core** it ran on last. So you see how the work is spread, and how the system moves a process from one core to another.',
      'Only processes that use at least 2% of a core get a line.',
    ],
    facts: () => { const p = busiestOnProcessor(); return p ? [['program', p.name], ['processor', `${Math.round(p.cpu)}%`], ['on core', `${p.core}`]] : []; },
  },
  {
    id: 'threads', part: 'the districts', title: 'Threads of a program', show: ['processes', 'threads'],
    exists: () => chosenProgram() !== null,
    cam: () => { const p = chosenProgram(); return { at: [p.x, Math.min(p.tallest / 2, 6), p.z], dist: 17 + p.tallest * 1.1, az: -24, el: 30 }; },
    lit: () => { const p = chosenProgram(); return [['ring', p.x, p.z, 2.2, 2.7]]; },
    tag: () => { const p = chosenProgram(); return [p.x, p.tallest + 4, p.z]; },
    text: [
      'A process can do several things at once, each in a **thread**. Click a building and its threads circle above it, the busiest nearest the middle.',
      'Pointing at one tells what it is called and what it is waiting for.',
    ],
    hint: 'Try it after the tour: click any building.',
    facts: () => { const p = chosenProgram(); return p ? [['program', p.name], ['threads', `${p.threads}`]] : []; },
  },
  {
    id: 'closed', part: 'the districts', title: 'What is closed to you', show: ['closed'],
    exists: () => !root() && closedOne() !== null,
    cam: () => { const p = closedOne(); return { at: [p.x, 1, p.z], dist: 20, az: 20, el: 40 }; },
    lit: () => { const p = closedOne(); return [['ring', p.x, p.z, 2.2, 2.7], ['beam', p.x, p.z, 0.4, 7]]; },
    tag: () => { const p = closedOne(); return [p.x, 5, p.z]; },
    text: [
      'A **grey** building belongs to another user, or to the system. You see how much processor and memory it uses, but **not its files or connections**; the system does not tell you.',
      'To see everything, stop neops and start it again with sudo.',
    ],
    facts: () => { const p = closedOne(); return p ? [['program', p.name]] : []; },
  },
  {
    id: 'owners', part: 'the districts', title: 'What runs as root', show: ['owners'],
    exists: () => root() && rootOne() !== null,
    cam: () => { const p = rootOne(); return { at: [p.x, 1, p.z], dist: 20, az: 20, el: 40 }; },
    lit: () => { const p = rootOne(); return [['ring', p.x, p.z, 2.2, 2.7], ['beam', p.x, p.z, 0.4, 7]]; },
    tag: () => { const p = rootOne(); return [p.x, 5, p.z]; },
    text: [
      'A **red edge** on the lot marks a program that runs as **root**, the user who may do anything on the machine.',
      'What goes wrong in these can do the most harm, so they are the ones to watch.',
    ],
    facts: () => { const p = rootOne(); return p ? [['program', p.name]] : []; },
  },
  {
    id: 'strips', part: 'the districts', title: 'Strips of one service', show: ['strips', 'totals'],
    exists: () => stripBoxes.length > 0,
    cam: () => over(stripBoxes[0], 0, 50, 16),
    lit: () => [['frame', stripBoxes[0].x, stripBoxes[0].z, stripBoxes[0].w, stripBoxes[0].d]],
    tag: () => [stripBoxes[0].x, 5, stripBoxes[0].z],
    text: [
      'A frame like this holds the programs of **one service** that brought several of them, such as the processes of a browser or a chat program.',
      'Its name says how many they are and how much memory they hold together.',
    ],
    facts: () => [['strips', `${stripBoxes.length}`], ['this one', stripBoxes[0].group]],
  },
  {
    id: 'ports', part: 'the districts', title: 'Open ports', show: ['ports', 'services'],
    exists: () => withPorts() !== null,
    cam: () => { const p = withPorts(); return { at: [p.x - 1.3, p.tall + 1, p.z - 1.3], dist: 20 + p.tall * 0.7, az: -28, el: 34 }; },
    lit: () => { const p = withPorts(); return [['ring', p.x - 1.3, p.z - 1.3, 0.8, 1.3], ['beam', p.x - 1.3, p.z - 1.3, 0.35, p.tall + 8]]; },
    tag: () => { const p = withPorts(); return [p.x - 1.3, p.tall + 5, p.z - 1.3]; },
    text: [
      'A **mast with a spinning light** on a building means that the program is **listening** on a network port: it waits for other programs to connect.',
      'The label tells which ports. Point at a gem in the east to see what a port is used for.',
    ],
    facts: () => { const p = withPorts(); return p ? [['program', p.name], ['listening on', p.ports.slice(0, 6).map(n => `:${n}`).join(' ')]] : []; },
  },
  {
    id: 'streets', part: 'the districts', title: 'Pipes and sockets', show: ['streets', 'talk'],
    exists: () => link() !== null,
    cam: () => { const [a, b] = link(); return { at: [(a.x + b.x) / 2, 0, (a.z + b.z) / 2], dist: 24 + Math.hypot(a.x - b.x, a.z - b.z) * 1.25, az: 0, el: 56 }; },
    lit: () => { const [a, b] = link(); return [['ribbon', street(a, b)], ['ring', a.x, a.z, 2, 2.6], ['ring', b.x, b.z, 2, 2.6]]; },
    tag: () => { const [a, b] = link(); return [(a.x + b.x) / 2, 3, (a.z + b.z) / 2]; },
    text: [
      'Programs talk to each other through **pipes and sockets**, and the **streets** between the lots show who is connected to whom.',
      'Blue dots run along a street when data travels between two programs.',
    ],
    facts: () => { const found = link(); return found ? [['between', `${found[0].name} and ${found[1].name}`]] : []; },
    demo: () => { const found = link(); if (found) for (let i = 0; i < 3; i++) drive(street(found[0], found[1], 0.25), FLOW.talk, 1, i * 0.25); },
  },
  {
    id: 'graphics', part: 'the districts', title: 'Graphics rings', show: ['graphics', 'gpuwork', 'power'],
    exists: () => withGraphics() !== null,
    cam: () => { const p = withGraphics(); return { at: [p.x, p.tall, p.z], dist: 17, az: 20, el: 30 }; },
    lit: () => { const p = withGraphics(); return [['ring', p.x, p.z, 2, 2.6], ['beam', p.x, p.z, 0.6, p.tall + 6]]; },
    tag: () => { const p = withGraphics(); return [p.x, p.tall + 4.5, p.z]; },
    text: [
      'A **pink ring turning above a building** means that the program is using the graphics processor. Pink light flies between the two.',
    ],
    facts: () => { const p = withGraphics(); return p ? [['program', p.name], ['graphics', `${p.gpu.toFixed(1)}%`]] : []; },
  },

  {
    id: 'light', part: 'what moves', title: 'What the light means', ui: ['footer'],
    show: ['network', 'hosts', 'drive', 'talk', 'streets', 'files', 'cpuwork', 'gpuwork', 'connections', 'legend'],
    cam: 'home', lit: () => [],
    text: [
      'Everything that moves is **light**, and its colour tells what it is: **blue** a file read, **orange** a file written, **green** data coming in from the network, **purple** going out.',
      'Programs talking to each other are **royal blue**, work of the processors **pale yellow**, graphics **pink**, the drive **gold**, and a signal **red**.',
    ],
    hint: 'The key at the bottom stays on screen if you turn on “legend” in the details menu.',
    demo: () => {
      const centre = V(0, 0.6, 0);
      send(V(-20, 0.5, -3), centre, FLOW.read, 1, 0, 1.6);
      send(centre, V(-24, 0.5, 4), FLOW.write, 1, 0.3, 1.6);
      send(V(30, 1.8, 0), V(13.8, 1.35, 0), FLOW.in, 1, 0.6, 1.4);
      send(V(13.8, 1.35, 0), V(30, 1.8, 3), FLOW.out, 1, 0.9, 1.4);
      send(V(-13.6, 1.1, 0), centre, FLOW.diskread, 1, 1.2, 1.2);
      send(centre, V(0, 0.6, 19), FLOW.gpu, 1, 1.4, 1.4);
      send(V(0, 3, 0), V(-9, 3, 18), FLOW.cpu, 1, 1.6, 1.2);
    },
  },
  {
    id: 'events', part: 'what moves', title: 'Starts, ends and signals', show: ['signals', 'lifecycle', 'events'], ui: ['#events-box'],
    exists: root, cam: 'home', lit: () => [],
    text: [
      'In root mode neops also sees **programs starting and ending**: a white ring spreads on the lot of a program that starts, a grey one where it ends.',
      '**Signals** are messages from one program to another, such as “please stop”. A red dot with the name of the signal flies from the sender to the receiver.',
      'Everything is also written in the list of events.',
    ],
  },

  {
    id: 'numbers', part: 'the controls', title: 'The numbers on top', show: [], ui: ['header .row:first-child .stat'],
    cam: 'home', lit: () => [],
    text: [
      'The bar at the top gives the **totals** of the whole machine: processor use, memory, network traffic, drive traffic and the number of processes.',
    ],
  },
  {
    id: 'details', part: 'the controls', title: 'How much to show', show: [], ui: ['#levels', '#choose'],
    cam: 'home', lit: () => [],
    text: [
      '**Calm, normal** and **everything** (keys 1, 2, 3) decide how much of the city is drawn. The tour has been showing the calm level plus what each stop needed.',
      'The **details** menu switches every single thing on and off, from lit windows to kernel drivers. neops remembers your choice.',
    ],
  },
  {
    id: 'looks', part: 'the controls', title: 'Four looks', show: [], ui: ['#looks'],
    cam: 'home', lit: () => [],
    text: [
      '**Normal**, **thermal** (the busier, the hotter the colour), **night vision** and **old screen**. Press V to go through them.',
    ],
  },
  {
    id: 'moving', part: 'the controls', title: 'Moving around', show: [], ui: ['#reset', '#top', '#panel'],
    cam: 'home', lit: () => [],
    text: [
      '**Drag** to turn the city, **right-drag** to move it, the **wheel** to zoom. A **click** shows the details of what is under the pointer, a **double click** flies there, and **F** follows a program.',
      '**Whole city** (0) and **from above** (T) bring you back; **panels** arranges the panels, and P hides them all.',
    ],
  },
  {
    id: 'search', part: 'the controls', title: 'Search', show: [], ui: ['.search'],
    cam: 'home', lit: () => [],
    text: [
      'Press **/** and type a program, a PID, a file, an address, or a port such as **:80**. The camera flies to what you choose.',
    ],
  },
  {
    id: 'ranking', part: 'the controls', title: 'The busiest and the last minutes', show: ['ranking', 'sparks'], ui: ['#ranking-box', '#sparks-box'],
    cam: 'home', lit: () => [],
    text: [
      '**Busiest** ranks the programs by processor use or by memory; click one to fly there.',
      '**Last minutes** draws the course of processor, memory, network and drive.',
    ],
  },
  {
    id: 'readings', part: 'the controls', title: 'Readings and events', show: ['coreload', 'readings', 'events'], ui: ['#cores-box', '#readings-box', '#events-box'],
    cam: 'home', lit: () => [],
    text: [
      '**Processors** shows one bar for each core, **machine** the readings of the hardware, and **events** a list of what just happened: files read, connections opened, programs started.',
    ],
  },
  {
    id: 'timeline', part: 'the controls', title: 'The time machine', show: ['timeline'], ui: ['#timeline'],
    cam: 'home', lit: () => [],
    text: [
      'neops keeps the **last fifteen minutes** in memory. Click in the graph to see the city as it was; **live** brings you back.',
      'While you look at the past, the city plays it back, and space pauses.',
    ],
  },
  {
    id: 'klog', part: 'the controls', title: 'Kernel messages', show: ['klog'], ui: ['#klog-box'],
    exists: root, cam: 'home', lit: () => [],
    text: [
      'In root mode the kernel’s own messages appear here, such as a drive being found or a program running out of memory. Warnings are yellow, errors red.',
    ],
  },
  {
    id: 'mode', part: 'the controls', title: 'Two modes', show: [], ui: ['#mode'],
    cam: 'home', lit: () => [],
    text: [
      'Started as an ordinary user, neops shows **your own programs in full** and the others from outside. Started with **sudo**, it shows **everything**: files, connections, signals and kernel messages of every program.',
      'Either way the page only looks. It cannot change or end anything.',
    ],
  },
  {
    id: 'inside', part: 'the controls', title: 'Looking inside, and learning', show: [], ui: ['#learn-button'],
    cam: 'home', lit: () => [],
    text: [
      'Select a program and press **I** to **inspect** it: its threads, its memory map, who it talks to, what it may do, and where its time goes.',
      '**Learn** (key L) opens a guide with seventeen chapters on how an operating system works, with your own machine as the example.',
    ],
  },
  {
    id: 'done', part: 'the controls', title: 'That is all of it', show: [],
    cam: 'home', lit: () => [],
    text: [
      'You have seen every part of the city. Press **Finish** and it is yours again, as you had it.',
      'You can take the tour again at any time with the button at the top right, or with the key **H**.',
    ],
  },
];

// ---------------------------------------------------------------- the card

let list = [];
let at = -1;
let visited = new Set();
let timer = null;
let playing = false;
let demoTimer = null;
let factsTimer = null;
let user = false;
let lastCam = null;
const tag = label('', 'tour', 1000);
tag.wanted = false;

const rich = text => {
  const made = element('p');
  text.split('**').forEach((piece, i) => made.append(i % 2 ? element('strong', piece) : document.createTextNode(piece)));
  return made;
};

const seenOnPage = selector => [...document.querySelectorAll(selector)].filter(one => one.getClientRects().length > 0);

function focusOn(selectors) {
  for (const old of document.querySelectorAll('.tour-focus')) old.classList.remove('tour-focus');
  for (const one of (selectors ?? []).flatMap(seenOnPage)) one.classList.add('tour-focus');
}

function drawFacts() {
  const state = reading();
  const step = list[at];
  const found = state && step?.facts ? step.facts(state) : [];
  const box = $('tour-facts');
  box.replaceChildren(...found.flatMap(([name, value]) => [element('dt', name), element('dd', value)]));
  box.hidden = found.length === 0;
}

function drawCard() {
  const step = list[at];
  const body = document.querySelector('.tour-body');
  body.classList.remove('swap');
  void body.offsetWidth;
  body.classList.add('swap');
  $('tour-part').textContent = step.part;
  $('tour-count').textContent = `${at + 1} of ${list.length}`;
  $('tour-title').textContent = step.title;
  $('tour-text').replaceChildren(...step.text.map(rich), ...(step.hint ? [element('p', step.hint, 'tour-hint')] : []));
  drawFacts();
  [...$('tour-dots').children].forEach((dot, i) => {
    dot.classList.toggle('on', i === at);
    dot.classList.toggle('done', visited.has(i) && i !== at);
  });
  $('tour-back').disabled = at === 0;
  $('tour-next').textContent = at === list.length - 1 ? 'finish ✓' : 'next →';
  $('tour-skip').hidden = at === list.length - 1;
  $('tour-auto').classList.toggle('on', playing);
  $('tour-auto').textContent = playing ? '❚❚ pause' : '▶ auto';
  $('tour').scrollTop = 0;
}

function drawDots() {
  let before = null;
  $('tour-dots').replaceChildren(...list.map((step, i) => {
    const dot = element('button', undefined, step.part !== before && before !== null ? 'gap' : '');
    before = step.part;
    dot.title = step.title;
    dot.setAttribute('aria-label', step.title);
    dot.onclick = () => go(i);
    return dot;
  }));
}

// ---------------------------------------------------------------- the flight

function fly(step) {
  if (step.cam === 'home') {
    if (lastCam !== 'home') view(HOME, allCorners(), { seconds: 2.4, lift: 8 });
    lastCam = 'home';
    return;
  }
  lastCam = null;
  const { position, target } = stand(step.cam());
  const far = position.distanceTo(camera.position);
  flyTo(position, target, { seconds: Math.min(1.5 + far / 70, 3.6), lift: Math.min(far / 7, 16) });
}

// Each stop lets the old lights fade, switches what is shown and flies the
// camera. `turn` tells which stop is the latest, so that a stop that was left
// before it was reached does nothing more.
let turn = 0;
const classes = document.body.classList;

async function go(index, fromDark = false) {
  clearTimeout(timer);
  if (index < 0) index = 0;
  if (index >= list.length) return stop();
  const mine = ++turn;
  at = index;
  const step = list[at];
  visited.add(at);
  user = false;
  controls.autoRotate = false;
  clearInterval(demoTimer);
  picked = new Map();
  drawCard();
  if (!fromDark) {
    goal = 0;
    tag.wanted = false;
    focusOn(null);
    await sleep(220);
  }
  if (!app.touring || mine !== turn) return;
  lend(step.show ?? []);
  // Panels that were just switched on need a moment to appear.
  if (step.ui) await sleep(60);
  if (!app.touring || mine !== turn) return;
  focusOn(step.ui);
  light(step.lit ? step.lit() : []);
  const place = typeof step.tag === 'function' ? step.tag() : step.tag;
  tag.wanted = Boolean(place);
  if (place) {
    tag.element.textContent = step.title;
    tag.at.set(...place);
  }
  fly(step);
  classes.remove('dark');
  if (step.demo) {
    step.demo();
    demoTimer = setInterval(step.demo, 2200);
  }
  if (playing) later(step);
}

// On its own, a stop lasts as long as it takes to read.
function later(step) {
  clearTimeout(timer);
  const words = step.text.join(' ').split(/\s+/).length;
  timer = setTimeout(() => go(at + 1), 4200 + words * 330);
}

const next = () => go(at + 1);
const back = () => go(at - 1);

function skip() {
  const part = list[at].part;
  let i = at;
  while (i < list.length && list[i].part === part) i++;
  go(i);
}

function play() {
  playing = !playing;
  if (playing) later(list[at]);
  else clearTimeout(timer);
  drawCard();
}

// ------------------------------------------------------------ start and stop

export async function start() {
  if (app.touring) return;
  if (app.inspecting) closeInspector();
  if (app.learning) setLearning(false);
  if (app.followed) follow(app.followed);
  select(null);
  toggleMenu(false);
  const mine = ++turn;
  app.touring = true;
  $('tour-button').classList.remove('new');
  try { localStorage.setItem(SEEN, '1'); } catch { /* Then the button stays bright. */ }
  // The picture fades to dark while the tour finds out what this computer
  // has. The drivers and USB devices are read once, and asking is quick.
  classes.add('dark');
  await Promise.all([Promise.race([loadInventory(), sleep(700)]), sleep(280)]);
  if (mine !== turn) return;
  list = STEPS.filter(step => !step.exists || step.exists());
  visited = new Set();
  playing = false;
  $('tour').hidden = false;
  classes.add('touring');
  drawDots();
  factsTimer = setInterval(drawFacts, 1000);
  shift();
  // The whole city is the first view; it is taken up in one go, unseen.
  lastCam = 'home';
  view(HOME, allCorners(), { seconds: 0.05 });
  go(0, true);
}

let leaving = false;

export async function stop() {
  if (!app.touring || leaving) return;
  leaving = true;
  const mine = ++turn;
  clearTimeout(timer);
  clearInterval(demoTimer);
  clearInterval(factsTimer);
  controls.autoRotate = false;
  classes.add('dark');
  await sleep(280);
  focusOn(null);
  light([]);
  tag.wanted = false;
  lend(null);
  $('tour').hidden = true;
  classes.remove('touring');
  app.touring = false;
  shift();
  view(HOME, allCorners(), { seconds: 0.05 });
  await sleep(200);
  classes.remove('dark');
  leaving = false;
  void mine;
}

$('tour-button').onclick = () => (app.touring ? stop() : start());
$('tour-close').onclick = stop;
$('tour-back').onclick = back;
$('tour-next').onclick = next;
$('tour-skip').onclick = skip;
$('tour-auto').onclick = play;
// The guide takes the same side of the page; opening it ends the tour.
$('learn-button').addEventListener('click', stop);
try {
  // Until the tour has been taken once, the button asks for it.
  if (!localStorage.getItem(SEEN)) $('tour-button').classList.add('new');
} catch { /* Without storage it always asks. */ }

// The tour takes the keys while it is on, so that nothing else answers them.
addEventListener('keydown', event => {
  if (event.ctrlKey || event.metaKey || event.altKey || event.target.tagName === 'INPUT') return;
  const pressed = event.key;
  if (!app.touring) {
    if (pressed.toLowerCase() === 'h') start();
    return;
  }
  event.stopImmediatePropagation();
  event.preventDefault();
  if (pressed === 'ArrowRight' || pressed === 'Enter' || pressed === 'n') next();
  else if (pressed === 'ArrowLeft' || pressed === 'Backspace' || pressed === 'b') back();
  else if (pressed === 'Escape' || pressed.toLowerCase() === 'h') stop();
  else if (pressed === ' ') play();
}, true);

controls.addEventListener('start', () => { user = true; });

// Called with every picture: the lights breathe, and where the camera has
// arrived it turns slowly round what is being shown.
export function tick(now) {
  if (!app.touring) return;
  glow(now);
  controls.autoRotate = !flying() && !user && Boolean(list[at]) && list[at].cam !== 'home';
  controls.autoRotateSpeed = 0.7;
}
