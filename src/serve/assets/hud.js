// The panels: rankings and curves on the left, details on the right, search
// and switches above, and a note at the pointer.

import { app, key, $, bytes, count, element, shift, visit, view, userName, HOME, ABOVE } from './stage.js';
import { programs, top, describe, districtTitle, connected, corners, drawRoads, owners } from './city.js';
import { files, hosts, describeThing, drawConnections, drawLog } from './traffic.js';
import { points, toggle } from './timeline.js';
import { setLevel, toggleMenu } from './details.js';
import { setThreads, findable, driverField } from './deep.js';
import { inspect, inspectorKey } from './inspect.js';

// ------------------------------------------------------------------ choosing

// The corners of all that is shown, for fitting the view.
export function allCorners() {
  const { files, filesystems, hosts, sensors, power, usb, drivers } = app.show;
  const found = [...corners(), [-15, -12], [15, -12], [-15, 12], [15, 12]];
  if (files) found.push([-31, -12], [-31, 12]);
  if (filesystems) found.push([-38, -12], [-38, 12]);
  if (hosts) found.push([39, -13], [39, 13]);
  if (sensors) found.push([0, -28]);
  if (power) found.push([0, 27]);
  if (usb) found.push([0, 36]);
  if (drivers) found.push([driverField.x + 19, driverField.z - 17]);
  return found;
}

export function positionOf(thing) {
  if (thing.kind === 'program') return top(thing);
  if (thing.kind === 'process') return top(thing.program);
  return thing.mesh.position.clone();
}

let detail = null;
let picked = null;

// Looks at one process of a program up close: the one meant, or else the one
// that has used the most processor time lately.
function dig(program) {
  if (!program) return;
  const busiest = [...program.processes].sort((a, b) => b.cpu - a.cpu || b.rss - a.rss)[0];
  const chosen = program.processes.some(p => p.pid === picked) ? picked : busiest?.pid;
  if (chosen) inspect(chosen);
}

export function select(thing) {
  // A tower stands for its program; the card marks which one was meant.
  picked = thing?.kind === 'process' ? thing.pid : null;
  app.selected = thing?.kind === 'process' ? thing.program : thing;
  if (app.followed && app.selected !== app.followed) app.followed = null;
  $('card').hidden = !app.selected;
  if (app.selected) showCard();
  shift();
  drawConnections();
  drawRoads();
  drawLog();
  refreshCard();
}

export function follow(program) {
  app.followed = app.followed === program ? null : program;
  if (app.followed) {
    visit(top(program), 26);
    if (app.selected !== program) select(program);
  }
  showCard();
  drawConnections();
  drawRoads();
  drawLog();
}

export function goTo(thing) {
  select(thing);
  visit(positionOf(thing), thing.kind === 'program' || thing.kind === 'process' ? 24 : 18);
}

// ------------------------------------------------------------------ the card

function line(left, what, right, title, after, chosen) {
  const made = element('div', undefined, chosen ? 'line picked' : 'line');
  if (left !== '') made.append(element('span', left, 'muted'));
  const middle = element('span', what, 'what');
  if (after) middle.append(element('span', after, 'dir'));
  middle.title = title ?? what;
  made.append(middle);
  if (right !== '') made.append(element('span', right, 'muted'));
  return made;
}

const age = seconds => seconds < 90 ? `${Math.round(seconds)}s` : seconds < 5400 ? `${Math.round(seconds / 60)}m`
  : seconds < 172800 ? `${Math.round(seconds / 3600)}h` : `${Math.round(seconds / 86400)}d`;

// The course of one program's CPU use and memory, kept while watching.
const courses = new Map();

export function remember(state) {
  for (const program of state.programs) {
    let course = courses.get(program.name);
    if (!course) courses.set(program.name, course = []);
    course.push([program.cpu, program.rss]);
    if (course.length > 240) course.shift();
  }
}

