// What moves: files, other computers, dots of light, and what happens to
// programs.

import * as THREE from './three.module.min.js';
import { app, scene, label, drop, bytes, element, $, FLOW } from './stage.js';
import { programs, programOf, top, street } from './city.js';
import { coreTop, gateway, driveTop, graphicsTop } from './machine.js';

// --------------------------------------------------------- files and computers

export const files = new Map();
export const hosts = new Map();
const tile = new THREE.BoxGeometry(2.2, 0.3, 1.2);
const gem = new THREE.OctahedronGeometry(0.8);
const stem = new THREE.CylinderGeometry(0.05, 0.05, 1, 6).translate(0, 0.5, 0);
const FILE_PLACES = 60;
const HOST_PLACES = 48;
const filesTitle = label('files in use', 'zone', 87);
filesTitle.at.set(-23.5, 3.5, 0);
const hostsTitle = label('other computers', 'zone', 86);
hostsTitle.at.set(27.5, 5, 0);

function freeSlot(map, places) {
  const used = new Set([...map.values()].map(t => t.slot));
  for (let i = 0; i < places; i++) if (!used.has(i)) return i;
  // All taken: the one that was quiet longest makes room.
  const oldest = [...map.values()].reduce((a, b) => (a.seen < b.seen ? a : b));
  removeThing(map, oldest);
  return oldest.slot;
}

// The i-th row counted from the middle outwards.
const fromMiddle = i => (i % 2 ? 1 : -1) * Math.ceil(i / 2);

function createThing(map, name, text, kind, slot, x, z, geometry, color) {
  const mesh = new THREE.Mesh(geometry, new THREE.MeshStandardMaterial(
    { color, emissive: color, emissiveIntensity: 0.25, transparent: true }));
  mesh.position.set(x, kind === 'host' ? 1.8 : 0.22, z);
  scene.add(mesh);
  const thing = { kind, name, mesh, slot, seen: performance.now(), heat: 1, bytes: 0, label: label(text, kind, 2), users: new Set() };
  if (kind === 'host') {
    thing.stem = new THREE.Mesh(stem, new THREE.MeshBasicMaterial({ color, transparent: true, opacity: 0.25 }));
    thing.stem.position.set(x, 0, z);
    thing.stem.scale.y = 1.4;
    scene.add(thing.stem);
  }
  mesh.userData.thing = thing;
  map.set(name, thing);
  return thing;
}

function removeThing(map, thing) {
  scene.remove(thing.mesh);
  thing.mesh.material.dispose();
  if (thing.stem) {
    scene.remove(thing.stem);
    thing.stem.material.dispose();
  }
  drop(thing.label);
  map.delete(thing.name);
}

export function fileThing(path) {
  let file = files.get(path);
  if (!file) {
    const slot = freeSlot(files, FILE_PLACES);
    const column = slot % 5;
    const z = fromMiddle(Math.floor(slot / 5)) * 2;
    const name = path.slice(path.lastIndexOf('/') + 1) || path;
    file = createThing(files, path, name.slice(0, 30), 'file', slot, -(17.5 + column * 3), z, tile, FLOW.read);
  }
  file.seen = performance.now();
  file.heat = 1;
  return file;
}

export function hostThing(address) {
  let host = hosts.get(address);
  if (!host) {
    const slot = freeSlot(hosts, HOST_PLACES);
    const column = slot % 6;
    const z = fromMiddle(Math.floor(slot / 6)) * 3;
    host = createThing(hosts, address, address, 'host', slot, 18 + column * 3.8, z, gem, FLOW.in);
  }
  host.seen = performance.now();
  return host;
}

export function clearThings() {
  for (const map of [files, hosts]) for (const thing of [...map.values()]) removeThing(map, thing);
  particles.length = 0;
  log.length = 0;
  drawLog();
}

// What the best known ports are used for.
const SERVICES = {
  22: 'ssh', 25: 'mail', 53: 'name lookup', 80: 'web', 123: 'time', 143: 'mail', 443: 'secure web', 465: 'mail',
  587: 'mail', 631: 'printing', 853: 'private name lookup', 993: 'mail', 1883: 'MQTT', 3306: 'MySQL',
  5222: 'chat', 5228: 'push messages', 5353: 'local names', 5432: 'PostgreSQL', 8080: 'web',
};

export const describeThing = thing => thing.kind === 'file'
  ? [thing.name, `${bytes(thing.bytes)} moved while watched`, `used by ${[...thing.users].join(', ') || '–'}`]
  : [thing.name, thing.port ? `port ${thing.port}${SERVICES[thing.port] ? ' · ' + SERVICES[thing.port] : ''}` : 'another computer',
    `${bytes(thing.bytes)} while watched`, `talks to ${[...thing.users].join(', ') || '–'}`];

