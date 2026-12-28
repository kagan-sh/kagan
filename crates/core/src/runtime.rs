use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

#[cfg(any(test, feature = "test"))]
type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[cfg(any(test, feature = "test"))]
type LocalFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;

#[cfg(any(test, feature = "test"))]
pub trait RuntimeExecutor: fmt::Debug + Send + Sync {
    fn spawn(&self, future: BoxFuture<()>) -> Box<dyn RuntimeHandle>;
    fn spawn_ordered(&self, future: BoxFuture<()>) -> Box<dyn RuntimeHandle>;
    fn spawn_local(&self, future: LocalFuture) -> Box<dyn RuntimeHandle>;
    fn spawn_blocking(&self, work: Box<dyn FnOnce() + Send + 'static>) -> Box<dyn RuntimeHandle>;
    fn timer(&self, duration: Duration) -> BoxFuture<()>;
    fn now(&self) -> Instant;
}

#[cfg(any(test, feature = "test"))]
#[derive(Debug)]
pub enum RuntimeOutcome {
    Done,
    Panic(Box<dyn std::any::Any + Send>),
}

#[cfg(any(test, feature = "test"))]
pub trait RuntimeHandle: Send {
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<RuntimeOutcome>;
    fn detach(self: Box<Self>);
}

#[cfg(any(test, feature = "test"))]
fn custom_task<F, D>(future: F, dispatch: D) -> RuntimeTask<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
    D: FnOnce(BoxFuture<()>) -> Box<dyn RuntimeHandle>,
{
    let (send, receive) = tokio::sync::oneshot::channel();
    let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = ready.clone();
    let handle = dispatch(Box::pin(async move {
        let _ = send.send(future.await);
        done.store(true, std::sync::atomic::Ordering::Release);
    }));
    RuntimeTask(Some(TaskInner::Custom {
        receive,
        handle,
        ready,
    }))
}

#[derive(Clone)]
pub enum Runtime {
    Tokio(tokio::runtime::Handle),
    #[cfg(any(test, feature = "test"))]
    Custom(std::sync::Arc<dyn RuntimeExecutor>),
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tokio(_) => f.write_str("Runtime::Tokio"),
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => write!(f, "Runtime::Custom({executor:?})"),
        }
    }
}

impl Runtime {
    #[must_use]
    pub fn tokio(handle: tokio::runtime::Handle) -> Self {
        Self::Tokio(handle)
    }

    #[must_use]
    pub fn is_tokio(&self) -> bool {
        #[cfg(any(test, feature = "test"))]
        {
            matches!(self, Self::Tokio(_))
        }
        #[cfg(not(any(test, feature = "test")))]
        {
            true
        }
    }

    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn custom(executor: std::sync::Arc<dyn RuntimeExecutor>) -> Self {
        Self::Custom(executor)
    }

    #[cfg(any(test, feature = "test"))]
    pub fn spawn_local<F>(&self, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        if let Self::Custom(executor) = self {
            executor.spawn_local(Box::pin(future)).detach();
        }
    }

    pub fn spawn<F>(&self, future: F) -> RuntimeTask<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self {
            Self::Tokio(handle) => RuntimeTask(Some(TaskInner::Tokio(handle.spawn(future)))),
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => custom_task(future, |future| executor.spawn(future)),
        }
    }

    pub(crate) fn spawn_ordered<F>(&self, future: F) -> RuntimeTask<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self {
            Self::Tokio(handle) => RuntimeTask(Some(TaskInner::Tokio(handle.spawn(future)))),
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => custom_task(future, |future| executor.spawn_ordered(future)),
        }
    }

    pub fn spawn_blocking<T, F>(&self, work: F) -> RuntimeTask<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        match self {
            Self::Tokio(handle) => RuntimeTask(Some(TaskInner::Tokio(handle.spawn_blocking(work)))),
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => {
                let (send, receive) = tokio::sync::oneshot::channel();
                let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let done = ready.clone();
                let handle = executor.spawn_blocking(Box::new(move || {
                    let _ = send.send(work());
                    done.store(true, std::sync::atomic::Ordering::Release);
                }));
                RuntimeTask(Some(TaskInner::Custom {
                    receive,
                    handle,
                    ready,
                }))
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
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => RuntimeTimer(TimerInner::Custom(executor.timer(duration))),
        }
    }

    #[must_use]
    pub fn now(&self) -> Instant {
        match self {
            Self::Tokio(handle) => {
                let _guard = handle.enter();
                tokio::time::Instant::now().into_std()
            }
            #[cfg(any(test, feature = "test"))]
            Self::Custom(executor) => executor.now(),
        }
    }
}

