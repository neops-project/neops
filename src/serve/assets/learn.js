// The tutorial: a guide beside the city, so that one can read and try at once.
// It watches what happens on the machine and on the page, and ticks off what
// has been done.

import { app, key, $, element, camera, controls, shift, view, HOME } from './stage.js';
import { programs } from './city.js';
import { allCorners } from './hud.js';
import { LESSONS, LAYERS, STATES } from './lessons.js';
import { inspect } from './inspect.js';
import { SIMULATORS } from './sims.js';

const STORED = 'neops.learn';
let progress = { chapter: 'start', done: {}, open: false };
try {
  Object.assign(progress, JSON.parse(localStorage.getItem(STORED) ?? '{}'));
} catch { /* A broken or missing store means a fresh start. */ }
const keep = () => {
  try { localStorage.setItem(STORED, JSON.stringify(progress)); } catch { /* Then it is not kept. */ }
};

let data = null;
let timer = null;
// What changes with every look: functions that bring parts up to date.
let updates = [];
// What has been there since the chapter was opened, for steps that wait for
// something to end.
let seen = new Set();
let turned = false;
let searched = false;
let layer = null;
// The simulators of the open chapter.
let sims = {};
// Processor shares and rates come from the difference of two looks.
let ticks = new Map();
let shares = new Map();
let rates = {};
let last = null;

// Everything that can be ticked off, by chapter.
const goals = lesson => lesson.steps.flatMap(step => [step.task, step.quiz].filter(Boolean).map(g => `${lesson.id}.${g.id}`));
const finished = lesson => goals(lesson).every(id => progress.done[id]);

const context = {
  app,
  get machine() { return data.machine; },
  find: wanted => data.processes.filter(wanted),
  sim: name => sims[name]?.state(),
  cpu: p => shares.get(p.pid) ?? 0,
  rate: name => rates[name] ?? 0,
  turned: () => turned,
  searched: () => searched,
  fromAbove: () => camera.position.clone().sub(controls.target).normalize().y > 0.97,
  // True once something that was there, a count above zero, is gone again.
  sawBefore(name, count) {
    if (count) seen.add(name);
    return !count && seen.has(name);
  },
  inspect: (pid, page) => inspect(pid, true, page),
};

