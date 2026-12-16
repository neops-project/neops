# neops

A small prototype of a modern `ps`, written in Rust. Linux only, no external crates.

## Build and run

    cargo run -- --all
    cargo run -- --all --sort mem
    cargo run -- --all --tree
    cargo run -- --live
    cargo run -- --live --tree
    cargo test

## Options

| Option              | Meaning                                  |
|---------------------|------------------------------------------|
| (none)              | your processes on the current terminal   |
| `-e`, `-A`, `--all` | all processes                            |
| `-s`, `--sort KEY`  | sort by `pid` (default), `cpu` or `mem`  |
| `--tree`, `--forest`| show the process tree                    |
| `--live`            | full-screen view, refreshes every second |
| `--compact`         | leave out the dashboard                  |
| `--no-color`        | disable colors (`NO_COLOR` works too)    |
| `-h`, `--help`      | show help                                |

## Task manager

`--live` opens a full-screen task manager with five views:

| View          | What it shows                                                  |
|---------------|----------------------------------------------------------------|
| 1 Processes   | dashboard, list or tree, search and detail panel               |
| 2 Graph       | parent, siblings and children of a process as connected boxes  |
| 3 Memory map  | treemap of the memory (or CPU) used by each program            |
| 4 Performance | CPU, cores, memory, network and disk over time                 |
| 5 System      | zoomable map of programs, kernel and hardware, with findings   |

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
| `1`-`5`, Tab         | switch tabs; same number again: its top |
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
so. The kernel does not count network traffic per process, so rates are shown
for the whole machine. Services need control groups (cgroup v2), as systemd
sets them up.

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
then `TIME`, then the small bars. In a pipe the list is plain columns without a
frame or totals.

## Layout

- `src/process.rs`: reads the processes from `/proc`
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
- `src/memory.rs`: physical memory and address spaces
- `src/sockets.rs`, `src/files.rs`, `src/services.rs`: network sockets, open
  files and control groups
- `src/canvas.rs`: free-form drawing for the graph and treemap
- `src/main.rs`: options, selection and sorting

## Not yet done

Most `ps` options are missing, for example selecting by PID or user (`-p`, `-u`),
custom columns (`-o`) and threads (`-L`).
