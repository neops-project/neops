# Roadmap: the scope of `ps`

What neops is still missing compared with `ps` from procps-ng 4.0.4, in the order
to build it. The order is a judgement about everyday use, not a measurement.

Size: **S** a flag or a column, **M** several related pieces, **L** reworks
something central.

## What neops has today

All four phases, from what people type every day to the rare options, are done.
`tests/like_ps.rs` compares these with `ps` on the same machine.

| `ps` | neops | |
|---|---|---|
| UNIX, BSD and long spellings (`-ef`, `aux`, `--pid=1`) | same | |
| no options, `-e`, `-A`, `a`, `x` | same, also `--all` | |
| `-p`, `--pid`, bare numbers | same | |
| `-u`, `U`, `--user` | same | names from `/etc/passwd` only |
| `-f`, `u` | same | |
| `-o`, `o`, `--format` | same, also `name:width` | all of `ps L` but its own test columns |
| `--sort`, `k` | same, also the words `cpu` and `mem` | |
| `--forest`, `f`, `-H` | same, also `--tree` | |
| exit status 1 when nothing matches | same | 2 for wrong usage, where `ps` has 1 |
| `-C`, `--ppid` | same | |
| `-t`, `t`, `T`, `--tty` | same | |
| `-L`, `-T`, `H`, `m`, `-m` | same | with `--sort` neops keeps the threads that `ps` drops |
| `--no-headers`, `h`, `--headers` | same | |
| `w`, `-w`, `--width`, `--cols`, `--columns` | same | |
| `-l`, `-ly`, `l` | same | |
| `c` | same | |
| `j`, `-j` | same | |
| `-s`, `--sid`, `-g`, `--group`, `-G`, `--Group`, `-U`, `--User` | same | |
| `r`, `-a`, `-d`, `-N`, `--deselect` | same | |
| `e` | same | |
| `-M`, `Z`, `-Z`, `--context` | same | |
| `-F`, `v`, `-O`, `O` | same | |
| `O` to sort, such as `O-r` | same | neops also sorts by `k`, `R` and `v`, which `ps` passes over |
| `L` | same idea | lists the names neops knows |
| `-V`, `--version`, `--help` topics | same spellings | neops's own text |
| `-aux`, `-f -o …` read again as BSD | same | |
| `s`, `X` | same | |
| `--signames` | same layout | neops names the signals correctly, procps-ng 4.0.4 does not |
| `-q`, `q`, `--quick-pid` | same | |
| `-c`, `S`, `--cumulative`, `n`, `g` | same | |
| `-D`, `--date-format`, `--rows`, `--lines` | same | |
| `PS_FORMAT`, `COLUMNS`, `LINES`, `LIBPROC_HIDE_KERNEL` | same | |
| `PS_PERSONALITY`, `CMD_ENV` | `bsd`, `old`, `linux` | the other manners are passed over |

In a pipe the output matches `ps`; on a terminal neops adds a frame and bars.
`-s` no longer stands for `--sort`.

## Still open

- The other manners of `PS_PERSONALITY`, such as `digital` and `sunos4`.
- The columns `_left`, `_right` and `_unlimited`, which test `ps` itself.

## Columns for `-o`

All four groups are done; each column is also a sort key.

1. `pid`, `ppid`, `user`, `uid`, `comm`, `args`/`cmd`, `%cpu`, `%mem`, `rss`,
   `vsz`, `stat`, `tty`, `time`
2. `etime`, `etimes`, `start`, `stime`, `lstart`, `ni`, `pri`, `nlwp`, `group`,
   `gid`, `ruser`, `euser`
3. `lwp`/`tid`, `psr`, `wchan`, `pgid`, `sid`, `state`, `unit`, `cgroup`
4. the rest of `ps L`, such as ids, namespaces, memory and drive counts

## Done means

For each feature: the same processes, columns and header names as `ps` on the
same machine (checked by a test that runs both), an entry in the man page and in
`--help`.
