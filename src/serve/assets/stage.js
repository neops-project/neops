// What everything else is drawn with: the camera, the ground, the labels, the
// looks, and a little shared state.

import * as THREE from './three.module.min.js';
import { OrbitControls } from './OrbitControls.js';

export const $ = id => document.getElementById(id);
export const key = location.hash.slice(1);

export const app = {
  selected: null,
  hovered: null,
  followed: null,
  // Set while looking at the past.
  replaying: false,
  paused: false,
  // Set while one process is looked at up close, which covers the city.
  inspecting: false,
  // Which process, and which of its pages.
  inspected: null,
  page: null,
  // Set while the tutorial takes the right side.
  learning: false,
  // Set during the tour, which also takes the right side.
  touring: false,
  look: 'normal',
  // What is shown; details.js fills this.
  show: {},
  // `root` or `user`, as neops was started; and who uses it.
  mode: null,
  uid: null,
  users: new Map(),
};

export const userName = uid => app.users.get(uid) ?? `user ${uid}`;

export const FLOW = {
  read: 0x35d7ff, write: 0xffa033, in: 0x4dff8c, out: 0xc07bff, talk: 0x5b86ff,
  cpu: 0xfff0a0, gpu: 0xff5fd2, signal: 0xff2d4f, diskread: 0xd8b26a, diskwrite: 0xd8b26a,
  exec: 0xffffff,
};

const SHORT = new Intl.NumberFormat('en', { maximumFractionDigits: 1 });

export function bytes(n) {
  const units = ['B', 'K', 'M', 'G', 'T'];
  let unit = 0;
  while (n >= 1024 && unit < units.length - 1) { n /= 1024; unit++; }
  return `${SHORT.format(n)} ${units[unit]}`;
}

export const count = n => n >= 1e6 ? `${SHORT.format(n / 1e6)}M` : n >= 1e4 ? `${SHORT.format(n / 1e3)}k` : `${Math.round(n)}`;

export function element(tag, text, className) {
  const made = document.createElement(tag);
  if (text !== undefined) made.textContent = text;
  if (className) made.className = className;
  return made;
}

// ---------------------------------------------------------------- the stage

export const renderer = new THREE.WebGLRenderer({ canvas: $('scene'), antialias: false });
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
export const scene = new THREE.Scene();
scene.background = new THREE.Color(0x04060c);
scene.fog = new THREE.FogExp2(0x04060c, 0.0032);

export const camera = new THREE.PerspectiveCamera(45, 1, 0.5, 1500);
export const controls = new OrbitControls(camera, renderer.domElement);
controls.enableDamping = true;
controls.maxPolarAngle = 1.48;
controls.minDistance = 5;
controls.maxDistance = 420;
controls.screenSpacePanning = false;

scene.add(new THREE.HemisphereLight(0x9fb8ff, 0x0a0f1c, 1.5));
const sun = new THREE.DirectionalLight(0xffffff, 1.3);
sun.position.set(30, 60, 20);
scene.add(sun);

// The ground: a fine grid, coarse lines and rings around the middle.
const ground = new THREE.Mesh(new THREE.PlaneGeometry(900, 900), new THREE.ShaderMaterial({
  uniforms: { time: { value: 0 } },
  vertexShader: `
    varying vec2 place;
    void main() {
      place = vec2(position.x, -position.y);
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }`,
  fragmentShader: `
    uniform float time;
    varying vec2 place;
    float lines(vec2 at, float step) {
      vec2 width = fwidth(at / step);
      vec2 away = abs(fract(at / step - 0.5) - 0.5) / max(width, vec2(1e-5));
      return (1.0 - min(min(away.x, away.y), 1.0)) * (1.0 - min(max(width.x, width.y) * 2.0, 1.0));
    }
    void main() {
      float away = length(place);
      vec3 color = vec3(0.0009, 0.0015, 0.0042);
      color += vec3(0.010, 0.017, 0.045) * lines(place, 3.0);
      color += vec3(0.022, 0.040, 0.100) * lines(place, 18.0);
      float ring = abs(fract(away / 24.0) - 0.5) / max(fwidth(away / 24.0), 1e-5);
      color += vec3(0.008, 0.030, 0.060) * (1.0 - min(ring, 1.0));
      // A slow wave running outwards.
      float wave = fract(away / 90.0 - time * 0.06);
      color += vec3(0.004, 0.018, 0.040) * pow(wave, 14.0);
      color += vec3(0.006, 0.012, 0.035) * exp(-away * away / 500.0);
      gl_FragColor = vec4(color * exp(-away / 190.0), 1.0);
    }`,
}));
ground.rotation.x = -Math.PI / 2;
ground.position.y = -0.08;
scene.add(ground);

