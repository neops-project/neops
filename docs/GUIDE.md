# neops: the guide

Everything neops does, in detail. For a first look see the [README](../README.md);
for a reference in the terminal, the [man page](../man/neops.1).

## Build and run

    cargo run -- --all
    cargo run -- --all --sort mem
    cargo run -- --all --tree
    cargo run -- --live
    cargo run -- --live --tree
    cargo test

## Options

The options of `ps` that are used most work as they do there, in the UNIX
(`-ef`), BSD (`aux`) and long (`--pid=1`) spellings. The man page has the rules
and all column names.

| Option                  | Meaning                                       |
|-------------------------|-----------------------------------------------|
| (none)                  | your processes on the current terminal        |
| `-e`, `-A`, `--all`     | all processes                                 |
| `-p`, `--pid LIST`      | these processes; a bare number works too      |
| `-u`, `U`, `--user LIST`| the processes of these users                  |
| `-s`, `-g`, `-G`, `-U`    | by session, group or real user                |
| `-a`, `-d`, `r`, `-N`   | no leaders; only running; everything else     |
| `-C LIST`               | the processes of these programs               |
| `--ppid LIST`           | the children of these processes               |
| `-t`, `t`, `T`, `--tty` | by terminal                                   |
| `a`, `x`                | BSD: of all users; also without a terminal    |
| `-f`                    | full format                                   |
| `u`                     | user format, as in `aux`                      |
| `-l`, `-ly`, `l`        | long formats                                  |
| `-o`, `o`, `--format`   | columns of your choice                        |
| `c`                     | program names instead of command lines        |
| `j`, `-j`, `-F`, `v`, `-O` | jobs, extra full, memory, added columns     |
| `Z`, `--context`, `e`, `L` | security label, environment, column names  |
| `s`, `X`, `-c`, `--signames` | signals, registers, scheduling class     |
| `-q`, `S`, `n`, `g`, `-D` | just these; with ended children; by number  |
| `-L`, `-T`, `H`, `m`    | threads                                       |
| `--no-headers`, `h`     | no header line                                |
| `--headers`             | the header on every page                      |
| `w`, `ww`, `--width N`  | how long lines may be                         |
| `--sort`, `k LIST`      | sort by columns; `cpu`, `mem`: biggest first  |
| `O[-]KEYS`              | sort by one-letter keys, as in `ps aux O-r`   |
| `--tree`, `--forest`, `f` | show the process tree                       |
| `-H`                    | tree by indenting only                        |
| `--live`                | full-screen view, refreshes every second      |
| `--web`                 | like `--live`, starting in the live web       |
| `--web-check`           | try what the live web can watch               |
| `--serve`               | the machine as a 3D city in a browser         |
| `--anonymous`           | with `--serve`: hide personal details         |
| `--port PORT`           | port for `--serve` (default 7420)             |
| `--no-mouse`            | leave the mouse to the terminal               |
| `--compact`             | leave out the dashboard                       |
| `--no-color`            | disable colors (`NO_COLOR` works too)         |
| `-h`, `--help`          | show help                                     |

`-s` used to mean `--sort`. It now means what it means in `ps` (sessions), which
neops does not do yet, and says so.

### Looks and compatibility

`ps` options choose the processes and columns. Into a pipe or file the output is
what `ps` prints. On a terminal neops draws a frame and, for `%CPU` and `%MEM`,
bars; without a choice of columns it shows its own view. `tests/like_ps.rs` runs
`ps` and neops side by side and compares them; it is skipped where there is no
`ps` from procps.

## Task manager

`--live` opens a full-screen task manager with six views:

| View          | What it shows                                                  |
|---------------|----------------------------------------------------------------|
| 1 Processes   | dashboard, list or tree, search and detail panel               |
| 2 Graph       | parent, siblings and children of a process as connected boxes  |
| 3 Memory map  | treemap of the memory (or CPU) used by each program            |
| 4 Performance | CPU, cores, memory, network and disk over time                 |
| 5 System      | zoomable map of programs, kernel and hardware, with findings   |
| 6 Web         | the whole machine as an animated graph of what is happening    |

It starts with all processes. Press `?` inside for this list:

### Getting around

The same rules apply everywhere:

