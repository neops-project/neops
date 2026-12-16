// The simulators of the tutorial: textbook algorithms one can play with. Each
// returns what to put on the page and `state()`, which the tasks look at.

import { element } from './stage.js';
import {
  SCHEDULERS, schedule, REPLACERS, replace,
  deadlockStart, deadlockStep, deadlocked, raceStart, raceStep,
} from './algorithms.js';

// Told apart by their names too, never by colour alone.
const COLOURS = ['#338ced', '#e76624', '#00a888', '#d28e05', '#e24d8b', '#0aac23'];

const row = (...parts) => {
  const made = element('div', undefined, 'sim-row');
  made.append(...parts);
  return made;
};
const button = (text, act, title) => {
  const made = element('button', text);
  if (title) made.title = title;
  made.onclick = act;
  return made;
};
// Buttons of which the chosen one is lit.
const choice = (options, chosen, pick) => options.map(([value, text]) => {
  const made = button(text, () => pick(value));
  made.classList.toggle('on', value === chosen);
  return made;
});
// A field whose keys are not taken for shortcuts of the page.
function field(value, label, change, type = 'number') {
  const made = element('input');
  made.type = type;
  made.value = value;
  made.setAttribute('aria-label', label);
  made.addEventListener('keydown', event => event.stopPropagation());
  made.addEventListener('change', () => change(made.value));
  return made;
}
const within = (value, low, high, otherwise) => {
  const n = Math.round(Number(value));
  return Number.isFinite(n) && value !== '' ? Math.min(Math.max(n, low), high) : otherwise;
};
const table = rows => {
  const made = element('table');
  made.append(...rows.map((cells, n) => {
    const line = element('tr');
    line.append(...cells.map(cell => {
      if (cell instanceof HTMLElement) {
        const holder = element(n ? 'td' : 'th');
        holder.append(cell);
        return holder;
      }
      return element(n ? 'td' : 'th', String(cell));
    }));
    return line;
  }));
  return made;
};
const number = value => (Math.round(value * 100) / 100).toString();

// One value for each of a few options, as bars from zero.
function compare(title, entries, chosen) {
  const most = Math.max(...entries.map(e => e[2]), 1e-9);
  const made = element('div', undefined, 'compare');
  made.append(element('div', title, 'muted'));
  for (const [id, name, value] of entries) {
    const line = element('div', undefined, id === chosen ? 'on' : '');
    const bar = element('i');
    bar.style.width = `${(value / most) * 100}%`;
    const track = element('span');
    track.append(bar);
    line.append(element('span', name), track, element('b', number(value)));
    made.append(line);
  }
  return made;
}

// ---------------------------------------------------------------- scheduling

const SETS = {
  'one long job first': [[0, 12, 1], [0, 3, 2], [0, 3, 3]],
  'arriving one by one': [[0, 8, 3], [1, 4, 1], [2, 9, 4], [3, 5, 2]],
};
const made = rows => rows.map(([arrival, burst, priority]) => ({ arrival, burst, priority }));

function scheduler(changed) {
  let algorithm = 'fcfs';
  let quantum = 4;
  let jobs = made(SETS['one long job first']);
  const box = element('div', undefined, 'sim');
  const named = () => jobs.map((job, i) => ({ name: `P${i + 1}`, ...job }));
  const run = which => schedule(named(), which, quantum);

  function draw() {
    const result = run(algorithm);
    const end = result.slices[result.slices.length - 1].end;

    const pick = row(...choice(SCHEDULERS, algorithm, value => { algorithm = value; redraw(); }));
    if (algorithm === 'rr') {
      pick.append(element('span', 'quantum', 'muted'), field(quantum, 'quantum', value => { quantum = within(value, 1, 30, quantum); redraw(); }));
    }

    const inputs = jobs.map((job, i) => {
      const edit = (key, low, high, label) => field(job[key], `P${i + 1} ${label}`, value => { job[key] = within(value, low, high, job[key]); redraw(); });
      const name = element('span', `P${i + 1}`, 'job');
      name.style.borderColor = COLOURS[i];
      return [name, edit('arrival', 0, 40, 'arrives at'), edit('burst', 1, 30, 'needs'), edit('priority', 1, 9, 'priority')];
    });
    const sizes = row(
      button('+ job', () => { if (jobs.length < COLOURS.length) { jobs.push({ arrival: 0, burst: 4, priority: 5 }); redraw(); } }),
      button('− job', () => { if (jobs.length > 1) { jobs.pop(); redraw(); } }),
      ...Object.keys(SETS).map(name => button(name, () => { jobs = made(SETS[name]); redraw(); })),
    );

    const chart = element('div', undefined, 'gantt');
    for (const slice of result.slices) {
      const part = element('div', slice.name ?? '', slice.name ? '' : 'idle');
      part.style.flexGrow = slice.end - slice.start;
      if (slice.name) part.style.background = COLOURS[slice.job];
      part.title = `${slice.name ?? 'nothing to run'}: ${slice.start} to ${slice.end}`;
      chart.append(part);
    }
    const scale = row(element('span', '0', 'muted'), element('span', `time ${end}`, 'muted'));
    scale.classList.add('scale');

    const waits = table([
      ['job', 'waiting', 'turnaround', 'response'],
      ...result.results.map(r => [r.name, r.waiting, r.turnaround, r.response]),
      ['average', number(result.waiting), number(result.turnaround), number(result.response)],
    ]);
    const all = compare('average waiting, by algorithm', SCHEDULERS.map(([id, name]) => [id, name, run(id).waiting]), algorithm);

    box.replaceChildren(
      pick,
      table([['job', 'arrives', 'needs', 'priority'], ...inputs]),
      sizes,
      chart,
      scale,
      waits,
      all,
      element('div', 'For priority, the smaller number goes first.', 'muted'),
    );
  }
  function redraw() {
    draw();
    changed();
  }
  draw();
  return {
    box,
    state: () => ({ algorithm, quantum, jobs, result: run(algorithm), of: run }),
  };
}

