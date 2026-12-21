use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Runtime {
    Tokio(tokio::runtime::Handle),
    Gpui(gpui::BackgroundExecutor),
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tokio(_) => f.write_str("Runtime::Tokio"),
            Self::Gpui(_) => f.write_str("Runtime::Gpui"),
        }
    }
}

impl Runtime {
    #[must_use]
    pub fn tokio(handle: tokio::runtime::Handle) -> Self {
        Self::Tokio(handle)
    }

    #[must_use]
    pub fn gpui(executor: gpui::BackgroundExecutor) -> Self {
        Self::Gpui(executor)
    }

    #[must_use]
    pub fn try_current_tokio() -> Option<Self> {
        tokio::runtime::Handle::try_current().ok().map(Self::Tokio)
    }

    pub fn spawn<F>(&self, future: F) -> RuntimeTask<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self {
            Self::Tokio(handle) => RuntimeTask(Some(TaskInner::Tokio(handle.spawn(future)))),
            Self::Gpui(executor) => RuntimeTask(Some(TaskInner::Gpui(executor.spawn(future)))),
        }
    }

    pub fn spawn_blocking<T, F>(&self, work: F) -> RuntimeTask<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        match self {
            Self::Tokio(handle) => RuntimeTask(Some(TaskInner::Tokio(handle.spawn_blocking(work)))),
            Self::Gpui(executor) => {
                RuntimeTask(Some(TaskInner::Gpui(executor.spawn(async move { work() }))))
            }
        }
    }

    #[must_use]
    pub fn timer(&self, duration: Duration) -> RuntimeTimer {
        match self {
            Self::Tokio(handle) => {
                let _guard = handle.enter();
                RuntimeTimer(TimerInner::Tokio(Box::pin(tokio::time::sleep(duration))))
            }
            Self::Gpui(executor) => RuntimeTimer(TimerInner::Gpui(executor.timer(duration))),
        }
    }

    #[must_use]
    pub fn now(&self) -> Instant {
        match self {
            Self::Tokio(handle) => {
                let _guard = handle.enter();
                tokio::time::Instant::now().into_std()
            }
            Self::Gpui(executor) => executor.now(),
        }
    }
}

enum TaskInner<T> {
    Tokio(tokio::task::JoinHandle<T>),
    Gpui(gpui::Task<T>),
    Ready(Option<T>),
}

#[must_use]
pub struct RuntimeTask<T>(Option<TaskInner<T>>);

impl<T> fmt::Debug for RuntimeTask<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(TaskInner::Tokio(_)) => f.write_str("RuntimeTask::Tokio"),
            Some(TaskInner::Gpui(_)) => f.write_str("RuntimeTask::Gpui"),
            Some(TaskInner::Ready(_)) => f.write_str("RuntimeTask::Ready"),
            None => f.write_str("RuntimeTask::Completed"),
        }
    }
}

impl<T> RuntimeTask<T> {
    pub fn ready(value: T) -> Self {
        Self(Some(TaskInner::Ready(Some(value))))
    }

    pub fn detach(mut self) {
        match self.0.take() {
            Some(TaskInner::Tokio(_) | TaskInner::Ready(_)) | None => {}
            Some(TaskInner::Gpui(task)) => task.detach(),
        }
    }
}

impl<T> Drop for RuntimeTask<T> {
    fn drop(&mut self) {
        if let Some(TaskInner::Tokio(handle)) = self.0.take() {
            handle.abort();
        }
    }
}

impl<T: Unpin + 'static> Future for RuntimeTask<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(inner) = self.0.as_mut() else {
            panic!("RuntimeTask polled after completion");
        };
        match inner {
            TaskInner::Tokio(handle) => match Pin::new(handle).poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(Ok(value)) => {
                    self.0 = None;
                    Poll::Ready(value)
                }
                Poll::Ready(Err(error)) => {
                    self.0 = None;
                    if error.is_panic() {
                        std::panic::resume_unwind(error.into_panic());
                    }
                    panic!("runtime task cancelled: {error}");
                }
            },
            TaskInner::Gpui(task) => match Pin::new(task).poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(value) => {
                    self.0 = None;
                    Poll::Ready(value)
                }
            },
            TaskInner::Ready(value) => match value.take() {
                Some(value) => {
                    self.0 = None;
                    Poll::Ready(value)
                }
                None => panic!("RuntimeTask polled after completion"),
            },
        }
    }
}

