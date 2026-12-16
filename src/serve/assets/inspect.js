// One process up close, over the whole page: what each thread is doing right
// now, what the process has been doing, and how it has run.

import { app, key, $, bytes, element } from './stage.js';
import { drawMap, drawRelations, drawRights, forgetViews } from './views.js';
import { drawFlame, forgetFlame } from './flame.js';

// How long ago something was.
export const ago = seconds => seconds < 1 ? 'now' : seconds < 90 ? `${Math.round(seconds)}s` : seconds < 5400
  ? `${Math.round(seconds / 60)}m` : seconds < 172800 ? `${Math.round(seconds / 3600)}h` : `${Math.round(seconds / 86400)}d`;

// ---------------------------------------------------------------- in words

// What the kernel function a thread sleeps in stands for.
const WAITS = [
  [/^ep_poll|^do_epoll/, 'waiting for news on its connections and files'],
  [/^futex|^do_futex|__futex/, 'waiting for another thread'],
  [/^locks_lock|^flock_lock|^do_lock_file|^fcntl_setlk/, 'waiting for a file lock'],
  [/^do_sys_poll|^do_poll|^poll_schedule|^do_select|^core_sys_select/, 'waiting for one of several files or connections'],
  [/pipe_read|anon_pipe_read|pipe_wait/, 'waiting for data from a pipe'],
  [/pipe_write/, 'waiting for room in a pipe'],
  [/^unix_stream|^unix_dgram|^unix_wait/, 'waiting for a message from another program'],
  [/^sk_wait|^tcp_recv|^__skb_wait|^udp/, 'waiting for the network'],
  // Used for sockets, terminals and watches on files alike.
  [/^wait_woken/, 'waiting for data to arrive'],
  [/^inet_csk_accept|^inet_accept|^unix_accept/, 'waiting for somebody to connect'],
  [/nanosleep/, 'sleeping until a timer goes off'],
  [/^do_wait|^kernel_wait/, 'waiting for a child process to end'],
  [/io_schedule|^rq_qos|^folio_wait|^blk_|^jbd2|^ext4|^btrfs/, 'waiting for the drive'],
  [/sigtimedwait|^do_signal_stop|^sigsuspend/, 'waiting for a signal'],
  [/^worker_thread|^kthread|^rcu|^smpboot/, 'idle until there is work'],
  [/^n_tty|^read_chan/, 'waiting for input'],
  [/^io_cqring|^io_wq|^io_sq/, 'waiting for queued requests to finish'],
];

// What a thread is doing, in words. `call` is only known in root mode.
function doing([, , state, , core, wchan, call, kind, target]) {
  if (state === 'R') return `running on cpu${core}`;
  if (state === 'T' || state === 't') return 'stopped';
  if (state === 'Z') return 'ended, not yet collected by its parent';
  const on = target && kind !== 'watcher' ? target : '';
  if (state === 'D') return on ? `waiting for the drive: ${on}` : 'waiting for the drive';
  if (call) {
    if (call.startsWith('epoll')) return target ? `waiting for news from ${target}` : 'waiting for news on its connections';
    if (['poll', 'ppoll', 'select', 'pselect6'].includes(call)) return 'waiting for one of several files or connections';
    if (/^(read|readv|pread64|recvfrom|recvmsg|recvmmsg)$/.test(call)) return `waiting for data from ${on || 'somewhere'}`;
    if (/^(write|writev|pwrite64|sendto|sendmsg|sendmmsg)$/.test(call)) return `waiting to send to ${on || 'somewhere'}`;
    if (call.startsWith('accept')) return `waiting for somebody to connect to ${on || 'it'}`;
    if (call === 'connect') return `connecting to ${on || 'somewhere'}`;
    if (call.startsWith('futex')) return 'waiting for another thread';
    if (call.includes('nanosleep')) return 'sleeping until a timer goes off';
    if (call.startsWith('wait')) return 'waiting for a child process to end';
    if (call === 'restart_syscall') return 'continuing to wait';
    return `in the kernel call ${call}${on ? ` on ${on}` : ''}`;
  }
  if (!wchan || wchan === '0') return 'waiting';
  return WAITS.find(([pattern]) => pattern.test(wchan))?.[1] ?? `waiting in the kernel (${wchan})`;
}