- **Enter** (or →) goes into what is selected. The right end of the second line
  says where that leads, for example `⏎ memory of firefox 4211`.
- **Esc** (or ←, Backspace, right click) goes back the way you came. The same
  line shows that way: `‹ esc  Processes › firefox 4211 › its memory`.
- **Digging in never changes the tab.** Each tab has its own path and keeps it
  while you look at another one; a `›` after its name marks that you are further
  down. Press the tab's number again to return to its top.

In the graph and the memory map, and on the top level of the system map, the
four arrows move around the picture instead.

| Key                  | Action                                  |
|----------------------|-----------------------------------------|
| Enter, →             | go into what is selected                |
| Esc, ←               | go back                                 |
| `1`-`6`, Tab         | switch tabs; same number again: its top |
| arrows, PgUp/Dn      | move around                             |
| `g`                  | family graph of the selected process    |
| `v`                  | address space of the selected process   |
| `e`                  | explain the selection (System view)     |
| `/`                  | search by name, command, user or PID    |
| `k`, `K`             | end a process (SIGTERM, SIGKILL)        |
| `z`                  | freeze or resume                        |
| `s`                  | choose another signal                   |
| `n`                  | change the priority                     |
| `c`, `m`, `p`        | sort by CPU, memory, PID                |
| `t`                  | table or tree                           |
| `a`                  | all processes or this terminal          |
| `d`                  | show or hide the diagrams               |
| space, `+`, `-`      | pause, refresh faster or slower         |
| `?`                  | this list                               |
| `q`, Ctrl+C          | quit                                    |

A click selects and a second click goes in. Tabs, the path, column titles and
buttons react to one click, and the wheel moves through lists. While it is captured, hold Shift to select
text, or start with `--no-mouse`.

Every signal asks for confirmation and only `y` sends it. Before acting, neops
checks that the PID still belongs to the same process. It uses `stty` to read
single key presses.

## System map

The top level shows the busiest programs, the four parts of the kernel
(scheduler, memory, files, network) and the hardware below them. Dots on the
lines move faster the more is going on. The findings list names problems in
plain words; Enter on a finding goes to its cause, and Esc comes back. Press `e`
on any level to have the selection explained.

From the top you can dig into:

| Start at      | Then                                                        |
|---------------|-------------------------------------------------------------|
| Memory        | RAM by use → processes of a program → address space         |
| Network       | programs with sockets → their connections and ports         |
| Files         | filesystems → programs using one → the files they have open |
| `services ›`  | services and applications → their processes                 |

`k`, `s`, `n`, `g` and `v` work on any line that stands for a process. The
Scheduler box has no levels of its own yet and leads to the performance charts.

Without root, neops can only look into your own processes: address spaces, open
files and the holders of sockets of other users stay hidden, and the screens say
so. The network screens show rates for the whole machine; the live web counts TCP
traffic for each connection. Services need control groups (cgroup v2), as systemd
sets them up.

## Live web

`neops --web` starts in it. Every program is a node, linked to the one that
started it; the CPU cores sit in the middle, files on the left, other computers
on the right. Dots travel along the lines when something happens: data is read,
written, sent or received, or a core works for a program. The log below says the
same in words.

Arrows or a click select a node and highlight its connections; Enter or a
second click opens its processes. You can look around and rearrange it:

| Mouse                | Keys        |                                          |
|----------------------|-------------|------------------------------------------|
| wheel                | `+` `-`     | zoom, around the pointer or selection    |
| drag the background  | Shift+arrows| pan                                      |
| click the overview   |             | jump there (shown when zoomed or panned) |
| `fit` button         | `0`, Home   | show everything again                    |
|                      | `o`         | zoom in on the selected node             |
| drag a node          | `p`         | pin it in place; `p` again releases it   |
|                      | `u`         | release all pinned nodes                 |

Zooming in makes room for more: further files, computers and programs appear,
from 2× also idle ones, and from 3× each program shows its memory and CPU.

`f`, `w` and `c` switch files, network and CPU on and off, `i` shows idle
programs too, `l` shows every pipe and socket between programs, and space
freezes the picture, which can still be explored.

What can be watched depends on who runs neops:

