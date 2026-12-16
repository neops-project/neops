// The panels: fold them, close them, enlarge them and drag their edges. What
// was arranged is kept in this browser.

import { app, $, element } from './stage.js';
import { setShown } from './details.js';
import { bare } from './hud.js';

const STORED = 'neops.layout';
const layout = { folded: {}, closed: {}, sizes: {} };
try {
  Object.assign(layout, JSON.parse(localStorage.getItem(STORED) ?? '{}'));
} catch { /* A broken or missing store means the usual layout. */ }
const keep = () => {
  try { localStorage.setItem(STORED, JSON.stringify(layout)); } catch { /* Then it is not kept. */ }
};
// Whatever draws to fit draws again.
const settled = () => dispatchEvent(new Event('resize'));
const between = (value, low, high) => Math.round(Math.min(Math.max(value, low), Math.max(high, low)));

const button = (text, title, act) => {
  const made = element('button', text);
  made.title = title;
  made.setAttribute('aria-label', title);
  made.onclick = act;
  return made;
};

// An edge to drag. `start()` is called when it is taken and returns what to do
// with the distance moved; `usual()` undoes all dragging of this edge.
function grip(className, start, usual) {
  const made = element('div', undefined, `grip ${className}`);
  made.title = 'drag to resize · double-click for the usual size';
  made.addEventListener('pointerdown', event => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    made.setPointerCapture(event.pointerId);
    const move = start();
    const [x, y] = [event.clientX, event.clientY];
    const moving = e => move(e.clientX - x, e.clientY - y);
    made.addEventListener('pointermove', moving);
    made.addEventListener('lostpointercapture', () => {
      made.removeEventListener('pointermove', moving);
      keep();
      settled();
    }, { once: true });
  });
  made.addEventListener('dblclick', () => {
    usual();
    keep();
    settled();
  });
  return made;
}

// ---------------------------------------------------------------------- city

// name: the element it sizes, which way it grows, its limits and its variable.
const EDGES = {
  left: ['left', 'x', 1, 190, 520, '--left'],
  card: ['card', 'x', -1, 280, 720, '--card'],
  guide: ['learn', 'x', -1, 300, 760, '--guide'],
  klog: ['klog-box', 'x', -1, 240, 800, '--klog'],
  history: ['timeline', 'y', -1, 44, 260, '--history'],
};
const root = document.documentElement;
const apply = name => {
  const [, , , , , variable] = EDGES[name];
  if (layout.sizes[name]) root.style.setProperty(variable, `${layout.sizes[name]}px`);
  else root.style.removeProperty(variable);
};

for (const [name, [id, way, sign, low, high]] of Object.entries(EDGES)) {
  const edge = grip(`edge grip-${way}`, () => {
    const from = way === 'x' ? $(id).offsetWidth : $(id).offsetHeight;
    return (dx, dy) => {
      const most = way === 'x' ? Math.min(high, innerWidth * 0.6) : Math.min(high, innerHeight * 0.4);
      layout.sizes[name] = between(from + sign * (way === 'x' ? dx : dy), low, most);
      apply(name);
    };
  }, () => { delete layout.sizes[name]; apply(name); });
  edge.id = `grip-${name}`;
  document.body.append(edge);
  apply(name);
}

function fold(panel) {
  const made = button('', 'fold away or open', () => {
    layout.folded[panel.id] = !layout.folded[panel.id];
    keep();
    show();
  });
  const show = () => {
    panel.classList.toggle('folded', Boolean(layout.folded[panel.id]));
    made.textContent = layout.folded[panel.id] ? '+' : '–';
  };
  show();
  return made;
}

