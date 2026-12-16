// The textbook algorithms behind the simulators of the tutorial, on their own:
// nothing here touches the page.

// ---------------------------------------------------------------- scheduling

export const SCHEDULERS = [
  ['fcfs', 'first come'], ['sjf', 'shortest job'], ['srtf', 'shortest remaining'], ['rr', 'round robin'], ['priority', 'priority'],
];

// Runs `jobs`, each with a name, arrival, burst and priority (lower is more
// important), on one core. Returns who ran when, and how long each waited.
export function schedule(jobs, algorithm, quantum = 2) {
  const left = jobs.map(j => j.burst);
  const first = jobs.map(() => null);
  const done = jobs.map(() => null);
  const queue = [];
  const slices = [];
  let current = null;
  let used = 0;
  const arrive = time => jobs.forEach((j, i) => { if (j.arrival === time) queue.push(i); });
  // The index in the queue of the job with the smallest `value`; ties go to
  // the one waiting longest.
  const best = value => queue.reduce((found, job, at) => (found < 0 || value(job) < value(queue[found]) ? at : found), -1);
  const take = at => queue.splice(at, 1)[0];

  for (let time = 0; done.includes(null); time++) {
    arrive(time);
    // Those that preempt choose again at every step.
    if (current !== null && (algorithm === 'srtf' || algorithm === 'priority')) {
      queue.unshift(current);
      current = null;
    }
    if (current !== null && algorithm === 'rr' && used >= quantum) {
      queue.push(current);
      current = null;
    }
    if (current === null && queue.length) {
      if (algorithm === 'sjf') current = take(best(i => jobs[i].burst));
      else if (algorithm === 'srtf') current = take(best(i => left[i]));
      else if (algorithm === 'priority') current = take(best(i => jobs[i].priority));
      else current = take(0);
      used = 0;
    }
    const name = current === null ? null : jobs[current].name;
    const last = slices[slices.length - 1];
    // A new turn starts a new slice, even for the same job.
    if (last && last.name === name && !(algorithm === 'rr' && used === 0)) last.end = time + 1;
    else slices.push({ name, job: current, start: time, end: time + 1 });
    if (current === null) continue;
    first[current] ??= time;
    used++;
    if (--left[current] === 0) {
      done[current] = time + 1;
      current = null;
    }
  }
  const results = jobs.map((job, i) => ({
    name: job.name,
    turnaround: done[i] - job.arrival,
    waiting: done[i] - job.arrival - job.burst,
    response: first[i] - job.arrival,
  }));
  const average = key => results.reduce((sum, r) => sum + r[key], 0) / results.length;
  return { slices, results, waiting: average('waiting'), turnaround: average('turnaround'), response: average('response') };
}

// ------------------------------------------------------------ page replacement

export const REPLACERS = [['fifo', 'first in, first out'], ['lru', 'least recently used'], ['clock', 'clock'], ['opt', 'optimal']];

// Which pages are in `frames` frames after each reference.
export function replace(references, frames, algorithm) {
  const held = Array(frames).fill(null);
  const loaded = Array(frames).fill(0);
  const used = Array(frames).fill(0);
  const second = Array(frames).fill(false);
  let hand = 0;
  let faults = 0;
  const steps = references.map((page, time) => {
    let at = held.indexOf(page);
    const fault = at < 0;
    let victim = null;
    if (fault) {
      faults++;
      at = held.indexOf(null);
      if (at < 0) {
        const smallest = values => values.indexOf(Math.min(...values));
        if (algorithm === 'fifo') at = smallest(loaded);
        else if (algorithm === 'lru') at = smallest(used);
        else if (algorithm === 'opt') {
          // The one needed furthest in the future, or never again.
          const next = held.map(p => {
            const found = references.indexOf(p, time + 1);
            return found < 0 ? Infinity : found;
          });
          at = next.indexOf(Math.max(...next));
        } else {
          while (second[hand]) {
            second[hand] = false;
            hand = (hand + 1) % frames;
          }
          at = hand;
          hand = (hand + 1) % frames;
        }
        victim = held[at];
      }
      held[at] = page;
      loaded[at] = time;
      // A page just brought in has not been asked for a second time yet.
      second[at] = false;
    } else second[at] = true;
    used[at] = time;
    return { page, frames: [...held], fault, victim, at };
  });
  return { steps, faults };
}

// ------------------------------------------------------------------- deadlock

// Each actor takes the things of its `wants` in order, one per step, and with
// the step after the last one gives them all back.
export function deadlockStart(actors) {
  return actors.map(a => ({ ...a, has: 0, waiting: null, finished: false }));
}

const holder = (state, thing) => state.findIndex(a => !a.finished && a.wants.slice(0, a.has).includes(thing));

export function deadlockStep(state, i) {
  const actor = state[i];
  if (!actor || actor.finished) return state;
  if (actor.has === actor.wants.length) {
    actor.finished = true;
    // Whoever waited may try again.
    for (const other of state) if (other.waiting !== null && holder(state, other.waiting) < 0) other.waiting = null;
    return state;
  }
  const thing = actor.wants[actor.has];
  const by = holder(state, thing);
  if (by < 0) {
    actor.has++;
    actor.waiting = null;
  } else actor.waiting = thing;
  return state;
}

// The actors that wait for each other in a circle, or an empty list.
export function deadlocked(state) {
  for (let start = 0; start < state.length; start++) {
    const path = [];
    for (let at = start; at >= 0 && state[at].waiting !== null; at = holder(state, state[at].waiting)) {
      if (path.includes(at)) return path.slice(path.indexOf(at));
      path.push(at);
    }
  }
  return [];
}

// ----------------------------------------------------------- a race for a sum

// Two threads each add one to a shared number in three steps.
export function raceStart(lock) {
  return { lock, counter: 0, owner: null, waited: false, threads: [{ at: 0, value: null, waiting: false }, { at: 0, value: null, waiting: false }] };
}

export function raceStep(race, i) {
  const thread = race.threads[i];
  if (thread.at >= 3) return race;
  if (thread.at === 0) {
    if (race.lock && race.owner !== null && race.owner !== i) {
      thread.waiting = true;
      race.waited = true;
      return race;
    }
    if (race.lock) race.owner = i;
    thread.waiting = false;
    thread.value = race.counter;
  } else if (thread.at === 1) thread.value++;
  else {
    race.counter = thread.value;
    if (race.owner === i) {
      race.owner = null;
      race.threads[1 - i].waiting = false;
    }
  }
  thread.at++;
  return race;
}
