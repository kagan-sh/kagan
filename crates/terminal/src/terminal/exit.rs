use crate::leader::Exit;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(windows)]
use super::shared::lock;

pub(super) const DRAIN: Duration = Duration::from_millis(500);

/// What one process check says about the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitState {
    Running,
    Draining,
    Exited(Exit),
}

impl super::Terminal {
    /// Checks how the program ended once: running, still draining its output, or final.
    #[must_use]
    pub fn poll_exit(&self) -> ExitState {
        if let Some(exit) = self.ended_with.get() {
            return ExitState::Exited(*exit);
        }
        let (exit, observed) = if let Some(&found) = self.observed.get() {
            found
        } else {
            let Some(exit) = self.observe() else {
                return if self.ended.load(Ordering::Acquire) {
                    ExitState::Draining
                } else {
                    ExitState::Running
                };
            };
            // The leader is gone, so its tree is what still holds the pty open. Kill it now, so
            // the output can end.
            #[cfg(unix)]
            kg_process::kill_tree(self.process_id);
            *self.observed.get_or_init(|| (exit, self.now()))
        };
        if !self.ended.load(Ordering::Acquire) && self.now().saturating_sub(observed) < DRAIN {
            return ExitState::Draining;
        }
        ExitState::Exited(*self.ended_with.get_or_init(|| exit))
    }

    // The clock the drain cap is read from. A test can drive it.
    fn now(&self) -> Duration {
        #[cfg(test)]
        if let Some(clock) = &self.clock {
            return Duration::from_millis(clock.load(Ordering::Acquire));
        }
        self.epoch.elapsed()
    }

    /// Asks the program and everything it started to end. Its screen is final once `poll_exit` says `Exited`.
    pub fn stop(&self) {
        // Unix reads exit from the unreaped child and reaps it in ending; kill the pid and tree here.
        #[cfg(unix)]
        {
            kg_process::kill_leader(self.process_id);
            kg_process::kill_tree(self.process_id);
        }
        #[cfg(windows)]
        {
            if let super::Containment::Job(job) = &self.containment {
                job.terminate();
            }
            if let Some(child) = lock(&self.child).as_mut() {
                // The program may already have exited.
                let _ = child.kill();
            }
        }
    }

    fn observe(&self) -> Option<Exit> {
        crate::leader::exit(self.process_id)
    }
}