// Specks far away give the eye something to measure the turning by.
const sky = new Float32Array(1400 * 3);
for (let i = 0; i < 1400; i++) {
  const angle = i * 2.39996;
  const height = 0.04 + ((i * 7919) % 1000) / 1000 * 0.9;
  const flat = Math.sqrt(1 - height * height);
  sky.set([Math.cos(angle) * flat * 600, height * 600, Math.sin(angle) * flat * 600], i * 3);
}
const stars = new THREE.Points(
  new THREE.BufferGeometry().setAttribute('position', new THREE.BufferAttribute(sky, 3)),
  new THREE.PointsMaterial({ color: 0x4a5c88, size: 1.3, sizeAttenuation: false, fog: false }));
scene.add(stars);

// ---------------------------------------------------------------- the looks

// The scene is drawn into a picture first, to which glow and a look are added.
const target = new THREE.WebGLRenderTarget(1, 1, { samples: 4, type: THREE.HalfFloatType });
const small = [0, 1].map(() => new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType }));
const flat = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
const sheet = new THREE.Mesh(new THREE.PlaneGeometry(2, 2));
const post = new THREE.Scene();
post.add(sheet);

const WHOLE = `varying vec2 at; void main() { at = uv; gl_Position = vec4(position.xy, 0.0, 1.0); }`;
const pass = (fragmentShader, uniforms) =>
  new THREE.ShaderMaterial({ vertexShader: WHOLE, fragmentShader, uniforms, depthTest: false, depthWrite: false });

const bright = pass(`
  uniform sampler2D picture; varying vec2 at;
  void main() {
    vec3 c = texture2D(picture, at).rgb;
    float light = max(c.r, max(c.g, c.b));
    gl_FragColor = vec4(c * smoothstep(0.22, 0.85, light), 1.0);
  }`, { picture: { value: null } });

const blur = pass(`
  uniform sampler2D picture; uniform vec2 step; varying vec2 at;
  void main() {
    vec3 sum = texture2D(picture, at).rgb * 0.227;
    sum += (texture2D(picture, at + step * 1.385).rgb + texture2D(picture, at - step * 1.385).rgb) * 0.316;
    sum += (texture2D(picture, at + step * 3.231).rgb + texture2D(picture, at - step * 3.231).rgb) * 0.070;
    gl_FragColor = vec4(sum, 1.0);
  }`, { picture: { value: null }, step: { value: new THREE.Vector2() } });

const LOOKS = ['normal', 'thermal', 'night', 'screen'];

const finish = pass(`
  uniform sampler2D picture; uniform sampler2D glow; uniform int look; uniform float time;
  uniform vec2 pixels; varying vec2 at;

  float noise(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
  vec3 seen(vec2 p) { return texture2D(picture, p).rgb + texture2D(glow, p).rgb * 0.9; }
  // From black over violet, red and yellow to white.
  vec3 iron(float t) {
    vec3 c = mix(vec3(0.0, 0.0, 0.06), vec3(0.35, 0.0, 0.55), smoothstep(0.0, 0.25, t));
    c = mix(c, vec3(0.88, 0.16, 0.22), smoothstep(0.25, 0.5, t));
    c = mix(c, vec3(1.0, 0.65, 0.0), smoothstep(0.5, 0.75, t));
    return mix(c, vec3(1.0, 1.0, 0.85), smoothstep(0.75, 1.0, t));
  }

  void main() {
    vec2 p = at;
    float edge = 1.0 - 0.35 * pow(length(at - 0.5) * 1.35, 3.0);
    if (look == 3) {
      // A slightly curved tube.
      vec2 c = p - 0.5;
      p = 0.5 + c * (1.0 + 0.045 * dot(c, c));
    }
    vec3 color = seen(p);
    float light = dot(color, vec3(0.299, 0.587, 0.114));
    if (look == 1) {
      gl_FragColor = vec4(iron(clamp(pow(light * 1.3, 0.75), 0.0, 1.0)), 1.0);
      return;
    }
    if (look == 2) {
      float g = clamp(pow(light * 2.4, 0.62), 0.0, 1.0) + (noise(at * pixels + time) - 0.5) * 0.12;
      gl_FragColor = vec4(vec3(0.08, 1.0, 0.32) * g * (edge - 0.1), 1.0);
      return;
    }
    if (look == 3) {
      vec2 shift = vec2(1.6 / pixels.x, 0.0);
      color = vec3(seen(p + shift).r, color.g, seen(p - shift).b);
      color *= (0.82 + 0.28 * step(0.5, fract(p.y * pixels.y / 3.0))) * edge;
      if (p.x < 0.0 || p.x > 1.0 || p.y < 0.0 || p.y > 1.0) color = vec3(0.0);
    } else {
      color *= edge;
    }
    gl_FragColor = vec4(color, 1.0);
    #include <colorspace_fragment>
  }`, {
  picture: { value: null }, glow: { value: null }, look: { value: 0 },
  time: { value: 0 }, pixels: { value: new THREE.Vector2() },
});