enum TaskInner<T> {
    Tokio(tokio::task::JoinHandle<T>),
    #[cfg(any(test, feature = "test"))]
    Custom {
        receive: tokio::sync::oneshot::Receiver<T>,
        handle: Box<dyn RuntimeHandle>,
        ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    Ready(Option<T>),
    #[cfg(any(test, feature = "test"))]
    Pumped {
        inner: Box<RuntimeTask<T>>,
        done: fn(),
    },
}

#[derive(Clone)]
pub struct OrderedRuntime {
    runtime: Runtime,
    _owner: Option<std::sync::Arc<OrderedOwner>>,
}

impl fmt::Debug for OrderedRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.runtime.fmt(f)
    }
}

struct OrderedOwner {
    stop: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for OrderedOwner {
    fn drop(&mut self) {
        if let Some(stop) = kg_process::lock(&self.stop).take() {
            let _ = stop.send(());
        }
        if let Some(thread) = kg_process::lock(&self.thread).take()
            && std::thread::current().id() != thread.thread().id()
        {
            let _ = thread.join();
        }
    }
}

impl OrderedRuntime {
    /// # Errors
    /// When the ordered executor thread cannot start.
    pub fn new(runtime: &Runtime) -> std::io::Result<Self> {
        match runtime {
            Runtime::Tokio(_) => {
                let (stop, stopping) = tokio::sync::oneshot::channel();
                let (ready, reading) = std::sync::mpsc::sync_channel(1);
                let thread = std::thread::Builder::new()
                    .name("kg-operations".into())
                    .spawn(move || {
                        let built = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build();
                        let runtime = match built {
                            Ok(runtime) => runtime,
                            Err(error) => {
                                let _ = ready.send(Err(error));
                                return;
                            }
                        };
                        if ready.send(Ok(runtime.handle().clone())).is_err() {
                            return;
                        }
                        let _ = runtime.block_on(stopping);
                    })?;
                let handle = reading
                    .recv()
                    .map_err(|_| std::io::Error::other("operations executor stopped"))??;
                Ok(Self {
                    runtime: Runtime::Tokio(handle),
                    _owner: Some(std::sync::Arc::new(OrderedOwner {
                        stop: std::sync::Mutex::new(Some(stop)),
                        thread: std::sync::Mutex::new(Some(thread)),
                    })),
                })
            }
            #[cfg(any(test, feature = "test"))]
            Runtime::Custom(executor) => Ok(Self {
                runtime: Runtime::Custom(executor.clone()),
                _owner: None,
            }),
        }
    }

    pub fn spawn<F>(&self, future: F) -> RuntimeTask<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.runtime.spawn_ordered(future)
    }
}

#[must_use]
pub struct RuntimeTask<T>(Option<TaskInner<T>>);

impl<T> fmt::Debug for RuntimeTask<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(TaskInner::Tokio(_)) => f.write_str("RuntimeTask::Tokio"),
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Custom { .. }) => f.write_str("RuntimeTask::Custom"),
            Some(TaskInner::Ready(_)) => f.write_str("RuntimeTask::Ready"),
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Pumped { .. }) => f.write_str("RuntimeTask::Pumped"),
            None => f.write_str("RuntimeTask::Completed"),
        }
    }
}

impl<T> RuntimeTask<T> {
    pub fn ready(value: T) -> Self {
        Self(Some(TaskInner::Ready(Some(value))))
    }

    #[cfg(any(test, feature = "test"))]
    pub(crate) fn pumped(task: Self, done: fn()) -> Self {
        Self(Some(TaskInner::Pumped {
            inner: Box::new(task),
            done,
        }))
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        match &self.0 {
            Some(TaskInner::Tokio(handle)) => handle.is_finished(),
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Custom { ready, .. }) => {
                ready.load(std::sync::atomic::Ordering::Acquire)
            }
            Some(TaskInner::Ready(_)) => true,
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Pumped { inner, .. }) => inner.is_ready(),
            None => true,
        }
    }

    pub fn detach(mut self) {
        match self.0.take() {
            Some(TaskInner::Tokio(handle)) => drop(handle),
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Custom { handle, .. }) => handle.detach(),
            #[cfg(any(test, feature = "test"))]
            Some(TaskInner::Pumped { inner, .. }) => inner.detach(),
            Some(TaskInner::Ready(_)) | None => {}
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
            unreachable!("RuntimeTask polled after completion");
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
            #[cfg(any(test, feature = "test"))]
            TaskInner::Custom {
                receive, handle, ..
            } => {
                if let Poll::Ready(outcome) = handle.poll(cx) {
                    match outcome {
                        RuntimeOutcome::Done => {}
                        RuntimeOutcome::Panic(payload) => {
                            self.0 = None;
                            std::panic::resume_unwind(payload);
                        }
                    }
                }
                match Pin::new(receive).poll(cx) {
                    Poll::Pending => Poll::Pending,
                    Poll::Ready(Ok(value)) => {
                        self.0 = None;
                        Poll::Ready(value)
                    }
                    Poll::Ready(Err(_)) => {
                        self.0 = None;
                        panic!("runtime task cancelled");
                    }
                }
            }
            TaskInner::Ready(value) => match value.take() {
                Some(value) => {
                    self.0 = None;
                    Poll::Ready(value)
                }
                None => unreachable!("RuntimeTask polled after completion"),
            },
            #[cfg(any(test, feature = "test"))]
            TaskInner::Pumped { inner, done } => {
                let done = *done;
                let ready = match Pin::new(inner.as_mut()).poll(cx) {
                    Poll::Pending => None,
                    Poll::Ready(value) => Some(value),
                };
                match ready {
                    Some(value) => {
                        self.0 = None;
                        done();
                        Poll::Ready(value)
                    }
                    None => Poll::Pending,
                }
            }
        }
    }
}

