// The pages of the inspector about memory, relations and permissions.

import { key, bytes, element } from './stage.js';

const kib = n => bytes(n * 1024);
const count = n => n.toLocaleString('en-US');

// What has been opened or chosen on these pages.
let floor = null;
let revealed = new Map();

export function forgetViews() {
  floor = null;
  revealed = new Map();
}

function panel(title, ...children) {
  const box = element('section');
  const body = element('div', undefined, 'body');
  body.append(...children);
  box.append(element('h2', title), body);
  return box;
}

// Keeps the panels, and with them how far they are scrolled.
function panels(box, list) {
  const old = [...box.children].filter(c => c.tagName === 'SECTION');
  if (old.length !== list.length) {
    box.replaceChildren(...list.map(([title, ...children]) => panel(title, ...children)));
    return;
  }
  list.forEach(([title, ...children], n) => {
    old[n].querySelector(':scope > h2').textContent = title;
    old[n].querySelector(':scope > .body').replaceChildren(...children);
  });
}

function fill(share, color) {
  const bar = element('div', undefined, 'bar');
  const inner = element('i');
  inner.style.width = `${Math.min(share, 1) * 100}%`;
  inner.style.background = color;
  bar.append(inner);
  return bar;
}

// ------------------------------------------------------------------ memory

const COLORS = {
  'program code': '#4f7cff', 'program data': '#7a9bff', heap: '#35d7ff', 'generated code': '#c07bff',
  'other private memory': '#4dd6a0', 'shared memory': '#d8b26a', 'mapped files': '#9aa6c0', libraries: '#ffa033',
  'thread stacks': '#ff6b7d', 'main stack': '#ff94a0', 'kernel helpers': '#56678a',
};

export function drawMap(box, map) {
  if (map.problem) {
    box.replaceChildren(element('p', map.problem, 'warning'));
    return;
  }
  const t = map.totals;
  const total = map.floors.reduce((sum, f) => sum + f[2], 0) || 1;
  const choose = name => {
    floor = floor === name ? null : name;
    drawMap(box, map);
  };

  // The building: each floor as high as its share of what is in RAM.
  const building = element('div', undefined, 'building');
  for (const [name, explanation, resident, , size, swapped] of map.floors) {
    const made = element('button', undefined, floor === name ? 'floor on' : 'floor');
    made.style.flexGrow = Math.max(resident / total, 0.001);
    made.style.borderLeftColor = COLORS[name];
    made.title = `${explanation}\n\n${kib(resident)} in RAM of ${kib(size)} set aside${swapped ? `, ${kib(swapped)} swapped out` : ''}`;
    made.append(element('span', name), element('b', kib(resident)));
    made.onclick = () => choose(name);
    building.append(made);
  }
  if (t.swapped) {
    const basement = element('div', undefined, 'floor basement');
    basement.style.flexGrow = Math.max(t.swapped / (total + t.swapped), 0.001);
    basement.title = 'Pages moved out to the drive to free RAM. Reading them again takes much longer.';
    basement.append(element('span', 'basement: swapped out'), element('b', kib(t.swapped)));
    building.append(basement);
  }

  const facts = [
    ['in RAM now', kib(t.resident), 'What it occupies, counting shared pages in full.'],
    ['its fair share', kib(t.proportional), 'Shared pages divided among those who share them.'],
    ['most it ever had', kib(t.peak), 'The largest it has been in RAM.'],
    ['set aside', kib(t.size), 'Addresses reserved. Most of this takes no RAM until it is used.'],
    ['swapped out', kib(t.swapped), 'Moved to the drive.'],
    ['locked in RAM', kib(t.locked), 'May not be swapped out.'],
    ['page faults, cheap', count(t.minorFaults), 'Times a page had to be hooked up while already in RAM.'],
    ['page faults, costly', count(t.majorFaults), 'Times a page had to be fetched from the drive.'],
  ].map(([name, value, help]) => {
    const made = element('div', undefined, 'fact');
    made.title = help;
    made.append(element('span', name, 'muted'), element('b', value));
    return made;
  });
  const chosen = map.floors.find(f => f[0] === floor);
  const about = element('p', chosen ? `${chosen[0]}: ${chosen[1]} ${count(chosen[6])} piece${chosen[6] === 1 ? '' : 's'}.`
    : 'Click a floor to see what is on it.', 'muted');

  const files = map.files.filter(f => !floor || f[1] === floor);
  const most = files[0]?.[2] || 1;
  const rows = files.map(([path, on, resident, , size, swapped]) => {
    const made = element('div', undefined, 'mapped');
    made.title = `${path}\n${on}\n${kib(resident)} in RAM of ${kib(size)}${swapped ? `, ${kib(swapped)} swapped out` : ''}`;
    const line = element('div');
    line.append(element('span', path.slice(path.lastIndexOf('/') + 1) || path, 'what'), element('span', `${kib(resident)} of ${kib(size)}`, 'muted'));
    made.append(line);
    if (!floor) made.append(element('div', on, 'muted small'));
    made.append(fill(resident / most, COLORS[on]));
    return made;
  });
  if (!rows.length) rows.push(element('p', 'No files on this floor.', 'muted'));
  panels(box, [
    ['the building, by what is in RAM', building],
    ['in numbers', ...facts, about],
    [floor ? `files on the floor “${floor}”` : `files and libraries in its memory (${map.files.length})`, ...rows],
  ]);
}

