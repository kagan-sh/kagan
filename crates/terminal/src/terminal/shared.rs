use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use crate::screen::{Edit, SNAPSHOT_MAX, Screen};
use kg_domain::Grid;

pub(super) struct Frame {
    pub(super) version: u64,
    pub(super) grid: Arc<Grid>,
}

#[cfg(test)]
pub(super) type PollGate = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

// What the reader thread and the terminal share. Versions move and grids are built only with the
// screen locked, so a grid's version is the screen's version when it was built.
#[derive(Clone)]
pub(super) struct Shared(Arc<SharedInner>);

impl Deref for Shared {
    type Target = SharedInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub(super) struct SharedInner {
    pub(super) screen: Mutex<Screen>,
    pub(super) frame: Mutex<Frame>,
    pub(super) title: Mutex<Option<String>>,
    pub(super) versions: AtomicU64,
    // A grid was asked for while the screen was busy: the reader builds one after its chunk.
    pub(super) wanted: AtomicBool,
    pub(super) edits: Mutex<Vec<Edit>>,
    pub(super) changed: AtomicBool,
    pub(super) settled: AtomicBool,
    pub(super) snapshot_bound: AtomicUsize,
    pub(super) wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    pub(super) builds: AtomicUsize,
    // Test only: the reader waits on this before it reports end of file.
    #[cfg(any(test, feature = "test"))]
    pub(super) eof_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    // Test only: the teardown waits on this before it publishes the final screen.
    #[cfg(test)]
    pub(super) publish_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    // Test only: the reader sends on the first channel when it reaches its poll, then waits on the second.
    #[cfg(test)]
    pub(super) poll_gate: Mutex<Option<PollGate>>,
}

impl Shared {
    pub(super) fn running(screen: Screen) -> Self {
        Self::parts(screen, None, false)
    }

    pub(super) fn settled(mut screen: Screen) -> Self {
        // Replies to a program that has ended go nowhere.
        let _ = screen.end_hold();
        let title = screen.title().map(str::to_owned);
        Self::parts(screen, title, true)
    }

    fn parts(screen: Screen, title: Option<String>, settled: bool) -> Self {
        let mut grid = screen.grid();
        grid.version = 1;
        Self(Arc::new(SharedInner {
            screen: Mutex::new(screen),
            frame: Mutex::new(Frame {
                version: 1,
                grid: Arc::new(grid),
            }),
            title: Mutex::new(title),
            versions: AtomicU64::new(1),
            wanted: AtomicBool::new(false),
            edits: Mutex::new(Vec::new()),
            changed: AtomicBool::new(false),
            settled: AtomicBool::new(settled),
            snapshot_bound: AtomicUsize::new(SNAPSHOT_MAX),
            wake: Mutex::new(None),
            #[cfg(test)]
            builds: AtomicUsize::default(),
            #[cfg(any(test, feature = "test"))]
            eof_gate: Mutex::default(),
            #[cfg(test)]
            publish_gate: Mutex::default(),
            #[cfg(test)]
            poll_gate: Mutex::default(),
        }))
    }

    pub(super) fn on_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.wake) = Some(Arc::new(wake));
    }

    pub(super) fn wake(&self) {
        let wake = lock(&self.wake).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    pub(super) fn feed(&self, bytes: &[u8]) -> Vec<u8> {
        let mut screen = lock(&self.screen);
        self.drain(&mut screen);
        let (reply, changed) = screen.feed_changed(bytes);
        if changed {
            self.publish(&screen);
        }
        reply
    }

    // Built only when the screen changed since the last grid. It never waits for the reader: while
    // the reader holds the screen, this is the last grid built.
    pub(super) fn grid_arc(&self, ended: bool) -> Arc<Grid> {
        if let Some(mut screen) = try_lock(&self.screen) {
            self.drain(&mut screen);
            self.wanted.store(false, Ordering::Relaxed);
            self.build(&screen);
        } else {
            self.wanted.store(true, Ordering::Relaxed);
            self.mark_changed();
        }
        let mut frame = lock(&self.frame);
        if ended && frame.grid.mouse.is_some() {
            Arc::make_mut(&mut frame.grid).mouse = None;
        }
        Arc::clone(&frame.grid)
    }

    pub(super) fn drained<T>(&self, read: impl FnOnce(&Screen) -> T) -> T {
        let mut screen = lock(&self.screen);
        self.drain(&mut screen);
        read(&screen)
    }

    // Applies the queued changes in order and publishes the result. Call with the screen locked.
    pub(super) fn drain(&self, screen: &mut Screen) {
        let edits = std::mem::take(&mut *lock(&self.edits));
        if edits.is_empty() {
            return;
        }
        for edit in edits {
            screen.apply(edit);
        }
        self.publish(screen);
    }

    // Marks the screen changed; the grid waits until it is read. Call with the screen locked.
    pub(super) fn publish(&self, screen: &Screen) {
        self.versions.fetch_add(1, Ordering::Relaxed);
        {
            let mut title = lock(&self.title);
            if title.as_deref() != screen.title() {
                *title = screen.title().map(str::to_owned);
            }
        }
        if self.wanted.swap(false, Ordering::Relaxed) {
            self.build(screen);
        }
        self.mark_changed();
    }

    fn mark_changed(&self) {
        if !self.changed.swap(true, Ordering::AcqRel) {
            self.wake();
        }
    }

    // Call with the screen locked.
    fn build(&self, screen: &Screen) {
        let version = self.versions.load(Ordering::Relaxed);
        if lock(&self.frame).version >= version {
            return;
        }
        #[cfg(test)]
        self.builds.fetch_add(1, Ordering::Relaxed);
        store_frame(&self.frame, version, screen.grid());
    }
}

// Replaces the frame unless it is newer. The old grid is dropped after the frame lock is released.
pub(super) fn store_frame(frame: &Mutex<Frame>, version: u64, mut grid: Grid) {
    let previous = {
        let mut current = lock(frame);
        if version < current.version {
            return;
        }
        grid.version = version;
        std::mem::replace(
            &mut *current,
            Frame {
                version,
                grid: Arc::new(grid),
            },
        )
    };
    drop(previous);
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    kg_process::lock(mutex)
}

// Takes the lock only if nobody holds it now.
pub(super) fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(_)) => {
            panic!("a shared lock was poisoned by a panicking holder")
        }
        Err(TryLockError::WouldBlock) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Edit;

    #[test]
    fn grid_arc_fast_path_drains_queued_edits() {
        let mut screen = Screen::new(20, 5);
        screen.feed(b"hello grid\r\nsecond line\r\n");
        let shared = Shared::running(screen);
        lock(&shared.edits).push(Edit::Resize(40, 10));
        let grid = shared.grid_arc(false);
        assert_eq!(grid.lines.len(), 10);
        assert_eq!(grid.lines[0].len(), 40);
        assert!(lock(&shared.edits).is_empty(), "the edit stayed queued");
        let text: String = grid.lines[0].iter().map(|cell| cell.c).collect();
        assert!(text.starts_with("hello grid"), "{text:?}");
    }
}
