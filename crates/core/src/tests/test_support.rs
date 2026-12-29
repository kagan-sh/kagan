//! Deterministic single-thread test scheduler used by the host's unit tests.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use crate::{Runtime, TestExecutor, TestHandle, TestOutcome};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type LocalFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;

thread_local! {
    static TASKS: RefCell<HashMap<u64, LocalFuture>> = RefCell::new(HashMap::new());
    static CANCEL: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn drain_cancels() {
    let pending = CANCEL.with(|cancel| std::mem::take(&mut *cancel.borrow_mut()));
    if pending.is_empty() {
        return;
    }
    let removed: Vec<LocalFuture> = TASKS.with(|tasks| {
        let mut tasks = tasks.borrow_mut();
        pending
            .into_iter()
            .filter_map(|id| tasks.remove(&id))
            .collect()
    });
    drop(removed);
}

static NEXT_TASK: AtomicU64 = AtomicU64::new(1);

struct TimerState {
    fired: bool,
    waker: Option<Waker>,
}

struct Timer {
    deadline: Instant,
    state: Arc<Mutex<TimerState>>,
}

struct Ready {
    queue: VecDeque<u64>,
    queued: HashSet<u64>,
    timers: Vec<Timer>,
    now: Instant,
    allow_parking: bool,
}

#[derive(Clone)]
struct Scheduler {
    ready: Arc<Mutex<Ready>>,
}

struct TaskWake {
    ready: Arc<Mutex<Ready>>,
    id: u64,
}

impl Wake for TaskWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut ready = lock_unpoisoned(&self.ready);
        if ready.queued.insert(self.id) {
            ready.queue.push_back(self.id);
        }
    }
}

struct TimerFuture {
    state: Arc<Mutex<TimerState>>,
}

