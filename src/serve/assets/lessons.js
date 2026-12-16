// What the tutorial teaches. A chapter is a list of steps; a step explains
// something and may show live readings, give a command to run, watch for its
// result, offer to show it in neops, or ask a question.
//
// In texts, `backticks` mark what is typed or read on the screen. Functions get
// the context `c` of learn.js: what is on the machine and on the page now.

import { bytes } from './stage.js';

const kib = n => bytes(n * 1024);
const duration = s => s < 5400 ? `${Math.round(s / 60)} minutes` : s < 172800 ? `${Math.round(s / 3600)} hours` : `${Math.round(s / 86400)} days`;
const WORDS = {
  R: 'running', S: 'sleeping', D: 'waiting for the drive', T: 'stopped', Z: 'zombie', I: 'idle',
};

// ---------------------------------------------------- the practice processes

const python = (c, part) => c.find(p => p.name === 'python3' && p.command.includes(part));
const sleeper = (c, seconds) => c.find(p => p.command === `sleep ${seconds}`);
const yeses = c => c.find(p => p.name === 'yes');
const reader = c => c.find(p => p.command === 'cat');
const tail = c => c.find(p => p.name === 'tail' && p.command.includes('/etc/hostname'));
const pinned = (c, nice) => yeses(c).find(p => p.cores === '0' && p.nice === nice);
const pipeOf = (p, fd) => p?.files.find(f => f[0] === fd && f[1] === 'pipe')?.[2];
// The `cat` that reads from the pipe `sleep 999` writes into.
const pipeline = c => {
  const from = sleeper(c, 999)[0];
  const to = reader(c).find(p => pipeOf(p, 0) && pipeOf(p, 0) === pipeOf(from, 1));
  return to && [from, to];
};
const zombie = c => c.find(p => p.state === 'Z' && c.find(q => q.pid === p.parent && q.command.includes('os.fork')).length);
const server = c => c.find(p => p.files.some(f => f[2] === 'tcp port 8765 (waiting)'));

// A button that opens the inspector for the first of these processes.
const look = (label, find, page) => ({
  label,
  show: c => Boolean(find(c)),
  go: c => c.inspect(find(c).pid, page),
});
const inspected = (c, find, page) => {
  const p = find(c);
  return Boolean(p && c.app.inspecting && c.app.inspected === p.pid && c.app.page === page);
};

const share = (c, p) => ({
  label: `PID ${p.pid}, nice ${p.nice}`,
  share: c.cpu(p) / 100,
  text: `${Math.round(c.cpu(p))}% of a core`,
});

// ---------------------------------------------------------------- chapters

