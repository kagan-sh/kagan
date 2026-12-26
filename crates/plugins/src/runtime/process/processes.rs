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
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::{MAX_CONCURRENT_PROCESSES, Processes};

    #[test]
    fn concurrent_processes_are_capped_and_slots_are_released() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let runtime = kg_core::Runtime::tokio(rt.handle().clone());
        rt.block_on(async {
            let processes = Arc::new(Processes::default());
            let (started, starts) = async_channel::unbounded();
            let (release, gate) = async_channel::unbounded::<()>();
            let active = Arc::new(AtomicUsize::new(0));
            let peak = Arc::new(AtomicUsize::new(0));
            let total = MAX_CONCURRENT_PROCESSES + 2;
            for index in 0..total {
                let (kill, _killed) = async_channel::bounded(1);
                let (_finish, finished) = async_channel::bounded(1);
                let (started, gate, active, peak) =
                    (started.clone(), gate.clone(), active.clone(), peak.clone());
                processes.spawn(&runtime, index.to_string(), kill, finished, async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    let _ = started.send(()).await;
                    let _ = gate.recv().await;
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            for _ in 0..MAX_CONCURRENT_PROCESSES {
                starts.recv().await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            assert!(starts.try_recv().is_err());
            assert_eq!(active.load(Ordering::SeqCst), MAX_CONCURRENT_PROCESSES);
            release.try_send(()).unwrap();
            starts.recv().await.unwrap();
            for _ in 0..total {
                let _ = release.try_send(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            assert!(peak.load(Ordering::SeqCst) <= MAX_CONCURRENT_PROCESSES);
            assert_eq!(active.load(Ordering::SeqCst), 0);
        });
    }

    #[test]
    fn cancelled_parked_process_does_not_leak_a_slot() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let runtime = kg_core::Runtime::tokio(rt.handle().clone());
        rt.block_on(async {
            let processes = Arc::new(Processes::default());
            let (started, starts) = async_channel::unbounded();
            let (release, gate) = async_channel::unbounded::<()>();
            let active = Arc::new(AtomicUsize::new(0));
            let total = MAX_CONCURRENT_PROCESSES + 2;
            for index in 0..total {
                let (kill, _killed) = async_channel::bounded(1);
                let (_finish, finished) = async_channel::bounded(1);
                let (started, gate, active) = (started.clone(), gate.clone(), active.clone());
                processes.spawn(&runtime, index.to_string(), kill, finished, async move {
                    active.fetch_add(1, Ordering::SeqCst);
                    let _ = started.send(()).await;
                    let _ = gate.recv().await;
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            for _ in 0..MAX_CONCURRENT_PROCESSES {
                starts.recv().await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            let cancelled = kg_process::lock(&processes.inner)
                .running
                .remove(&(MAX_CONCURRENT_PROCESSES + 1).to_string())
                .unwrap()
                .task;
            drop(cancelled);
            tokio::time::sleep(Duration::from_millis(10)).await;
            assert_eq!(active.load(Ordering::SeqCst), MAX_CONCURRENT_PROCESSES);
            assert!(starts.try_recv().is_err());
            for _ in 0..total {
                let _ = release.try_send(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
    }
}