function draw(material, into) {
  sheet.material = material;
  renderer.setRenderTarget(into);
  renderer.render(post, flat);
}

export function render(time) {
  ground.material.uniforms.time.value = time;
  renderer.setRenderTarget(target);
  renderer.render(scene, camera);
  bright.uniforms.picture.value = target.texture;
  draw(bright, small[0]);
  for (let round = 0; round < 2; round++) {
    for (const [from, to, x, y] of [[0, 1, 1, 0], [1, 0, 0, 1]]) {
      blur.uniforms.picture.value = small[from].texture;
      blur.uniforms.step.value.set(x / small[from].width, y / small[from].height);
      draw(blur, small[to]);
    }
  }
  finish.uniforms.picture.value = target.texture;
  finish.uniforms.glow.value = small[0].texture;
  finish.uniforms.look.value = LOOKS.indexOf(app.look);
  finish.uniforms.time.value = time % 100;
  draw(finish, null);
}

const guide = () => app.learning ? $('learn').offsetWidth : app.touring && !$('tour').hidden ? $('tour').offsetWidth : 0;

// The tutorial and an open card take the right side, so the middle of the
// picture moves left.
// The picture is moved aside to make room for a card or the guide. It slides
// there, so that opening a card does not make the city jump.
let offset = 0;
let wanted = 0;
const settle = () => camera.setViewOffset(innerWidth, innerHeight, offset, 0, innerWidth, innerHeight);

export function shift() {
  const card = $('card').hidden ? 0 : Math.min($('card').offsetWidth + 16, innerWidth / 2);
  wanted = (card + guide()) / 2;
}

function resize() {
  renderer.setSize(innerWidth, innerHeight, false);
  const size = renderer.getDrawingBufferSize(new THREE.Vector2());
  target.setSize(size.x, size.y);
  for (const one of small) one.setSize(Math.max(size.x >> 2, 1), Math.max(size.y >> 2, 1));
  finish.uniforms.pixels.value.copy(size).divideScalar(renderer.getPixelRatio());
  camera.aspect = innerWidth / innerHeight;
  shift();
  offset = wanted;
  settle();
}
addEventListener('resize', resize);
resize();

// ----------------------------------------------------------------- the views

// The directions the two standard views look from.
export const HOME = new THREE.Vector3(0, 0.66, 0.75).normalize();
export const ABOVE = new THREE.Vector3(0, 1, 0.03).normalize();
camera.position.copy(HOME).multiplyScalar(150);

// Where to stand, looking from `direction`, so that all `corners` are seen
// between the panels.
function fit(direction, corners) {
  // Hidden panels have no size.
  const left = $('left').querySelector(':scope > section:not([hidden])') ? $('left').offsetWidth + ($('left').offsetWidth ? 10 : 0) : 0;
  const bottom = document.querySelector('footer').offsetHeight + $('timeline').offsetHeight + 8;
  // The picture is moved by half the guide, which leaves this much less room
  // on either side.
  const beside = guide() / innerWidth;
  const [west, east] = [-1 + 2 * (left + 10) / innerWidth + beside, 1 - 20 / innerWidth - beside];
  const [south, north] = [-1 + 2 * bottom / innerHeight, 1 - 2 * 74 / innerHeight];
  const trial = camera.clone();
  trial.clearViewOffset();
  const aim = new THREE.Vector3();
  const seen = new THREE.Vector3();
  let distance = 150;
  for (let round = 0; round < 12; round++) {
    let [near, far] = [20, 900];
    let box;
    for (let step = 0; step < 22; step++) {
      distance = (near + far) / 2;
      trial.position.copy(direction).multiplyScalar(distance).add(aim);
      trial.lookAt(aim);
      trial.updateMatrixWorld();
      box = [1e9, -1e9, 1e9, -1e9];
      for (const [x, z] of corners) {
        seen.set(x, 1, z).project(trial);
        box = [Math.min(box[0], seen.x), Math.max(box[1], seen.x), Math.min(box[2], seen.y), Math.max(box[3], seen.y)];
      }
      if (box[1] - box[0] < east - west && box[3] - box[2] < north - south) far = distance;
      else near = distance;
    }
    // Move towards the middle of what is there.
    const half = Math.tan(camera.fov * Math.PI / 360) * distance;
    aim.x += ((box[0] + box[1]) / 2 - (west + east) / 2) * half * camera.aspect;
    aim.z -= ((box[2] + box[3]) / 2 - (south + north) / 2) * half / Math.max(direction.y, 0.3);
  }
  return { position: direction.clone().multiplyScalar(distance).add(aim), target: aim };
}

