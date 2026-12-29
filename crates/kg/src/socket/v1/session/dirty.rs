use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_channel::{Receiver, Sender};
use kg_domain::ThreadId;
use tokio::sync::watch;

const SCREEN_TICK: Duration = Duration::from_millis(33);

struct DirtyState {
    threads: HashSet<(ThreadId, Option<u32>)>,
    closed: bool,
}

pub(super) struct DirtyScreens {
    state: Mutex<DirtyState>,
    signal: Sender<()>,
}

impl DirtyScreens {
    pub(super) fn new(signal: Sender<()>) -> Self {
        Self {
            state: Mutex::new(DirtyState {
                threads: HashSet::new(),
                closed: false,
            }),
            signal,
        }
    }

    pub(super) fn mark(&self, thread_id: ThreadId, terminal: Option<u32>) {
        {
            let mut state = kg_process::lock(&self.state);
            if state.closed {
                return;
            }
            state.threads.insert((thread_id, terminal));
        }
        let _ = self.signal.try_send(());
    }

    pub(super) fn close(&self) {
        kg_process::lock(&self.state).closed = true;
        self.signal.close();
    }

    pub(super) fn start<F, Fut>(
        self: Arc<Self>,
        dirty: Receiver<()>,
        mut cancel: watch::Receiver<bool>,
        deliver: F,
    ) where
        F: Fn(ThreadId, Option<u32>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        super::super::transport::spawn_task(async move {
            loop {
                let stopped = tokio::select! {
                    biased;
                    changed = cancel.changed() => changed.is_err() || *cancel.borrow(),
                    result = dirty.recv() => {
                        if result.is_err() {
                            return;
                        }
                        false
                    }
                };
                if stopped {
                    return;
                }
                tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        if changed.is_err() || *cancel.borrow() {
                            return;
                        }
                    }
                    () = tokio::time::sleep(SCREEN_TICK) => {}
                }
                let batch = {
                    let mut state = kg_process::lock(&self.state);
                    if state.closed {
                        return;
                    }
                    std::mem::take(&mut state.threads)
                };
                for (thread_id, terminal) in batch {
                    deliver(thread_id, terminal).await;
                }
            }
        });
    }
}