const STATES = { R: 'running', S: 'sleeping', D: 'waiting for the drive', T: 'stopped', t: 'stopped', Z: 'ended', I: 'idle' };

// ----------------------------------------------------------------- the page

let pid = null;
let data = null;
let problem = '';
let paused = false;
let filter = 'all';
let trail = [];
// What is kept from one look to the next.
let samples = [];
let changes = [];
let before = null;
let times = new Map();
let asked = 0;
let timer = null;
// Which page is shown, what the others last got, and whether stacks are being
// sampled, which goes on once their page has been opened.
let tab = 'overview';
let extra = {};
let drawn = {};
let fetched = 0;
let sampling = false;
let restart = false;

const PAGES = [['overview', 'what it does'], ['map', 'memory'], ['relations', 'relations'], ['rights', 'permissions'], ['flame', 'processor time']];
// The pages that are read from the server only while shown.
const VIEWS = ['map', 'relations', 'rights'];

function forget() {
  data = null;
  problem = '';
  samples = [];
  changes = [];
  before = null;
  times = new Map();
  extra = {};
  drawn = {};
  fetched = 0;
  sampling = tab === 'flame';
  restart = false;
  forgetViews();
  forgetFlame();
}

function show(next) {
  tab = next;
  app.page = next;
  $('inspector').dispatchEvent(new Event('page'));
  if (tab === 'flame') sampling = true;
  drawn = {};
  for (const [id] of PAGES) {
    $(`page-${id}`).hidden = id !== tab;
    $(`tab-${id}`).classList.toggle('on', id === tab);
  }
  render();
  // Not to wait for the next round.
  fetched = 0;
  poll();
}

// `page` opens one page of it rather than the one shown last.
export function inspect(next, remember = true, page) {
  if (next === pid) {
    if (page) show(page);
    return;
  }
  if (remember && pid !== null) trail.push(pid);
  pid = next;
  app.inspected = next;
  if (page) tab = page;
  forget();
  paused = false;
  app.inspecting = true;
  $('inspector').hidden = false;
  $('tip').hidden = true;
  build();
  poll();
  clearInterval(timer);
  timer = setInterval(poll, 1000);
}

export function closeInspector() {
  pid = null;
  app.inspected = null;
  app.page = null;
  trail = [];
  tab = 'overview';
  forget();
  app.inspecting = false;
  $('inspector').hidden = true;
  clearInterval(timer);
}

function back() {
  const last = trail.pop();
  if (last === undefined) return closeInspector();
  inspect(last, false);
}

export function inspectorKey(event) {
  // First out of an enlarged panel, then out of the inspector.
  const big = $('inspector').querySelector('.panel.big');
  if (event.key === 'Escape') {
    if (big) big.classList.remove('big');
    else closeInspector();
  }
  else if (PAGES[event.key - 1]) show(PAGES[event.key - 1][0]);
  else if (event.key === 'Backspace') back();
  else if (event.key === ' ') {
    event.preventDefault();
    paused = !paused;
    render();
  }
}