export const forget = () => courses.clear();

function curve(canvas, values, color, ceiling) {
  const g = canvas.getContext('2d');
  g.beginPath();
  values.forEach((v, i) => {
    const x = canvas.width - (values.length - 1 - i) * (canvas.width / 120);
    const y = canvas.height - 2 - Math.min(v / ceiling, 1) * (canvas.height - 6);
    if (i) g.lineTo(x, y);
    else g.moveTo(x, y);
  });
  g.strokeStyle = color;
  g.lineWidth = 1.3;
  g.stroke();
}

function programCard(program) {
  const parts = [];
  const followed = app.followed === program;
  parts.push(element('div', `${districtTitle(program)}${program.service ? ' · ' + program.service : ''}`, 'muted'));
  parts.push(element('div', `${Math.round(program.cpu)}% CPU · ${bytes(program.rss * 1024)} · ${program.count} ` +
    `process${program.count === 1 ? '' : 'es'} · ${program.threads} threads${program.gpu > 0.2 ? ` · ${program.gpu.toFixed(1)}% graphics` : ''}`));
  parts.push(element('div', owners(program), 'muted'));
  if (app.mode === 'user' && !program.open && !program.ghost && program.district !== 'kernel') {
    parts.push(element('div', 'Closed to you: its CPU use and memory are shown, but not its files, ' +
      'connections or drive traffic. Root mode shows them.', 'closed'));
  }
  const course = courses.get(program.name) ?? [];
  if (course.length > 1) {
    const canvas = element('canvas');
    canvas.width = 376;
    canvas.height = 52;
    curve(canvas, course.map(c => c[1]), '#4f7cff', Math.max(...course.map(c => c[1])) * 1.15 || 1);
    curve(canvas, course.map(c => c[0]), '#ffa033', Math.max(...course.map(c => c[0]), 20) * 1.15);
    canvas.title = 'CPU (orange) and memory (blue) over the last two minutes';
    parts.push(canvas);
  }
  if (program.ports.length) parts.push(element('h2', 'waits on'), element('div', program.ports.map(p => `:${p}`).join('  ')));
  const friends = connected(program);
  if (friends.length) parts.push(element('h2', 'connected to'), element('div', friends.slice(0, 14).join(' · ') + (friends.length > 14 ? ' …' : '')));
  if (app.replaying) {
    parts.push(element('h2', 'details'), element('div', 'Processes and files can only be read for the present. Go back to live to see them.', 'muted'));
  } else if (detail?.name !== program.name) {
    parts.push(element('div', 'reading…', 'muted'));
  } else {
    parts.push(element('h2', 'processes'));
    for (const p of detail.processes) {
      const made = line(`${p.pid} ${p.user} ${p.state}`, p.command, `${bytes(p.memory * 1024)} · ${age(p.age)}`,
        `click to inspect\n${p.command}\nprogram: ${p.program || 'not visible'}\nfolder: ${p.folder || 'not visible'}`, '', p.pid === picked);
      made.classList.add('link');
      made.onclick = () => inspect(p.pid);
      parts.push(made);
    }
    if (detail.more) parts.push(element('div', `and ${detail.more} more`, 'muted'));
    if (detail.threads.length) parts.push(element('h2', `threads (${detail.threadCount})`));
    for (const t of detail.threads) parts.push(line(String(t.id), t.name, `cpu${t.core} · ${t.seconds}s`));
    if (detail.files.length) parts.push(element('h2', 'open files'));
    for (const f of detail.files) {
      // The name first, as the end of a long path would be cut off.
      const cut = f.path.lastIndexOf('/');
      parts.push(line(f.writes ? 'write' : 'read', f.path.slice(cut + 1), bytes(f.size * 1024), f.path, f.path.slice(0, cut)));
    }
    if (detail.connections.length) parts.push(element('h2', 'sockets'));
    for (const c of detail.connections) {
      const listening = c.state === 'listening';
      parts.push(line(c.protocol, listening ? c.local : c.remote, c.state, `${c.local} → ${c.remote}`));
    }
    if (detail.hidden) {
      parts.push(element('h2', 'not visible'), element('div', 'Files and connections of other users’ processes need sudo.', 'muted'));
    }
  }
  return { followed, parts };
}

