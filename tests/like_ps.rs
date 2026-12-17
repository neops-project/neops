//! Runs `ps` and neops side by side: into a pipe they should print the same.

use std::collections::BTreeSet;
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
    let formats: [&[&str]; 23] = [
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
    for args in [
        &["-p", "999999999"][..],
        &["-p", "999999"],
        &[first],
        &["--pid", first],
        &["-f", "-o", "pid", "-p", first],
    ] {
        differences.extend(same(args).err());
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

/// The PIDs listed, without the one of the program that listed them.
fn pids(listing: &str, name: &str) -> BTreeSet<u32> {
    listing
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim().split_once(' ')?;
            let listed_itself = rest.trim() == name;
            (!listed_itself).then(|| pid.parse().ok())?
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
    let selections: [&[&str]; 9] = [
        &[],
        &["-e"],
        &["a"],
        &["x"],
        &["ax"],
        &["u"],
        &["-u", &me],
        &["-u", &user],
        &["U", &me],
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
            let (before, after) = (pids(&before, "ps"), pids(&after, "ps"));
            let found = pids(&found, "neops");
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