| Activity                 | Normal user                 | With `sudo`            |
|--------------------------|-----------------------------|------------------------|
| CPU, starts and ends     | all, read twice a second    | all, also very short   |
| TCP traffic              | your own programs           | all                    |
| File reads and writes    | your own, read once a second | every access (fanotify) |
| Signals                  | not visible                 | all (kernel tracing)   |

```bash
cargo build --release
sudo ./target/release/neops --web-check   # try the root sources, then exit
sudo ./target/release/neops --web
```

The root sources only observe: file access is reported after the fact, so no
program is ever held up, and tracing runs in a private instance under
`/sys/kernel/tracing/instances` that is removed when the web is closed. UDP
traffic and Unix sockets are not counted. Libraries and `/proc`, `/sys` and
`/dev` are left out of the files. The web uses noticeably more CPU than the
other views, about a seventh of one core on a desktop with 480 processes.

## City in the browser

```bash
neops --serve
```

prints an address such as `http://127.0.0.1:7420/#…`; open it in a browser to
see the machine as a 3D city that moves with it:

| What you see                        | What it stands for                            |
|-------------------------------------|-----------------------------------------------|
| lots in four districts              | programs: system services, kernel threads, applications, desktop session |
| strips in the applications district | programs started by the same service          |
| a tower on a lot                    | one process; height is its memory             |
| lit windows, colour towards orange  | its CPU use and threads                       |
| red, grey or amber tower            | a zombie, stopped or disk-waiting process     |
| violet ring over a lot              | the program uses the graphics processor       |
| yellow mast with `:port`            | the program waits for network connections     |
| lines through the streets           | pipes and sockets between programs            |
| towers in the middle                | CPU cores: load, temperature (cap), clock (thin bar) |
| rings around them                   | what memory is used for; outer ring: swap     |
| short cylinders and hoops beside    | drives and network cards                      |
| masts, violet block, green cylinder | temperatures, graphics processor, battery     |
| large tanks in the west             | file systems, filled as far as they are used  |
| flat tiles in the west              | files in use                                  |
| gems in the east                    | other computers                               |
| moving dots                         | reads, writes, network and drive traffic, CPU and graphics work, signals |
| cubes above a selected program      | its threads; lines lead to the core they run on |

The page opens **calm**: one building for each program, the processors, memory,
devices and other computers, and the main traffic. **Normal** adds a tower for
each process, files, hardware and more panels. **Everything** also shows where
each core's time goes and how deeply it sleeps, which devices interrupt which
core, USB devices, the drivers in the kernel, process IDs, drive traffic per
process and which core runs what. `details` switches single things; the choice
is kept by the browser.

The panels show the busiest programs, the course of the last minutes, the load
of each processor, readings of the machine and a list of events.

Every panel can be arranged. `–` folds it away, `×` closes it, `panels ▾`
opens it again, and its edges can be dragged: the left column, each panel in it,
the card, the guide and the timeline. In the inspector, `⤢` lets one panel fill
the page (`Esc` goes back), `×` closes it and a `+` button beside the tabs
brings it back, and the lines between panels can be dragged. Double-clicking an
edge gives its usual size, and `usual layout` undoes everything. The browser
keeps the arrangement.

| Action                          | How                                         |
|---------------------------------|---------------------------------------------|
| turn, move, zoom                | drag, drag with the right button, wheel     |
| details of a program            | click: processes, threads, files, sockets   |
| fly to something                | double-click                                |
| search                          | `/`, then a name, PID, file, address or `:port` |
| follow one program              | `F`: the camera stays on it, the rest dims  |
| look back in time               | click or drag in the timeline at the bottom |
| pause, and back to the present  | space, `live` button                        |
| calm, normal, everything        | `1`, `2`, `3`                               |
| choose single things            | `details` or `D`                            |
| change the look                 | `V`: normal, thermal, night vision, old screen |
| whole city, from above          | `0`, `T`                                    |
| hide or show all panels         | `P`                                         |

The server keeps the last 15 minutes (at most 96 MB) in memory, and nothing on
disk. Files, threads and command lines of processes can only be read for the
present, not for the past.

### Anonymous mode