let flight = null;

// `seconds` is how long the flight takes, and `lift` how high it rises on the
// way, which makes a long flight look like one.
export function flyTo(position, to, { seconds = 0.625, lift = 0 } = {}) {
  flight = { from: camera.position.clone(), at: controls.target.clone(), position, to, t: 0, seconds, lift };
}

export const flying = () => flight !== null;

export function view(direction, corners, how) {
  const { position, target: to } = fit(direction, corners);
  flyTo(position, to, how);
}

// Close to a thing, from where one is looking now.
export function visit(point, distance = 22) {
  const away = camera.position.clone().sub(controls.target).setLength(distance);
  away.y = Math.max(away.y, distance * 0.55);
  flyTo(point.clone().add(away.setLength(distance)), point.clone());
}

renderer.domElement.addEventListener('pointerdown', () => { flight = null; });
renderer.domElement.addEventListener('wheel', () => { flight = null; }, { passive: true });

export function steer(seconds) {
  if (offset !== wanted) {
    offset += (wanted - offset) * (1 - Math.exp(-seconds * 8));
    if (Math.abs(wanted - offset) < 0.5) offset = wanted;
    settle();
  }
  if (flight) {
    flight.t = Math.min(flight.t + seconds / flight.seconds, 1);
    const s = flight.t * flight.t * (3 - 2 * flight.t);
    camera.position.lerpVectors(flight.from, flight.position, s);
    camera.position.y += flight.lift * Math.sin(Math.PI * s);
    controls.target.lerpVectors(flight.at, flight.to, s);
    if (flight.t === 1) flight = null;
  }
  controls.update();
}

// Keeps the camera on a moving point without changing how one looks at it.
export function keepOn(point, seconds) {
  if (flight) return;
  const step = point.clone().sub(controls.target).multiplyScalar(1 - Math.exp(-seconds * 4));
  controls.target.add(step);
  camera.position.add(step);
}

// ---------------------------------------------------------------- the labels

// Text on top of the picture, at a constant size. Where two would overlap, the
// more important one wins.
const labels = new Set();

export function label(text, kind, priority) {
  const made = element('div', text, `label ${kind}`);
  made.style.display = 'none';
  $('labels').append(made);
  const one = { element: made, kind, priority, at: new THREE.Vector3(), wanted: true, shown: false };
  labels.add(one);
  return one;
}

export function drop(one) {
  one.element.remove();
  labels.delete(one);
}

const projected = new THREE.Vector3();

const WIDTH = 6.4;

// Follows the camera: where each label that is shown stands. This is cheap and
// is done with every picture, so that the labels move as smoothly as the city.
export function moveLabels() {
  for (const one of labels) {
    if (!one.shown) continue;
    projected.copy(one.at).project(camera);
    const behind = projected.z >= 1;
    const width = one.element.textContent.length * WIDTH + 8;
    const x = behind ? -9999 : (projected.x + 1) / 2 * innerWidth - width / 2;
    const y = (1 - projected.y) / 2 * innerHeight - 15;
    one.element.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  }
}

// Decides which labels are shown, the more important first, where they do not
// cover each other. One that is shown already keeps its place against one of
// nearly the same importance, so that they do not flicker as the city moves.
export function placeLabels() {
  const taken = [];
  const order = [...labels].filter(one => one.wanted && (app.show.names || one.kind === 'zone' || one.priority >= 900));
  const rank = one => one.priority + (one.shown ? 1.5 : 0);
  order.sort((a, b) => rank(b) - rank(a));
  const shown = new Set();
  for (const one of order) {
    projected.copy(one.at).project(camera);
    if (projected.z >= 1 || Math.abs(projected.x) > 1.05 || Math.abs(projected.y) > 1.05) continue;
    const x = (projected.x + 1) / 2 * innerWidth;
    const y = (1 - projected.y) / 2 * innerHeight;
    const width = one.element.textContent.length * WIDTH + 8;
    const box = [x - width / 2, y - 15, x + width / 2, y];
    if (taken.some(t => box[0] < t[2] && box[2] > t[0] && box[1] < t[3] && box[3] > t[1])) continue;
    taken.push(box);
    shown.add(one);
    one.element.style.transform = `translate(${Math.round(box[0])}px, ${Math.round(box[1])}px)`;
  }
  for (const one of labels) {
    const show = shown.has(one);
    if (show !== one.shown) {
      one.shown = show;
      one.element.style.display = show ? '' : 'none';
    }
  }
}
