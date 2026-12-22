use crate::leader::Exit;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(windows)]
use super::shared::lock;

pub(super) const DRAIN: Duration = Duration::from_millis(500);

impl super::Terminal {
    /// How the program ended, once it has. `None` while it runs and until the 500 ms drain ends.
    #[must_use]
    pub fn exit(&self) -> Option<Exit> {
        if let Some(exit) = self.ended_with.get() {
            return Some(*exit);
        }
        let (exit, observed) = if let Some(&found) = self.observed.get() {
            found
        } else {
            let exit = self.observe()?;
            // The leader is gone, so its tree is what still holds the pty open. Kill it now, so
            // the output can end.
            #[cfg(unix)]
            kg_process::kill_tree(self.process_id);
            *self.observed.get_or_init(|| (exit, self.now()))
        };
        if !self.ended.load(Ordering::Acquire) && self.now().saturating_sub(observed) < DRAIN {
            return None;
        }
        Some(*self.ended_with.get_or_init(|| exit))
    }

    // The clock the drain cap is read from. A test can drive it.
    fn now(&self) -> Duration {
        #[cfg(test)]
        if let Some(clock) = &self.clock {
            return Duration::from_millis(clock.load(Ordering::Acquire));
        }
        self.epoch.elapsed()
    }

    /// Asks the program and everything it started to end. Its screen is final once `exit` returns `Some`.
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

    /// Whether the program has ended. A background job it left can keep the pty open, so the
    /// output may not be at its end.
    #[must_use]
    pub fn exited(&self) -> bool {
        // ConPTY keeps the output open after the program exits, so ask the process too.
        self.observe().is_some() || self.ended.load(Ordering::Acquire)
    }
}
