```
        ███╗   ██╗███████╗ ██████╗ ██████╗ ███████╗
        ████╗  ██║██╔════╝██╔═══██╗██╔══██╗██╔════╝
        ██╔██╗ ██║█████╗  ██║   ██║██████╔╝███████╗
        ██║╚██╗██║██╔══╝  ██║   ██║██╔═══╝ ╚════██║
        ██║ ╚████║███████╗╚██████╔╝██║     ███████║
        ╚═╝  ╚═══╝╚══════╝ ╚═════╝ ╚═╝     ╚══════╝
    ▁▂▁ ▃▅▃ ▂ ▆█▆ ▁▃▁ ▄▄▂ ▇▅ ▂▃▂ ▁█▄ ▃▂ ▅▇▅ ▂▁▃ ▆▃▁
  ───●───────●────────●─────────●───────●───────●──────●───
          a modern ps · task manager · a city you can walk
```

<p align="center">
<b>See what your Linux machine is really doing.</b><br>
A <code>ps</code> you can pipe, a task manager, and your whole machine as a 3D city.<br>
Rust · Linux · no external crates · changes nothing unless you ask it to
</p>

**neops** starts where `ps` stops. It lists your processes, manages them, draws
the whole system as it moves, and teaches how an operating system works, with
your own computer as the example.

<p align="center">
<img src="docs/images/tour.gif" width="100%"
     alt="A tour of neops: the process list, the task manager, memory map, system map and live web in a terminal, then the 3D city, the inspector and the tutorial in a browser">
</p>

<p align="center"><sub>Recorded on a demo machine with made-up programs; the city runs with
<a href="#anonymous-mode"><code>--anonymous</code></a>.</sub></p>

Install it with one command (x86-64 Linux), then run `neops`:

```bash
# Debian, Ubuntu, Mint
curl -fLo neops.deb https://github.com/neops-project/neops/releases/latest/download/neops_amd64.deb && sudo apt install ./neops.deb

# Fedora, RHEL, Rocky, Alma
sudo dnf install https://github.com/neops-project/neops/releases/latest/download/neops_x86_64.rpm

# Arch
git clone https://github.com/neops-project/neops.git && cd neops/packaging/arch && makepkg -si

# Any distribution with Rust installed (builds from source; no man page)
cargo install neops
```

**Is it safe to try?**

- **It only reads.** Nothing changes unless you end, freeze or renice a process
  in the task manager, and it asks first.
- **One program, nothing else.** Built from the Rust standard library only, with
  no other crates. It loads nothing from the internet and sends nothing anywhere.
- **The city stays on your machine.** It listens on `127.0.0.1` only, behind a
  key that changes at every start, and nothing can be changed from the browser.
- **`sudo` is optional.** It adds other users' processes and kernel events. The
  release files can be checked against `SHA256SUMS`.