const BOXES = [
  ['ranking-box', 'ranking'], ['sparks-box', 'sparks'], ['cores-box', 'coreload'],
  ['readings-box', 'readings'], ['events-box', 'events'], ['klog-box', 'klog'],
];
for (const [id, shown] of BOXES) {
  const panel = $(id);
  const tools = element('div', undefined, 'tools');
  tools.append(fold(panel), button('×', 'close (open again under “panels”)', () => setShown(shown, false)));
  panel.append(tools);
  panel.classList.add('panel');
  // The last one takes what is left, and the kernel's box stands alone.
  if (id === 'events-box' || id === 'klog-box') continue;
  const sized = `height:${id}`;
  const set = () => { panel.style.height = layout.sizes[sized] ? `${layout.sizes[sized]}px` : ''; };
  panel.after(grip('grip-row', () => {
    const from = panel.offsetHeight;
    return (_, dy) => {
      layout.sizes[sized] = between(from + dy, 40, innerHeight * 0.7);
      set();
    };
  }, () => { delete layout.sizes[sized]; set(); }));
  set();
}
// Before the clock, which takes a line of its own.
$('clock').before(button('×', 'close the timeline', () => setShown('timeline', false)));
document.querySelector('footer').append(button('×', 'close the legend', () => setShown('legend', false)));

// ------------------------------------------------------------- the panel menu

const LIST = [
  ['ranking', 'busiest'], ['sparks', 'last minutes'], ['coreload', 'processor bars'], ['readings', 'machine readings'],
  ['events', 'events'], ['klog', 'kernel messages'], ['timeline', 'timeline'], ['legend', 'legend'],
];
const menu = element('div', undefined, '');
menu.id = 'panels-menu';
menu.hidden = true;
document.body.append(menu);

function reset() {
  for (const name of ['folded', 'closed', 'sizes']) layout[name] = {};
  keep();
  Object.keys(EDGES).forEach(apply);
  for (const [id] of BOXES) {
    $(id).style.height = '';
    $(id).classList.remove('folded');
    $(id).querySelector(':scope > .tools button').textContent = '–';
  }
  tidy();
  settled();
}

function fill() {
  const lines = LIST.map(([id, name]) => {
    const line = element('label');
    const box = element('input');
    box.type = 'checkbox';
    box.checked = Boolean(app.show[id]);
    box.disabled = id === 'klog' && app.mode !== 'root';
    box.onchange = () => setShown(id, box.checked);
    line.append(box, document.createTextNode(name));
    return line;
  });
  menu.replaceChildren(element('h2', 'panels'), ...lines,
    button('hide or show all · P', 'key P', () => { bare(); toggle(false); }),
    button('usual layout', 'open everything that was folded or closed, and undo all resizing', () => { reset(); toggle(false); }));
}

function toggle(open = menu.hidden) {
  if (open) fill();
  menu.hidden = !open;
  // Under its button.
  if (open) menu.style.left = `${Math.min($('panel').getBoundingClientRect().left, innerWidth - menu.offsetWidth - 8)}px`;
  $('panel').classList.toggle('on', open);
}
$('panel').onclick = () => toggle();
$('scene').addEventListener('pointerdown', () => toggle(false));
$('choose').addEventListener('click', () => toggle(false));

// ----------------------------------------------------------------- inspector

// The rows of panels of the inspector, their page and their usual widths.
const ROWS = [
  ['middle', '#page-overview .middle', 'overview', [1, 1.25, 0.8]],
  ['course', '#page-overview .course', 'overview', [1, 1, 1, 1]],
  ['map', '#page-map', 'map', [0.8, 0.7, 1.2]],
  ['relations', '#page-relations', 'relations', [0.7, 1.6]],
  ['rights', '#page-rights', 'rights', [1, 1, 1, 1.1]],
  ['flame', '#page-flame', 'flame', [3, 1]],
];
const panelsOf = row => [...row.querySelectorAll(':scope > section')];
const titleOf = section => (section.querySelector(':scope > h2')?.firstChild?.textContent ?? 'flame graph').replace(', last minutes', '');

