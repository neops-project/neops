//! Changing processes: sending signals and setting priorities.

use std::fs;
use std::io;

use crate::process::read_process;

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn setpriority(which: i32, who: u32, priority: i32) -> i32;
}

const PRIO_PROCESS: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Signal {
    Terminate,
    Kill,
    Stop,
    Continue,
    Interrupt,
    Hangup,
}

impl Signal {
    pub const ALL: [Signal; 6] = [
        Signal::Terminate,
        Signal::Kill,
        Signal::Stop,
        Signal::Continue,
        Signal::Interrupt,
        Signal::Hangup,
    ];

    fn number(self) -> i32 {
        match self {
            Signal::Hangup => 1,
            Signal::Interrupt => 2,
            Signal::Kill => 9,
            Signal::Terminate => 15,
            Signal::Continue => 18,
            Signal::Stop => 19,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Signal::Terminate => "SIGTERM",
            Signal::Kill => "SIGKILL",
            Signal::Stop => "SIGSTOP",
            Signal::Continue => "SIGCONT",
            Signal::Interrupt => "SIGINT",
            Signal::Hangup => "SIGHUP",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Signal::Terminate => "ask it to exit cleanly",
            Signal::Kill => "force it to end, unsaved work is lost",
            Signal::Stop => "freeze it until continued",
            Signal::Continue => "resume a frozen process",
            Signal::Interrupt => "like pressing Ctrl+C",
            Signal::Hangup => "terminal closed, many services reload",
        }
    }
}

/// A process chosen for an action. The start time makes sure that we do not
/// hit a new process that was given the same pid in the meantime.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub pid: u32,
    pub start_time: u64,
    pub name: String,
}

/// Checks that the target still exists and returns its pid for system calls.
fn verify(target: &Target) -> Result<i32, String> {
    if target.pid == std::process::id() {
        return Err("that is neops itself, press q to quit".to_string());
    }
    // 0 and negative numbers would address whole groups of processes.
    let pid = i32::try_from(target.pid)
        .ok()
        .filter(|&pid| pid > 0)
        .ok_or("invalid pid")?;
    match read_process(target.pid, 0.0) {
        Some(p) if p.start_time == target.start_time => Ok(pid),
        _ => Err("the process has already exited".to_string()),
    }
}

fn explain(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        "permission denied".to_string()
    } else {
        error.to_string()
    }
}

pub fn send(target: &Target, signal: Signal) -> Result<(), String> {
    let pid = verify(target)?;
    // SAFETY: `kill` takes no pointers.
    if unsafe { kill(pid, signal.number()) } == 0 {
        Ok(())
    } else {
        Err(explain(io::Error::last_os_error()))
    }
}

/// Sets the nice value from -20 (most important) to 19 (least important).
pub fn set_nice(target: &Target, nice: i32) -> Result<(), String> {
    verify(target)?;
    // Linux keeps a priority for each thread, so change all of them.
    let threads = fs::read_dir(format!("/proc/{}/task", target.pid)).map_err(explain)?;
    for thread in threads.flatten() {
        let Some(tid) = thread.file_name().to_str().and_then(|s| s.parse().ok()) else {
            continue;
        };
        // SAFETY: `setpriority` takes no pointers.
        if unsafe { setpriority(PRIO_PROCESS, tid, nice.clamp(-20, 19)) } != 0 {
            return Err(explain(io::Error::last_os_error()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command};

    // These tests only ever touch a `sleep` that they started themselves.
    fn sleeper() -> (Child, Target) {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let start_time = read_process(child.id(), 0.0).unwrap().start_time;
        let target = Target {
            pid: child.id(),
            start_time,
            name: "sleep".to_string(),
        };
        (child, target)
    }

    #[test]
    fn ends_a_process() {
        let (mut child, target) = sleeper();
        send(&target, Signal::Kill).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(send(&target, Signal::Kill).is_err());
    }

    #[test]
    fn lowers_the_priority() {
        let (mut child, target) = sleeper();
        // Only lowering is allowed to everyone, and the tests may already run
        // at a low priority.
        let lower = (read_process(child.id(), 0.0).unwrap().nice + 5).min(19);
        set_nice(&target, lower).unwrap();
        assert_eq!(read_process(child.id(), 0.0).unwrap().nice, lower);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn refuses_a_reused_pid_and_itself() {
        let (mut child, mut target) = sleeper();
        target.start_time += 1;
        assert!(send(&target, Signal::Kill).is_err());
        assert!(child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        child.wait().unwrap();

        target.pid = std::process::id();
        assert!(send(&target, Signal::Kill).is_err());
    }
}