async function poll() {
  if (paused || document.hidden || pid === null) return;
  const mine = pid;
  const after = samples.length ? samples[samples.length - 1][0] : 0;
  let more = '';
  // These change slowly and cost more to read.
  if (VIEWS.includes(tab) && (!extra[tab] || performance.now() - fetched > 2800)) {
    fetched = performance.now();
    more = `&view=${tab}`;
  }
  if (sampling) more += `&sample=1${restart ? '&restart=1' : ''}`;
  restart = false;
  let found;
  try {
    const answer = await fetch(`/inspect?k=${encodeURIComponent(key)}&pid=${mine}&after=${after}${more}`);
    if (!answer.ok) return;
    found = await answer.json();
  } catch { return; }
  // Meanwhile the user may have gone elsewhere.
  if (mine !== pid || paused) return;
  if (found.gone || (data && found.started !== data.started)) {
    problem = 'This process has ended. What it did last is still shown.';
    clearInterval(timer);
    render();
    return;
  }
  const now = performance.now();
  const seconds = (now - asked) / 1000;
  asked = now;
  // The share of a processor that each thread used since the last look.
  for (const thread of found.threads) {
    const last = times.get(thread[0]);
    thread.percent = last === undefined ? 0 : Math.max((thread[3] - last) / seconds * 100, 0);
    times.set(thread[0], thread[3]);
  }
  compare(found);
  for (const name of [...VIEWS, 'flame']) if (found[name]) extra[name] = found[name];
  if (found.flame || found.unsampled) extra.unsampled = found.unsampled;
  data = found;
  // Two looks under way at once are answered with the same stretch.
  for (const sample of found.history) {
    if (!samples.length || sample[0] > samples[samples.length - 1][0]) samples.push(sample);
  }
  while (samples.length && samples[0][0] < found.t - 15 * 60 * 1000) samples.shift();
  render();
}

// What is new or gone since the last look, for when calls cannot be followed.
function compare(found) {
  const now = {
    files: new Map(found.files.map(([fd, kind, text]) => [`${fd} ${text}`, [kind, text]])),
    threads: new Map(found.threads.map(t => [t[0], t[1]])),
    children: new Map(found.children.map(c => [c[0], c[1]])),
  };
  if (before) {
    const note = (kind, verb, target) => {
      // Counters and watchers come and go all the time.
      if (kind === 'other') return;
      const last = changes[changes.length - 1];
      if (last && last[3] === verb && last[4] === target && found.t - last[1] < 10000) {
        last[1] = found.t;
        last[6]++;
      } else changes.push([0, found.t, kind, verb, target, 0, 1, '']);
    };
    for (const [id, [kind, text]] of now.files) if (!before.files.has(id)) note(kind, 'opened', text);
    for (const [id, [kind, text]] of before.files) if (!now.files.has(id)) note(kind, 'closed', text);
    for (const [id, name] of now.children) if (!before.children.has(id)) note('process', 'started a process', `${name} (${id})`);
    for (const [id, name] of before.children) if (!now.children.has(id)) note('process', 'a child ended', `${name} (${id})`);
    // Above the most that are listed, coming and going cannot be told.
    if (found.threadCount <= found.threads.length) {
      for (const [id, name] of now.threads) if (!before.threads.has(id)) note('process', 'started a thread', `${name} (${id})`);
      for (const [id, name] of before.threads) if (!now.threads.has(id)) note('process', 'a thread ended', `${name} (${id})`);
    }
    changes = changes.slice(-200);
  }
  before = now;
}

// ------------------------------------------------------------------- drawing

const FILTERS = [['all', 'all'], ['file', 'files'], ['network', 'network'], ['process', 'processes'], ['other', 'pipes & devices']];
const inFilter = kind => filter === 'all' || (filter === 'network' ? kind === 'network' || kind === 'local'
  : filter === 'other' ? ['pipe', 'device', 'other', 'unknown'].includes(kind) : kind === filter);

const GRAPHS = [
  ['processor', [[1, '#ffa033', '']], v => `${Math.round(v)}%`],
  ['memory', [[2, '#4f7cff', '']], v => bytes(v * 1024)],
  ['drive', [[4, '#35d7ff', 'read'], [5, '#ffa033', 'written']], v => `${bytes(v)}/s`],
  ['network', [[6, '#4dff8c', 'in'], [7, '#c07bff', 'out']], v => `${bytes(v)}/s`],
];