`neops --serve --anonymous` hides what tells who and where, before it leaves the
server: user and computer names, addresses, file paths outside the system's own
folders, command arguments, variable values and kernel messages. The same thing
keeps the same made-up name (`address-3`, `hidden-7.pdf`) while neops runs, so
the city still tells them apart. Names of programs, threads, services and
devices stay; see the [man page](../man/neops.1) for the exact list.

### Taking the tour

The gold `▶ take the tour` button at the top right, or the key `H`, starts a
guided flight over the city. Each stop moves the camera there, draws a pulsing
gold frame, ring or beam around the place, names it with a label and explains it
on a card at the right, with numbers from your own machine under the text.

| Part           | Stops                                                                 |
|----------------|-----------------------------------------------------------------------|
| welcome        | the whole city                                                        |
| the machine    | processor cores, where core time goes, processor power (root mode), interrupts, memory and swap, temperatures, graphics processor, battery, drives, network cards, file systems, files in use, other computers, USB devices, kernel drivers |
| the districts  | system services, applications, desktop session, kernel threads, one building, names, process numbers, drive traffic of each process, which core runs what, threads, what is closed to you (user mode) or runs as root (root mode), service strips, open ports, pipes and sockets, graphics rings |
| what moves     | what the colours of the light mean; starts, ends and signals (root mode) |
| the controls   | the totals, how much to show, looks, moving around, search, the busiest and last minutes, readings and events, the time machine, kernel messages (root mode), the two modes, inspecting and learning |

Every switch in the details menu is shown by some stop, so nothing that the
`everything` level draws goes unexplained.

Stops for things this computer does not have (no battery, no sensors, no USB
devices) are left out, and so are those that need root mode when you run as an
ordinary user. The light at a drive, a network card, a file or a street is
a demonstration, so that it is visible even when the machine is idle.

Each stop turns on what it needs; at the end, or on leaving, everything is as
you had it, and only the fact that you took the tour is remembered. Keys: `→` or `Enter` next,
`←` back, `space` go on by itself, `Esc` or `H` leave. The dots on the card
jump to any stop, `skip part` to the next part. Opening the tutorial ends the
tour, and the button glows until you have taken it once.

### Learning with it

`? learn` in the header, or the key `L`, opens a guide beside the city:
seventeen short chapters on how Linux works and how to see it with neops, from
processes, scheduling and priorities to threads, race conditions, deadlocks,
system calls, file descriptors, pipes, signals, memory, page replacement,
zombies, the network and permissions.

Scheduling, races, deadlocks and page replacement come with simulators: the
textbook algorithms, to play through step by step, followed by the same thing
happening on your own machine.

You try things in a terminal and the guide ticks them off when it sees them
happen, shows live meters for your processes and opens the inspector where
there is something to see. Each chapter has a short question. neops only
watches: the commands are yours, and every one acts only on what you started.
The browser remembers how far you came.

### Inspecting a process

Select a program and press `I`, use `inspect` on its card, or click one of its
processes there. The inspector covers the city. It has five pages, also on the
keys `1` to `5`.

**What it does**

- **right now**: what each thread is doing, in words
- **live story** (root mode): every file opened, read or written, data sent and
  received, programs started and signals sent, as they happen. In user mode
  this is **what changed**, looked up once a second.
- **holds open**: connections, files, pipes and devices
- the course of its processor, memory, drive and network use over the last
  minutes, and the processes that started it and that it started

**Memory** cuts the process into floors, each as high as its share of what is in
RAM: code, libraries, data, heap, stacks and more, with what was swapped out in
the basement. Click a floor to see the files on it.

**Relations** shows the processes above and below it, and a picture of those it
exchanges data with: other programs by pipes, local sockets and connections,
and addresses elsewhere. Network bytes are counted since each connection began.
The kernel keeps no count for pipes and local sockets; root mode counts them
while the inspector is open.

**Permissions** says in short sentences who it runs as, what special rights it
has, how it is fenced in and how close it is to its limits. Of the environment
only the names are sent to the page; a value is fetched when you press `show`.

**Processor time** is a flame graph. neops looks at the stacks of its running
threads 99 times a second (`perf_event_open`, no other tool needed) from the
moment the page is first opened. In user mode that works for your own processes
and shows the program's side; root mode also shows the kernel's. Function names
come from the program and library files, and from their debug packages if
installed (such as `libc6-dbg`). Programs without names show only the file, and
for Python, JavaScript and the like you see the interpreter. Programs built
without frame pointers have shallow or broken stacks.

