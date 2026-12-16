// The last minutes along the bottom. Click or drag there to look at them again.

import { app, key, $, bytes } from './stage.js';

export const points = [];
let now = 0;
let play = null;
let apply = () => {};
let restart = () => {};

const ask = async (path, query) => {
  const answer = await fetch(`${path}?k=${encodeURIComponent(key)}&${query}`);
  return answer.ok ? answer.json() : null;
};

export function connectTimeline(handlers) {
  ({ apply, restart } = handlers);
  poll();
  setInterval(poll, 1000);
}

// The server's clock, as the newest reading told it.
export function tell(time) { now = Math.max(now, time); }

async function poll() {
  const found = await ask('/timeline', `after=${points.length ? points[points.length - 1][0] : 0}`).catch(() => null);
  if (!found) return;
  now = Math.max(now, found.now);
  points.push(...found.points);
  while (points.length && points[0][0] < found.start) points.shift();
  draw();
}

const span = () => Math.max(points.length ? now - points[0][0] : 0, 60_000);

// --------------------------------------------------------------------- replay

async function load(from) {
  const found = await ask('/replay', `from=${Math.round(from)}&to=${Math.round(from) + 20000}`).catch(() => null);
  return found && { to: found.to, frames: found.frames };
}

// Goes to the moment `at` of the past.
export async function seek(at, playing = true) {
  const first = points.length ? points[0][0] : 0;
  at = Math.max(Math.min(at, now), first);
  const speed = play?.speed ?? Number($('speed').dataset.speed ?? 1);
  const mine = { at, speed, frames: [], next: 0, to: at, loading: true };
  play = mine;
  app.replaying = true;
  app.paused = !playing;
  const found = await load(at);
  // Meanwhile the user may have gone elsewhere.
  if (!found || play !== mine) return;
  mine.frames = found.frames;
  mine.to = found.to;
  mine.loading = false;
  restart();
  // The reading that was current then.
  while (mine.next < mine.frames.length && mine.frames[mine.next].at <= at) show(mine.frames[mine.next++], true);
  draw();
}

export function goLive() {
  if (play) restart();
  play = null;
  app.replaying = false;
  app.paused = false;
  draw();
}

function show(frame, jump) {
  if (frame.state) apply.state(frame.state, jump);
  // Jumping there, only the last events would matter; they are left out.
  else if (!jump) apply.events(frame.events);
}

export function playOn(seconds) {
  if (!play || app.paused) return;
  play.at += seconds * 1000 * play.speed;
  while (play.next < play.frames.length && play.frames[play.next].at <= play.at) show(play.frames[play.next++], false);
  if (play.at >= now - 700) {
    goLive();
  } else if (!play.loading && play.to - play.at < 6000 * play.speed) {
    const mine = play;
    mine.loading = true;
    load(mine.to).then(found => {
      if (play !== mine) return;
      mine.loading = false;
      if (!found) return;
      mine.frames = mine.frames.slice(mine.next).concat(found.frames.filter(f => f.at > mine.to));
      mine.next = 0;
      mine.to = found.to;
    });
  }
}

export function toggle() {
  if (!play) seek(now, false);
  else app.paused = !app.paused;
  draw();
}

// ---------------------------------------------------------------- the picture

const canvas = $('history');
const clock = seconds => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;

let pointerAt = null;