// The parts that stay; their content is replaced at every look.
function build() {
  const part = (id, title) => {
    const box = element('section');
    box.id = id;
    if (title) box.append(element('h2', title));
    const body = element('div', undefined, 'body');
    body.id = `${id}-body`;
    box.append(body);
    return box;
  };
  const pages = element('nav');
  PAGES.forEach(([id, title], n) => {
    const button = element('button', title);
    button.id = `tab-${id}`;
    button.title = `key ${n + 1}`;
    button.onclick = () => show(id);
    pages.append(button);
  });
  const page = id => {
    const made = element('div', undefined, 'page');
    made.id = `page-${id}`;
    return made;
  };
  const middle = element('div', undefined, 'middle');
  const story = part('story', '');
  const head = element('h2');
  head.id = 'story-title';
  const tabs = element('span', undefined, 'tabs');
  for (const [id, title] of FILTERS) {
    const button = element('button', title, id === filter ? 'on' : '');
    button.onclick = () => {
      filter = id;
      for (const other of tabs.children) other.classList.toggle('on', other === button);
      render();
    };
    tabs.append(button);
  }
  head.append(element('span'), tabs);
  story.prepend(head);
  middle.append(part('now', 'right now'), story, part('holds', 'holds open'));
  const course = element('div', undefined, 'course');
  for (const [name] of GRAPHS) {
    const box = element('section');
    const title = element('h2');
    title.append(element('span', `${name}, last minutes`), element('span', '', 'muted'));
    const canvas = element('canvas');
    box.append(title, canvas);
    course.append(box);
  }
  const top = element('div', undefined, 'top');
  top.id = 'inspect-top';
  const overview = page('overview');
  overview.append(middle, course);
  $('inspector').replaceChildren(top, pages, overview, ...PAGES.slice(1).map(p => page(p[0])));
  show(tab);
}

function chip(text, id, title) {
  const made = element('button', text);
  made.title = title ?? '';
  made.onclick = () => inspect(id);
  return made;
}

function drawTop() {
  const box = $('inspect-top');
  // A button must not be replaced while the pointer presses it.
  if (box.matches(':hover') && box.dataset.pid === String(pid)) return;
  box.dataset.pid = data ? pid : '';
  const line = element('div', undefined, 'title');
  const buttons = element('span', undefined, 'actions');
  const go = element('button', trail.length ? '← back' : '← city');
  go.title = 'Backspace';
  go.onclick = back;
  const hold = element('button', paused ? '▶ go on' : '⏸ pause', paused ? 'on' : '');
  hold.title = 'space';
  hold.onclick = () => { paused = !paused; box.dataset.pid = ''; render(); };
  const close = element('button', 'close');
  close.title = 'Esc';
  close.onclick = closeInspector;
  buttons.append(go, hold, close);
  if (!data) {
    line.append(element('h1', `process ${pid}`), element('span', problem || 'reading…', 'muted'), buttons);
    box.replaceChildren(line);
    return;
  }
  const facts = [`PID ${data.pid}`, data.user, STATES[data.state] ?? data.state, `running for ${ago(data.age)}`,
    `${data.cpuSeconds}s of CPU altogether`, bytes(data.memory * 1024), `${data.threadCount} thread${data.threadCount === 1 ? '' : 's'}`];
  line.append(element('h1', data.name), element('span', facts.join(' · '), 'muted'), buttons);
  const command = element('div', data.command, 'command');
  command.title = data.command;
  const family = element('div', undefined, 'family');
  family.append(element('span', 'started by', 'muted'), chip(`${data.parent[1] || 'the kernel'} ${data.parent[0]}`, data.parent[0]));
  if (data.children.length) family.append(element('span', `· started (${data.children.length})`, 'muted'));
  for (const [id, name, age, full] of data.children.slice(0, 14)) family.append(chip(`${name} ${id}`, id, `${full}\n${ago(age)} old`));
  const where = element('div', `program ${data.exe || 'not visible'} · folder ${data.cwd || 'not visible'}`, 'muted command');
  where.title = where.textContent;
  box.replaceChildren(line, command, where, family);
  if (problem) box.append(element('div', problem, 'warning'));
}

function row(className, ...cells) {
  const made = element('div', undefined, className);
  for (const [text, kind] of cells) {
    const cell = element('span', text, kind);
    cell.title = text;
    made.append(cell);
  }
  return made;
}

