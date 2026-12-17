# Roadmap: the scope of `ps`

What neops is still missing compared with `ps` from procps-ng 4.0.4, in the order
to build it. The order is a judgement about everyday use, not a measurement.

Size: **S** a flag or a column, **M** several related pieces, **L** reworks
something central.

## What neops has today

| `ps` | neops | |
|---|---|---|
| no options: your processes on this terminal | same | |
| `-e`, `-A` | same, also `--all` | |
| `--sort` | `-s`, `--sort` | only `pid`, `cpu`, `mem`, one key, fixed direction |
| `--forest`, `f`, `-H` | `--tree`, `--forest` | only the long spellings |

## Phase 1: the commands people type every day

| # | Feature | Example | What it needs | Size |
|--:|---|---|---|:-:|
| 1 | ps-style arguments | `ps -ef`, `ps aux` | joined flags (`-ef`), BSD flags without a dash (`aux`), values joined or apart (`-p1`, `-p 1`). Everything below depends on it; today `-ef` is "unknown option" | L |
| 2 | BSD user format | `ps aux` | `a`, `x`, `u`; columns USER PID %CPU %MEM VSZ RSS TTY STAT START TIME COMMAND | M |
| 3 | Full format | `ps -ef`, `ps -f` | `-f`; columns UID PID PPID C STIME TTY TIME CMD | S |
| 4 | Select by PID | `ps -p 1234,5678` | `-p`, `--pid`, a bare number; comma and blank lists | S |
| 5 | Choose columns | `ps -eo pid,ppid,%mem,cmd` | `-o`, `--format`, `o`; renaming (`pid=ID`), empty headers (`pid=`) | L |
| 6 | Sort by any column | `ps aux --sort=-%mem` | every `-o` name as a key, `+` and `-`, several keys, `k` | M |
| 7 | Select by user | `ps -u alice` | `-u`, `U`, `--user`; names or numbers | S |
| 8 | Fit for scripts | `ps -p 1 -o comm=` | exit status 1 when nothing matches; in a pipe plain ASCII columns as `ps` prints them, without symbols or bars | M |
| 9 | Tree spellings | `ps auxf`, `ps -ejH` | `f`, `-H`, also inside a selection | S |

## Phase 2: regular use

| # | Feature | Example | What it needs | Size |
|--:|---|---|---|:-:|
| 10 | Select by name | `ps -C nginx` | `-C` | S |
| 11 | Threads | `ps -eLf`, `ps -T -p 1234` | `-L`, `-T`, `H`, `m`, `-m`; LWP, NLWP, SPID | M |
| 12 | Header and width | `ps -e --no-headers`, `ps auxww` | `--no-headers`, `h`, `--headers`; `w`, `ww`, `--width`, `--cols` | S |
| 13 | Children of a process | `ps --ppid 1` | `--ppid` | S |
| 14 | Long format | `ps -l` | `-l`, `l`, `-y`; F, PRI, ADDR, SZ, WCHAN | M |
| 15 | True command name | `ps -ec`, `ps axc` | `c` | S |
| 16 | Select by terminal | `ps -t pts/0` | `-t`, `t`, `T`, `--tty` | S |

## Phase 3: now and then

| # | Feature | Example | What it needs | Size |
|--:|---|---|---|:-:|
| 17 | Jobs format | `ps -ej`, `ps axj` | `-j`, `j`; PGID, SID, TPGID | S |
| 18 | Sessions and groups | `ps -s 100`, `ps -G staff` | `-s`, `--sid`, `-g`, `--group`, `-G`, `--Group` | S |
| 19 | Other selections | `ps r`, `ps -N -u root` | `r`, `-a`, `-d`, `-U`, `--User`, `-N`, `--deselect` | S |
| 20 | Environment | `ps eww -p 1234` | `e` | S |
| 21 | Security label | `ps -eZ` | `-M`, `Z`, `--context` | S |
| 22 | More formats | `ps -eF`, `ps v` | `-F`, `v`, `-O`, `O` | S |
| 23 | List the columns | `ps L` | `L` | S |
| 24 | Version and help | `ps -V`, `ps --help all` | `-V`, `--version`, help by topic | S |

## Phase 4: rare

| # | Feature | What it needs | Size |
|--:|---|---|:-:|
| 25 | Signal and register formats | `s`, `X`, `--signames` | M |
| 26 | Small switches | `-q`/`--quick-pid`, `S`/`--cumulative`, `-D`, `--rows`/`--lines`, `n`, `-c` | M |
| 27 | Settings from the environment | `PS_FORMAT`, `COLUMNS`, `LINES`, the personality variables | S |

## Columns for `-o`

Build them in this order; each is also a sort key.

1. `pid`, `ppid`, `user`, `uid`, `comm`, `args`/`cmd`, `%cpu`, `%mem`, `rss`,
   `vsz`, `stat`, `tty`, `time`
2. `etime`, `etimes`, `start`, `stime`, `lstart`, `ni`, `pri`, `nlwp`, `group`,
   `gid`, `ruser`, `euser`
3. `lwp`/`tid`, `psr`, `wchan`, `pgid`, `sid`, `state`, `unit`, `cgroup`
4. the rest of `ps L`

## To decide before phase 1

- **`-s` clashes.** neops uses it for `--sort`; in `ps` it selects sessions.
  Suggestion: give it back to `ps` and keep `--sort`.
- **Look or compatibility.** Suggestion: the `ps` flags choose processes and
  columns; on a terminal neops keeps its colors and bars, in a pipe the output
  matches `ps`.

## Done means

For each feature: the same processes, columns and header names as `ps` on the
same machine (checked by a test that runs both), an entry in the man page and in
`--help`.
