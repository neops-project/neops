//! Runs `ps` and neops side by side: into a pipe they should print the same.

use std::collections::BTreeSet;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// Output and exit status.
fn run(program: &str, args: &[&str]) -> (String, i32) {
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .expect("cannot run");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code().unwrap_or(-1),
    )
}

fn ps(args: &[&str]) -> (String, i32) {
    run("ps", args)
}

fn neops(args: &[&str]) -> (String, i32) {
    run(env!("CARGO_BIN_EXE_neops"), args)
}

/// Some machines have no `ps` to compare with, or another one.
fn has_procps() -> bool {
    Command::new("ps")
        .arg("--version")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("procps"))
}

/// A small family that does nothing: a shell, its two children and one
/// grandchild, and a process that has ended but was not collected.
struct Family {
    shell: Child,
    pids: String,
}

impl Family {
    fn start() -> Family {
        let shell = Command::new("sh")
            .args([
                "-c",
                "sh -c 'sleep 61 & exec sleep 62' & nice -n 5 sleep 63 & sleep 0.1 & exec sleep 64",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("cannot start");
        sleep(Duration::from_millis(500));
        let mut pids = vec![shell.id().to_string()];
        let mut at = 0;
        while at < pids.len() {
            let (children, _) = ps(&["-o", "pid=", "--ppid", &pids[at]]);
            pids.extend(children.split_whitespace().map(str::to_string));
            at += 1;
        }
        assert_eq!(pids.len(), 5, "{pids:?}");
        Family {
            shell,
            pids: pids.join(","),
        }
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        // Exactly the processes started here.
        for pid in self.pids.split(',') {
            // The one that ended is gone with its parent.
            let _ = Command::new("kill").arg(pid).stderr(Stdio::null()).status();
        }
        let _ = self.shell.wait();
    }
}

/// Running times move on, so a difference has to stay to count.
fn same(args: &[&str]) -> Result<(), String> {
    let mut seen = String::new();
    for _ in 0..3 {
        let (expected, status) = ps(args);
        let (found, ours) = neops(args);
        if expected == found && status == ours {
            return Ok(());
        }
        seen = format!("{args:?}\n--- ps ({status})\n{expected}--- neops ({ours})\n{found}");
    }
    Err(seen)
}

#[test]
fn prints_what_ps_prints() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let family = Family::start();
    let p = family.pids.as_str();
    let formats: [&[&str]; 125] = [
        &["-p", p],
        &["-f", "-p", p],
        &["u", "-p", p],
        &["up", p],
        &["-o", "pid,ppid,user,uid,comm", "-p", p],
        &[
            "-o",
            "args,cmd,%cpu,%mem,rss,vsz,stat,tty,time,pid",
            "-p",
            p,
        ],
        &[
            "-o",
            "etime,etimes,start,stime,lstart,ni,pri,nlwp,pid",
            "-p",
            p,
        ],
        &[
            "-o",
            "group,gid,ruser,euser,rgroup,rgid,ruid,euid,pid",
            "-p",
            p,
        ],
        &["-o", "lwp,tid,psr,wchan,pgid,sid,state,s,pid", "-p", p],
        &[
            "-o",
            "unit,cgroup,pcpu,pmem,tt,tname,command,ucmd,ucomm,pid",
            "-p",
            p,
        ],
        &["-o", "pid=X,comm=Y", "-p", p],
        &["-o", "pid=", "-o", "comm=", "-p", p],
        &["-o", "user=A_LONG_HEADER,pid", "-p", p],
        &["--forest", "-o", "pid,ppid,cmd", "-p", p],
        &["-H", "-o", "pid,ppid,cmd", "-p", p],
        &["f", "-o", "pid,args", "-p", p],
        &["--forest", "-f", "-p", p],
        &["--forest", "-o", "cmd,pid", "-p", p],
        &["-o", "pid,ppid,cmd", "--sort=-pid", "-p", p],
        &["--forest", "-o", "pid,cmd", "--sort=-pid", "-p", p],
        &["-o", "pid,ni,comm", "--sort=-ni,pid", "-p", p],
        &["f", "-p", p],
        &["--forest", "-p", p],
        &["-l", "-p", p],
        &["-ly", "-p", p],
        &["l", "-p", p],
        &["-fl", "-p", p],
        &["-f", "a", "-p", p],
        &["c", "-p", p],
        &["uc", "-p", p],
        &["--no-headers", "-f", "-p", p],
        &["h", "-p", p],
        &["--headers", "-p", p],
        &["-o", "pid,user", "-p", p],
        &["-o", "pid,ruser=", "-p", p],
        &["-o", "comm,pid=", "-p", p],
        &["-o", "f,flags,sz,addr,opri,priority,pid", "-p", p],
        &["u", "--width", "90", "-p", p],
        &["-f", "--width", "14", "-p", p],
        &["--cols=40", "-o", "pid,args", "-p", p],
        &["-f", "-w", "-p", p],
        &["j", "-p", p],
        &["-j", "-p", p],
        &["-fj", "-p", p],
        &["-jl", "-p", p],
        &["-F", "-p", p],
        &["-Fl", "-p", p],
        &["v", "-p", p],
        &["Z", "-p", p],
        &["-Z", "-p", p],
        &["--context", "-p", p],
        &["--context", "-f", "-p", p],
        &["-fZ", "-p", p],
        &["uZ", "-p", p],
        &["-Zj", "-p", p],
        &["lZ", "-p", p],
        &["O", "%cpu", "-p", p],
        &["-O", "%cpu", "-p", p],
        &["O", "comm,nlwp", "-p", p],
        &["-O", "pid,user", "-p", p],
        &["-F", "-L", "-p", p],
        &["-j", "-L", "-p", p],
        &["-F", "-m", "-p", p],
        &["vm", "-p", p],
        &["-ly", "-F", "-p", p],
        &["-fj", "w", "-p", p],
        &["j", "H", "-p", p],
        &["-j", "-T", "-p", p],
        &["-F", "c", "-p", p],
        &["v", "e", "-p", p],
        &["-F", "e", "-p", p],
        &["e", "-p", p],
        &["eww", "-p", p],
        &["-o", "pid,args", "e", "-p", p],
        &["-o", "pid,comm", "e", "-p", p],
        &["-f", "e", "-p", p],
        &["-o", "pid,tpgid,trs,drs,majflt,minflt,label", "-p", p],
        &["-o", "pid,context", "-p", p],
        &["-fO", "%cpu", "-p", p],
        &["-ef", "-o", "pid,comm", "-p", p],
        &["--context", "-f", "-p", p],
        &["-o", "pid,label,rss,comm", "-p", p],
        &["-f", "-o", "pid,args", "-p", p],
        &["-r", "-p", p],
        &["-s", "999999", "-p", p],
        &["-N", "-e", "-o", "pid"],
        &["s", "-p", p],
        &["X", "-p", p],
        &["-c", "-p", p],
        &["-cl", "-p", p],
        &["-cf", "-p", p],
        &["-Fc", "-p", p],
        &["-jc", "-p", p],
        &["l", "-c", "-p", p],
        &["S", "-p", p],
        &["-f", "S", "-p", p],
        &["n", "-p", p],
        &["nl", "-p", p],
        &["-f", "n", "-p", p],
        &["-o", "pid,cls,class,policy,sched,rtprio", "-p", p],
        &["-o", "pid,pending,blocked,ignored,caught", "-p", p],
        &["-o", "pid,stackp,esp,eip,alarm,tmout", "-p", p],
        &["-D", "%F", "-o", "pid,lstart", "-p", p],
        &["-q", p],
        &["q", p],
        &["-q", p, "-f"],
        &["-o", "suid,svuid,suser,svuser,fuid,fsuid,fuser,fsuser,pid", "-p", p],
        &["-o", "sgid,svgid,sgroup,svgroup,fgid,fsgid,fgroup,fsgroup,pid", "-p", p],
        &["-o", "exe,fname,supgid,supgrp,pid", "-p", p],
        &["-o", "luid,lsession,seat,machine,ouid,slice,uunit,lxc,zone,pid", "-p", p],
        &["-o", "lim,oom,oomadj,pss,uss,size,dsiz,m_drs,m_size,pid", "-p", p],
        &["-o", "rbytes,rchars,rops,wbytes,wchars,wops,wcbytes,pid", "-p", p],
        &["-o", "cgroupns,ipcns,mntns,netns,pidns,timens,userns,utsns,pid", "-p", p],
        &["-o", "numa,sgi_p,longtname,tty4,tty8,cp,cuu,cuc,cputimes,times,pid", "-p", p],
        &["-o", "pri_foo,pri_bar,pri_baz,pri_api,intpri,tgid,lastcpu,cpuid,util,pid", "-p", p],
        &["-o", "ag_id,ag_nice,atime,cgname,tsig,start_stack,wname,uid_hack,trss,tsiz,m_trs,sgi_rss,pagein,pid", "-p", p],
        &["-o", "supgrp:10,exe:8,uunit:6,pid", "-p", p],
        &["-o", "comm:3=ABCDEFGHIJ,user:3,pid:2,args:5,%cpu:1,ppid", "-p", p],
        &["O-p", "-o", "pid", "-p", p],
        &["Orp", "-o", "pid,rss", "-p", p],
        &["O-r", "-o", "pid,rss", "-p", p],
        &["Ou", "-o", "pid,user", "-p", p],
        &["Oc", "-o", "pid,args", "-p", p],
        &["O-t", "-o", "pid,tty", "-p", p],
        &["Of", "-o", "pid,f", "-p", p],
    ];
    let mut differences: Vec<String> = formats.iter().filter_map(|a| same(a).err()).collect();

    // Several trees, which `ps` lists in an order of its own.
    let other = Family::start();
    let both = format!("{p},{}", other.pids);
    for tree in ["--forest", "-H", "f"] {
        differences.extend(same(&[tree, "-o", "pid,ppid,cmd", "-p", &both]).err());
    }
    for sort in ["--sort=pid", "--sort=-pid"] {
        differences.extend(same(&["--forest", sort, "-o", "pid,cmd", "-p", &both]).err());
    }

    let first = p.split(',').next().unwrap_or_default();
    let shell = p.split(',').next().unwrap_or_default();
    for args in [
        &["--ppid", shell, "-o", "pid,comm"][..],
        &["--ppid=999999", "-o", "pid"],
        &["-C", "nosuchprogram"],
        &["-p", "999999999"],
        &["-p", "999999"],
        &[first],
        &["--pid", first],
        &["-f", "-o", "pid", "-p", first],
    ] {
        differences.extend(same(args).err());
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The settings `ps` reads from the environment.
#[test]
fn follows_the_settings_of_ps() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let family = Family::start();
    let p = family.pids.as_str();
    let cases: [(&str, &str, &[&str]); 10] = [
        ("PS_FORMAT", "pid,comm", &["-p", p]),
        ("PS_FORMAT", "pid,comm", &["-f", "-p", p]),
        ("PS_FORMAT", "pid=,user=", &["-p", p]),
        ("COLUMNS", "30", &["-f", "-p", p]),
        ("COLUMNS", "30", &["-ww", "-f", "-p", p]),
        ("LINES", "2", &["--headers", "-p", p]),
        ("PS_PERSONALITY", "bsd", &["-f", "-p", p]),
        ("CMD_ENV", "bsd", &["-p", p]),
        ("PS_PERSONALITY", "linux", &["-f", "-p", p]),
        ("LIBPROC_HIDE_KERNEL", "1", &["-p", p]),
    ];
    let mut differences = Vec::new();
    for (name, value, args) in cases {
        let with = |program: &str| {
            let output = Command::new(program)
                .args(args)
                .env(name, value)
                .output()
                .expect("run");
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        let (expected, found) = (with("ps"), with(env!("CARGO_BIN_EXE_neops")));
        if expected != found {
            differences.push(format!(
                "{name}={value} {args:?}\n--- ps\n{expected}--- neops\n{found}"
            ));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Dates and decimals in other languages. Where the system does not have one,
/// both fall back to English and the comparison says nothing about it.
#[test]
fn writes_dates_as_ps_does_in_other_languages() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let family = Family::start();
    let p = family.pids.as_str();
    let columns = "lstart,start,stime,start_time,bsdstart,cuu,cuc,%cpu,pid";
    let cases: [&[&str]; 4] = [
        &["-o", columns, "-p", p],
        &["-f", "-p", p],
        &["u", "-p", p],
        &["-o", "lstart,pid", "-D", "%c %B %p", "-p", p],
    ];
    let mut differences = Vec::new();
    for language in ["de_DE.UTF-8", "fr_FR.UTF-8", "ja_JP.UTF-8"] {
        for args in cases {
            let with = |program: &str| {
                let output = Command::new(program)
                    .args(args)
                    .env("LC_ALL", language)
                    .output()
                    .expect("run");
                String::from_utf8_lossy(&output.stdout).into_owned()
            };
            let (expected, found) = (with("ps"), with(env!("CARGO_BIN_EXE_neops")));
            if expected != found {
                differences.push(format!(
                    "{language} {args:?}\n--- ps\n{expected}--- neops\n{found}"
                ));
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Idle and batch processes, which show their priorities differently.
#[test]
fn shows_other_scheduling_as_ps_does() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let mut differences = Vec::new();
    for policy in ["-i", "-b"] {
        // Without `chrt` there is nothing to compare.
        let Ok(mut program) = Command::new("chrt")
            .args([policy, "0", "sleep", "30"])
            .spawn()
        else {
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let pid = program.id().to_string();
        let formats = [
            &["-o", "pid,cls,sched,rtprio,ni,pri,stat"][..],
            &["-l"],
            &["l"],
            &["-c"],
        ];
        for format in formats {
            let args = [format, &["-p", &pid]].concat();
            differences.extend(same(&args).err());
        }
        let _ = program.kill();
        let _ = program.wait();
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn prints_odd_characters_as_ps_does() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    // Shells that wait for input, with arguments full of trouble: the second
    // has wide characters where a column is cut off.
    let shells = [
        "a\tb\x1b \u{fc}\u{6f22}\u{85}e\u{301} ".to_string(),
        "\u{6f22}".repeat(20),
    ]
    .map(|argument| {
        Command::new("sh")
            .args(["-c", "read x", &argument])
            .stdin(Stdio::piped())
            .spawn()
            .expect("cannot start")
    });
    sleep(Duration::from_millis(200));
    let pid = format!("{},{}", shells[0].id(), shells[1].id());
    let mut differences = Vec::new();
    for locale in ["C", "C.UTF-8"] {
        for columns in ["pid,args", "args,pid", "comm,pid"] {
            let args = ["-o", columns, "-p", &pid];
            let listed = |program: &str| {
                let mut command = Command::new(program);
                command.args(args).env("LC_ALL", locale);
                command.output().expect("cannot run").stdout
            };
            let (expected, found) = (listed("ps"), listed(env!("CARGO_BIN_EXE_neops")));
            if expected != found {
                differences.push(format!(
                    "{locale} {columns}\nps    {:?}\nneops {:?}",
                    String::from_utf8_lossy(&expected),
                    String::from_utf8_lossy(&found)
                ));
            }
        }
    }
    for mut shell in shells {
        let _ = shell.kill();
        let _ = shell.wait();
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// A program with two threads besides its own, each with a name.
const THREADS: &str = "
import ctypes, threading, time
def work(name):
    ctypes.CDLL(None).prctl(15, name, 0, 0, 0)
    time.sleep(60)
for name in (b'alpha', b'beta'):
    threading.Thread(target=work, args=(name,), daemon=True).start()
time.sleep(60)
";

#[test]
fn lists_threads_as_ps_does() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    // A shell cannot start threads.
    let Ok(mut program) = Command::new("python3").args(["-I", "-c", THREADS]).spawn() else {
        eprintln!("skipped: no python3 to start threads with");
        return;
    };
    sleep(Duration::from_millis(2500));
    let pid = program.id().to_string();
    let formats = [
        "-L",
        "-T",
        "-Lf",
        "-Tf",
        "H",
        "-m",
        "-fm",
        "um",
        "-L u",
        "-T l",
        "-lL",
        "-lm",
        "-fLm",
        "-L -o pid,tid,nlwp,comm,stat,pcpu,time",
        "-mo pid,lwp,nlwp,comm,args,stat,user,ppid,rss,ni,pri,wchan,psr,tty,cgroup,unit",
    ];
    let differences: Vec<String> = formats
        .iter()
        .filter_map(|format| {
            let mut args: Vec<&str> = format.split(' ').collect();
            args.extend(["-p", &pid]);
            same(&args).err()
        })
        .collect();
    let _ = program.kill();
    let _ = program.wait();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// A program whose second thread has used a second of processor time.
const BUSY: &str = "
import threading, time
def work():
    while time.thread_time() < 1.2:
        pass
    print(flush=True)
    time.sleep(60)
threading.Thread(target=work, daemon=True).start()
time.sleep(60)
";

#[test]
fn counts_thread_time_as_ps_does() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let busy = Command::new("python3")
        .args(["-I", "-c", BUSY])
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut program) = busy else {
        eprintln!("skipped: no python3 to start threads with");
        return;
    };
    // It says when the work is done. Soon after its start a process shows how
    // exactly its share of the processor is worked out.
    let mut done = [0];
    let _ = program.stdout.as_mut().map(|out| out.read_exact(&mut done));
    let pid = program.id().to_string();
    let mut differences: Vec<String> = ["-L", "-m"]
        .iter()
        .filter_map(|threads| same(&[threads, "-o", "pid,lwp,time,bsdtime", "-p", &pid]).err())
        .collect();
    // Falling too fast to be the same twice: close is enough.
    let share = |listing: (String, i32)| listing.0.trim().parse::<f64>().unwrap_or(-1.0);
    let args = ["-o", "%cpu=", "-p", &pid];
    let (before, found, after) = (share(ps(&args)), share(neops(&args)), share(ps(&args)));
    if found > before + 0.5 || found < after - 0.5 {
        differences.push(format!("%cpu: ps {before}, neops {found}, ps {after}"));
    }
    let _ = program.kill();
    let _ = program.wait();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The PIDs listed, without those of `ps` and `neops` themselves, also of
/// others that happen to run.
fn pids(listing: &str) -> BTreeSet<u32> {
    listing
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim().split_once(' ')?;
            let lister = matches!(rest.trim(), "ps" | "neops");
            (!lister).then(|| pid.parse().ok())?
        })
        .collect()
}

#[test]
fn selects_what_ps_selects() {
    if !has_procps() {
        eprintln!("skipped: no ps from procps to compare with");
        return;
    }
    let family = Family::start();
    let user = ps(&["-o", "uid=", "-p", "1"]).0.trim().to_string();
    let me = run("id", &["-un"]).0.trim().to_string();
    let selections: [&[&str]; 22] = [
        &[],
        &["-e"],
        &["a"],
        &["x"],
        &["ax"],
        &["u"],
        &["-u", &me],
        &["-u", &user],
        &["U", &me],
        &["-a"],
        &["-d"],
        &["-N", "-p", "1"],
        &["-N", "-u", &me],
        &["-N", "x"],
        &["-s", "1"],
        &["-g", "1"],
        &["-g", "root"],
        &["--group", "0"],
        &["-G", "root"],
        &["-U", &me],
        &["-U", "root", "-u", "root"],
        &["-d", "-N"],
    ];
    for selection in selections {
        // Only the PID and the name, which the BSD forms allow as well.
        let mut args = selection.to_vec();
        args.extend(["-o", "pid,comm"]);
        if selection == ["u"] {
            args = vec!["u"];
        }
        // `u` puts the user first.
        let strip = |listing: String| {
            if selection == ["u"] {
                let words = listing.lines().map(|l| {
                    let mut w = l.split_whitespace().skip(1);
                    format!(
                        "{} {}\n",
                        w.next().unwrap_or(""),
                        l.rsplit(':').next().unwrap_or("")
                    )
                });
                words.map(|l| l.replacen("00 ", "", 1)).collect()
            } else {
                listing
            }
        };
        // Processes come and go: what `ps` saw both before and after must be
        // there, and nothing that it saw neither time.
        let mut problem = None;
        for _ in 0..3 {
            let before = strip(ps(&args).0);
            let found = strip(neops(&args).0);
            let after = strip(ps(&args).0);
            let (before, after) = (pids(&before), pids(&after));
            let found = pids(&found);
            let missing: Vec<u32> = before
                .intersection(&after)
                .filter(|p| !found.contains(p))
                .copied()
                .collect();
            let extra: Vec<u32> = found
                .iter()
                .filter(|p| !before.contains(p) && !after.contains(p))
                .copied()
                .collect();
            if missing.is_empty() && extra.len() <= 1 {
                problem = None;
                break;
            }
            problem = Some(format!(
                "{selection:?}: missing {missing:?}, extra {extra:?}"
            ));
        }
        assert!(problem.is_none(), "{}", problem.unwrap_or_default());
    }
    drop(family);
}
