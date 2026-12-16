// The flame graph: where the processor time of a process goes. Each bar is a
// function, as wide as the share of samples it was part of; the functions it
// called lie above it.

import { element } from './stage.js';

const ROW = 17;
const COLORS = {
  thread: '#3b4a6e', program: '#ffa033', library: '#e0c04a', kernel: '#e2607a', generated: '#c07bff', unknown: '#56678a',
};

// The functions from the bottom up to the one looked at closely.
let zoom = [];
let hovered = '';
let bars = [];
let latest = null;

export function forgetFlame() {
  zoom = [];
  hovered = '';
  latest = null;
}

const label = ([name, module]) => name || (module === 'generated code' ? module : `in ${module}`);

function build(box, again) {
  if (box.querySelector('canvas')) return;
  const head = element('div', undefined, 'flame-head');
  const all = element('button', 'all of it');
  all.onclick = () => { zoom = []; paint(box); };
  const over = element('button', 'start over');
  over.onclick = () => { zoom = []; again(); };
  head.append(element('span', '', 'about'), all, over);
  const graph = element('section', undefined, 'graph');
  const scroll = element('div', undefined, 'body');
  const canvas = element('canvas');
  scroll.append(canvas);
  graph.append(element('div', ' ', 'hovered'), scroll);
  const own = element('section', undefined, 'hottest');
  own.append(element('h2', 'functions busy themselves'), element('div', undefined, 'body'));
  box.replaceChildren(head, graph, own);

  const at = event => {
    const bounds = canvas.getBoundingClientRect();
    const [x, y] = [event.clientX - bounds.left, event.clientY - bounds.top];
    return bars.find(b => x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + ROW);
  };
  canvas.onpointermove = event => {
    hovered = at(event)?.path.join('\n') ?? '';
    paint(box);
  };
  canvas.onpointerleave = () => { hovered = ''; paint(box); };
  canvas.onclick = event => {
    const bar = at(event);
    if (bar) zoom = bar.path;
    paint(box);
  };
}

// Draws the tree from the bar that is zoomed into.
function paint(box) {
  const { tree, frames, samples } = latest;
  const canvas = box.querySelector('canvas');
  const scroll = canvas.parentElement;
  // Down the path to the zoomed function, as far as it still exists.
  let node = tree;
  const under = [];
  for (const step of zoom) {
    const next = node[2].find(child => label(frames[child[0]]) === step);
    if (!next) break;
    under.push([next, step]);
    node = next;
  }
  const path = under.map(u => u[1]);
  const depth = n => 1 + Math.max(0, ...n[2].map(depth));
  const rows = under.length + depth(node) - (node === tree ? 1 : 0);
  const ratio = Math.min(devicePixelRatio, 2);
  const width = scroll.clientWidth;
  const height = Math.max(rows * ROW, scroll.clientHeight);
  canvas.width = width * ratio;
  canvas.height = height * ratio;
  canvas.style.width = `${width}px`;
  canvas.style.height = `${height}px`;
  const g = canvas.getContext('2d');
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.font = '11px ui-monospace, monospace';
  g.textBaseline = 'middle';
  bars = [];
  let shown = null;
  const draw = (frame, total, x, w, row, trail) => {
    const y = height - (row + 1) * ROW;
    const info = frames[frame];
    const text = label(info);
    const chosen = hovered === trail.join('\n');
    g.fillStyle = chosen ? '#ffffff' : COLORS[info[2]];
    g.fillRect(x, y, Math.max(w - 1, 0.5), ROW - 1);
    if (w > 30) {
      g.fillStyle = info[2] === 'thread' && !chosen ? '#e8eefb' : '#0b0f1c';
      const room = Math.floor((w - 6) / 6.7);
      g.fillText(text.length > room ? `${text.slice(0, room - 1)}…` : text, x + 3, y + ROW / 2);
    }
    bars.push({ x, y, width: w, path: trail });
    if (chosen) shown = [info, total];
  };
  // The bars below the zoomed one fill the width.
  under.forEach(([n], row) => draw(n[0], n[1], 0, width, row, path.slice(0, row + 1)));
  const spread = (n, x, w, row, trail) => {
    let from = x;
    for (const child of n[2]) {
      const share = w * child[1] / n[1];
      const next = [...trail, label(frames[child[0]])];
      if (share >= 0.5) {
        draw(child[0], child[1], from, share, row, next);
        spread(child, from, share, row + 1, next);
      }
      from += share;
    }
  };
  if (node[1]) spread(node, 0, width, under.length, path);
  box.querySelector('.hovered').textContent = shown
    ? `${label(shown[0])} — ${shown[0][1]} — ${Math.round(shown[1] / samples * 100)}% of the time (${shown[1]} samples)`
    : 'Point at a bar to read it; click it to look closer.';
}

export function drawFlame(box, flame, refused, mode, again) {
  if (refused) {
    box.replaceChildren(element('p', refused, 'warning'));
    return;
  }
  if (!flame) {
    box.replaceChildren(element('p', 'starting to sample…', 'muted'));
    return;
  }
  build(box, again);
  latest = flame;
  const { samples, lost, seconds, kernel, threads, watched, own, frames } = flame;
  const about = [`${samples} samples in ${Math.round(seconds)}s`,
    `about ${(samples / Math.max(seconds, 1) / 99).toFixed(2)} processors busy`,
    kernel ? 'program and kernel' : 'the program’s side only; root mode also sees into the kernel'];
  if (watched < threads) about.push(`${watched} of ${threads} threads watched`);
  if (lost) about.push(`${lost} samples lost`);
  box.querySelector('.about').textContent = about.join(' · ');

  if (!samples) {
    bars = [];
    const canvas = box.querySelector('canvas');
    canvas.width = 0;
    canvas.style.height = '0';
    box.querySelector('.hovered').textContent = 'It has not used the processor yet. Waiting takes no room here: see “what it does” for that.';
  } else paint(box);

  const rows = own.map(([frame, n]) => {
    const made = element('div', undefined, 'mapped');
    const [name, module, kind] = frames[frame];
    made.title = `${label(frames[frame])}\n${module}\n${n} samples`;
    const line = element('div');
    line.append(element('span', label(frames[frame]), 'what'), element('span', `${Math.round(n / samples * 100)}%`, 'muted'));
    const bar = element('div', undefined, 'bar');
    const inner = element('i');
    inner.style.width = `${n / own[0][1] * 100}%`;
    inner.style.background = COLORS[kind];
    bar.append(inner);
    made.append(line, element('div', name ? module : 'no function names in this file', 'muted small'), bar);
    return made;
  });
  rows.push(element('p', 'Programs without function names show only the file. For scripts, such as Python or JavaScript, you see the interpreter rather than the script’s own functions.', 'muted'));
  box.querySelector('.hottest .body').replaceChildren(...rows);
}