impl Future for TimerFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = lock_unpoisoned(&self.state);
        if state.fired {
            return Poll::Ready(());
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

struct DoneFlag(Arc<AtomicBool>);

impl Drop for DoneFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Ready {
    fn take_due(&mut self) -> Vec<Arc<Mutex<TimerState>>> {
        let now = self.now;
        let mut due = Vec::new();
        let mut keep = Vec::new();
        for timer in self.timers.drain(..) {
            if timer.deadline <= now {
                due.push(timer.state);
            } else {
                keep.push(timer);
            }
        }
        self.timers = keep;
        due
    }
}

fn fire_timers(due: Vec<Arc<Mutex<TimerState>>>) {
    for state in due {
        let waker = {
            let mut state = lock_unpoisoned(&state);
            if state.fired {
                continue;
            }
            state.fired = true;
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Scheduler {
    fn new() -> Self {
        Self {
            ready: Arc::new(Mutex::new(Ready {
                queue: VecDeque::new(),
                queued: HashSet::new(),
                timers: Vec::new(),
                now: Instant::now(),
                allow_parking: false,
            })),
        }
    }

    fn spawn<F>(&self, future: F) -> Task<F::Output>
    where
        F: Future + 'static,
        F::Output: 'static,
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let done = Arc::new(AtomicBool::new(false));
        let marked = done.clone();
        let wrapped = async move {
            let _done = DoneFlag(marked);
            let output = future.await;
            let _ = sender.send(output);
        };
        let id = NEXT_TASK.fetch_add(1, Ordering::Relaxed);
        TASKS.with(|tasks| {
            tasks.borrow_mut().insert(id, Box::pin(wrapped));
        });
        drain_cancels();
        let mut ready = lock_unpoisoned(&self.ready);
        ready.queue.push_back(id);
        ready.queued.insert(id);
        drop(ready);
        Task {
            id,
            receiver: Some(receiver),
            done,
        }
    }

    fn timer(&self, duration: Duration) -> Task<()> {
        let (deadline, state) = {
            let ready = lock_unpoisoned(&self.ready);
            let deadline = ready.now + duration;
            let state = Arc::new(Mutex::new(TimerState {
                fired: duration.is_zero() || deadline <= ready.now,
                waker: None,
            }));
            (deadline, state)
        };
        if !lock_unpoisoned(&state).fired {
            let mut ready = lock_unpoisoned(&self.ready);
            ready.timers.push(Timer {
                deadline,
                state: state.clone(),
            });
        }
        self.spawn(async move {
            TimerFuture { state }.await;
        })
    }

    fn now(&self) -> Instant {
        lock_unpoisoned(&self.ready).now
    }

    fn advance_clock(&self, duration: Duration) {
        let target = {
            let ready = lock_unpoisoned(&self.ready);
            ready.now + duration
        };
        loop {
            self.run();
            let next = {
                let mut ready = lock_unpoisoned(&self.ready);
                let Some(next) = ready.timers.iter().map(|timer| timer.deadline).min() else {
                    if ready.now < target {
                        ready.now = target;
                    }
                    return;
                };
                if next > target {
                    if ready.now < target {
                        ready.now = target;
                    }
                    return;
                }
                if next > ready.now {
                    ready.now = next;
                }
                ready.take_due()
            };
            fire_timers(next);
        }
    }

    fn allow_parking(&self) {
        lock_unpoisoned(&self.ready).allow_parking = true;
    }

    fn advance_to_next_timer(&self) -> bool {
        let due = {
            let mut ready = lock_unpoisoned(&self.ready);
            let Some(next) = ready.timers.iter().map(|timer| timer.deadline).min() else {
                return false;
            };
            if next > ready.now {
                ready.now = next;
            }
            ready.take_due()
        };
        fire_timers(due);
        true
    }

    fn step(&self) -> bool {
        drain_cancels();
        loop {
            let id = {
                let mut ready = lock_unpoisoned(&self.ready);
                let Some(id) = ready.queue.pop_front() else {
                    return false;
                };
                ready.queued.remove(&id);
                id
            };
            let Some(mut task) = TASKS.with(|tasks| tasks.borrow_mut().remove(&id)) else {
                continue;
            };
            let waker = Waker::from(Arc::new(TaskWake {
                ready: self.ready.clone(),
                id,
            }));
            let mut cx = Context::from_waker(&waker);
            match task.as_mut().poll(&mut cx) {
                Poll::Ready(()) => return true,
                Poll::Pending => {
                    TASKS.with(|tasks| {
                        tasks.borrow_mut().insert(id, task);
                    });
                    return true;
                }
            }
        }
    }

    fn run(&self) {
        while self.step() {}
    }

    fn tick(&self) -> bool {
        let ran = self.step();
        if !ran {
            std::thread::sleep(Duration::from_millis(1));
        }
        ran
    }
}

pub struct Task<T> {
    id: u64,
    receiver: Option<tokio::sync::oneshot::Receiver<T>>,
    done: Arc<AtomicBool>,
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if self.receiver.is_some() {
            let id = self.id;
            let removed = TASKS
                .try_with(|tasks| {
                    tasks
                        .try_borrow_mut()
                        .ok()
                        .and_then(|mut tasks| tasks.remove(&id))
                })
                .ok()
                .flatten();
            if removed.is_some() {
                drop(removed);
            } else {
                let _ = CANCEL.try_with(|cancel| cancel.borrow_mut().push(id));
            }
        }
    }
}

impl<T> std::fmt::Debug for Task<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Task").finish_non_exhaustive()
    }
}

impl<T> Task<T> {
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    pub fn detach(mut self) {
        let _ = self.receiver.take();
    }
}

impl<T> Future for Task<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let Some(receiver) = self.receiver.as_mut() else {
            panic!("Task polled after completion");
        };
        match Pin::new(receiver).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(value)) => {
                self.receiver = None;
                Poll::Ready(value)
            }
            Poll::Ready(Err(_)) => panic!("runtime task cancelled"),
        }
    }
}

struct TestSupportHandle(Task<()>);

impl TestHandle for TestSupportHandle {
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<TestOutcome> {
        Pin::new(&mut self.0).poll(cx).map(|()| TestOutcome::Done)
    }

    fn detach(self: Box<Self>) {
        self.0.detach();
    }
}

struct TestSupportExecutor {
    scheduler: Scheduler,
}