// ------------------------------------------------------------ page replacement

const STRINGS = {
  'Belady’s string': '123412512345',
  'textbook': '70120304230321201701',
  'a loop': '1234512345123',
};

function paging(changed) {
  let algorithm = 'fifo';
  let frames = 3;
  let text = STRINGS.textbook;
  const box = element('div', undefined, 'sim');
  const references = () => [...text].map(Number);
  const run = (which, count) => replace(references(), count, which);

  function draw() {
    const result = run(algorithm, frames);
    const input = field(text, 'page references', value => {
      const digits = value.replace(/\D/g, '').slice(0, 40);
      if (digits) text = digits;
      redraw();
    }, 'text');
    input.className = 'wide';

    const grid = element('div', undefined, 'pages');
    const line = (label, cells) => {
      const made = element('div');
      made.append(element('b', label, 'muted'), ...cells);
      return made;
    };
    grid.append(line('asked', result.steps.map(s => element('span', String(s.page), 'ref'))));
    for (let f = 0; f < frames; f++) {
      grid.append(line(`frame ${f + 1}`, result.steps.map(s => {
        const page = s.frames[f];
        const cell = element('span', page === null ? '' : String(page), s.fault && s.at === f ? 'new' : '');
        if (s.fault && s.at === f) cell.title = s.victim === null ? `page ${s.page} brought in` : `page ${s.victim} thrown out for page ${s.page}`;
        return cell;
      })));
    }
    grid.append(line('fault', result.steps.map(s => element('span', s.fault ? '✕' : '', 'fault'))));

    box.replaceChildren(
      row(...choice(REPLACERS, algorithm, value => { algorithm = value; redraw(); })),
      row(element('span', 'frames', 'muted'), ...choice([1, 2, 3, 4, 5, 6].map(n => [n, String(n)]), frames, value => { frames = value; redraw(); })),
      row(input),
      row(...Object.entries(STRINGS).map(([name, value]) => button(name, () => { text = value; redraw(); }))),
      grid,
      element('p', `${result.faults} faults in ${text.length} requests. A framed page was just brought in.`),
      compare('faults, by algorithm', REPLACERS.map(([id, name]) => [id, name, run(id, frames).faults]), algorithm),
      compare('faults of this algorithm, by number of frames', [1, 2, 3, 4, 5, 6].map(n => [n, `${n} frame${n > 1 ? 's' : ''}`, run(algorithm, n).faults]), frames),
    );
  }
  function redraw() {
    draw();
    changed();
  }
  draw();
  return {
    box,
    state: () => ({
      algorithm, frames, length: text.length,
      faults: run(algorithm, frames).faults,
      of: (which, count = frames) => run(which, count).faults,
    }),
  };
}

// ----------------------------------------------------------- a race for a sum