// --------------------------------------------------------------- relations

const SVG = 'http://www.w3.org/2000/svg';

function shape(tag, attributes, text) {
  const made = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) made.setAttribute(name, value);
  if (text !== undefined) made.textContent = text;
  return made;
}

const cut = (text, length) => text.length > length ? `${text.slice(0, length - 1)}…` : text;
const ways = partner => partner.ways.map(([way, n]) => n > 1 ? `${n} × ${way}` : way).join(', ');
const traffic = p => p.counted && p.sent + p.received > 0 ? `↑${bytes(p.sent)} ↓${bytes(p.received)}` : '';

// The process in the middle, programs on this machine to the left, addresses
// elsewhere to the right. Lines are thicker the more went through.
function diagram(partners, name, width, height, visit) {
  const local = partners.filter(p => p.pid !== null || !p.ways.some(w => w[0] === 'network'));
  const away = partners.filter(p => !local.includes(p));
  const picture = shape('svg', { width: '100%', height, viewBox: `0 0 ${width} ${height}` });
  const wide = Math.min(Math.max(width * 0.3, 140), 260);
  const middle = [width / 2, height / 2];
  const nodes = [];
  for (const [side, list] of [[0, local], [1, away]]) {
    const room = Math.floor((height - 20) / 40);
    const shown = list.slice(0, list.length > room ? room - 1 : room);
    const step = Math.min((height - 20) / Math.max(shown.length + (list.length > shown.length), 1), 62);
    const top = height / 2 - step * (shown.length + (list.length > shown.length)) / 2;
    const x = side ? width - wide - 4 : 4;
    shown.forEach((p, n) => {
      const y = top + step * n + step / 2;
      const moved = p.sent + p.received;
      picture.append(shape('line', {
        x1: side ? x : x + wide, y1: y, x2: middle[0], y2: middle[1],
        class: p.counted ? 'link counted' : 'link',
        'stroke-width': 1 + (moved ? Math.min(Math.log10(1 + moved) * 0.7, 6) : 0),
      }));
      const node = shape('g', { class: p.pid === null ? 'node' : 'node go' });
      node.append(
        shape('title', {}, `${p.name}${p.pid === null ? '' : ` (${p.pid})`}\n${ways(p)}\n${traffic(p)}`),
        shape('rect', { x, y: y - 17, width: wide, height: 34, rx: 4 }),
        shape('text', { x: x + 8, y: y - 3 }, cut(p.pid === null ? p.name : `${p.name} ${p.pid}`, wide / 7)),
        shape('text', { x: x + 8, y: y + 11, class: 'small' }, cut(`${traffic(p)} ${ways(p)}`.trim(), wide / 6)));
      if (p.pid !== null) node.addEventListener('click', () => visit(p.pid));
      nodes.push(node);
    });
    if (list.length > shown.length) {
      picture.append(shape('text', { x: x + 8, y: top + step * shown.length + step / 2, class: 'small' }, `and ${list.length - shown.length} more`));
    }
  }
  const centre = shape('g', { class: 'node centre' });
  centre.append(shape('rect', { x: middle[0] - 70, y: middle[1] - 18, width: 140, height: 36, rx: 6 }),
    shape('text', { x: middle[0], y: middle[1] + 4, 'text-anchor': 'middle' }, cut(name, 18)));
  picture.append(centre, ...nodes);
  return picture;
}

function relative([pid, name, memory, seconds, depth, command], visit, self) {
  const made = element('div', undefined, self ? 'relative self' : 'relative');
  made.style.setProperty('padding-left', `${depth * 14}px`);
  made.title = command;
  const chip = element('button', `${name} ${pid}`);
  if (!self) chip.onclick = () => visit(pid);
  made.append(chip, element('span', `${kib(memory)} · ${Math.round(seconds)}s CPU`, 'muted'));
  return made;
}