More in [Root mode and safety](#root-mode-and-safety).

```
      /proc        /sys       fanotify      tracing        perf
        │            │            │            │             │
        └────────────┴────────────┼────────────┴─────────────┘
                              ┌───┴───┐
                              │ neops │
                              └───┬───┘
        ┌───────────────┬─────────┴─────┬────────────────┐
        ▼               ▼               ▼                ▼
      neops        neops --live    neops --web     neops --serve
    a better ps    task manager    the live web    3D city + tutorial
     terminal        terminal        terminal          browser
```

## What you get

| | |
|---|---|
| 📋 **A better `ps`** | the options of `ps`, with bars, colors and a small dashboard; plain columns in a pipe |
| 🎛️ **Task manager** | six tabs: processes, family graph, memory treemap, performance, system map, live web. End, freeze and renice with confirmation |
| 🕸️ **Live web** | programs, cores, files and other computers as an animated graph, right in the terminal |
| 🏙️ **3D city** | the machine in a browser: every program a building, traffic moving between them, and the last minutes to replay |
| 🔬 **Inspector** | one process up close: threads, memory map, relations, permissions and flame graphs |
| 🎓 **Tutorial** | 17 chapters on operating systems, with simulators and tasks that notice when you have done them |

## A look around

### In the terminal

| `neops --all --tree` | `neops --live` |
|:---:|:---:|
| ![The process list sorted by processor use, then the process tree](docs/images/list.png) | ![The task manager with processor, memory and pressure diagrams above the process table](docs/images/live.png) |
| the list and the tree | the task manager |
| ![A treemap of the memory each program uses](docs/images/memory-map.png) | ![The system map: programs, scheduler, memory, files and network, with findings](docs/images/system.png) |
| memory map | system map |

![The live web: programs around the processor, files on the left, other computers on the right](docs/images/web.png)

The live web (`neops --web`): files on the left, other computers on the right.

### In the browser

![The 3D city: programs as buildings in districts, with traffic to files and other computers](docs/images/city.png)

The city (`neops --serve`).

| Inspector | Tutorial |
|:---:|:---:|
| ![The relations of a web server: the database, browser and cache it exchanges data with](docs/images/relations.png) | ![The tutorial beside the city](docs/images/tutorial.png) |
| who a process exchanges data with | learning beside the running machine |

## How it compares

[htop](https://htop.dev), [btop](https://github.com/aristocratos/btop) and
[procs](https://github.com/dalance/procs) are good tools with years of use
behind them. neops overlaps with them and adds a few things they do not do.

| | neops | htop | btop | procs |
|---|---|---|---|---|
| `ps` options, and the same output as `ps` in a pipe | yes | no | no | own format |
| Interactive task manager | yes | yes | yes | watch mode |
| Graphs of processors, memory, drives, network | yes | meters | yes | no |
| Live graph of programs, files and connections | yes | no | no | no |
| 3D view, process inspector, OS tutorial in the browser | yes | no | no | no |
| Runs on | Linux | Linux, macOS, BSDs | Linux, macOS, BSDs | Linux, macOS, Windows, FreeBSD |
| Packaged by distributions | not yet | yes | yes | many |

For a light monitor that runs everywhere, htop and btop are the safer choice.
neops is for seeing how the pieces of a Linux system fit together, and for
replacing `ps` in your scripts without changing them.

## Quick start

You need Linux and [Rust](https://www.rust-lang.org/tools/install) 1.93 or newer.
There is nothing else to download.

```bash
git clone https://github.com/neops-project/neops.git
cd neops
cargo build --release

./target/release/neops                 # your processes, like ps
./target/release/neops --all --tree    # all of them, as a tree
./target/release/neops --live          # the task manager (? for keys, q quits)
./target/release/neops --serve         # the city: open the printed address
```

The city needs a browser with WebGL.

## Install

From a [release](https://github.com/neops-project/neops/releases),
built for x86-64 Linux with glibc 2.28 or newer (Debian 11, Ubuntu 20.04,
RHEL 8 and everything newer):

```bash
sudo apt install ./neops_amd64.deb              # Debian, Ubuntu, Mint
sudo dnf install ./neops_x86_64.rpm             # Fedora, RHEL (openSUSE: zypper install)
tar xzf neops_x86_64-linux.tar.gz               # any other: program, man page, license
```

The files have the same names in every release, so the one-line commands at the
top always fetch the latest one. `SHA256SUMS` lists their checksums.

With Rust installed, `cargo install neops` builds the program from
[crates.io](https://crates.io/crates/neops) on any distribution. It installs
only the program, not the man page.

On Arch, build the package from [`packaging/arch/PKGBUILD`](packaging/arch/PKGBUILD)
with `makepkg -si`. To make releases yourself, see
[`docs/RELEASING.md`](docs/RELEASING.md).

Or from the source you built above:

```bash
sudo install -Dm755 target/release/neops /usr/local/bin/neops
sudo install -Dm644 man/neops.1 /usr/local/share/man/man1/neops.1
man neops
```

Installed there, `sudo neops` works too. To remove it, delete those two files.

## The city

```bash
neops --serve               # your own programs in full, others from outside
sudo neops --serve          # everything
neops --serve --anonymous   # names, addresses and paths hidden
```

Open the address it prints. A building is a program, its height the memory it
uses, its color how busy it is.

| Key | | Key | |
|---|---|---|---|
| `1` `2` `3` | calm, normal, everything | `/` | search name, PID, file, `:port` |
| `I` | inspect the selected program | `F` | follow it |
| `L` | open the tutorial | `V` | change the look |
| `H` | take the tour | `Esc` | leave it |
| `D` | choose details | `P` | hide all panels |
| `0` `T` | whole city, from above | `space` | pause |

Panels can be folded, closed, resized and enlarged, and the browser remembers
how you like them.

### Take the tour

New to it? Press the gold **▶ take the tour** button at the top right (or `H`).
The camera flies over every part of the city in turn, lights it up and says what
it is, with the numbers of your own machine: processor cores, memory, sensors,
network cards, drives, file systems, the districts, ports, streets, and then the
controls of the page. Arrow keys move on, `space` lets it go on by itself, and
`Esc` leaves. Nothing you had switched on or off is changed.

## Learn how an operating system works

Press **`L`** in the city. The guide sits beside your live machine:

```
 1 the system      5 priorities        9 system calls     13 page replacement
 2 processes       6 threads          10 files            14 zombies, orphans
 3 process states  7 races and locks  11 pipes, signals   15 the network
 4 scheduling      8 deadlock         12 memory           16 users, rights
                                                          17 neops in depth
```

Scheduling, races, deadlock and page replacement come with simulators of the
textbook algorithms. Then you try the same thing for real: start a process in a
terminal, and the guide shows what happened and ticks the task off. neops never
runs a command for you.

## Root mode and safety

With `sudo`, neops also sees other users' processes, every file access, signals
and kernel messages. Watching stops or holds up no program. Only the task manager
can end, freeze or renice processes, and it asks before it sends a signal; under
`sudo` that includes other users' processes.

The page shows command lines, file names and connections, so:

- the server listens on `127.0.0.1` only;
- reading needs the key in the printed address, which changes at every start;
- requests for another host name or from another website are refused;
- nothing can be changed or ended from the browser.

**Do not share the address, or screenshots you would not want others to read.**
From another device, use a tunnel: `ssh -L 7420:127.0.0.1:7420 user@machine`.

### Anonymous mode

To show the city to others, in a talk or a screenshot, start it anonymously:

```bash
neops --serve --anonymous
```

User and computer names, network addresses, personal file paths, command
arguments, variable values and kernel messages are hidden before they reach the
browser. Names of programs, threads and devices stay, so still look before you
share.

## Options

The options of `ps` work, written the same way (`-ef`, `aux`, `-p1`). Into a
pipe neops prints what `ps` prints, so scripts can read it; on a terminal it adds
a frame and bars. The few differences are listed under `LIMITATIONS` in the man
page.

```bash
neops aux --sort=-%mem          # who uses the memory
neops -ef --forest              # all processes, as a tree
neops -p 1234 -o pid,comm=NAME  # columns of your choice
neops -u root                   # one user's processes
neops -C pipewire -L            # the threads of a program
neops auxww                     # command lines in full
```

| Option | Meaning |
|---|---|
| `-e`, `-A`, `--all`, `ax` | all processes |
| `-p`, `--pid LIST` | these processes; a bare number works too |
| `-u`, `U`, `--user LIST` | the processes of these users |
| `-s`, `-g`, `-G`, `-U`, `--group LIST` | by session, group or real user |
| `-a`, `-d`, `r`, `-N` | without session leaders; only running; everything else |
| `-C LIST` | the processes of these programs |
| `--ppid LIST` | the children of these processes |
| `-t`, `t`, `T`, `--tty` | by terminal |
| `a`, `x` | BSD style: of all users; also without a terminal |
| `-f` | full format |
| `u` | user format, as in `aux` |
| `-l`, `-ly`, `l` | long formats |
| `-o`, `o`, `--format LIST` | columns of your choice, as in `pid,comm:20=NAME` |
| `c` | program names instead of command lines |
| `j`, `-j`, `-F`, `v`, `-O LIST` | jobs, extra full, virtual memory, your columns added |
| `Z`, `--context`, `e`, `L` | security label, environment, list of columns |
| `s`, `X`, `-c`, `--signames` | signals, registers, scheduling class |
| `-q`, `S`, `n`, `g`, `-D`, `--rows` | just these; with ended children; by number; and more |
| `-L`, `-T`, `H`, `m` | threads |
| `--no-headers`, `h`, `--headers` | without or with repeated headers |
| `w`, `ww`, `--width N` | how long lines may be |
| `--sort`, `k LIST` | sort by any columns, `-` turns one around |
| `O[-]KEYS` | sort by one-letter keys, as in `ps aux O-r` |
| `--tree`, `--forest`, `f`, `-H` | process tree |
| `--live` | task manager |
| `--web` | task manager, starting in the live web |
| `--web-check` | test what can be watched on this machine |
| `--serve` | the 3D city |
| `--anonymous` | with `--serve`: hide names, addresses, paths and arguments |
| `--port PORT` | port for `--serve` (default 7420) |
| `--no-mouse` | leave the mouse to the terminal |
| `--compact` | no dashboard |
| `--no-color` | no colors (`NO_COLOR` works too) |
| `-h`, `--help` | help |

The exit status is 1 when no process matched, as with `ps`.

## Documentation

- [`docs/GUIDE.md`](docs/GUIDE.md): every view and key in detail
- [`man/neops.1`](man/neops.1): the man page (`man -l man/neops.1`)

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Where `ps` from procps is installed, `cargo test` also compares the output of
both on your machine.

The program uses the Rust standard library only; the page is plain JavaScript
with no build step. A test makes sure the man page lists every option.

To report a problem, share feedback or send a change, see
[CONTRIBUTING.md](CONTRIBUTING.md).

neops was written with the help of an AI assistant, [Claude](https://claude.com)
by Anthropic, used through Claude Code. The commits carry no co-author line for
it; this is where it is said.

## Limitations

A young project, for Linux only.

- The rarer `PS_PERSONALITY` manners of `ps` and the columns that test `ps`
  itself are not supported.
- The live web does not count UDP traffic or Unix sockets.
- Flame graphs of scripts show the interpreter.

## Third-party code

The city is drawn with [three.js](https://threejs.org), MIT license, included in
[`src/serve/assets/vendor`](src/serve/assets/vendor) so that nothing is loaded
from the internet.

## License

neops is released under the [MIT license](LICENSE).