export function showCard() {
  const card = $('card');
  const thing = app.selected;
  if (!thing) {
    card.hidden = true;
    shift();
    return;
  }
  const actions = element('div', undefined, 'actions');
  const close = element('button', 'close');
  close.onclick = () => select(null);
  let parts;
  if (thing.kind === 'program') {
    const made = programCard(thing);
    const track = element('button', made.followed ? 'following' : 'follow', made.followed ? 'on' : '');
    track.onclick = () => follow(thing);
    const look = element('button', 'inspect');
    look.title = 'what its process does, up close (key I)';
    look.onclick = () => dig(thing);
    actions.append(look, track);
    parts = made.parts;
  } else {
    const lines = thing.kind === 'part' ? thing.lines : describeThing(thing);
    parts = lines.slice(1).map(text => element('div', text));
  }
  actions.append(close);
  const scrolled = card.scrollTop;
  card.replaceChildren(actions, element('h1', thing.name), ...parts);
  card.scrollTop = scrolled;
}

async function refreshCard() {
  const thing = app.selected;
  if (thing?.kind !== 'program' || app.replaying || app.paused) return;
  try {
    const answer = await fetch(`/program?k=${encodeURIComponent(key)}&name=${encodeURIComponent(thing.name)}`);
    if (!answer.ok) return;
    detail = await answer.json();
    if (app.selected !== thing) return;
    showCard();
    if (app.show.threads) setThreads(thing, detail.threads);
  } catch { /* A lost connection is shown elsewhere. */ }
}
setInterval(refreshCard, 2000);
// The buttons must not be replaced while the pointer presses one.
setInterval(() => {
  // What was selected may be gone by now.
  if (app.selected ? !$('card').matches(':hover') : !$('card').hidden) showCard();
}, 1000);

// ---------------------------------------------------------------- left panels

let rankBy = 'cpu';
let state = null;

for (const [id, by] of [['by-cpu', 'cpu'], ['by-memory', 'rss']]) {
  $(id).onclick = () => {
    rankBy = by;
    $('by-cpu').classList.toggle('on', by === 'cpu');
    $('by-memory').classList.toggle('on', by === 'rss');
    ranking();
  };
}

function ranking() {
  const list = [...programs.values()].filter(p => !p.ghost).sort((a, b) => b[rankBy] - a[rankBy]).slice(0, 8);
  const most = list[0]?.[rankBy] || 1;
  // Rows are reused, so that one can be clicked while the numbers change.
  const box = $('ranking');
  while (box.children.length < list.length) {
    const row = element('div', undefined, 'rank');
    const bar = element('div', undefined, 'bar');
    bar.append(element('b'));
    row.append(element('span'), bar, element('span'));
    row.onclick = () => { const program = programs.get(row.dataset.name); if (program) goTo(program); };
    box.append(row);
  }
  while (box.children.length > list.length) box.lastChild.remove();
  list.forEach((program, i) => {
    const row = box.children[i];
    row.dataset.name = program.name;
    row.firstChild.textContent = program.name;
    row.children[1].firstChild.style.width = `${Math.max(program[rankBy] / most * 100, 2)}%`;
    row.lastChild.textContent = rankBy === 'cpu' ? `${Math.round(program.cpu)}%` : bytes(program.rss * 1024);
  });
}

