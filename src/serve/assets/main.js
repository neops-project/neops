// The machine as a city. This connects the readings to what is drawn and runs
// the clock of the picture.

import * as THREE from './three.module.min.js';
import { app, key, $, renderer, camera, steer, keepOn, view, visit, render, placeLabels, moveLabels, HOME } from './stage.js';
import { programs, towers, setCity, animateCity, top, drawRoads, drawStrips } from './city.js';
import { setUpDetails, setMode } from './details.js';
import { pickables as deeper, setDeep, animateDeep } from './deep.js';
import { pickables as machine, setMachine, animateMachine } from './machine.js';
import { files, hosts, happen, work, send, setPeers, drawConnections, drawLog, animateTraffic, clearThings } from './traffic.js';
import { connectTimeline, tell, playOn, draw as drawTimeline } from './timeline.js';
import './learn.js';
import { tick as tourTick } from './tour.js';
import './layout.js';
import { select, updatePanels, remember, forget, tip, showCard, showMode, positionOf, allCorners } from './hud.js';

// ------------------------------------------------------------------- readings

let framed = false;

// `jump` is set for a reading that does not follow on the one shown before.
function setState(state, jump = false) {
  setCity(state, jump);
  // Nothing new flies while the city is covered.
  const still = jump || app.inspecting;
  setMachine(state, still ? null : send);
  setDeep(state, !still);
  setPeers(state.peers);
  remember(state);
  updatePanels(state);
  if (!still) work();
  drawConnections();
  drawLog();
  // Once the city is built, stand where all of it can be seen.
  if (!framed) {
    framed = true;
    view(HOME, allCorners());
  }
}

const events = batch => {
  batch.events.forEach(happen);
};

// Coming from another time: nothing of what moves is kept.
function restart() {
  clearThings();
  forget();
}

// In root mode, says if a source does not work after all.
function status(id, name, problem) {
  const chip = $(id);
  chip.textContent = `${name}: off`;
  chip.title = problem ?? '';
  chip.hidden = !(app.mode === 'root' && problem);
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
    app.uid = hello.uid;
    app.users = new Map(hello.users);
    $('anonymous').hidden = !hello.anonymous;
    setMode(hello.root ? 'root' : 'user');
    showMode();
    status('files-status', 'file access', hello.files);
    status('signals-status', 'signals', hello.signals);
  });
  source.addEventListener('state', message => {
    const state = JSON.parse(message.data);
    tell(state.t);
    if (!app.replaying) setState(state);
  });
  source.addEventListener('events', message => {
    // A hidden page does not draw, so nothing may pile up.
    if (!app.replaying && !document.hidden && !app.inspecting) events(JSON.parse(message.data));
  });
  connectTimeline({ apply: { state: setState, events }, restart });
}

// ------------------------------------------------------------------ pointing

// Whether a mesh and all that holds it are shown.
function seen(mesh) {
  for (let one = mesh; one; one = one.parent) if (!one.visible) return false;
  return true;
}

const ray = new THREE.Raycaster();
const pointer = new THREE.Vector2();
let pressed = null;

function under(event) {
  pointer.set(event.clientX / innerWidth * 2 - 1, -(event.clientY / innerHeight) * 2 + 1);
  ray.setFromCamera(pointer, camera);
  const meshes = [towers, ...[...programs.values()].map(p => p.plate), ...[...files.values()].map(f => f.mesh),
    ...[...hosts.values()].map(h => h.mesh), ...machine, ...deeper].filter(seen);
  const hit = ray.intersectObjects(meshes, false)[0];
  if (!hit) return null;
  return hit.object.userData.pick ? hit.object.userData.pick(hit.instanceId) ?? null : hit.object.userData.thing;
}

renderer.domElement.addEventListener('pointerdown', event => {
  pressed = [event.clientX, event.clientY];
  tip(null);
});
renderer.domElement.addEventListener('pointerup', event => {
  if (event.button === 0 && pressed && Math.hypot(event.clientX - pressed[0], event.clientY - pressed[1]) < 5) {
    select(under(event));
  }
  pressed = null;
});
let moved = null;
renderer.domElement.addEventListener('pointermove', event => { moved = event; });
renderer.domElement.addEventListener('pointerleave', () => {
  moved = null;
  app.hovered = null;
  tip(null);
});
renderer.domElement.addEventListener('dblclick', event => {
  const thing = under(event);
  if (thing) visit(positionOf(thing));
});

// ----------------------------------------------------------------- pictures

let before = performance.now();
let decluttered = 0;
let pointed = 0;
let slow = 0;

function animate(now) {
  // The city is not drawn while the inspector covers it.
  if (app.inspecting) {
    before = now;
    requestAnimationFrame(animate);
    return;
  }
  // Motion is slowed down when frames are slow, but the past is replayed by
  // the clock.
  const elapsed = Math.max(now - before, 0) / 1000;
  const seconds = Math.min(elapsed, 0.1);
  before = now;
  steer(seconds);
  playOn(Math.min(elapsed, 1));
  if (app.followed) keepOn(top(app.followed), seconds);
  animateCity(now, seconds, camera);
  animateMachine(now, seconds, camera);
  animateDeep(now, seconds);
  animateTraffic(now, seconds, camera);
  tourTick(now);
  // What is under the pointer changes while the city moves.
  if (moved && !pressed && now - pointed > 80) {
    pointed = now;
    app.hovered = under(moved);
    renderer.domElement.style.cursor = app.hovered ? 'pointer' : 'default';
    tip(app.hovered, moved.clientX, moved.clientY);
  }
  render(now / 1000);
  // Where the labels stand follows the camera at every picture; which of them
  // are shown is decided twenty times a second.
  if (now - decluttered > 50) {
    decluttered = now;
    placeLabels();
  } else {
    moveLabels();
  }
  if (now - slow > 1000) {
    slow = now;
    drawTimeline();
    drawRoads();
    if (app.replaying) showCard();
  }
  requestAnimationFrame(animate);
}

addEventListener('resize', drawTimeline);
setUpDetails(whole => {
  drawStrips();
  drawRoads();
  drawConnections();
  drawTimeline();
  // A level changes how much there is to see, so stand back or come closer.
  // The buildings need a moment to learn their new size first.
  if (whole && framed) setTimeout(() => view(HOME, allCorners()), 150);
});
connect();
requestAnimationFrame(animate);