function drawNow() {
  const parts = [];
  // Busy ones by themselves; those that only wait are put together.
  const busy = data.threads.filter(t => t[2] === 'R' || t[2] === 'D' || t.percent >= 1).sort((a, b) => b.percent - a.percent);
  const waiting = new Map();
  for (const thread of data.threads) {
    if (busy.includes(thread)) continue;
    const words = doing(thread);
    if (!waiting.has(words)) waiting.set(words, []);
    waiting.get(words).push(thread);
  }
  const running = data.threads.filter(t => t[2] === 'R').length;
  parts.push(element('div', busy.length
    ? `${busy.length} of ${data.threadCount} threads at work${running ? `, ${running} running this moment` : ''}.`
    : 'All of it is waiting.', 'summary'));
  for (const thread of busy) {
    const made = row('thread busy', [thread[1], 'name'], [doing(thread), 'words'], [`${Math.round(thread.percent)}%`, 'share']);
    made.title = `thread ${thread[0]}${thread[6] ? `\nkernel call: ${thread[6]}` : ''}${thread[5] && thread[5] !== '0' ? `\nwaits in: ${thread[5]}` : ''}`;
    parts.push(made);
  }
  for (const [words, threads] of [...waiting].sort((a, b) => b[1].length - a[1].length)) {
    const names = [...new Set(threads.map(t => t[1]))];
    const who = threads.length === 1 ? names[0] : `${threads.length} threads`;
    const made = row('thread', [who, 'name'], [words, 'words'], ['', 'share']);
    made.title = `${words}\n${names.slice(0, 20).join(', ')}`;
    parts.push(made);
  }
  if (app.mode !== 'root') {
    parts.push(element('p', 'Root mode also tells which file or connection each one waits for.', 'muted'));
  }
  $('now-body').replaceChildren(...parts);
}

const DOTS = { file: '#35d7ff', network: '#4dff8c', local: '#5b86ff', pipe: '#5b86ff', process: '#ffffff', device: '#d8b26a', other: '#7385a8' };

function drawStory() {
  const traced = app.mode === 'root' && data.story;
  $('story-title').firstChild.textContent = traced ? 'live story' : 'what changed';
  const parts = [];
  if (traced) {
    const { calls, seconds, missed } = data.story;
    const rate = n => Math.round(n / Math.max(seconds, 0.1));
    parts.push(element('div', calls.length
      ? `kernel calls a second: ${calls.slice(0, 8).map(([name, n]) => `${name} ${rate(n)}`).join(' · ')}`
      : 'no kernel calls in the last second', 'summary'));
    if (missed) parts.push(element('div', `${missed} events came too fast and were missed.`, 'warning'));
  } else {
    parts.push(element('div', data.untraced ? `Calls cannot be followed: ${data.untraced}.`
      : !data.open ? 'This process is closed to you. Root mode shows what it does.'
      : 'neops looks once a second here, so brief actions are missed. Root mode records every call.', 'summary'));
  }
  const entries = (traced ? data.story.entries : changes).filter(e => inFilter(e[2]))
    .sort((a, b) => b[1] - a[1] || b[0] - a[0]).slice(0, 120);
  for (const [, at, kind, verb, target, size, times, error] of entries) {
    const made = element('div', undefined, 'deed');
    const dot = element('i');
    dot.style.background = DOTS[kind] ?? DOTS.other;
    const words = element('span', `${verb} ${target}`, 'words');
    words.title = `${verb} ${target}`;
    if (error) words.append(element('span', ` · ${error}`, 'failed'));
    made.append(element('span', ago((data.t - at) / 1000), 'muted when'), dot, words,
      element('span', `${size ? bytes(size) : ''}${times > 1 ? ` ×${times}` : ''}`, 'muted'));
    parts.push(made);
  }
  if (!entries.length) parts.push(element('p', 'Nothing yet.', 'muted'));
  $('story-body').replaceChildren(...parts);
}