const SPARKS = [
  ['CPU', 1, '#ffa033', v => `${Math.round(v)}%`, 100],
  ['memory', 2, '#4f7cff', v => `${Math.round(v)}%`, 100],
  ['network', 3, '#4dff8c', v => `${bytes(v)}/s`, 0],
  ['disk', 4, '#d8b26a', v => `${bytes(v)}/s`, 0],
];
for (const [name] of SPARKS) {
  const row = element('div', undefined, 'spark');
  const canvas = element('canvas');
  canvas.width = 220;
  canvas.height = 36;
  row.append(element('span', name), canvas, element('span'));
  $('sparks').append(row);
}

function sparks() {
  const recent = points.slice(-120);
  SPARKS.forEach(([, i, color, format, fixed], n) => {
    const row = $('sparks').children[n];
    const canvas = row.children[1];
    canvas.getContext('2d').clearRect(0, 0, canvas.width, canvas.height);
    const values = recent.map(p => p[i]);
    curve(canvas, values, color, fixed || Math.max(...values, 1));
    row.lastChild.textContent = values.length ? format(values[values.length - 1]) : '–';
  });
}

function processors() {
  const canvas = $('cores');
  const g = canvas.getContext('2d');
  g.clearRect(0, 0, canvas.width, canvas.height);
  const n = state.cores.length;
  const width = canvas.width / n;
  state.cores.forEach((load, i) => {
    g.fillStyle = '#16213b';
    g.fillRect(i * width + 1, 0, width - 2, canvas.height - 10);
    g.fillStyle = `hsl(${130 - 1.3 * load}, 85%, 52%)`;
    const height = load / 100 * (canvas.height - 10);
    g.fillRect(i * width + 1, canvas.height - 10 - height, width - 2, height);
    g.fillStyle = '#66779a';
    g.font = '8px ui-monospace, monospace';
    g.fillText(String(i), i * width + width / 2 - 4, canvas.height - 1);
  });
}

function hardware() {
  const hw = state.hw;
  const temps = hw.cores.map(c => c.temp).filter(Boolean);
  const clocks = hw.cores.map(c => c.mhz);
  const facts = [
    ['load', state.load],
    ['clock', clocks.length ? `${(Math.max(...clocks) / 1000).toFixed(2)} GHz top` : '–'],
    ['hottest core', temps.length ? `${Math.round(Math.max(...temps))} °C` : '–'],
    ...(hw.gpu ? [['graphics', `${hw.gpu.mhz} MHz`]] : []),
    ...(hw.battery ? [['battery', `${hw.battery.percent}% ${hw.battery.status.toLowerCase()}`]] : []),
    ['switches', `${count(hw.kernel.switches)}/s`],
    ['interrupts', `${count(hw.kernel.interrupts)}/s`],
    ['new processes', `${hw.kernel.forks.toFixed(1)}/s`],
    ['running · blocked', `${hw.kernel.running} · ${hw.kernel.blocked}`],
    ['stalls cpu·mem·io', `${hw.kernel.pressureCpu} · ${hw.kernel.pressureMemory} · ${hw.kernel.pressureIo}%`],
    ['uptime', age(state.uptime)],
  ];
  if (app.show.cpupower && hw.power.length) {
    const watts = new Map(hw.power);
    const of = name => (watts.has(name) ? `${watts.get(name).toFixed(1)} W` : '–');
    facts.push(['processor power', of('package-0')], ['cores · graphics', `${of('core')} · ${of('uncore')}`]);
    if (watts.has('psys')) facts.push(['whole machine', of('psys')]);
  }
  $('hardware').replaceChildren(...facts.map(([name, value]) => {
    const row = element('div', undefined, 'fact');
    row.append(element('span', name), element('span', value));
    return row;
  }));
}

// What the kernel said, the newest last. Only root may read it.
function kernelLog() {
  const found = state.hw.log ?? [];
  $('klog').replaceChildren(...found.slice(-7).map(([, level, at, text]) => {
    const item = element('li', undefined, level <= 3 ? 'bad' : level === 4 ? 'warn' : '');
    item.append(element('span', age(Math.max(state.uptime - at, 0)), 'muted'), document.createTextNode(text));
    item.title = text;
    return item;
  }));
  if (!found.length) $('klog').replaceChildren(element('li', 'nothing to report', 'muted'));
}

