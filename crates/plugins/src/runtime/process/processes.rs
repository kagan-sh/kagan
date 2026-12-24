use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_channel::{Receiver, Sender};
use kg_core::{Runtime, RuntimeTask};

#[derive(Default)]
pub(crate) struct Processes {
    inner: Mutex<ProcessState>,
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
        let task = runtime.spawn(async move {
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
