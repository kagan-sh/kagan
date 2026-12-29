use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_channel::{Receiver, Sender};
use kg_core::{Runtime, RuntimeTask};

const MAX_CONCURRENT_PROCESSES: usize = 8;

pub(crate) struct Processes {
    inner: Mutex<ProcessState>,
    tokens: Sender<()>,
    wait: Receiver<()>,
}

impl Default for Processes {
    fn default() -> Self {
        let (tokens, wait) = async_channel::bounded(MAX_CONCURRENT_PROCESSES);
        for _ in 0..MAX_CONCURRENT_PROCESSES {
            let _ = tokens.try_send(());
        }
        Self {
            inner: Mutex::new(ProcessState::default()),
            tokens,
            wait,
        }
    }
}

struct Slot {
    tokens: Sender<()>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = self.tokens.try_send(());
    }
}

#[derive(Default)]
struct ProcessState {
    next: u64,
    running: BTreeMap<String, Running>,
}

struct Running {
    kill: Sender<()>,
    finished: Receiver<()>,
    task: RuntimeTask<()>,
}

impl Processes {
    pub(crate) fn close(&self) -> Vec<Receiver<()>> {
        let mut state = kg_process::lock(&self.inner);
        for running in state.running.values() {
            running.kill.close();
        }
        std::mem::take(&mut state.running)
            .into_values()
            .map(|running| {
                running.task.detach();
                running.finished
            })
            .collect()
    }

    pub(crate) fn spawn<F>(
        self: &Arc<Self>,
        runtime: &Runtime,
        key: String,
        kill: Sender<()>,
        finished: Receiver<()>,
        work: F,
    ) where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut state = kg_process::lock(&self.inner);
        let owner = self.clone();
        let cleanup = key.clone();
        let wait = self.wait.clone();
        let tokens = self.tokens.clone();
        let task = runtime.spawn(async move {
            if wait.recv().await.is_err() {
                return;
            }
            let _slot = Slot { tokens };
            work.await;
            owner.untrack(&cleanup);
        });
        state.running.insert(
            key,
            Running {
                kill,
                finished,
                task,
            },
        );
    }

    pub(crate) fn next_id(&self) -> String {
        let mut state = kg_process::lock(&self.inner);
        state.next += 1;
        state.next.to_string()
    }

    fn untrack(&self, key: &str) {
        kg_process::lock(&self.inner).running.remove(key);
    }
}

#[cfg(test)]
#[path = "processes_test.rs"]
mod tests;
