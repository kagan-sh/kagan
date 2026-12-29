use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::{MAX_CONCURRENT_PROCESSES, Processes};

fn spawn_gated(
    processes: &Arc<Processes>,
    runtime: &kg_core::Runtime,
    total: usize,
    peak: Option<&Arc<AtomicUsize>>,
) -> (
    async_channel::Receiver<()>,
    async_channel::Sender<()>,
    Arc<AtomicUsize>,
) {
    let (started, starts) = async_channel::unbounded();
    let (release, gate) = async_channel::unbounded::<()>();
    let active = Arc::new(AtomicUsize::new(0));
    for index in 0..total {
        let (kill, _killed) = async_channel::bounded(1);
        let (_finish, finished) = async_channel::bounded(1);
        let (started, gate, active, peak) =
            (started.clone(), gate.clone(), active.clone(), peak.cloned());
        processes.spawn(runtime, index.to_string(), kill, finished, async move {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some(peak) = peak {
                peak.fetch_max(now, Ordering::SeqCst);
            }
            let _ = started.send(()).await;
            let _ = gate.recv().await;
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
    (starts, release, active)
}

#[test]
fn concurrent_processes_are_capped_and_slots_are_released() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let runtime = kg_core::Runtime::tokio(rt.handle().clone());
    rt.block_on(async {
        let processes = Arc::new(Processes::default());
        let peak = Arc::new(AtomicUsize::new(0));
        let total = MAX_CONCURRENT_PROCESSES + 2;
        let (starts, release, active) = spawn_gated(&processes, &runtime, total, Some(&peak));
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
        let total = MAX_CONCURRENT_PROCESSES + 2;
        let (starts, release, active) = spawn_gated(&processes, &runtime, total, None);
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
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while active.load(Ordering::SeqCst) != 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "cancelled process leaked a slot: {} still active",
                active.load(Ordering::SeqCst)
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (restarts, release_again, active_again) =
            spawn_gated(&processes, &runtime, MAX_CONCURRENT_PROCESSES, None);
        for slot in 0..MAX_CONCURRENT_PROCESSES {
            tokio::time::timeout(Duration::from_secs(2), restarts.recv())
                .await
                .unwrap_or_else(|_| {
                    panic!("slot {slot} stayed leaked after cancelling a parked process")
                })
                .unwrap();
        }
        assert_eq!(
            active_again.load(Ordering::SeqCst),
            MAX_CONCURRENT_PROCESSES
        );
        for _ in 0..MAX_CONCURRENT_PROCESSES {
            release_again.try_send(()).unwrap();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while active_again.load(Ordering::SeqCst) != 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "a restarted process stayed active"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
}