enum TimerInner {
    Tokio(Pin<Box<tokio::time::Sleep>>),
    Gpui(gpui::Task<()>),
}

pub struct RuntimeTimer(TimerInner);

impl fmt::Debug for RuntimeTimer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            TimerInner::Tokio(_) => f.write_str("RuntimeTimer::Tokio"),
            TimerInner::Gpui(_) => f.write_str("RuntimeTimer::Gpui"),
        }
    }
}

impl Future for RuntimeTimer {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.0 {
            TimerInner::Tokio(sleep) => sleep.as_mut().poll(cx),
            TimerInner::Gpui(task) => Pin::new(task).poll(cx),
        }
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    const fn assert_send_unpin<T: Send + Unpin>() {}
    assert_send_sync::<Runtime>();
    assert_send_unpin::<RuntimeTask<()>>();
    assert_send_unpin::<RuntimeTimer>();
};

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use super::{Runtime, RuntimeTask};
    use crate::host::database::Database;

    #[test]
    fn ready_task_resolves_immediately_and_detach_and_drop_are_clean() {
        let mut task = RuntimeTask::ready(42);
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        assert!(matches!(Pin::new(&mut task).poll(&mut cx), Poll::Ready(42)));

        RuntimeTask::ready(Ok::<u8, &str>(7)).detach();
        drop(RuntimeTask::ready(9u8));
    }

    #[test]
    fn tokio_runtime_spawns_timers_and_database_without_gpui() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .expect("tokio runtime builds");
        let runtime = Runtime::tokio(rt.handle().clone());

        rt.block_on(async {
            assert_eq!(runtime.spawn(async { 40 + 2 }).await, 42);
            assert_eq!(runtime.spawn_blocking(|| 6 * 7).await, 42);

            let before = runtime.now();
            runtime.timer(Duration::from_millis(5)).await;
            assert!(runtime.now() >= before);

            let dir = tempfile::tempdir().expect("temp dir creates");
            let store = kg_store::Store::open(dir.path().join("kagan.db")).expect("store opens");
            let (db, _task) = Database::new(store, &runtime);
            let projects = db.call(|store| store.projects()).await.expect("query runs");
            assert!(projects.is_empty());
        });
    }

    #[test]
    fn tokio_task_cancels_on_drop_and_runs_when_detached() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .expect("tokio runtime builds");
        let runtime = Runtime::tokio(rt.handle().clone());

        rt.block_on(async {
            let (started_tx, started_rx) = tokio::sync::oneshot::channel();
            let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel::<()>();
            let task = runtime.spawn(async move {
                let _guard = dropped_tx;
                let _ = started_tx.send(());
                std::future::pending::<()>().await;
            });
            started_rx.await.expect("task starts");
            drop(task);
            assert!(matches!(
                tokio::time::timeout(Duration::from_secs(1), dropped_rx).await,
                Ok(Err(_))
            ));

            let (tx, rx) = tokio::sync::oneshot::channel();
            runtime
                .spawn(async move {
                    let _ = tx.send(99u32);
                })
                .detach();
            assert_eq!(rx.await.expect("detached task completes"), 99);
        });
    }

    #[gpui::test]
    async fn gpui_runtime_uses_test_clock_and_runs_database(cx: &mut gpui::TestAppContext) {
        let runtime = Runtime::gpui(cx.background_executor.clone());
        assert_eq!(runtime.spawn(async { 11 + 31 }).await, 42);

        let before = runtime.now();
        let timer = runtime.timer(Duration::from_secs(10));
        cx.background_executor
            .advance_clock(Duration::from_secs(10));
        timer.await;
        assert!(runtime.now().duration_since(before) >= Duration::from_secs(10));

        let dir = tempfile::tempdir().expect("temp dir creates");
        let store = kg_store::Store::open(dir.path().join("kagan.db")).expect("store opens");
        let (db, _task) = Database::new(store, &runtime);
        let projects = db.call(|store| store.projects()).await.expect("query runs");
        assert!(projects.is_empty());
    }
}