export function updatePanels(next) {
  state = next;
  ranking();
  sparks();
  processors();
  hardware();
  kernelLog();
  $('host').textContent = state.host;
  $('cpu').textContent = `${Math.round(state.cpu)}%`;
  $('memory').textContent = `${bytes(state.memory.used * 1024)} of ${bytes(state.memory.total * 1024)}`;
  $('network').textContent = `↓${bytes(state.rates.received)}/s ↑${bytes(state.rates.sent)}/s`;
  $('disk').textContent = `r ${bytes(state.rates.read)}/s w ${bytes(state.rates.written)}/s`;
  $('count').textContent = `${state.processes.length}`;
}

// ---------------------------------------------------------------- the mode

// What the mode in use can see, and what the other one would.
function explainMode() {
  const name = userName(app.uid);
  const lines = app.mode === 'root' ? ['root mode',
    'neops runs as root and shows the whole system: what other users and the system do, their command lines ' +
      'and files, and what the kernel reports.',
    `You are ${name}. What runs as root has a red edge.`,
    'Anyone who has the address of this page can see all of it. The page cannot change anything.',
  ] : ['user mode',
    `neops runs as ${name}. Your own programs are shown in full.`,
    'Of other users’ programs you see CPU use, memory and command lines, but not their files, connections ' +
      'or drive traffic. They are grey.',
    'Only root mode has signals, programs starting and ending, every file access, kernel messages and processor power.',
    'For root mode, stop neops and start it again with sudo.',
  ];
  select({ kind: 'part', name: lines[0], lines });
}
$('mode').onclick = explainMode;

export function showMode() {
  document.body.classList.toggle('root', app.mode === 'root');
  $('mode').textContent = app.mode === 'root' ? 'root mode ⓘ' : `user mode · ${userName(app.uid)} ⓘ`;
  $('mode').hidden = false;
}

// --------------------------------------------------------------------- looks

export function setLook(look) {
  app.look = look;
  for (const button of $('looks').children) button.classList.toggle('on', button.dataset.look === look);
}
for (const [look, title] of [['normal', 'normal'], ['thermal', 'thermal'], ['night', 'night vision'], ['screen', 'old screen']]) {
  const button = element('button', title, look === app.look ? 'on' : '');
  button.dataset.look = look;
  button.title = look === 'thermal' ? 'brighter and hotter colors for more CPU use (key V)' : 'key V';
  button.onclick = () => setLook(look);
  $('looks').append(button);
}

$('reset').onclick = () => view(HOME, allCorners());
$('top').onclick = () => view(ABOVE, allCorners());
const bare = () => {
  document.body.classList.toggle('bare');
  view(HOME, allCorners());
};
$('panel').onclick = bare;

// -------------------------------------------------------------------- search

let results = [];

function matches(text) {
  const wanted = text.trim().toLowerCase();
  if (!wanted) return [];
  const found = [];
  const add = (thing, what, kind) => found.length < 14 && found.push({ thing, what, kind });
  if (wanted.startsWith(':')) {
    for (const program of programs.values()) {
      if (program.ports.some(p => `:${p}`.startsWith(wanted))) add(program, `${program.name}  ${program.ports.map(p => `:${p}`).join(' ')}`, 'port');
    }
    return found;
  }
  const names = [...programs.values()].filter(p => p.name.toLowerCase().includes(wanted) || p.service.toLowerCase().includes(wanted));
  names.sort((a, b) => b.name.toLowerCase().startsWith(wanted) - a.name.toLowerCase().startsWith(wanted) || b.rss - a.rss);
  for (const program of names) add(program, program.name, program.service || 'program');
  if (/^\d+$/.test(wanted)) {
    for (const program of programs.values()) {
      for (const one of program.processes) if (String(one.pid).startsWith(wanted)) add(one, `${one.pid}  ${program.name}`, 'process');
    }
  }
  for (const file of files.values()) if (file.name.toLowerCase().includes(wanted)) add(file, file.name, 'file');
  for (const [thing, kind] of findable()) if (thing.name.toLowerCase().includes(wanted)) add(thing, thing.name, kind);
  for (const host of hosts.values()) if (host.name.toLowerCase().includes(wanted)) add(host, host.name, 'address');
  return found;
}