export const LESSONS = [
  {
    id: 'start',
    title: 'An operating system at work',
    steps: [
      {
        text: [
          'Your computer is busy right now, even if you do nothing. The operating system decides which program may use the processor, hands out memory, and stands between programs and the hardware. Its core is the **kernel**.',
          'neops shows all of this as it happens. This guide explains both: how the system works, and how to see it with neops. Do the steps in a terminal; the guide notices when you have. neops itself only looks and never changes anything.',
        ],
        live: c => [
          ['this computer', c.machine.host],
          ['kernel', `Linux ${c.machine.kernel}`],
          ['running for', duration(c.machine.uptime)],
          ['processors', `${c.machine.cores}`],
          ['memory', kib(c.machine.memory)],
          ['processes right now', `${c.machine.processes}, with ${c.machine.threads} threads`],
        ],
      },
      {
        title: 'The layers',
        text: ['Click a layer.'],
        diagram: 'layers',
      },
      {
        title: 'Find your way in the city',
        text: ['The city behind this guide is your machine. A lot is a program, a tower’s height is its memory, warm colours mean it is using the processor, and the towers in the middle are the processors themselves.'],
        task: { id: 'turn', text: 'Turn the city: drag it with the mouse. The wheel zooms.', done: c => c.turned() && 'You can turn, zoom, and move it with the right button.' },
      },
      {
        task: { id: 'click', text: 'Click a building.', done: c => c.app.selected?.kind === 'program' && `${c.app.selected.name} is a program. The card shows its processes, files and connections.` },
      },
      {
        task: { id: 'above', text: 'Look from above: press `T`.', done: c => c.fromAbove() && 'Press `0` to see the whole city again.' },
      },
      {
        task: { id: 'search', text: 'Search: press `/` and type a program’s name, a PID or `:port`.', done: c => c.searched() && 'Enter flies to the first result.' },
        quiz: { id: 'height', q: 'What does the height of a tower stand for?', a: ['how long it has run', 'the memory it uses', 'its priority'], right: 1, why: 'Height is memory; light and colour show processor use.' },
      },
    ],
  },
  {
    id: 'processes',
    title: 'Programs and processes',
    steps: [
      {
        text: [
          'A **program** is a file on the drive. A **process** is that program running: with its own number (the **PID**), its own memory, and its own open files. Start the same program twice and you have two processes.',
          'Open a terminal and run this. It does nothing for a long while, which makes it easy to study.',
        ],
        run: 'sleep 1234',
        task: { id: 'sleep', text: 'Start `sleep 1234`.', done: c => { const p = sleeper(c, 1234)[0]; return p && `There it is: PID ${p.pid}, started by ${p.parentName} (PID ${p.parent}).`; } },
        buttons: [look('inspect it', c => sleeper(c, 1234)[0], 'overview')],
      },
      {
        title: 'Every process has a parent',
        text: [
          'Your shell started it. To do so it **forked**, making a copy of itself, and the copy **exec’d**, replacing itself with the program `sleep`. That is how every process begins, so they form one family tree with `$init` (PID 1) at its root.',
        ],
        task: { id: 'family', text: 'See its family: open the relations page of your `sleep`.', done: c => inspected(c, x => sleeper(x, 1234)[0], 'relations') && 'On the left is the chain from PID 1 down to your process.' },
        buttons: [look('show relations', c => sleeper(c, 1234)[0], 'relations')],
      },
      {
        title: 'Two processes, one program',
        text: ['Open a second terminal and run the same command there.'],
        run: 'sleep 1234',
        task: { id: 'twice', text: 'Have two of them running.', done: c => sleeper(c, 1234).length > 1 && `PIDs ${sleeper(c, 1234).map(p => p.pid).join(' and ')}: the same instructions in memory, but separate processes.` },
        quiz: { id: 'share', q: 'What do the two share?', a: ['the same PID', 'the program’s instructions in memory', 'their variables'], right: 1, why: 'The code is loaded once and mapped into both. Each has its own PID and data.' },
      },
      {
        title: 'The end of a process',
        text: ['Press `Ctrl+C` in both terminals. The terminal sends the process a **signal** that asks it to stop.'],
        task: { id: 'gone', text: 'End them.', done: c => c.sawBefore('sleep', sleeper(c, 1234).length) && 'Both are gone. Their memory and PIDs can be used again.' },
      },
    ],
  },
  {
    id: 'cpu',
    title: 'The processor and process states',
    steps: [
      {
        text: [
          'A processor core runs one thread at a time. There are far more processes than cores, so the **scheduler** switches between them thousands of times a second.',
          'Most processes are not waiting for a core at all: they sleep until something happens, such as a key press or data from the network.',
        ],
        live: c => [
          ['cores', `${c.machine.cores}`],
          ['load average (1, 5, 15 min)', c.machine.load.join('  ')],
          ['switches between tasks', `${Math.round(c.rate('switches')).toLocaleString('en-US')} a second`],
        ],
      },
      {
        text: ['The **load** is how many tasks were running or ready to run (or waiting for the drive), on average. A load below the number of cores means nobody has to wait long.'],
        diagram: 'states',
        state: c => yeses(c)[0]?.state,
      },
      {
        title: 'Make a core busy',
        text: ['`yes` writes the letter y as fast as it can; `> /dev/null` throws it all away. It never waits, so it is always ready to run.'],
        run: 'yes > /dev/null',
        task: { id: 'busy', text: 'Start it and watch it use a whole core.', done: c => { const p = yeses(c).find(x => c.cpu(x) > 50); return p && `PID ${p.pid} uses ${Math.round(c.cpu(p))}% of one core. Its state is R.`; } },
        meters: c => yeses(c).slice(0, 4).map(p => ({ label: `yes ${p.pid}: ${WORDS[p.state] ?? p.state}`, share: c.cpu(p) / 100, text: `${Math.round(c.cpu(p))}%` })),
        buttons: [look('where does its time go?', c => yeses(c)[0], 'flame'), look('inspect it', c => yeses(c)[0], 'overview')],
      },
      {
        title: 'Stop and go on',
        text: ['In the same terminal press `Ctrl+Z`. The process is **stopped**: it keeps its memory but gets no processor time until it is told to continue.'],
        task: { id: 'stopped', text: 'Stop it.', done: c => yeses(c).some(p => p.state === 'T') && 'State T. The meter above has fallen to zero.' },
      },
      {
        text: ['`bg` lets it go on in the background; the shell sends it the signal `SIGCONT`.'],
        run: 'bg',
        task: { id: 'resumed', text: 'Let it continue.', done: c => c.sawBefore('stopped', yeses(c).filter(p => p.state === 'T').length) && yeses(c).some(p => p.state === 'R') && 'Running again, while your terminal stays free.' },
      },
      {
        title: 'End it',
        text: ['`pkill -x yes` sends every `yes` of yours the signal `SIGTERM`, which asks a program to end.'],
        run: 'pkill -x yes',
        task: { id: 'killed', text: 'End it.', done: c => c.sawBefore('yes', yeses(c).length) && 'Gone.' },
        quiz: { id: 'waiting', q: 'A program waits for you to press a key. How much processor time does that take?', a: ['a whole core, checking again and again', 'none: it sleeps until the kernel wakes it', 'a little, ten times a second'], right: 1, why: 'The kernel puts it to sleep and wakes it when the key arrives.' },
      },
    ],
  },
  {
    id: 'priority',
    title: 'Sharing a core: priorities',
    steps: [
      {
        text: [
          'What if two processes want the same core? The scheduler shares it. Each process has a **niceness** from -20 to 19: the nicer it is, the smaller its share. One step is about 25% more or less weight.',
          '`taskset -c 0` ties a process to core 0, so the two here must compete. Run both in the **same** terminal:',
        ],
        run: ['taskset -c 0 yes > /dev/null &', 'taskset -c 0 nice -n 10 yes > /dev/null &'],
        task: { id: 'two', text: 'Start both.', done: c => pinned(c, 0) && pinned(c, 10) && 'Both are on core 0.' },
        meters: c => [pinned(c, 0), pinned(c, 10)].filter(Boolean).map(p => share(c, p)),
      },
      {
        text: ['Give the meters a few seconds. The process with niceness 10 weighs about a ninth of the other, so it should get about 10% and the other about 90%.'],
        task: { id: 'ratio', text: 'See the unequal share.', done: c => { const [a, b] = [pinned(c, 0), pinned(c, 10)]; return a && b && c.cpu(b) > 1 && c.cpu(a) > c.cpu(b) * 4 && `${Math.round(c.cpu(a))}% against ${Math.round(c.cpu(b))}%.`; } },
      },
      {
        text: ['Then end them.'],
        run: 'pkill -x yes',
        task: { id: 'over', text: 'End both.', done: c => c.sawBefore('pinned', yeses(c).length) && 'Gone.' },
        quiz: { id: 'nice', q: 'A process with niceness 19 runs alone on a core. How fast is it?', a: ['very slow', 'as fast as any other', 'it does not run at all'], right: 1, why: 'Niceness only matters when others want the same core. Alone, it gets all of it.' },
      },
    ],
  },
  {
    id: 'threads',
    title: 'Threads',
    steps: [
      {
        text: [
          'A process can do several things at once with **threads**. They share the process’s memory and open files, but each has its own place in the program. The scheduler hands cores to threads, not to processes.',
        ],
        run: "python3 -c 'import threading, time; [threading.Thread(target=time.sleep, args=(1234,), daemon=True).start() for _ in range(4)]; time.sleep(1234)'",
        task: { id: 'five', text: 'Start a process with five threads.', done: c => { const p = python(c, 'threading').find(x => x.threads >= 5); return p && `PID ${p.pid} has ${p.threads} threads.`; } },
        buttons: [look('see its threads', c => python(c, 'threading')[0], 'overview')],
      },
      {
        text: ['On the page “what it does”, **right now** lists what each thread is waiting for. `Ctrl+C` ends the process, and all its threads with it.'],
        task: { id: 'seen', text: 'Look at its threads in neops.', done: c => inspected(c, x => python(x, 'threading')[0], 'overview') && 'Under “right now” you can see them sleeping.' },
        quiz: { id: 'threads', q: 'What do the threads of one process share?', a: ['memory and open files', 'nothing', 'the same place in the program'], right: 0, why: 'That makes them cheap and able to work together, and also lets them get in each other’s way.' },
      },
    ],
  },
  {
    id: 'calls',
    title: 'Asking the kernel: system calls',
    steps: [
      {
        text: [
          'Programs may not touch the hardware or each other. Whatever they need, a file, the network, the screen, more memory, they ask the kernel for with a **system call** such as `openat`, `read`, `write` or `mmap`. The processor switches into a protected mode, the kernel does the work, and switches back.',
          '`cat` without a file copies what you type. Run it, and do not type anything yet:',
        ],
        run: 'cat',
        task: { id: 'cat', text: 'Start `cat`.', done: c => { const p = reader(c)[0]; return p && `PID ${p.pid} is ${WORDS[p.state] ?? p.state}: it has asked to read and there is nothing yet.`; } },
        buttons: [look('what is it waiting for?', c => reader(c)[0], 'overview')],
      },
      {
        text: ['It called `read` on its input, and the kernel will not return until you type. Look at it in neops.'],
        task: { id: 'wait', text: 'Open its page “what it does”.', done: c => inspected(c, x => reader(x)[0], 'overview') && 'It says what it waits for. In root mode also which file.' },
      },
      {
        text: c => [
          'Type a line in the terminal and press Enter. `cat` wakes, gets your line from `read`, hands it to `write`, and sleeps again.',
          c.app.mode === 'root' ? 'Watch the **live story**: each read and write appears there.' : 'In root mode (`sudo`) neops shows each of these calls live, under **live story**.',
          'Then press `Ctrl+D`, which means “end of input”.',
        ],
        task: { id: 'end', text: 'End it with `Ctrl+D`.', done: c => c.sawBefore('cat', reader(c).length) && '`read` returned zero bytes, so `cat` ended.' },
        quiz: { id: 'why', q: 'Why must a program ask the kernel to read a file?', a: ['only the kernel may use the drive, so it can check permissions and keep programs apart', 'programs are too slow', 'files are stored in the kernel'], right: 0, why: 'The kernel owns the hardware. That is what keeps one program from reading another’s data.' },
      },
    ],
  },
  {
    id: 'files',
    title: 'Files and descriptors',
    steps: [
      {
        text: [
          'When a process opens a file, the kernel gives it a small number, a **file descriptor**. Reading and writing use that number. By convention 0 is input, 1 is output and 2 is for errors.',
          '`tail -f` shows the end of a file and then waits for more to be added:',
        ],
        run: 'tail -f /etc/hostname',
        task: { id: 'tail', text: 'Start it.', done: c => { const p = tail(c)[0]; return p && `PID ${p.pid} holds these descriptors:`; } },
        live: c => (tail(c)[0]?.files ?? []).map(([fd, , text]) => [`descriptor ${fd}`, text]),
        buttons: [look('inspect it', c => tail(c)[0], 'overview')],
      },
      {
        text: [
          '0, 1 and 2 are your terminal: to Linux a device is a file too. 3 is the file. Sockets and pipes get descriptors in the same way, and `read` and `write` work on all of them.',
          'The folder `/proc` is the kernel’s window into itself. neops, like `ps`, reads from it. This lists your shell’s descriptors:',
        ],
        run: 'ls -l /proc/$$/fd',
        quiz: { id: 'fd', q: 'A program writes to descriptor 1. Where does it go?', a: ['to its standard output, wherever that points', 'always to the screen', 'to the first file it opened'], right: 0, why: 'The shell decides what 1 stands for: the terminal, a file (`>`) or a pipe (`|`).' },
      },
    ],
  },
  {
    id: 'pipes',
    title: 'Pipes and signals',
    steps: [
      {
        text: [
          'A **pipe** joins two processes: what one writes, the other reads. The shell sets it up when you write `|`, by giving one end to each as descriptor 1 and 0.',
        ],
        run: 'sleep 999 | cat',
        task: { id: 'pipe', text: 'Build this pipeline.', done: c => { const p = pipeline(c); return p && `sleep ${p[0].pid} writes into the pipe, cat ${p[1].pid} reads from it.`; } },
        buttons: [look('see the connection', c => pipeline(c)?.[1], 'relations')],
      },
      {
        text: ['`sleep` writes nothing, so `cat` waits. A **signal** is a short message to a process. `Ctrl+C` sends `SIGINT` to every process of the pipeline at once; `Ctrl+Z` sends `SIGTSTP`. A program may handle most signals itself.'],
        task: { id: 'both', text: 'End both with one `Ctrl+C`.', done: c => c.sawBefore('pipeline', sleeper(c, 999).length) && 'One key, two processes ended.' },
        quiz: { id: 'kill', q: 'Which signal can a program not catch or ignore?', a: ['SIGTERM', 'SIGINT', 'SIGKILL'], right: 2, why: '`SIGKILL` (and `SIGSTOP`) are carried out by the kernel without asking the program.' },
      },
    ],
  },
  {
    id: 'memory',
    title: 'Memory: asked for and used',
    steps: [
      {
        text: [
          'Each process sees its own memory, with its own addresses: **virtual memory**. The kernel maps those addresses to real RAM in **pages** of 4 KiB, and only when a page is first touched.',
        ],
        live: c => [
          ['RAM', kib(c.machine.memory)],
          ['available to programs', kib(c.machine.available)],
          ['entirely unused', kib(c.machine.free)],
          ['swapped to the drive', `${kib(c.machine.swapUsed)} of ${kib(c.machine.swap)}`],
        ],
      },
      {
        text: ['“Unused” is small on a healthy system: Linux keeps file contents in spare RAM and drops them when programs need it. **Available** is what matters.'],
      },
      {
        title: 'Ask, then touch',
        text: ['This program asks for 200 MB, waits 20 seconds, and only then writes into it.'],
        run: "python3 -c 'import mmap, time; a = mmap.mmap(-1, 200_000_000, flags=mmap.MAP_PRIVATE); time.sleep(20); a.write(b\"x\" * 200_000_000); time.sleep(1234)'",
        task: { id: 'asked', text: 'Start it and catch it before it writes.', done: c => { const p = python(c, 'MAP_PRIVATE').find(x => x.size > 190000 && x.memory < 100000); return p && `${kib(p.size)} set aside, but only ${kib(p.memory)} in RAM.`; } },
        meters: c => python(c, 'MAP_PRIVATE').slice(0, 1).flatMap(p => [
          { label: 'set aside', share: p.size / 450000, text: kib(p.size) },
          { label: 'in RAM', share: p.memory / 450000, text: kib(p.memory) },
        ]),
        buttons: [look('see its memory', c => python(c, 'MAP_PRIVATE')[0], 'map')],
      },
      {
        task: { id: 'used', text: 'Wait until it has written.', done: c => { const p = python(c, 'MAP_PRIVATE').find(x => x.memory > 180000); return p && `Now ${kib(p.memory)} are in RAM.`; } },
        text: ['On the memory page the floor **other private memory** grows. `Ctrl+C` when you are done.'],
        quiz: { id: 'gigabyte', q: 'A program asks for 1 GB and never touches it. How much RAM does that take?', a: ['1 GB', 'almost none', '500 MB'], right: 1, why: 'Pages are only given out when they are first used.' },
      },
    ],
  },
  {
    id: 'zombies',
    title: 'Zombies and orphans',
    steps: [
      {
        text: [
          'When a process ends, the kernel keeps its exit status until the parent asks for it with `wait`. Until then it is a **zombie**: ended, but still in the list.',
          'Here a process forks, the child ends at once, and the parent never asks:',
        ],
        run: "python3 -c 'import os, time; os.fork() or os._exit(0); time.sleep(1234)'",
        task: { id: 'zombie', text: 'Make a zombie.', done: c => { const p = zombie(c)[0]; return p && `PID ${p.pid} is a zombie, waiting for its parent ${p.parent}.`; } },
        buttons: [look('see the family', c => zombie(c)[0], 'relations')],
        diagram: 'states',
        state: c => zombie(c)[0]?.state,
      },
      {
        text: ['It uses no memory and no processor. `Ctrl+C` ends the parent; the zombie is then taken over by another process, which asks, and it is gone. (In the city, key `2` shows a tower for each process, with zombies in red.)'],
        task: { id: 'reaped', text: 'End the parent.', done: c => c.sawBefore('zombie', zombie(c).length || python(c, 'os.fork').length) && 'The zombie has been collected.' },
      },
      {
        title: 'Orphans',
        text: ['The other way round: a parent ends and its child goes on. Then another process adopts the child, usually `systemd`.'],
        run: "sh -c 'sleep 4321 &'",
        task: { id: 'orphan', text: 'Make an orphan.', done: c => { const p = sleeper(c, 4321).find(x => !['sh', 'dash', 'bash', 'zsh', 'fish'].includes(x.parentName)); return p && `Its parent is now ${p.parentName} (PID ${p.parent}), not the shell that started it.`; } },
      },
      {
        text: ['Clean up:'],
        run: "pkill -f 'sleep 4321'",
        quiz: { id: 'zombie', q: 'What does a zombie take up?', a: ['its memory', 'one core', 'only an entry in the process table'], right: 2, why: 'But the table has a limit, so a program that never waits can fill it.' },
      },
    ],
  },
  {
    id: 'network',
    title: 'The network',
    steps: [
      {
        text: [
          'A **socket** is a descriptor for talking over the network. A server **listens** on a numbered **port**; a client connects to it. `127.0.0.1` is this computer itself, so nothing here leaves your machine.',
          'This serves the files of a new, empty folder, to your computer only:',
        ],
        run: 'cd "$(mktemp -d)" && python3 -m http.server 8765 --bind 127.0.0.1',
        task: { id: 'listen', text: 'Start the server.', done: c => { const p = server(c)[0]; return p && `PID ${p.pid} listens on port 8765.`; } },
        buttons: [look('see its relations', c => server(c)[0], 'relations')],
      },
      {
        text: ['In a second terminal, ask it for its front page. The server’s terminal prints each request.'],
        run: 'curl http://127.0.0.1:8765/',
        quiz: { id: 'local', q: 'Who can reach a server bound to 127.0.0.1?', a: ['anyone on your network', 'only programs on this computer', 'anyone on the internet'], right: 1, why: 'The page you are reading is served the same way.' },
      },
      {
        text: ['End the server with `Ctrl+C`. In the city, search `:8765` while it runs; with key `2`, a yellow mast marks each program that waits for connections.'],
        task: { id: 'closed', text: 'End it.', done: c => c.sawBefore('server', server(c).length) && 'The port is free again.' },
      },
    ],
  },
  {
    id: 'users',
    title: 'Users and permissions',
    steps: [
      {
        text: [
          'Every process runs as a **user**. The kernel checks that number on every system call: may this user open that file, signal that process? User 0, **root**, may do nearly anything.',
          'Try to read the file with the password hashes:',
        ],
        run: 'cat /etc/shadow',
        live: c => [
          ['you are', c.machine.user],
          ['neops runs in', c.app.mode === 'root' ? 'root mode' : 'user mode'],
        ],
      },
      {
        text: ['Root’s powers are split into **capabilities**, and programs can be fenced in further. Look at PID 1, the first process:'],
        buttons: [{ label: 'permissions of PID 1', show: () => true, go: c => c.inspect(1, 'rights') }],
        task: { id: 'pid1', text: 'Open its permissions page.', done: c => c.app.inspecting && c.app.inspected === 1 && c.app.page === 'rights' && 'It runs as root.' },
      },
      {
        text: ['Some programs may act as root even when you start them, such as `passwd`, which must change a protected file. An `s` in the permissions marks this:'],
        run: 'ls -l /usr/bin/passwd',
        quiz: { id: 'root', q: 'Why does neops show less about other users’ processes without sudo?', a: ['it is a bug', 'the kernel does not let one user look into another’s processes', 'they use no memory'], right: 1, why: 'The same checks apply to neops as to any program. With sudo it runs as root.' },
      },
    ],
  },
  {
    id: 'neops',
    title: 'neops in depth',
    steps: [
      {
        title: 'More in the city',
        text: ['`1`, `2`, `3` choose how much is shown; `D` switches single things. `V` changes the look, `F` follows the selected program, and `P` hides the panels.'],
        task: { id: 'all', text: 'Show everything: press `3`.', done: c => c.app.show.usb && c.app.show.sleep && 'Press `1` for the calm view.' },
      },
      {
        task: { id: 'look', text: 'Try another look: press `V`.', done: c => c.app.look !== 'normal' && `That is the ${c.app.look} look.` },
      },
      {
        task: { id: 'follow', text: 'Follow a program: select one and press `F`.', done: c => c.app.followed && `The camera stays on ${c.app.followed.name}.` },
      },
      {
        title: 'Back in time',
        text: ['The server keeps the last minutes. Click in the graph at the bottom to see them again; `live` returns to the present.'],
        task: { id: 'past', text: 'Look into the past.', done: c => c.app.replaying && 'You are watching what happened before.' },
      },
      {
        title: 'The inspector',
        text: ['Select a program and press `I`. Its five pages answer: what is it doing, what is in its memory, whom does it talk to, what may it do, and where does its processor time go? `Backspace` goes back, `Esc` returns to the city.'],
        task: { id: 'flame', text: 'Open the page “processor time” of any process.', done: c => c.app.inspecting && c.app.page === 'flame' && 'Wider bars took more time; what a function called lies above it.' },
      },
      {
        title: 'In the terminal',
        text: ['neops also works without a browser. A process list, then as a family tree:'],
        run: c => [`'${c.machine.program}' --all --sort cpu`, `'${c.machine.program}' --all --tree`],
      },
      {
        text: ['A full-screen task manager (press `?` inside for its keys, `q` to leave), and the animated web:'],
        run: c => [`'${c.machine.program}' --live`, `'${c.machine.program}' --web`],
      },
      {
        title: 'Root mode',
        text: ['Stop neops with `Ctrl+C` in its terminal and start it with `sudo` to see every process in full: each file access, signals, kernel messages and the live story of a process.'],
        run: c => [`sudo '${c.machine.program}' --serve`],
      },
    ],
  },
];