function race(changed) {
  let state = raceStart(false);
  const box = element('div', undefined, 'sim');
  const done = () => state.threads.every(t => t.at >= 3);

  function draw() {
    const threads = state.threads.map((thread, i) => {
      const name = 'AB'[i];
      const column = element('div', undefined, 'thread-box');
      const steps = [
        state.lock ? 'take the lock, read the sum' : 'read the sum',
        'add 1 to my copy',
        state.lock ? 'write it back, free the lock' : 'write it back',
      ];
      column.append(element('b', `thread ${name}`), ...steps.map((text, n) => element('div', text, n < thread.at ? 'past' : n === thread.at ? 'next' : '')));
      column.append(element('div', `my copy: ${thread.value ?? '–'}`, 'muted'));
      if (thread.waiting) column.append(element('div', 'waits for the lock', 'waits'));
      const step = button(`step ${name}`, () => { raceStep(state, i); redraw(); });
      step.disabled = thread.at >= 3;
      column.append(step);
      return column;
    });
    const sum = element('div', undefined, 'sum');
    sum.append(element('span', 'the shared sum', 'muted'), element('b', String(state.counter)));
    const columns = element('div', undefined, 'threads');
    columns.append(...threads);
    const verdict = !done() ? '' : state.counter === 2 ? 'Both added 1 and the sum is 2: right.' : 'Both added 1, but the sum is only 1: one addition is lost.';

    box.replaceChildren(
      row(...choice([[false, 'no lock'], [true, 'with a lock']], state.lock, lock => { state = raceStart(lock); redraw(); }),
        button('start again', () => { state = raceStart(state.lock); redraw(); })),
      sum,
      columns,
      element('p', verdict),
    );
  }
  function redraw() {
    draw();
    changed();
  }
  draw();
  return { box, state: () => ({ lock: state.lock, counter: state.counter, waited: state.waited, done: done() }) };
}

// ------------------------------------------------------------------- deadlock

const table5 = turned => [0, 1, 2, 3, 4].map(i => ({
  name: `phil. ${i + 1}`,
  // The last one may reach for the other fork first.
  wants: turned && i === 4 ? [0, 4] : [i, (i + 1) % 5],
}));
const SCENES = {
  crossed: ['opposite order', 'lock', [{ name: 'thread A', wants: [0, 1] }, { name: 'thread B', wants: [1, 0] }]],
  ordered: ['same order', 'lock', [{ name: 'thread A', wants: [0, 1] }, { name: 'thread B', wants: [0, 1] }]],
  table: ['five philosophers', 'fork', table5(false)],
  lefty: ['one of them left-handed', 'fork', table5(true)],
};

function deadlock(changed) {
  let scene = 'crossed';
  let state = deadlockStart(SCENES.crossed[2]);
  const box = element('div', undefined, 'sim');
  const pick = next => {
    scene = next;
    state = deadlockStart(SCENES[next][2]);
    redraw();
  };

  function draw() {
    const [, thing] = SCENES[scene];
    const named = n => `${thing} ${n + 1}`;
    const circle = deadlocked(state);
    const actors = state.map((actor, i) => {
      const line = element('div', undefined, circle.includes(i) ? 'actor stuck' : 'actor');
      const wants = actor.wants.map((want, n) => {
        const holds = !actor.finished && n < actor.has;
        const waits = actor.waiting === want && !holds;
        return element('span', `${named(want)}${holds ? ' · held' : waits ? ' · waits' : ''}`, holds ? 'held' : waits ? 'waits' : '');
      });
      const step = button(actor.has === actor.wants.length ? 'put back' : 'step', () => { deadlockStep(state, i); redraw(); });
      step.disabled = actor.finished;
      line.append(element('b', actor.name), ...wants, actor.finished ? element('span', 'done ✓', 'done') : step);
      return line;
    });
    const holding = n => state.find(a => !a.finished && a.wants.slice(0, a.has).includes(n));
    const message = circle.length
      ? `Deadlock. ${circle.map(i => `${state[i].name} waits for ${named(state[i].waiting)}, which ${holding(state[i].waiting).name} holds`).join('; ')}.`
      : state.every(a => a.finished) ? 'Everyone finished.' : '';

    box.replaceChildren(
      row(...choice(Object.entries(SCENES).map(([id, [name]]) => [id, name]), scene, pick)),
      ...actors,
      row(button('everyone takes a step', () => { state.forEach((_, i) => deadlockStep(state, i)); redraw(); }),
        button('start again', () => pick(scene))),
      element('p', message, circle.length ? 'alarm' : ''),
    );
  }
  function redraw() {
    draw();
    changed();
  }
  draw();
  return {
    box,
    state: () => ({ scene, stuck: deadlocked(state).length > 0, finished: state.every(a => a.finished) }),
  };
}

export const SIMULATORS = { schedule: scheduler, pages: paging, race, deadlock };