function choose(result) {
  $('search').value = '';
  $('search').blur();
  $('results').hidden = true;
  goTo(result.thing);
}

function search() {
  results = matches($('search').value);
  $('results').hidden = !$('search').value.trim();
  $('results').replaceChildren(...results.map((result, i) => {
    const item = element('li', undefined, i === 0 ? 'first' : '');
    item.append(element('span', result.what, 'what'), element('span', result.kind, 'muted'));
    item.onpointerdown = event => { event.preventDefault(); choose(result); };
    return item;
  }));
  if (!results.length) $('results').replaceChildren(element('li', 'nothing found', 'muted'));
}

$('search').addEventListener('input', search);
$('search').addEventListener('blur', () => { $('results').hidden = true; });
$('search').addEventListener('keydown', event => {
  event.stopPropagation();
  if (event.key === 'Enter' && results[0]) choose(results[0]);
  if (event.key === 'Escape') { $('search').value = ''; $('search').blur(); $('results').hidden = true; }
});

// ---------------------------------------------------------------------- keys

addEventListener('keydown', event => {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  if (app.inspecting) return inspectorKey(event);
  const pressed = event.key.toLowerCase();
  if (pressed === '0') view(HOME, allCorners());
  else if (pressed === 't') view(ABOVE, allCorners());
  else if (pressed === 'p') bare();
  else if (pressed === 'i' && app.selected?.kind === 'program') dig(app.selected);
  else if (pressed === 'd') toggleMenu();
  else if (['1', '2', '3'].includes(pressed)) setLevel(Number(pressed) - 1);
  else if (pressed === 'f' && app.selected?.kind === 'program') follow(app.selected);
  else if (pressed === 'v') {
    const looks = ['normal', 'thermal', 'night', 'screen'];
    setLook(looks[(looks.indexOf(app.look) + 1) % looks.length]);
  } else if (pressed === '/') { event.preventDefault(); $('search').focus(); }
  else if (pressed === 'escape') {
    if (!$('menu').hidden) toggleMenu(false);
    else if (app.followed) follow(app.followed);
    else select(null);
  } else if (pressed === ' ') { event.preventDefault(); toggle(); }
});

// ------------------------------------------------------- the note at the pointer

export function tip(thing, x, y) {
  const box = $('tip');
  box.hidden = !thing;
  if (!thing) return;
  let lines;
  if (thing.kind === 'process') {
    lines = [`${thing.program.name}  ${thing.pid}`, `${thing.cpu}% CPU · ${bytes(thing.rss * 1024)} · ${thing.threads} threads · state ${thing.state}`,
      `${thing.uid === app.uid ? 'yours' : `runs as ${userName(thing.uid)}`}${thing.open ? '' : ' · closed to you'}`,
      ...(thing.gpu > 0.2 ? [`${thing.gpu}% graphics`] : [])];
  } else if (thing.kind === 'program') lines = describe(thing);
  else if (thing.kind === 'part') lines = thing.lines;
  else lines = describeThing(thing);
  box.replaceChildren(...lines.map(text => element('div', text)));
  box.style.left = `${Math.min(x + 14, innerWidth - box.offsetWidth - 8)}px`;
  box.style.top = `${Math.min(y + 14, innerHeight - box.offsetHeight - 8)}px`;
}