For the live story neops follows that one process with the kernel's tracing.
The process is not stopped, and only names, addresses and sizes are kept, never
what is read or sent. `Backspace` goes back, space pauses, `Esc` returns to the
city.

### Modes

There are two modes, decided by how neops was started. The page names the one
in use; click the name to see what it shows.

| user mode: `neops --serve` | root mode: `sudo neops --serve` |
|---|---|
| your programs in full; others from outside, in grey | every program in full |
| files and traffic sampled           | every file access                           |
| | signals, programs starting and ending       |
| | a red edge on what runs as root             |
| | kernel messages, processor power in watts   |

Each mode remembers its own choice of details.

```bash
cargo build --release
sudo ./target/release/neops --serve
```

Open the printed address in your normal browser, not one run as root.

The page shows command lines, file names and connections, so:

- the server listens on `127.0.0.1` only; from another device, use
  `ssh -L 7420:127.0.0.1:7420 user@machine`;
- the readings need the key that is part of the printed address and changes at
  every start;
- requests for another host name or from another web page are refused;
- it only reads: nothing can be ended or changed from the browser.

The sources keep running while the server does, even with no browser open. The
browser that shows the city appears in it too. The page is drawn with
[three.js](https://threejs.org) (MIT), a copy of which is built into neops, so
nothing is loaded from the internet.

## Dashboard

In a terminal at least 72 columns wide, panels above the list show CPU usage
(per core, or over time in live mode), memory, swap and task states, and from
112 columns on the programs using the most memory. That last chart adds up the
resident memory of all processes of a program, so shared memory is counted more
than once. The dashboard is left out when the output goes to a pipe.

The **pressure** bars show the share of the last 10 seconds in which at least
one task had to wait for CPU, memory or disk (`/proc/pressure`). Green is below
10 %, yellow below 25 %, red above.

## Detail panel

In the task manager, select a process and press Enter. The panel shows its CPU and
memory over the last two minutes, the chain of parent processes, how its memory
is made up, threads, the core it last ran on, open files and context switches.
Open files are only visible for your own processes.

## Columns

`CPU %` is CPU time divided by the process's lifetime, as in `ps`. In live mode
it is the usage since the last refresh (100 = one full core). The memory bar is
relative to the largest process shown. Narrow terminals drop the `TTY` column,
then `TIME`, then the small bars. These are neops's own columns; for those of
`ps` see [Looks and compatibility](#looks-and-compatibility).

## Layout

- `src/process.rs`: reads the processes from `/proc`
- `src/args.rs`: the command line, in the spellings of `ps`
- `src/select.rs`: which processes are listed
- `src/columns.rs`: the columns of `ps`, their values and the sort order
- `src/table.rs`: prints those columns, plain or with bars
- `src/system.rs`: reads CPU and memory usage of the machine
- `src/ui.rs`: colors, panels, bars and charts
- `src/dashboard.rs`: the panels with diagrams
- `src/detail.rs`: the panel about one process
- `src/display.rs`: the process list
- `src/tree.rs`: orders processes as a tree
- `src/live/`: the task manager and its views
- `src/actions.rs`: signals and priorities
- `src/live/explore/`: the levels of the system map
- `src/live/nav.rs`: the paths through the tabs
- `src/live/web/`: the live web
- `src/watch/`: what the live web and the city watch
- `src/serve/`: the web server, with the page in `assets/`; `assets/layout.js`
  arranges the panels, `anon.rs` is the anonymous mode
- `src/memory.rs`: physical memory and address spaces
- `src/sockets.rs`, `src/files.rs`, `src/services.rs`: network sockets, open
  files and control groups
- `src/canvas.rs`: free-form drawing for the graph and treemap
- `src/main.rs`: help text and the process list
- `tests/like_ps.rs`: compares the output with `ps`
- `man/neops.1`: the man page

## Not yet done

A few corners of `ps` are still missing, such as the rarer `PS_PERSONALITY`
manners; see the [roadmap](ROADMAP.md).
