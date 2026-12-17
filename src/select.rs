//! Which processes are listed, by the rules of `ps`.

use std::os::unix::fs::{FileTypeExt, MetadataExt};

use crate::process::Process;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Selection {
    /// `-e`, `-A`: everything.
    pub all: bool,
    /// `-p` and bare numbers.
    pub pids: Vec<u32>,
    /// `-u`: effective user ids.
    pub users: Vec<u32>,
    /// `-C`: names of programs.
    pub names: Vec<Vec<u8>>,
    /// `--ppid`: the children of these.
    pub parents: Vec<u32>,
    /// `-t`: device numbers of terminals, 0 for none.
    pub ttys: Vec<u32>,
    /// `T`: the terminal of neops.
    pub own_tty: bool,
    /// `-s`: session ids.
    pub sessions: Vec<u32>,
    /// `--group` and `-g` with names: effective group ids.
    pub groups: Vec<u32>,
    /// `-G`: real group ids.
    pub real_groups: Vec<u32>,
    /// `-U`: real user ids.
    pub real_users: Vec<u32>,
    /// `-a`: all but session leaders and those without a terminal.
    pub not_leaders_with_tty: bool,
    /// `-d`: all but session leaders.
    pub not_leaders: bool,
    /// `r`: of the chosen ones, only those that are running.
    pub running: bool,
    /// `-N`: all the others instead.
    pub negate: bool,
    /// Whether any option was written the BSD way, without a dash. It changes
    /// what is listed when nothing else says so.
    pub bsd: bool,
    /// `a`: the processes of all users, not only one's own.
    pub any_user: bool,
    /// `g`: the usual ones too, even where processes are named.
    pub usual_too: bool,
    /// `-q`: exactly these, in this order.
    pub quick: Option<Vec<u32>>,
    /// `x`: also those without a terminal.
    pub any_tty: bool,
}

impl Selection {
    /// Whether processes were named, one by one or by their user.
    pub fn has_lists(&self) -> bool {
        let lists = [
            &self.pids,
            &self.users,
            &self.parents,
            &self.ttys,
            &self.sessions,
            &self.groups,
            &self.real_groups,
            &self.real_users,
        ];
        self.own_tty || !self.names.is_empty() || lists.iter().any(|list| !list.is_empty())
    }

    /// Whether anything but the usual choice was asked for.
    pub fn narrowed(&self) -> bool {
        self.has_lists()
            || self.not_leaders
            || self.not_leaders_with_tty
            || self.running
            || self.negate
            || self.quick.is_some()
    }

    /// Whether `p` is listed. `own` is the user and terminal of neops.
    fn takes(&self, p: &Process, own: (u32, u32)) -> bool {
        let chosen = self.chooses(p, own) && (!self.running || p.state == 'R');
        chosen != self.negate
    }

    fn chooses(&self, p: &Process, own: (u32, u32)) -> bool {
        if self.all {
            return true;
        }
        let listed = self.pids.contains(&p.pid)
            || self.users.contains(&p.uid)
            || self.names.iter().any(|name| named(p, name))
            || self.parents.contains(&p.ppid)
            || self.sessions.contains(&p.session)
            || self.groups.contains(&p.gid)
            || self.real_groups.contains(&p.real_gid)
            || self.real_users.contains(&p.real_uid)
            || self.ttys.contains(&p.tty_nr)
            || (self.own_tty && p.tty_nr == own.1);
        let leader = p.session == p.pid;
        let terminal = p.tty_nr != 0;
        match (self.not_leaders_with_tty, self.not_leaders) {
            (true, false) => return listed || (!leader && terminal),
            (false, true) => return listed || !leader,
            // What `ps` makes of both together.
            (true, true) => return listed || !leader || terminal,
            (false, false) => {}
        }
        // What names processes replaces the usual choice; `a` and `x` add to it.
        if self.has_lists() && !self.any_user && !self.any_tty && !self.usual_too {
            return listed;
        }
        let usual = if self.bsd {
            (self.any_user || p.uid == own.0) && (self.any_tty || p.tty_nr != 0)
        } else {
            p.uid == own.0 && p.tty_nr == own.1
        };
        listed || usual
    }

