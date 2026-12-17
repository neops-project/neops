//! Which processes are listed, by the rules of `ps`.

use crate::process::Process;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Selection {
    /// `-e`, `-A`: everything.
    pub all: bool,
    /// `-p` and bare numbers.
    pub pids: Vec<u32>,
    /// `-u`: effective user ids.
    pub users: Vec<u32>,
    /// Whether any option was written the BSD way, without a dash. It changes
    /// what is listed when nothing else says so.
    pub bsd: bool,
    /// `a`: the processes of all users, not only one's own.
    pub any_user: bool,
    /// `x`: also those without a terminal.
    pub any_tty: bool,
}

impl Selection {
    /// Whether processes were named, one by one or by their user.
    pub fn has_lists(&self) -> bool {
        !self.pids.is_empty() || !self.users.is_empty()
    }

    /// Whether `p` is listed. `own` is the user and terminal of neops.
    fn takes(&self, p: &Process, own: (u32, u32)) -> bool {
        if self.all {
            return true;
        }
        let listed = self.pids.contains(&p.pid) || self.users.contains(&p.uid);
        // What names processes replaces the usual choice; `a` and `x` add to it.
        if self.has_lists() && !self.any_user && !self.any_tty {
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
        let own_pid = std::process::id();
        let own = processes
            .iter()
            .find(|p| p.pid == own_pid)
            .map(|p| (p.uid, p.tty_nr));
        match own {
            Some(own) => processes.retain(|p| self.takes(p, own)),
            // Without knowing ourselves only what was named can be told apart.
            None if self.has_lists() => processes.retain(|p| self.takes(p, (u32::MAX, 0))),
            None => {}
        }
    }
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