enum TimerInner {
    Tokio(Pin<Box<tokio::time::Sleep>>),
    #[cfg(any(test, feature = "test"))]
    Custom(Pin<Box<dyn Future<Output = ()> + Send + 'static>>),
}

pub struct RuntimeTimer(TimerInner);

impl fmt::Debug for RuntimeTimer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            TimerInner::Tokio(_) => f.write_str("RuntimeTimer::Tokio"),
            #[cfg(any(test, feature = "test"))]
            TimerInner::Custom(_) => f.write_str("RuntimeTimer::Custom"),
        }
    }
}

impl Future for RuntimeTimer {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.0 {
            TimerInner::Tokio(sleep) => sleep.as_mut().poll(cx),
            #[cfg(any(test, feature = "test"))]
            TimerInner::Custom(task) => task.as_mut().poll(cx),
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

/// A shared multi-threaded tokio runtime for desktop use.
///
/// # Panics
/// This panics when the runtime cannot be created.
#[must_use]
pub fn tokio_runtime() -> Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("kg-runtime")
            .build()
            .unwrap_or_else(|error| panic!("the tokio runtime builds: {error}"))
    });
    Runtime::tokio(runtime.handle().clone())
}

#[cfg(any(test, feature = "test"))]
#[macro_export]
macro_rules! test_runtime {
    ($ui:ident, $executor:expr, $ordered:expr) => {{
        use std::future::Future;
        use std::pin::Pin;
        use std::task::{Context as TaskContext, Poll};
        use $crate::{RuntimeHandle, RuntimeOutcome};
        struct Handle($ui::Task<()>);
        impl RuntimeHandle for Handle {
            fn poll(&mut self, cx: &mut TaskContext<'_>) -> Poll<RuntimeOutcome> {
                Pin::new(&mut self.0)
                    .poll(cx)
                    .map(|()| RuntimeOutcome::Done)
            }
            fn detach(self: Box<Self>) {
                self.0.detach();
            }
        }
        struct Executor {
            background: $ui::BackgroundExecutor,
            ordered: $ui::SendForegroundExecutor,
        }
        impl std::fmt::Debug for Executor {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("TestGpuiExecutor")
            }
        }
        impl $crate::RuntimeExecutor for Executor {
            fn spawn(
                &self,
                future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
            ) -> Box<dyn RuntimeHandle> {
                Box::new(Handle(self.background.spawn(future)))
            }
            fn spawn_ordered(
                &self,
                future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
            ) -> Box<dyn RuntimeHandle> {
                Box::new(Handle(self.ordered.spawn(future)))
            }
            fn spawn_local(
                &self,
                future: Pin<Box<dyn Future<Output = ()> + 'static>>,
            ) -> Box<dyn RuntimeHandle> {
                use std::cell::RefCell;
                use std::collections::HashMap;
                use std::sync::atomic::{AtomicU64, Ordering};
                std::thread_local! {
                    static LOCAL: RefCell<HashMap<u64, Pin<Box<dyn Future<Output = ()> + 'static>>>> =
                        RefCell::new(HashMap::new());
                }
                static NEXT: AtomicU64 = AtomicU64::new(1);
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                LOCAL.with(|tasks| {
                    tasks.borrow_mut().insert(id, future);
                });
                Box::new(Handle(self.ordered.spawn(async move {
                    std::future::poll_fn(|cx| {
                        LOCAL.with(|tasks| {
                            let future = tasks.borrow_mut().remove(&id);
                            let Some(mut future) = future else {
                                return Poll::Ready(());
                            };
                            match future.as_mut().poll(cx) {
                                Poll::Ready(()) => Poll::Ready(()),
                                Poll::Pending => {
                                    tasks.borrow_mut().insert(id, future);
                                    Poll::Pending
                                }
                            }
                        })
                    })
                    .await;
                })))
            }
            fn spawn_blocking(
                &self,
                work: Box<dyn FnOnce() + Send + 'static>,
            ) -> Box<dyn RuntimeHandle> {
                Box::new(Handle(self.background.spawn(async move { work() })))
            }
            fn timer(
                &self,
                duration: std::time::Duration,
            ) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
                Box::pin(self.background.timer(duration))
            }
            fn now(&self) -> std::time::Instant {
                self.background.now()
            }
        }
        $crate::Runtime::custom(std::sync::Arc::new(Executor {
            background: $executor,
            ordered: $ordered,
        }))
    }};
}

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
}