    /// Keeps the selected ones of all processes.
    pub fn apply(&self, processes: &mut Vec<Process>) {
        if let Some(quick) = &self.quick {
            let found = |pid: &u32| processes.iter().find(|p| p.pid == *pid);
            let running = |p: &&Process| !self.running || p.state == 'R';
            *processes = quick
                .iter()
                .filter_map(found)
                .filter(running)
                .cloned()
                .collect();
            return;
        }
        let own_pid = std::process::id();
        let own = processes
            .iter()
            .find(|p| p.pid == own_pid)
            .map(|p| (p.uid, p.tty_nr));
        match own {
            Some(own) => processes.retain(|p| self.takes(p, own)),
            // Without knowing ourselves only what was named can be told apart.
            None if self.narrowed() => processes.retain(|p| self.takes(p, (u32::MAX, 0))),
            None => {}
        }
    }
}

/// Whether `-C name` means `p`. The kernel keeps only 15 characters of a
/// program's name, so what follows them does not count.
fn named(p: &Process, name: &[u8]) -> bool {
    p.raw_name == name || (p.raw_name.len() == 15 && name.starts_with(&p.raw_name))
}

/// The device number of a terminal given as `pts/0`, `tty1`, `1` or
/// `/dev/pts/0`; `?` and `-` mean none.
pub fn terminal_number(name: &str) -> Option<u32> {
    if name == "?" || name == "-" {
        return Some(0);
    }
    let paths = if name.starts_with('/') {
        vec![name.to_string()]
    } else {
        ["", "tty", "pts/"]
            .map(|start| format!("/dev/{start}{name}"))
            .to_vec()
    };
    paths.iter().find_map(|path| {
        let file = std::fs::metadata(path).ok()?;
        // Only terminals: they are character devices.
        let device = file.file_type().is_char_device();
        device.then(|| u32::try_from(file.rdev()).ok()).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, uid: u32, tty_nr: u32) -> Process {
        Process {
            pid,
            uid,
            tty_nr,
            ..Process::default()
        }
    }

    fn taken(selection: Selection) -> Vec<u32> {
        // Ourselves are user 1 on terminal 5.
        let all = [
            process(10, 1, 5),
            process(11, 1, 6),
            process(12, 1, 0),
            process(13, 2, 5),
            process(14, 2, 0),
        ];
        let kept = all.iter().filter(|p| selection.takes(p, (1, 5)));
        kept.map(|p| p.pid).collect()
    }

    #[test]
    fn matches_names_as_ps_does() {
        let with = |name: &str| Process {
            raw_name: name.into(),
            ..Process::default()
        };
        assert!(named(&with("systemd-journal"), b"systemd-journald"));
        assert!(!named(&with("systemd-journal"), b"systemd"));
        // Kernel threads can have longer names, which have to be given in full.
        assert!(!named(&with("kworker/R-rcu_gp"), b"kworker/R-rcu_g"));
    }

    #[test]
    fn follows_the_rules_of_ps() {
        let unix = Selection::default();
        assert_eq!(taken(unix.clone()), [10]);
        let all = Selection {
            all: true,
            ..unix.clone()
        };
        assert_eq!(taken(all), [10, 11, 12, 13, 14]);
        let named = Selection {
            pids: vec![14],
            users: vec![1],
            ..unix
        };
        assert_eq!(taken(named), [10, 11, 12, 14]);

        let bsd = |any_user, any_tty| Selection {
            bsd: true,
            any_user,
            any_tty,
            ..Selection::default()
        };
        // `u`, `a`, `x` and `ax`.
        assert_eq!(taken(bsd(false, false)), [10, 11]);
        assert_eq!(taken(bsd(true, false)), [10, 11, 13]);
        assert_eq!(taken(bsd(false, true)), [10, 11, 12]);
        assert_eq!(taken(bsd(true, true)), [10, 11, 12, 13, 14]);
        let named = Selection {
            pids: vec![14],
            ..bsd(false, false)
        };
        assert_eq!(taken(named), [14]);
    }
}