// ----------------------------------------------------------------- the light

const PARTICLES = 5000;
const TAIL = 6;
const particles = [];
const positions = new Float32Array(PARTICLES * TAIL * 3);
const colors = new Float32Array(PARTICLES * TAIL * 3);
const sizes = new Float32Array(PARTICLES * TAIL);
const cloud = new THREE.BufferGeometry();
cloud.setAttribute('position', new THREE.BufferAttribute(positions, 3));
cloud.setAttribute('color', new THREE.BufferAttribute(colors, 3));
cloud.setAttribute('size', new THREE.BufferAttribute(sizes, 1));
const sparks = new THREE.Points(cloud, new THREE.ShaderMaterial({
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
      gl_PointSize = size * clamp(520.0 / -seen.z, 2.5, 34.0);
      gl_Position = projectionMatrix * seen;
    }`,
  fragmentShader: `
    varying vec3 tint;
    void main() {
      float away = length(gl_PointCoord - 0.5) * 2.0;
      if (away > 1.0) discard;
      gl_FragColor = vec4(tint * 1.4, (1.0 - away * away));
    }`,
}));
sparks.frustumCulled = false;
scene.add(sparks);

function add(particle) {
  if (particles.length >= PARTICLES) return null;
  particles.push(particle);
  return particle;
}

// A dot flying in an arc. `delay` in seconds lets several follow each other.
export function send(from, to, color, size = 1, delay = 0, seconds = 1.3) {
  return add({ from, to, color: new THREE.Color(color), size, seconds, t: -delay / seconds, lift: from.distanceTo(to) * 0.22 + 1 });
}

// A dot running through the streets.
export function drive(path, color, size, delay, seconds = 1.6) {
  const lengths = [0];
  for (let i = 1; i < path.length; i++) lengths.push(lengths[i - 1] + path[i].distanceTo(path[i - 1]));
  return add({ path, lengths, color: new THREE.Color(color), size, seconds, t: -delay / seconds });
}

function along(particle, t, point) {
  if (particle.path) {
    const { path, lengths } = particle;
    const far = t * lengths[lengths.length - 1];
    let i = 1;
    while (i < path.length - 1 && lengths[i] < far) i++;
    const piece = lengths[i] - lengths[i - 1] || 1;
    return point.lerpVectors(path[i - 1], path[i], THREE.MathUtils.clamp((far - lengths[i - 1]) / piece, 0, 1));
  }
  point.lerpVectors(particle.from, particle.to, t);
  point.y += Math.sin(Math.PI * t) * particle.lift;
  return point;
}

const point = new THREE.Vector3();

function moveLight(seconds) {
  let n = 0;
  for (let i = particles.length - 1; i >= 0; i--) {
    const particle = particles[i];
    particle.t += seconds / particle.seconds;
    if (particle.label) along(particle, THREE.MathUtils.clamp(particle.t, 0, 1), particle.label.at);
    if (particle.t >= 1.15) {
      if (particle.label) drop(particle.label);
      particles.splice(i, 1);
      continue;
    }
    for (let tail = 0; tail < TAIL; tail++) {
      const t = particle.t - tail * 0.026;
      if (t < 0 || t > 1) continue;
      along(particle, t, point);
      positions.set([point.x, point.y, point.z], n * 3);
      const fade = 1 - tail / TAIL;
      colors.set([particle.color.r * fade, particle.color.g * fade, particle.color.b * fade], n * 3);
      sizes[n] = particle.size * (0.4 + 0.6 * fade);
      n++;
    }
  }
  cloud.setDrawRange(0, n);
  for (const name of ['position', 'color', 'size']) cloud.attributes[name].needsUpdate = true;
}

// Rings that spread on the ground where something starts or ends.
const pulses = [];
const circle = new THREE.RingGeometry(0.9, 1.15, 48).rotateX(-Math.PI / 2);
function pulse(at, color) {
  if (pulses.length > 60) return;
  const mesh = new THREE.Mesh(circle, new THREE.MeshBasicMaterial({ color, side: THREE.DoubleSide, transparent: true }));
  mesh.position.set(at.x, 0.1, at.z);
  scene.add(mesh);
  pulses.push({ mesh, age: 0 });
}

// -------------------------------------------------------------------- the log

const log = [];

function note(kind, text, who) {
  const last = log.slice(-7).find(e => e.text === text);
  if (last) last.times++;
  else log.push({ kind, text, who, times: 1 });
  if (log.length > 300) log.shift();
}

export function drawLog() {
  const focus = app.followed?.name;
  $('log-title').textContent = focus ? `events of ${focus}` : 'events';
  const shown = log.filter(e => !focus || e.who.includes(focus)).slice(-30).reverse();
  $('log').replaceChildren(...shown.map(entry => {
    const item = element('li');
    const dot = element('i');
    dot.className = { diskread: 'disk', diskwrite: 'disk', exec: 'start', exit: 'start' }[entry.kind] ?? entry.kind;
    item.title = entry.text;
    item.append(dot, document.createTextNode(entry.times > 1 ? `${entry.text}  ×${entry.times}` : entry.text));
    return item;
  }));
}

// ------------------------------------------------------------- what happens

const dots = b => Math.min(Math.max(Math.floor(Math.log10(b + 1)) - 1, 1), 5);

export function happen(event) {
  const program = programOf(event.p);
  program.heat = Math.min(program.heat + 0.5, 1.5);
  const focus = app.followed;
  const other = event.q ? programs.get(event.q) : null;
  // While following, only what concerns that program is shown.
  const concerns = !focus || program === focus || other === focus;
  const burst = (from, to, size = 1, delay = 0) => {
    for (let i = 0; i < dots(event.b) && concerns; i++) send(from, to, FLOW[event.k], size, delay + i * 0.11);
  };
  const who = [event.p, event.q];
  switch (event.k) {
    case 'read':
    case 'write': {
      if (!app.show.files) break;
      const file = fileThing(event.t);
      file.mesh.material.color.setHex(FLOW[event.k]);
      file.mesh.material.emissive.setHex(FLOW[event.k]);
      file.bytes += event.b;
      file.users.add(event.p);
      const at = file.mesh.position.clone();
      if (event.k === 'read') burst(at, top(program));
      else burst(top(program), at);
      note(event.k, `${event.p} ${event.k}s ${file.label.element.textContent}${event.b ? '  ' + bytes(event.b) : ''}`, who);
      break;
    }
    case 'in':
    case 'out': {
      if (!app.show.network && !app.show.hosts) break;
      const host = hostThing(event.t);
      Object.assign(host, { heat: 1, port: event.port, bytes: host.bytes + event.b });
      host.users.add(event.p);
      const gate = gateway();
      const at = host.mesh.position.clone();
      // Through the network card, if it is known.
      const way = gate ? [at, gate, top(program)] : [at, top(program)];
      if (event.k === 'out') way.reverse();
      // Without the computers shown, the dots only go as far as the network card.
      if (app.show.network) {
        for (let leg = 1; leg < way.length; leg++) {
          if (app.show.hosts || (way[leg] !== at && way[leg - 1] !== at)) burst(way[leg - 1], way[leg], 1.15, (leg - 1) * 0.9);
        }
      }
      const verb = event.k === 'in' ? 'receives from' : 'sends to';
      note(event.k, `${event.p} ${verb} ${event.t}:${event.port}  ${bytes(event.b)}`, who);
      break;
    }
    case 'talk': {
      const to = programOf(event.q);
      for (let i = 0; i < dots(event.b) && concerns && app.show.talk; i++) {
        drive(street(program, to, 0.25), FLOW.talk, 0.9, i * 0.11);
      }
      note('talk', `${event.p} → ${event.q}  ${bytes(event.b)}`, who);
      break;
    }
    case 'diskread':
    case 'diskwrite': {
      const at = driveTop();
      if (!at || !app.show.drive) break;
      if (event.k === 'diskread') burst(at, top(program));
      else burst(top(program), at);
      break;
    }
    case 'signal': {
      if (!app.show.signals) break;
      const target = programOf(event.q);
      if (concerns) {
        const particle = send(top(program), top(target), FLOW.signal, 2.4, 0, 2.2);
        if (particle) particle.label = label(event.s, 'signal', 950);
        pulse(target, FLOW.signal);
      }
      target.heat = 1.5;
      note('signal', `${event.p} sends ${event.s} to ${event.q}`, who);
      break;
    }
    case 'fork':
      if (concerns && app.show.lifecycle) pulse(program, 0xffffff);
      break;
    case 'exec':
      if (event.q && event.q !== event.p) {
        if (concerns && app.show.lifecycle) send(top(programOf(event.q)), top(program), FLOW.exec, 1.4);
        note('exec', `${event.q} starts ${event.p}`, who);
      }
      if (concerns && app.show.lifecycle) pulse(program, FLOW.exec);
      break;
    case 'exit':
      if (concerns && app.show.lifecycle) pulse(program, 0x7a8499);
      note('exit', `${event.p} ends`, who);
      break;
  }
}

// What the processors and the graphics processor do for the programs.
export function work() {
  const focus = app.followed;
  const gpu = app.show.gpuwork ? graphicsTop() : null;
  for (const program of programs.values()) {
    if (focus && program !== focus) continue;
    const core = app.show.cpuwork && program.cpu >= 2 ? coreTop(program.core) : null;
    if (core) {
      for (let i = 0; i < Math.min(Math.ceil(program.cpu / 30), 5); i++) send(core, top(program), FLOW.cpu, 0.7, i * 0.1, 1);
    }
    if (program.gpu > 0.2 && gpu) {
      for (let i = 0; i < Math.min(Math.ceil(program.gpu / 15), 5); i++) send(top(program), gpu, FLOW.gpu, 0.9, i * 0.12, 1.2);
    }
  }
}

// ---------------------------------------------- connections that are open

function arcs(color, opacity) {
  const lines = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial(
    { color, transparent: true, opacity, depthWrite: false, blending: THREE.AdditiveBlending }));
  lines.frustumCulled = false;
  scene.add(lines);
  return lines;
}

const openArcs = arcs(0x3fbf77, 0.12);
const chosenArcs = arcs(0xffffff, 0.7);
let peers = [];

export function setPeers(found) {
  peers = found;
  if (app.show.hosts) for (const [, address, port] of peers) hostThing(address).port = port;
}

function setArcs(lines, pairs) {
  const points = [];
  for (const [from, to] of pairs) {
    const curve = { from, to, lift: from.distanceTo(to) * 0.22 + 1 };
    for (let i = 0; i < 20; i++) {
      points.push(along(curve, i / 20, new THREE.Vector3()), along(curve, (i + 1) / 20, new THREE.Vector3()));
    }
  }
  lines.geometry.dispose();
  lines.geometry = new THREE.BufferGeometry().setFromPoints(points);
}

export function drawConnections() {
  const open = [];
  const chosen = [];
  const selected = app.followed ?? (app.selected?.kind === 'process' ? app.selected.program : app.selected);
  for (const [name, address] of peers) {
    const program = programs.get(name);
    const host = hosts.get(address);
    if (!program || !host || !app.show.hosts) continue;
    const pair = [top(program), host.mesh.position.clone()];
    host.users.add(name);
    if (program === selected || host === selected) chosen.push(pair);
    else if (!app.followed && app.show.connections) open.push(pair);
  }
  // A file shows who has used it.
  if (selected?.kind === 'file' || selected?.kind === 'host') {
    for (const name of selected.users) {
      const program = programs.get(name);
      if (program) chosen.push([top(program), selected.mesh.position.clone()]);
    }
  }
  setArcs(openArcs, open);
  setArcs(chosenArcs, chosen);
}

export function animateTraffic(now, seconds, camera) {
  filesTitle.wanted = app.show.files && files.size > 0;
  hostsTitle.wanted = app.show.hosts && hosts.size > 0;
  for (const [map, lifetime, layer] of [[files, 25000, 'files'], [hosts, 40000, 'hosts']]) {
    for (const thing of map.values()) {
      if (app.paused) thing.seen = now;
      const idle = now - thing.seen;
      if (idle > lifetime && thing !== app.selected) {
        removeThing(map, thing);
        continue;
      }
      if (!app.paused) thing.heat *= Math.exp(-seconds * 0.9);
      const marked = thing === app.selected || thing === app.hovered;
      const shown = app.show[layer];
      thing.mesh.visible = shown;
      if (thing.stem) thing.stem.visible = shown;
      thing.mesh.material.emissiveIntensity = 0.12 + thing.heat * 0.9 + (marked ? 0.7 : 0);
      thing.mesh.material.opacity = Math.max(1 - idle / lifetime, 0.3);
      if (map === hosts) thing.mesh.rotation.y += seconds * 0.7;
      thing.label.at.set(thing.mesh.position.x, thing.mesh.position.y + 0.9, thing.mesh.position.z);
      if (map === hosts) {
        const service = app.show.services && SERVICES[thing.port];
        const text = service ? `${thing.name} · ${service}` : thing.name;
        if (thing.label.element.textContent !== text) thing.label.element.textContent = text;
      }
      thing.label.priority = (marked ? 1000 : 0) + thing.heat * 9;
      // While a program is looked at, only what concerns it is named.
      const chosen = app.followed ?? (app.selected?.kind === 'program' ? app.selected : null);
      thing.label.wanted = shown && (marked || ((!chosen || thing.users.has(chosen.name)) &&
        (thing.heat > 0.15 || camera.position.distanceTo(thing.mesh.position) < 50)));
      thing.label.element.classList.toggle('marked', marked);
    }
  }
  for (let i = pulses.length - 1; i >= 0; i--) {
    const one = pulses[i];
    if (!app.paused) one.age += seconds;
    one.mesh.scale.setScalar(1 + one.age * 3);
    one.mesh.material.opacity = Math.max(0.8 - one.age, 0);
    if (one.age > 0.8) {
      scene.remove(one.mesh);
      one.mesh.material.dispose();
      pulses.splice(i, 1);
    }
  }
  if (!app.paused) moveLight(seconds);
}