const KINDS = [['network', 'network'], ['local', 'other programs'], ['file', 'files'], ['pipe', 'pipes'], ['device', 'devices'], ['other', 'bookkeeping']];

function drawHolds() {
  const parts = [];
  if (!data.open) parts.push(element('p', 'Closed to you: only root mode can see what it holds open.', 'warning'));
  for (const [kind, title] of KINDS) {
    const found = new Map();
    for (const [, one, text] of data.files) if (one === kind) found.set(text, (found.get(text) ?? 0) + 1);
    if (!found.size) continue;
    parts.push(element('h3', `${title} (${[...found.values()].reduce((a, b) => a + b, 0)})`));
    for (const [text, times] of [...found].sort((a, b) => a[0].localeCompare(b[0]))) {
      const made = element('div', times > 1 ? `${text}  ×${times}` : text, 'held');
      made.title = text;
      parts.push(made);
    }
  }
  if (data.fileCount > data.files.length) parts.push(element('p', `and ${data.fileCount - data.files.length} more`, 'muted'));
  $('holds-body').replaceChildren(...parts);
}

function drawCourse() {
  const span = Math.max(samples.length ? data.t - samples[0][0] : 0, 60000);
  // When it started others.
  const marks = data.children.map(c => data.t - c[2] * 1000).filter(at => data.t - at < span);
  [...$('inspector').querySelectorAll('.course section')].forEach((box, n) => {
    const [, lines, format] = GRAPHS[n];
    const canvas = box.querySelector('canvas');
    const ratio = Math.min(devicePixelRatio, 2);
    canvas.width = canvas.clientWidth * ratio;
    canvas.height = canvas.clientHeight * ratio;
    const [width, height] = [canvas.clientWidth, canvas.clientHeight];
    const g = canvas.getContext('2d');
    g.setTransform(ratio, 0, 0, ratio, 0, 0);
    g.font = '10px ui-monospace, monospace';
    const most = Math.max(...samples.flatMap(s => lines.map(([i]) => s[i])), n === 0 ? 10 : 1);
    const x = at => width - (data.t - at) / span * width;
    g.fillStyle = 'rgba(255, 255, 255, 0.25)';
    for (const at of marks) g.fillRect(x(at), 0, 1, height);
    for (const [i, color] of lines) {
      g.beginPath();
      samples.forEach((s, k) => {
        const y = height - 2 - s[i] / most * (height - 14);
        if (k) g.lineTo(x(s[0]), y);
        else g.moveTo(x(s[0]), y);
      });
      g.strokeStyle = color;
      g.lineWidth = 1.3;
      g.stroke();
    }
    g.fillStyle = '#56678a';
    g.fillText(`top ${format(most === 1 ? 0 : most)}`, 2, 9);
    g.fillText(`−${ago(span / 1000)}`, 2, height - 2);
    const last = samples[samples.length - 1];
    box.querySelector('h2 span:last-child').textContent = last
      ? lines.map(([i, , name]) => `${name} ${format(last[i])}`.trim()).join(' · ') : '–';
  });
}

function render() {
  if (pid === null) return;
  drawTop();
  if (!data) return;
  if (tab === 'overview') {
    drawNow();
    drawStory();
    drawHolds();
    drawCourse();
    return;
  }
  const box = $(`page-${tab}`);
  if (tab === 'flame') {
    drawFlame(box, extra.flame, extra.unsampled, app.mode, () => { restart = true; delete extra.flame; poll(); });
    return;
  }
  // Only redrawn when something changed, so that it holds still.
  const state = JSON.stringify(extra[tab] ?? null);
  if (drawn[tab] === state) return;
  drawn[tab] = state;
  if (!extra[tab]) box.replaceChildren(element('p', 'reading…', 'muted'));
  else if (tab === 'map') drawMap(box, extra.map);
  else if (tab === 'relations') drawRelations(box, extra.relations, data, app.mode, inspect);
  else drawRights(box, extra.rights, pid);
}

addEventListener('resize', () => { drawn = {}; render(); });