// The layers of the diagram in the first chapter, from the top.
export const LAYERS = [
  { name: 'programs', text: 'Your browser, shell and services. Each runs in its own protected memory, in “user mode”.', live: c => `${c.machine.processes} processes`, chapter: 'processes' },
  { name: 'system calls', text: 'The only door into the kernel: open, read, write, fork and a few hundred more.', chapter: 'calls' },
  {
    name: 'kernel', parts: [
      { name: 'scheduler', text: 'Decides which thread runs on which core.', live: c => `${Math.round(c.rate('switches')).toLocaleString('en-US')} switches a second`, chapter: 'cpu' },
      { name: 'memory', text: 'Gives each process its own address space and hands out RAM page by page.', live: c => `${kib(c.machine.available)} available`, chapter: 'memory' },
      { name: 'files', text: 'Makes drives, devices and pipes look like files.', chapter: 'files' },
      { name: 'network', text: 'Sockets, ports and the protocols below them.', chapter: 'network' },
      { name: 'permissions', text: 'Checks who may do what.', chapter: 'users' },
    ],
  },
  { name: 'hardware', text: 'Processor, RAM, drives, network cards, graphics. Drivers in the kernel speak to them, and they call back with interrupts.', live: c => `${c.machine.cores} cores, ${kib(c.machine.memory)} RAM` },
];

export const STATES = [
  ['R', 'running or ready', 'on a core, or waiting for one'],
  ['S', 'sleeping', 'waiting for something to happen'],
  ['D', 'waiting for the drive', 'cannot be interrupted'],
  ['T', 'stopped', 'paused by a signal'],
  ['Z', 'zombie', 'ended, not yet collected'],
];