impl std::fmt::Debug for TestSupportExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestExecutor")
    }
}

impl TestExecutor for TestSupportExecutor {
    fn now(&self) -> Instant {
        self.scheduler.now()
    }

    fn timer(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(self.scheduler.timer(duration))
    }

    fn spawn(
        &self,
        future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
    ) -> Box<dyn TestHandle> {
        Box::new(TestSupportHandle(self.scheduler.spawn(future)))
    }

    fn spawn_ordered(
        &self,
        future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
    ) -> Box<dyn TestHandle> {
        Box::new(TestSupportHandle(self.scheduler.spawn(future)))
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn TestHandle> {
        Box::new(TestSupportHandle(self.scheduler.spawn(future)))
    }

    fn spawn_blocking(&self, work: Box<dyn FnOnce() + Send + 'static>) -> Box<dyn TestHandle> {
        Box::new(TestSupportHandle(
            self.scheduler.spawn(async move { work() }),
        ))
    }
}

#[derive(Clone)]
pub struct BackgroundExecutor {
    scheduler: Scheduler,
}

impl std::fmt::Debug for BackgroundExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestBackgroundExecutor")
    }
}

impl BackgroundExecutor {
    pub fn spawn<R>(&self, future: impl Future<Output = R> + Send + 'static) -> Task<R>
    where
        R: Send + 'static,
    {
        self.scheduler.spawn(future)
    }

    #[must_use]
    pub fn timer(&self, duration: Duration) -> Task<()> {
        self.scheduler.timer(duration)
    }

    #[must_use]
    pub fn now(&self) -> Instant {
        self.scheduler.now()
    }

    pub fn advance_clock(&self, duration: Duration) {
        self.scheduler.advance_clock(duration);
    }

    pub fn allow_parking(&self) {
        self.scheduler.allow_parking();
    }

    #[must_use]
    pub fn tick(&self) -> bool {
        self.scheduler.tick()
    }
}

#[derive(Clone)]
pub struct ForegroundExecutor {
    scheduler: Scheduler,
}

impl std::fmt::Debug for ForegroundExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestForegroundExecutor")
    }
}

impl ForegroundExecutor {
    pub fn spawn<R>(&self, future: impl Future<Output = R> + 'static) -> Task<R>
    where
        R: 'static,
    {
        self.scheduler.spawn(future)
    }

    #[must_use]
    pub fn to_send(&self) -> SendForegroundExecutor {
        SendForegroundExecutor {
            scheduler: self.scheduler.clone(),
        }
    }

    pub fn block_test<R>(&self, future: impl Future<Output = R>) -> R {
        block_on_with_scheduler(&self.scheduler, future)
    }
}

#[derive(Clone)]
pub struct SendForegroundExecutor {
    scheduler: Scheduler,
}

impl std::fmt::Debug for SendForegroundExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestSendForegroundExecutor")
    }
}

impl SendForegroundExecutor {
    pub fn spawn<R>(&self, future: impl Future<Output = R> + Send + 'static) -> Task<R>
    where
        R: Send + 'static,
    {
        self.scheduler.spawn(future)
    }
}

struct NoopWake(AtomicBool);

impl Wake for NoopWake {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Release);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.store(true, Ordering::Release);
    }
}

fn block_on_with_scheduler<R>(scheduler: &Scheduler, future: impl Future<Output = R>) -> R {
    let wake = Arc::new(NoopWake(AtomicBool::new(false)));
    let waker = Waker::from(wake.clone());
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        wake.0.store(false, Ordering::Release);
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        let mut ran = false;
        while scheduler.step() {
            ran = true;
        }
        if !ran && !wake.0.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "test future did not finish");
            let allow_parking = lock_unpoisoned(&scheduler.ready).allow_parking;
            if allow_parking {
                let started = Instant::now();
                std::thread::sleep(Duration::from_millis(1));
                scheduler.advance_clock(started.elapsed());
            } else if !scheduler.advance_to_next_timer() {
                std::thread::sleep(Duration::from_micros(100));
            }
        }
    }
}