// Text with `code` and **strong** marked.
function rich(tag, text, className) {
  const made = element(tag, undefined, className);
  const filled = text.replace('$init', data?.machine.init ?? 'the first process');
  for (const part of filled.split(/(`[^`]+`|\*\*[^*]+\*\*)/)) {
    if (part.startsWith('`')) made.append(element('code', part.slice(1, -1)));
    else if (part.startsWith('**')) made.append(element('strong', part.slice(2, -2)));
    else if (part) made.append(part);
  }
  return made;
}

// Replaces what is shown only when it changed, so that nothing flickers.
function steady(box, state, build) {
  if (box.dataset.state === state) return;
  box.dataset.state = state;
  box.replaceChildren(...build());
}

function commands(step) {
  const box = element('div');
  updates.push(() => {
    const run = typeof step.run === 'function' ? step.run(context) : step.run;
    const lines = [run].flat();
    steady(box, lines.join('\n'), () => lines.map(line => {
      const made = element('div', undefined, 'cmd');
      const copy = element('button', 'copy');
      copy.onclick = async () => {
        try {
          await navigator.clipboard.writeText(line);
          copy.textContent = 'copied';
        } catch { copy.textContent = 'select it'; }
        setTimeout(() => { copy.textContent = 'copy'; }, 1500);
      };
      made.append(element('code', line), copy);
      return made;
    }));
  });
  return box;
}

function layers() {
  const box = element('div', undefined, 'layers');
  const about = element('div', undefined, 'about');
  const chip = one => {
    const button = element('button', one.name);
    button.onclick = () => {
      layer = one;
      for (const other of box.querySelectorAll('button.layer')) other.classList.toggle('on', other === button);
      about.dataset.state = '';
      update();
    };
    button.className = 'layer';
    return button;
  };
  for (const one of LAYERS) {
    if (one.parts) {
      const kernel = element('div', undefined, 'kernel');
      kernel.append(element('div', one.name, 'muted'), ...one.parts.map(chip));
      box.append(kernel);
    } else box.append(chip(one));
  }
  box.append(about);
  updates.push(() => {
    if (!layer) return;
    const live = layer.live?.(context) ?? '';
    steady(about, `${layer.name} ${live}`, () => {
      const parts = [rich('p', `**${layer.name}**: ${layer.text}`)];
      if (live) parts.push(element('p', `On this machine now: ${live}.`, 'muted'));
      const chapter = LESSONS.find(l => l.id === layer.chapter);
      if (chapter) {
        const go = element('button', `chapter: ${chapter.title} →`);
        go.onclick = () => open(chapter.id);
        parts.push(go);
      }
      return parts;
    });
  });
  return box;
}

function states(step) {
  const box = element('div', undefined, 'states');
  const boxes = STATES.map(([letter, name, meaning]) => {
    const made = element('div', undefined, 'state');
    made.append(element('b', `${letter}  ${name}`), element('span', meaning, 'muted'));
    box.append(made);
    return [letter, made];
  });
  updates.push(() => {
    const now = step.state?.(context);
    for (const [letter, made] of boxes) made.classList.toggle('now', letter === now);
  });
  return box;
}

function meters(step) {
  const box = element('div');
  updates.push(() => {
    const list = step.meters(context);
    while (box.children.length > list.length) box.lastChild.remove();
    while (box.children.length < list.length) {
      const made = element('div', undefined, 'meter');
      const line = element('div');
      line.append(element('span'), element('span', '', 'muted'));
      const bar = element('div', undefined, 'bar');
      bar.append(element('i'));
      made.append(line, bar);
      box.append(made);
    }
    list.forEach(({ label, share, text }, n) => {
      const [line, bar] = box.children[n].children;
      line.children[0].textContent = label;
      line.children[1].textContent = text;
      bar.firstChild.style.width = `${Math.min(share, 1) * 100}%`;
    });
  });
  return box;
}

function live(step) {
  const box = element('dl');
  updates.push(() => {
    const rows = step.live(context);
    steady(box, JSON.stringify(rows), () => rows.flatMap(([name, value]) => [element('dt', name), element('dd', value)]));
  });
  return box;
}

function buttons(step) {
  const box = element('div', undefined, 'buttons');
  const made = step.buttons.map(one => {
    const button = element('button', one.label);
    button.onclick = () => one.go(context);
    box.append(button);
    return [one, button];
  });
  updates.push(() => {
    for (const [one, button] of made) button.hidden = !one.show(context);
  });
  return box;
}

function task(lesson, step) {
  const id = `${lesson.id}.${step.task.id}`;
  const box = element('div', undefined, 'task');
  const result = element('div', undefined, 'result');
  box.append(rich('div', step.task.text, 'what'), result);
  box.classList.toggle('done', Boolean(progress.done[id]));
  updates.push(() => {
    const found = step.task.done(context);
    if (!found) return;
    // The result stays as it was last seen.
    steady(result, found, () => [rich('span', found)]);
    if (!progress.done[id]) {
      progress.done[id] = true;
      keep();
      contents();
    }
    box.classList.add('done');
  });
  return box;
}

function quiz(lesson, { id: name, q, a, right, why }) {
  const id = `${lesson.id}.${name}`;
  const box = element('div', undefined, 'quiz');
  const answer = element('div', undefined, 'why');
  box.append(rich('p', q));
  const choices = a.map((text, n) => {
    const button = element('button', text);
    button.onclick = () => {
      for (const other of choices) other.classList.remove('right', 'wrong');
      button.classList.add(n === right ? 'right' : 'wrong');
      answer.replaceChildren(rich('p', n === right ? `Right. ${why}` : 'Not quite. Think again and try another.'));
      if (n === right) {
        progress.done[id] = true;
        keep();
        contents();
      }
    };
    box.append(button);
    return button;
  });
  // Answered before.
  if (progress.done[id]) {
    choices[right].classList.add('right');
    answer.replaceChildren(rich('p', why));
  }
  box.append(answer);
  return box;
}

function drawStep(lesson, step) {
  const box = element('section', undefined, 'step');
  if (step.title) box.append(element('h3', step.title));
  if (step.text) {
    const text = element('div');
    updates.push(() => {
      const lines = typeof step.text === 'function' ? step.text(context) : step.text;
      steady(text, lines.join('\n') + data.machine.init, () => lines.map(line => rich('p', line)));
    });
    box.append(text);
  }
  if (step.diagram === 'layers') box.append(layers());
  if (step.sim) {
    sims[step.sim] = SIMULATORS[step.sim](update);
    box.append(sims[step.sim].box);
  }
  if (step.run) box.append(commands(step));
  if (step.task) box.append(task(lesson, step));
  if (step.diagram === 'states') box.append(states(step));
  if (step.meters) box.append(meters(step));
  if (step.live) box.append(live(step));
  if (step.buttons) box.append(buttons(step));
  if (step.quiz) box.append(quiz(lesson, step.quiz));
  return box;
}

// The chapter numbers with what is finished, and the overall count.
function contents() {
  const total = LESSONS.flatMap(goals);
  $('learn-progress').textContent = `${total.filter(id => progress.done[id]).length} of ${total.length} done`;
  LESSONS.forEach((lesson, n) => {
    const button = $('learn-chapters').children[n];
    button.classList.toggle('on', lesson.id === progress.chapter);
    button.classList.toggle('done', finished(lesson));
  });
}

function open(id) {
  const lesson = LESSONS.find(l => l.id === id) ?? LESSONS[0];
  progress.chapter = lesson.id;
  keep();
  updates = [];
  seen = new Set();
  sims = {};
  turned = false;
  searched = false;
  layer = null;
  const n = LESSONS.indexOf(lesson);
  const body = $('learn-body');
  body.replaceChildren(element('h2', `${n + 1}. ${lesson.title}`), ...lesson.steps.map(step => drawStep(lesson, step)));
  const next = element('div', undefined, 'buttons');
  for (const [other, text] of [[LESSONS[n - 1], '← back'], [LESSONS[n + 1], `next: ${LESSONS[n + 1]?.title} →`]]) {
    if (!other) continue;
    const button = element('button', text);
    button.onclick = () => open(other.id);
    next.append(button);
  }
  body.append(next);
  body.scrollTop = 0;
  contents();
  update();
}

function update() {
  if (!data) return;
  for (const one of updates) one();
}

async function poll() {
  if (document.hidden) return;
  let found;
  try {
    const answer = await fetch(`/learn?k=${encodeURIComponent(key)}`);
    if (!answer.ok) return;
    found = await answer.json();
  } catch { return; }
  const now = performance.now();
  const seconds = last && (now - last.at) / 1000;
  const next = new Map();
  shares = new Map();
  for (const p of found.processes) {
    next.set(p.pid, p.ticks);
    if (seconds && ticks.has(p.pid)) shares.set(p.pid, Math.max(p.ticks - ticks.get(p.pid), 0) / seconds);
  }
  ticks = next;
  if (seconds) rates = { switches: (found.machine.switches - last.switches) / seconds };
  last = { at: now, switches: found.machine.switches };
  data = found;
  update();
}

export function setLearning(on) {
  app.learning = on;
  progress.open = on;
  keep();
  $('learn').hidden = !on;
  $('learn-button').classList.toggle('on', on);
  document.body.classList.toggle('learning', on);
  // The city and whatever draws to fit make room.
  shift();
  dispatchEvent(new Event('resize'));
  if (programs.size) view(HOME, allCorners());
  clearInterval(timer);
  if (!on) return;
  open(progress.chapter);
  poll();
  timer = setInterval(poll, 1000);
}

LESSONS.forEach((lesson, n) => {
  const button = element('button', `${n + 1}`);
  button.title = lesson.title;
  button.onclick = () => open(lesson.id);
  $('learn-chapters').append(button);
});
$('learn-button').onclick = () => setLearning(!app.learning);
$('learn-close').onclick = () => setLearning(false);
$('learn-reset').onclick = () => {
  progress.done = {};
  open(progress.chapter);
};
addEventListener('keydown', event => {
  if (event.ctrlKey || event.metaKey || event.altKey || event.target.tagName === 'INPUT') return;
  if (event.key.toLowerCase() === 'l') setLearning(!app.learning);
});
// Turning means that the view was taken and moved, not merely clicked.
let held = null;
controls.addEventListener('start', () => { held = camera.position.clone(); });
controls.addEventListener('end', () => {
  if (held && camera.position.distanceTo(held) > 3) turned = true;
});
$('search').addEventListener('input', () => { if ($('search').value.trim()) searched = true; });
// What the user does on the page shows right away.
addEventListener('pointerup', () => setTimeout(update, 150));
addEventListener('keyup', () => setTimeout(update, 150));
if (progress.open) setLearning(true);