// Gives a new panel its buttons and its edge.
function dress(row, name, section, at) {
  section.classList.add('panel');
  const tools = element('div', undefined, 'tools');
  tools.append(
    button('⤢', 'fill the page with this panel, or go back', () => { section.classList.toggle('big'); settled(); }),
    button('×', 'close this panel', () => {
      section.classList.remove('big');
      layout.closed[`${name}:${at}`] = titleOf(section);
      keep();
      tidy();
      settled();
    }),
  );
  const edge = grip('grip-col', () => {
    const shown = panelsOf(row).filter(s => !s.hidden);
    const widths = shown.map(s => s.offsetWidth);
    const mine = shown.indexOf(section);
    const all = panelsOf(row);
    return dx => {
      const both = widths[mine] + widths[mine + 1];
      const next = [...widths];
      next[mine] = between(widths[mine] + dx, 110, both - 110);
      next[mine + 1] = both - next[mine];
      const weights = layout.sizes[name] ?? [];
      // In pixels for all that are open, so that the others stay as they are.
      shown.forEach((s, i) => { weights[all.indexOf(s)] = next[i] / 100; });
      layout.sizes[name] = weights;
      tidy();
    };
  }, () => { delete layout.sizes[name]; tidy(); });
  section.append(tools, edge);
}

function arrange([name, selector, , usual]) {
  const row = $('inspector').querySelector(selector);
  if (!row) return;
  const all = panelsOf(row);
  if (!all.length) return;
  all.forEach((section, at) => {
    if (!section.querySelector(':scope > .tools')) dress(row, name, section, at);
    const closed = `${name}:${at}` in layout.closed;
    if (section.hidden !== closed) section.hidden = closed;
  });
  const shown = all.filter(s => !s.hidden);
  const weights = layout.sizes[name];
  if (weights || shown.length < all.length) {
    row.style.setProperty('--cols', shown.map(s => {
      const at = all.indexOf(s);
      return `minmax(0, ${weights?.[at] ?? usual[at] ?? 1}fr)`;
    }).join(' '));
  } else row.style.removeProperty('--cols');
  all.forEach(s => s.classList.toggle('last', s === shown[shown.length - 1]));
  // A row of the overview with nothing in it gives its room to the other.
  if (!row.classList.contains('page')) row.hidden = !shown.length;
}

// Between the upper panels of the overview and its graphs.
function graphs() {
  const page = $('inspector').querySelector('#page-overview');
  const course = page?.querySelector('.course');
  if (!course) return;
  const height = course.hidden ? 0 : layout.sizes.graphs;
  if (height === undefined) page.style.removeProperty('--graphs');
  else page.style.setProperty('--graphs', `${height}px`);
  if (page.querySelector(':scope > .grip-rows')) return;
  page.append(grip('grip-rows', () => {
    const from = course.offsetHeight;
    return (_, dy) => {
      layout.sizes.graphs = between(from - dy, 70, innerHeight * 0.6);
      graphs();
    };
  }, () => { delete layout.sizes.graphs; graphs(); }));
}

// What is closed on this page, to open again.
function closedChips() {
  const nav = $('inspector').querySelector('nav');
  if (!nav) return;
  const names = ROWS.filter(r => r[2] === app.page).map(r => r[0]);
  const here = Object.entries(layout.closed).filter(([id]) => names.includes(id.split(':')[0]));
  const changed = here.length || names.some(n => layout.sizes[n]) || (app.page === 'overview' && layout.sizes.graphs);
  let box = nav.querySelector('.closed');
  if (!box) {
    box = element('span', undefined, 'closed');
    nav.append(box);
  }
  // Replaced only when it changed: replacing is seen as a change itself.
  const state = JSON.stringify([here, Boolean(changed)]);
  if (box.dataset.state === state) return;
  box.dataset.state = state;
  box.replaceChildren(...here.map(([id, title]) => button(`+ ${title}`, 'open this panel again', () => {
    delete layout.closed[id];
    keep();
    tidy();
    settled();
  })));
  if (changed) {
    box.append(button('usual layout', 'open the panels of this page and undo their resizing', () => {
      for (const [id] of here) delete layout.closed[id];
      for (const name of names) delete layout.sizes[name];
      if (app.page === 'overview') delete layout.sizes.graphs;
      keep();
      tidy();
      settled();
    }));
  }
}

function tidy() {
  ROWS.forEach(arrange);
  graphs();
  closedChips();
}
// The inspector builds its pages anew as it learns more.
new MutationObserver(tidy).observe($('inspector'), { childList: true, subtree: true });
$('inspector').addEventListener('page', tidy);