#[derive(Clone)]
pub struct TestAppContext {
    scheduler: Scheduler,
    pub background_executor: BackgroundExecutor,
    pub foreground_executor: ForegroundExecutor,
}

impl std::fmt::Debug for TestAppContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestAppContext").finish_non_exhaustive()
    }
}

impl TestAppContext {
    #[must_use]
    pub fn new() -> Self {
        let scheduler = Scheduler::new();
        Self {
            background_executor: BackgroundExecutor {
                scheduler: scheduler.clone(),
            },
            foreground_executor: ForegroundExecutor {
                scheduler: scheduler.clone(),
            },
            scheduler,
        }
    }

    #[must_use]
    pub fn runtime(&self) -> Runtime {
        Runtime::test(Arc::new(TestSupportExecutor {
            scheduler: self.scheduler.clone(),
        }))
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut TestAppContext) -> R) -> R {
        let mut handle = self.clone();
        f(&mut handle)
    }

    pub fn read<R>(&self, f: impl FnOnce(&TestAppContext) -> R) -> R {
        f(self)
    }

    #[must_use]
    pub fn executor(&self) -> &BackgroundExecutor {
        &self.background_executor
    }

    pub fn run_until_parked(&self) {
        self.scheduler.run();
    }

    #[must_use]
    pub fn foreground_executor(&self) -> &ForegroundExecutor {
        &self.foreground_executor
    }

    pub fn spawn<AsyncFn, R>(&self, f: AsyncFn) -> Task<R>
    where
        AsyncFn: std::ops::AsyncFnOnce(&mut TestAppContext) -> R + 'static,
        R: 'static,
    {
        let mut context = self.clone();
        self.foreground_executor
            .spawn(async move { f(&mut context).await })
    }

    #[cfg(test)]
    pub(crate) fn shutdown() {
        if let Some(workspace) = crate::workspace::test_support::current() {
            workspace.handle().end_programs();
        }
    }
}

impl Default for TestAppContext {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test"))]
struct ClearTasks;

#[cfg(any(test, feature = "test"))]
impl Drop for ClearTasks {
    fn drop(&mut self) {
        let _ = CANCEL.try_with(|cancel| std::mem::take(&mut *cancel.borrow_mut()));
        let leftover = TASKS.try_with(|tasks| std::mem::take(&mut *tasks.borrow_mut()));
        if let Ok(leftover) = leftover {
            drop(leftover);
        }
    }
}

#[cfg(any(test, feature = "test"))]
pub fn set_test_homes(workspace: &mut crate::Workspace, dir: &std::path::Path) {
    workspace
        .homes
        .insert("CLAUDE_CONFIG_DIR", dir.join("claude"));
    workspace.homes.insert("CODEX_HOME", dir.join("codex-home"));
    workspace
        .homes
        .insert("KIMI_CODE_HOME", dir.join("kimi-home"));
}

#[cfg(any(test, feature = "test"))]
pub fn block_on<R>(cx: &TestAppContext, future: impl Future<Output = R>) -> R {
    let _clear = ClearTasks;
    block_on_with_scheduler(&cx.scheduler, future)
}

#[cfg(test)]
pub(crate) mod gpui {
    pub(crate) use super::{BackgroundExecutor, SendForegroundExecutor, Task};
}

#[cfg(test)]
pub(crate) use kg_test_macro::kg_test;
#[cfg(test)]
mod tests {
    use super::TestAppContext;

    #[test]
    fn spawned_tasks_and_timers_are_deterministic() {
        let cx = TestAppContext::new();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = order.clone();
        cx.foreground_executor
            .spawn(async move {
                seen.lock().unwrap().push(1);
            })
            .detach();
        cx.run_until_parked();
        assert_eq!(*order.lock().unwrap(), [1]);

        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = fired.clone();
        let timer = cx
            .background_executor
            .timer(std::time::Duration::from_secs(5));
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mark = done.clone();
        let bg = cx.background_executor.clone();
        let task = bg.spawn(async move {
            timer.await;
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            mark.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        cx.run_until_parked();
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        assert!(done.load(std::sync::atomic::Ordering::SeqCst));
        task.detach();
    }
}
