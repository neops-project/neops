# Roadmap: the scope of `ps`

What neops is still missing compared with `ps` from procps-ng 4.0.4, in the order
to build it. The order is a judgement about everyday use, not a measurement.

Size: **S** a flag or a column, **M** several related pieces, **L** reworks
something central.

## What neops has today

Phase 1, the commands people type every day, is done. `tests/like_ps.rs`
compares these with `ps` on the same machine.

| `ps` | neops | |
|---|---|---|
| UNIX, BSD and long spellings (`-ef`, `aux`, `--pid=1`) | same | |
| no options, `-e`, `-A`, `a`, `x` | same, also `--all` | |
| `-p`, `--pid`, bare numbers | same | |
| `-u`, `U`, `--user` | same | names from `/etc/passwd` only |
| `-f`, `u` | same | |
| `-o`, `o`, `--format` | same | the columns in groups 1 to 3 below |
| `--sort`, `k` | same, also the words `cpu` and `mem` | |
| `--forest`, `f`, `-H` | same, also `--tree` | |
| exit status 1 when nothing matches | same | 2 for wrong usage, where `ps` has 1 |

In a pipe the output matches `ps`; on a terminal neops adds a frame and bars.
`-s` no longer stands for `--sort`.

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

Groups 1 to 3 are done; each is also a sort key.

1. `pid`, `ppid`, `user`, `uid`, `comm`, `args`/`cmd`, `%cpu`, `%mem`, `rss`,
   `vsz`, `stat`, `tty`, `time`
2. `etime`, `etimes`, `start`, `stime`, `lstart`, `ni`, `pri`, `nlwp`, `group`,
   `gid`, `ruser`, `euser`
3. `lwp`/`tid`, `psr`, `wchan`, `pgid`, `sid`, `state`, `unit`, `cgroup`
4. the rest of `ps L`

## Done means

For each feature: the same processes, columns and header names as `ps` on the
same machine (checked by a test that runs both), an entry in the man page and in
`--help`.
