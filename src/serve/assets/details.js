// How much is shown: three levels, and a menu to switch single things. Some
// things exist only in root mode or only in user mode.

import { app, $, element } from './stage.js';

export const LEVELS = ['calm', 'normal', 'everything'];

// Each thing has a name, a title, the level from which on it is shown, and the
// mode it needs if it does not exist in both.
const GROUPS = [
  ['programs', [
    ['names', 'names', 0], ['threads', 'threads of the selection', 0],
    ['closed', 'grey what is closed to you', 0, 'user'], ['owners', 'red edge on what runs as root', 0, 'root'],
    ['processes', 'a tower per process', 1], ['windows', 'lit windows', 1], ['strips', 'service strips', 1],
    ['kernel', 'kernel threads', 1], ['ports', 'listening ports', 1], ['graphics', 'graphics rings', 1],
    ['pids', 'process IDs up close', 2], ['processio', 'drive traffic per process', 2],
    ['pinning', 'which core runs what', 2], ['totals', 'strip totals', 2],
  ]],
  ['movement', [
    ['network', 'network traffic', 0], ['hosts', 'other computers', 0], ['drive', 'drive traffic', 0],
    ['signals', 'signals', 0, 'root'],
    ['talk', 'between programs', 1], ['streets', 'pipes & sockets', 1], ['files', 'files', 1],
    ['connections', 'open connections', 1], ['cpuwork', 'CPU work', 1], ['gpuwork', 'graphics work', 1],
    ['lifecycle', 'starts and ends', 1, 'root'],
    ['services', 'what ports are for', 2],
  ]],
  ['machine', [
    ['cores', 'processor cores', 0], ['memory', 'memory ring', 0], ['devices', 'drives & network cards', 0],
    ['shares', 'memory shares', 1], ['filesystems', 'file systems', 1], ['sensors', 'temperatures', 1],
    ['power', 'graphics & battery', 1],
    ['coretime', 'where core time goes', 2], ['sleep', 'how deep cores sleep', 2], ['interrupts', 'interrupts', 2],
    ['usb', 'USB devices', 2], ['drivers', 'kernel drivers', 2],
    ['cpupower', 'processor power in watts', 1, 'root'],
  ]],
  ['panels', [
    ['ranking', 'busiest', 0], ['sparks', 'last minutes', 0], ['timeline', 'timeline', 0],
    ['coreload', 'processor bars', 1], ['readings', 'machine readings', 1], ['events', 'events', 1],
    ['legend', 'legend', 1], ['klog', 'kernel messages', 1, 'root'],
  ]],
];

const ITEMS = GROUPS.flatMap(([, items]) => items);
const STORED = 'neops.details';
// The server tells the mode; until then neither kind of thing is there.
const available = ([, , , needs]) => !needs || needs === app.mode;
const preset = level => Object.fromEntries(ITEMS.map(item => [item[0], available(item) && item[2] <= level]));

app.show = preset(0);

export const level = () => LEVELS.findIndex((_, i) =>
  ITEMS.filter(available).every(([id, , from]) => app.show[id] === (from <= i)));

// Each mode remembers its own choice.
export function setMode(mode) {
  app.mode = mode;
  Object.assign(app.show, preset(0));
  try {
    // What was chosen last time; new things start as the calm level has them.
    const kept = JSON.parse(localStorage.getItem(`${STORED}.${mode}`) ?? '{}');
    for (const item of ITEMS) if (available(item) && typeof kept[item[0]] === 'boolean') app.show[item[0]] = kept[item[0]];
  } catch { /* Without storage the choice lasts until the page is closed. */ }
  for (const box of $('menu').querySelectorAll('input')) {
    const needs = ITEMS.find(item => item[0] === box.dataset.id)[3];
    box.disabled = Boolean(needs) && needs !== mode;
    box.parentElement.classList.toggle('off', box.disabled);
    box.parentElement.title = !box.disabled ? '' : needs === 'root' ? 'root mode only: start neops with sudo' : 'user mode only';
  }
  apply(false);
}

let changed = () => {};
// While the tour shows things, what is shown is not the user's choice and is
// not kept.
let lent = false;

export function setShown(id, on) {
  app.show[id] = on;
  apply(false);
}

// The panels around the picture.
function panels() {
  for (const [id, box] of [['ranking', 'ranking-box'], ['sparks', 'sparks-box'], ['coreload', 'cores-box'],
    ['readings', 'readings-box'], ['events', 'events-box'], ['timeline', 'timeline'], ['klog', 'klog-box']]) {
    $(box).hidden = !app.show[id];
  }
  document.querySelector('footer').hidden = !app.show.legend;
  document.body.style.setProperty('--foot', app.show.legend ? '28px' : '0px');
  document.body.style.setProperty('--line', app.show.timeline ? '60px' : '0px');
}

// `whole` tells that a level was chosen, after which the view is set anew.
function apply(whole) {
  panels();
  for (const [i, button] of [...$('levels').children].entries()) button.classList.toggle('on', level() === i);
  for (const box of $('menu').querySelectorAll('input')) box.checked = app.show[box.dataset.id];
  try { if (app.mode && !lent) localStorage.setItem(`${STORED}.${app.mode}`, JSON.stringify(app.show)); } catch { /* See above. */ }
  changed(whole);
}

// The calm level and these things besides, for the tour; `null` gives back
// what the user had chosen.
let chosen = null;

export function lend(ids) {
  if (ids === null) {
    if (chosen) Object.assign(app.show, chosen);
    chosen = null;
    lent = false;
    apply(false);
    return;
  }
  chosen ??= { ...app.show };
  lent = true;
  Object.assign(app.show, preset(0));
  for (const item of ITEMS) if (available(item) && ids.includes(item[0])) app.show[item[0]] = true;
  apply(false);
}

export function setLevel(i) {
  Object.assign(app.show, preset(i));
  apply(true);
}

export function toggleMenu(open = $('menu').hidden) {
  $('menu').hidden = !open;
  $('choose').classList.toggle('on', open);
}

export function setUpDetails(onChange) {
  LEVELS.forEach((name, i) => {
    const button = element('button', name);
    button.title = `key ${i + 1}`;
    button.onclick = () => setLevel(i);
    $('levels').append(button);
  });
  for (const [title, items] of GROUPS) {
    // Those have a menu of their own.
    if (title === 'panels') continue;
    const column = element('div');
    column.append(element('h2', title));
    for (const [id, text, from] of items) {
      const line = element('label', undefined, `from-${from}`);
      const box = element('input');
      box.type = 'checkbox';
      box.dataset.id = id;
      box.onchange = () => {
        app.show[id] = box.checked;
        apply(false);
      };
      line.append(box, document.createTextNode(text));
      column.append(line);
    }
    $('menu').append(column);
  }
  $('choose').onclick = () => toggleMenu();
  $('scene').addEventListener('pointerdown', () => toggleMenu(false));
  changed = onChange;
  apply(false);
}