export function draw() {
  const ratio = Math.min(devicePixelRatio, 2);
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
  }
  const g = canvas.getContext('2d');
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, width, height);
  g.font = '10px ui-monospace, monospace';

  const total = span();
  const x = t => width - (now - t) / total * width;
  // A line every half minute or every minute.
  const step = total > 300_000 ? 60_000 : 30_000;
  for (let back = step; back < total; back += step) {
    const at = x(now - back);
    g.fillStyle = '#16213b';
    g.fillRect(at, 0, 1, height);
    g.fillStyle = '#4a5a7d';
    g.fillText(`−${clock(back / 1000)}`, at + 3, height - 3);
  }
  const most = i => Math.max(...points.map(p => p[i]), 1);
  const trace = (i, color, ceiling, fill) => {
    g.beginPath();
    points.forEach((p, n) => {
      const y = height - 2 - Math.min(p[i] / ceiling, 1) * (height - 16);
      if (n) g.lineTo(x(p[0]), y);
      else g.moveTo(x(p[0]), y);
    });
    if (fill && points.length) {
      g.lineTo(x(points[points.length - 1][0]), height);
      g.lineTo(x(points[0][0]), height);
      g.fillStyle = fill;
      g.fill();
    } else {
      g.strokeStyle = color;
      g.lineWidth = 1.2;
      g.stroke();
    }
  };
  trace(1, '', 100, 'rgba(255, 160, 51, 0.22)');
  trace(1, '#ffa033', 100);
  trace(2, '#4f7cff', 100);
  trace(3, '#4dff8c', most(3));
  trace(4, '#d8b26a', most(4));
  let left = 6;
  for (const [text, color] of [['CPU', '#ffa033'], ['memory', '#4f7cff'], ['network', '#4dff8c'], ['disk', '#d8b26a']]) {
    g.fillStyle = color;
    g.fillText(text, left, 10);
    left += text.length * 6 + 12;
  }
  if (play) {
    g.fillStyle = '#fff';
    g.fillRect(x(play.at) - 1, 0, 2, height);
  }
  if (pointerAt !== null) {
    const t = now - (width - pointerAt) / width * total;
    const found = points.reduce((best, p) => (!best || Math.abs(p[0] - t) < Math.abs(best[0] - t) ? p : best), null);
    if (found) {
      const text = `−${clock((now - found[0]) / 1000)}  CPU ${Math.round(found[1])}%  memory ${Math.round(found[2])}%  ` +
        `net ${bytes(found[3])}/s  disk ${bytes(found[4])}/s  busiest ${found[5]} ${Math.round(found[6])}%`;
      const wide = g.measureText(text).width + 10;
      const at = Math.min(Math.max(pointerAt - wide / 2, 160), width - wide);
      g.fillStyle = '#0d1530';
      g.fillRect(at, 0, wide, 14);
      g.fillStyle = '#e8eefb';
      g.fillText(text, at + 5, 10);
      g.fillStyle = 'rgba(255, 255, 255, 0.35)';
      g.fillRect(pointerAt, 14, 1, height);
    }
  }

  $('play').textContent = app.paused ? '▶' : '⏸';
  $('now').classList.toggle('on', !play);
  $('clock').textContent = play ? `${clock((now - play.at) / 1000)} ago${app.paused ? ', paused' : ''}` : `${clock(points.length ? (now - points[0][0]) / 1000 : 0)} recorded`;
  $('clock').classList.toggle('past', Boolean(play));
}

const timeAt = event => now - (canvas.clientWidth - event.offsetX) / canvas.clientWidth * span();

let dragging = false;
let asked = 0;
canvas.addEventListener('pointerdown', event => {
  dragging = true;
  canvas.setPointerCapture(event.pointerId);
  seek(timeAt(event), !app.paused);
});
canvas.addEventListener('pointermove', event => {
  pointerAt = event.offsetX;
  if (dragging && performance.now() - asked > 150) {
    asked = performance.now();
    seek(timeAt(event), !app.paused);
  }
  draw();
});
canvas.addEventListener('pointerup', event => {
  if (dragging) seek(timeAt(event), !app.paused);
  dragging = false;
});
canvas.addEventListener('pointerleave', () => { pointerAt = null; draw(); });

$('play').onclick = toggle;
$('now').onclick = goLive;
$('speed').onclick = () => {
  const speed = { 1: 2, 2: 4, 4: 8, 8: 1 }[play?.speed ?? Number($('speed').dataset.speed ?? 1)];
  $('speed').dataset.speed = speed;
  $('speed').textContent = `${speed}×`;
  if (play) play.speed = speed;
};
