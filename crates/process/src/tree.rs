use std::collections::BTreeSet;
use std::process::Command;

use rustix::process::{Pid, Signal, kill_process};

// Pid 0 and 1 are never ours, and `kill -9 -1` would signal everything the user owns.
#[must_use]
pub fn pid_of(raw: u32) -> Option<Pid> {
    i32::try_from(raw)
        .ok()
        .filter(|raw| *raw > 1)
        .and_then(Pid::from_raw)
}

// Kills the leader without reaping it, so its exit can still be read from the same pid.
pub fn kill_leader(raw: u32) {
    if let Some(pid) = pid_of(raw) {
        // The process may already be gone.
        let _ = kill_process(pid, Signal::KILL);
    }
}

// A shell's background jobs keep the pty open after the shell dies, so everything that
// started under the program ends, found with `getsid` and a parent walk for descendants
// that called `setsid` themselves. A pid is checked before the kill: a wrong one ends others.
pub fn kill_tree(raw_leader: u32) {
    let Some(leader) = pid_of(raw_leader) else {
        return;
    };
    let Ok(listed) = Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output() else {
        return;
    };
    let rows: Vec<(u32, Option<u32>)> = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields
                .next()?
                .parse::<u32>()
                .ok()
                .filter(|pid| pid_of(*pid).is_some())?;
            let parent = fields
                .next()
                .and_then(|raw| raw.parse::<u32>().ok())
                .filter(|parent| pid_of(*parent).is_some());
            Some((pid, parent))
        })
        .collect();
    let mut doomed: BTreeSet<u32> = rows
        .iter()
        .filter_map(|(pid, _)| {
            let pid = *pid;
            (sid_of(pid_of(pid)?) == Some(leader)).then_some(pid)
        })
        .collect();
    let mut frontier: Vec<u32> = doomed.iter().copied().collect();
    if !doomed.contains(&raw_leader) {
        frontier.push(raw_leader);
    }
    while let Some(parent) = frontier.pop() {
        for (pid, ppid) in &rows {
            if *ppid == Some(parent) && doomed.insert(*pid) {
                frontier.push(*pid);
            }
        }
    }
    for pid in doomed.into_iter().filter_map(pid_of) {
        // The process may already be gone.
        let _ = kill_process(pid, Signal::KILL);
    }
}

// Linux gives kernel threads and a container's init sid 0, and rustix's `getsid` turns
// that 0 into a `Pid` unchecked, so the call goes to libc. 0 and -1 (no access) mean none.
fn sid_of(pid: Pid) -> Option<Pid> {
    // SAFETY: getsid takes a pid by value and reads no memory of ours.
    let sid = unsafe { libc::getsid(pid.as_raw_nonzero().get()) };
    (sid > 0).then_some(sid).and_then(Pid::from_raw)
}