export function drawRelations(box, relations, data, mode, visit) {
  const { above, below, partners = [], listening = [], closed } = relations;
  const family = above.map((member, n) => relative([...member.slice(0, 4), n, member[5]], visit));
  const depth = above.length;
  family.push(relative([data.pid, data.name, data.memory, data.cpuSeconds, depth, data.command], visit, true));
  family.push(...below.map(member => relative([...member.slice(0, 4), depth + member[4], member[5]], visit)));
  if (!below.length) family.push(element('p', 'It has started no processes that still run.', 'muted'));

  const talk = [];
  if (closed) talk.push(element('p', 'Closed to you: only root mode can see whom it talks to.', 'warning'));
  else if (!partners.length) talk.push(element('p', 'It has no connections or pipes to others.', 'muted'));
  if (listening.length) {
    talk.push(element('p', `Waits for others to connect: ${listening.map(([protocol, port]) => `${protocol} port ${port}`).join(', ')}.`, 'muted'));
  }
  panels(box, [['family: who started whom', ...family], ['who it exchanges data with', ...talk]]);
  const body = box.querySelectorAll(':scope > section > .body')[1];
  if (partners.length) {
    const height = Math.max(body.clientHeight - 90, 260);
    body.prepend(diagram(partners, data.name, Math.max(body.clientWidth - 4, 420), height, visit));
    body.append(element('p', mode === 'root'
      ? 'Network bytes are counted since each connection began; pipes and local sockets only while this inspector is open.'
      : 'Network bytes are counted since each connection began. The kernel keeps no count for pipes and local sockets; root mode counts them while the inspector is open.', 'muted'));
  }
}

// ------------------------------------------------------------- permissions

function amount(value, unit) {
  if (value === null) return 'no limit';
  if (unit === 'bytes') return bytes(value);
  return unit === 'seconds' ? `${count(value)}s` : count(value);
}

export function drawRights(box, rights, pid) {
  // Not to take a button away from under the pointer.
  if (box.querySelector('button:hover') && box.dataset.pid === String(pid)) return;
  box.dataset.pid = pid;
  if (!rights.summary) {
    box.replaceChildren(element('p', 'This process has ended.', 'warning'));
    return;
  }
  const summary = rights.summary.map(([level, text]) => element('div', text, `verdict ${level}`));
  const special = rights.rights.map(([name, what]) => {
    const made = element('div', undefined, 'right');
    made.append(element('b', name), element('span', `may ${what}`, 'muted'));
    return made;
  });
  if (special.length) summary.push(element('h3', 'its special rights'), ...special);
  const facts = rights.facts.map(([name, value]) => {
    const made = element('div', undefined, 'fact');
    made.title = value;
    made.append(element('span', name, 'muted'), element('b', value || '–'));
    return made;
  });

  const limits = rights.limits.map(([name, used, soft, hard, unit]) => {
    const made = element('div', undefined, 'limit');
    const share = soft ? used / soft : 0;
    const line = element('div');
    line.append(element('span', name), element('span', `${amount(used, unit)} of ${amount(soft, unit)}`, 'muted'));
    made.append(line, fill(share, share > 0.9 ? '#ff6b7d' : share > 0.7 ? '#ffcf5e' : '#35d7ff'));
    made.title = soft === null ? 'No limit is set.' : `${Math.round(share * 100)}% used${hard !== null && hard !== soft ? `; it may raise the limit to ${amount(hard, unit)}` : ''}`;
    return made;
  });

  const variables = [element('p', rights.environmentOpen === false ? 'Closed to you: only root mode can read them.'
    : 'Values often hold passwords and keys, so each one is only fetched when you ask for it.', 'muted')];
  const list = element('div');
  const draw = () => list.replaceChildren(...rights.environment.map(name => {
    const made = element('div', undefined, 'variable');
    const shown = revealed.has(name);
    const button = element('button', shown ? 'hide' : 'show');
    button.onclick = async () => {
      if (shown) revealed.delete(name);
      else {
        try {
          const answer = await fetch(`/variable?k=${encodeURIComponent(key)}&pid=${pid}&name=${encodeURIComponent(name)}`);
          revealed.set(name, (await answer.json()).value ?? '(gone)');
        } catch { return; }
      }
      draw();
    };
    made.append(button, element('b', name));
    if (shown) made.append(element('span', revealed.get(name)));
    return made;
  }));
  draw();
  variables.push(list);

  panels(box, [
    ['in short', ...summary],
    ['the details', ...facts],
    ['limits, and how close it is', ...limits],
    [`environment (${rights.environment.length})`, ...variables],
  ]);
}
