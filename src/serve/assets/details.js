// How much is shown: three levels, and a menu to switch single things.

import { app, $, element } from './stage.js';

export const LEVELS = ['calm', 'normal', 'everything'];

// Each thing has a name, a title and the level from which on it is shown.
const GROUPS = [
  ['programs', [
    ['names', 'names', 0], ['threads', 'threads of the selection', 0],
    ['processes', 'a tower per process', 1], ['windows', 'lit windows', 1], ['strips', 'service strips', 1],
    ['kernel', 'kernel threads', 1], ['ports', 'listening ports', 1], ['graphics', 'graphics rings', 1],
    ['pids', 'process IDs up close', 2], ['processio', 'drive traffic per process', 2],
    ['pinning', 'which core runs what', 2], ['totals', 'strip totals', 2],
  ]],
  ['movement', [
    ['network', 'network traffic', 0], ['hosts', 'other computers', 0], ['drive', 'drive traffic', 0],
    ['signals', 'signals', 0],
    ['talk', 'between programs', 1], ['streets', 'pipes & sockets', 1], ['files', 'files', 1],
    ['connections', 'open connections', 1], ['cpuwork', 'CPU work', 1], ['gpuwork', 'graphics work', 1],
    ['lifecycle', 'starts and ends', 1],
    ['services', 'what ports are for', 2],
  ]],
  ['machine', [
    ['cores', 'processor cores', 0], ['memory', 'memory ring', 0], ['devices', 'drives & network cards', 0],
    ['shares', 'memory shares', 1], ['filesystems', 'file systems', 1], ['sensors', 'temperatures', 1],
    ['power', 'graphics & battery', 1],
    ['coretime', 'where core time goes', 2], ['sleep', 'how deep cores sleep', 2], ['interrupts', 'interrupts', 2],
    ['usb', 'USB devices', 2], ['drivers', 'kernel drivers', 2],
  ]],
  ['panels', [
    ['ranking', 'busiest', 0], ['sparks', 'last minutes', 0], ['timeline', 'timeline', 0],
    ['coreload', 'processor bars', 1], ['readings', 'machine readings', 1], ['events', 'events', 1],
    ['legend', 'legend', 1],
  ]],
];

const ITEMS = GROUPS.flatMap(([, items]) => items);
const STORED = 'neops.details';
const preset = level => Object.fromEntries(ITEMS.map(([id, , from]) => [id, from <= level]));

app.show = preset(0);
try {
  // What was chosen last time; new things start as the calm level has them.
  const kept = JSON.parse(localStorage.getItem(STORED) ?? '{}');
  for (const [id] of ITEMS) if (typeof kept[id] === 'boolean') app.show[id] = kept[id];
} catch { /* Without storage the choice lasts until the page is closed. */ }

export const level = () => LEVELS.findIndex((_, i) => ITEMS.every(([id, , from]) => app.show[id] === (from <= i)));

let changed = () => {};

// The panels around the picture.
function panels() {
  for (const [id, box] of [['ranking', 'ranking-box'], ['sparks', 'sparks-box'], ['coreload', 'cores-box'],
    ['readings', 'readings-box'], ['events', 'events-box'], ['timeline', 'timeline']]) {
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
  try { localStorage.setItem(STORED, JSON.stringify(app.show)); } catch { /* See above. */ }
  changed(whole);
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
