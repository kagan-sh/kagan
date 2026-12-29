use std::any::{Any, TypeId};
use std::cell::{Ref, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use kg_core::{Runtime, TestExecutor, TestHandle, TestOutcome};

type LocalFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;

thread_local! {
    static TASKS: RefCell<HashMap<u64, LocalFuture>> = RefCell::new(HashMap::new());
}

static NEXT_TASK: AtomicU64 = AtomicU64::new(1);

struct TimerState {
    fired: bool,
    waker: Option<Waker>,
}

struct TimerEntry {
    deadline: Instant,
    state: Arc<Mutex<TimerState>>,
}

struct Ready {
    queue: VecDeque<u64>,
    queued: HashSet<u64>,
    timers: Vec<TimerEntry>,
    now: Instant,
    allow_parking: bool,
}

#[derive(Clone)]
struct Scheduler {
    ready: Arc<Mutex<Ready>>,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestScheduler")
    }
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
        let mut ready = self.ready.lock().expect("schedule");
        if ready.queued.insert(self.id) {
            ready.queue.push_back(self.id);
        }
    }
}

pub(crate) struct TimerFuture {
    state: Arc<Mutex<TimerState>>,
}

impl Future for TimerFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = self.state.lock().expect("timer state");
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
            let mut state = state.lock().expect("timer state");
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
        let wrapped = async move {
            let _done = DoneFlag(done);
            let output = future.await;
            let _ = sender.send(output);
        };
        let id = NEXT_TASK.fetch_add(1, Ordering::Relaxed);
        TASKS.with(|tasks| {
            tasks.borrow_mut().insert(id, Box::pin(wrapped));
        });
        let mut ready = self.ready.lock().expect("schedule");
        ready.queue.push_back(id);
        ready.queued.insert(id);
        drop(ready);
        Task {
            id,
            receiver: Some(receiver),
        }
    }

    fn timer(&self, duration: Duration) -> TimerFuture {
        let (deadline, state) = {
            let ready = self.ready.lock().expect("schedule");
            let deadline = ready.now + duration;
            let state = Arc::new(Mutex::new(TimerState {
                fired: duration.is_zero(),
                waker: None,
            }));
            (deadline, state)
        };
        if !state.lock().expect("timer").fired {
            let mut ready = self.ready.lock().expect("schedule");
            ready.timers.push(TimerEntry {
                deadline,
                state: state.clone(),
            });
        }
        TimerFuture { state }
    }

    fn now(&self) -> Instant {
        self.ready.lock().expect("schedule").now
    }

    fn advance_clock(&self, duration: Duration) {
        let target = {
            let ready = self.ready.lock().expect("schedule");
            ready.now + duration
        };
        loop {
            self.run();
            let due = {
                let mut ready = self.ready.lock().expect("schedule");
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
            fire_timers(due);
        }
    }

    fn allow_parking(&self) {
        self.ready.lock().expect("schedule").allow_parking = true;
    }

    fn advance_to_next_timer(&self) -> bool {
        let due = {
            let mut ready = self.ready.lock().expect("schedule");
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
        loop {
            let id = {
                let mut ready = self.ready.lock().expect("schedule");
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
            if task.as_mut().poll(&mut cx).is_pending() {
                TASKS.with(|tasks| {
                    tasks.borrow_mut().insert(id, task);
                });
            }
            return true;
        }
    }

    fn run(&self) {
        while self.step() {}
    }
}

pub(crate) struct Task<T> {
    id: u64,
    receiver: Option<tokio::sync::oneshot::Receiver<T>>,
}

impl<T> Unpin for Task<T> {}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        if self.receiver.is_some() {
            let id = self.id;
            let _ = TASKS.try_with(|tasks| {
                if let Ok(mut tasks) = tasks.try_borrow_mut() {
                    tasks.remove(&id);
                }
            });
        }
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

impl<T> Task<T> {
    pub(crate) fn detach(mut self) {
        let _ = self.receiver.take();
    }
}

struct Handle(Task<()>);

impl TestHandle for Handle {
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<TestOutcome> {
        Pin::new(&mut self.0).poll(cx).map(|()| TestOutcome::Done)
    }

    fn detach(self: Box<Self>) {
        self.0.detach();
    }
}

struct Executor {
    scheduler: Scheduler,
}

impl std::fmt::Debug for Executor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestExecutor")
    }
}

impl TestExecutor for Executor {
    fn spawn(
        &self,
        future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
    ) -> Box<dyn TestHandle> {
        Box::new(Handle(self.scheduler.spawn(future)))
    }

    fn spawn_ordered(
        &self,
        future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>,
    ) -> Box<dyn TestHandle> {
        Box::new(Handle(self.scheduler.spawn(future)))
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn TestHandle> {
        Box::new(Handle(self.scheduler.spawn(future)))
    }

    fn spawn_blocking(&self, work: Box<dyn FnOnce() + Send + 'static>) -> Box<dyn TestHandle> {
        Box::new(Handle(self.scheduler.spawn(async move { work() })))
    }

    fn timer(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(self.scheduler.timer(duration))
    }

    fn now(&self) -> Instant {
        self.scheduler.now()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BackgroundExecutor {
    scheduler: Scheduler,
}

impl BackgroundExecutor {
    pub(crate) fn timer(&self, duration: Duration) -> TimerFuture {
        self.scheduler.timer(duration)
    }

    pub(crate) fn advance_clock(&self, duration: Duration) {
        self.scheduler.advance_clock(duration);
    }

    pub(crate) fn allow_parking(&self) {
        self.scheduler.allow_parking();
    }

    pub(crate) fn tick(&self) -> bool {
        let ran = self.scheduler.step();
        if !ran {
            std::thread::sleep(Duration::from_millis(1));
        }
        ran
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ForegroundExecutor {
    scheduler: Scheduler,
}

impl ForegroundExecutor {
    pub(crate) fn spawn<R>(&self, future: impl Future<Output = R> + 'static) -> Task<R>
    where
        R: 'static,
    {
        self.scheduler.spawn(future)
    }

    pub(crate) fn block_test<R>(&self, future: impl Future<Output = R>) -> R {
        block_on_with_scheduler(&self.scheduler, future)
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
            let allow_parking = scheduler.ready.lock().expect("schedule").allow_parking;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowId(u64);

impl WindowId {
    #[must_use]
    pub(crate) fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowHandle {
    id: u64,
}

impl WindowHandle {
    #[must_use]
    pub(crate) fn window_id(self) -> WindowId {
        WindowId(self.id)
    }
}

type QuitCallback =
    Box<dyn FnOnce(&mut TestContext) -> Pin<Box<dyn Future<Output = ()> + 'static>>>;

#[derive(Clone)]
pub(crate) struct TestContext {
    scheduler: Scheduler,
    pub(crate) background_executor: BackgroundExecutor,
    foreground: ForegroundExecutor,
    globals: Rc<RefCell<HashMap<TypeId, Box<dyn Any>>>>,
    windows: Rc<RefCell<Vec<WindowHandle>>>,
    quit: Rc<RefCell<Vec<QuitCallback>>>,
}

impl TestContext {
    pub(crate) fn run<R>(run: impl FnOnce(&mut Self) -> R) -> R {
        let mut cx = Self::new();
        run(&mut cx)
    }

    pub(crate) fn new() -> Self {
        let scheduler = Scheduler::new();
        Self {
            background_executor: BackgroundExecutor {
                scheduler: scheduler.clone(),
            },
            foreground: ForegroundExecutor {
                scheduler: scheduler.clone(),
            },
            scheduler,
            globals: Rc::new(RefCell::new(HashMap::new())),
            windows: Rc::new(RefCell::new(Vec::new())),
            quit: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub(crate) fn runtime(&self) -> Runtime {
        Runtime::test(Arc::new(Executor {
            scheduler: self.scheduler.clone(),
        }))
    }

    pub(crate) fn update<R>(&mut self, update: impl FnOnce(&mut Self) -> R) -> R {
        update(self)
    }

    pub(crate) fn read<R>(&self, read: impl FnOnce(&Self) -> R) -> R {
        read(self)
    }

    pub(crate) fn run_until_parked(&self) {
        self.scheduler.run();
    }

    pub(crate) fn executor(&self) -> &BackgroundExecutor {
        &self.background_executor
    }

    pub(crate) fn foreground_executor(&self) -> &ForegroundExecutor {
        &self.foreground
    }

    pub(crate) fn global<T: 'static>(&self) -> Ref<'_, T> {
        Ref::map(self.globals.borrow(), |globals| {
            globals
                .get(&TypeId::of::<T>())
                .and_then(|value| value.downcast_ref::<T>())
                .expect("global was not set")
        })
    }

    pub(crate) fn set_global<T: 'static>(&self, value: T) {
        self.globals
            .borrow_mut()
            .insert(TypeId::of::<T>(), Box::new(value));
    }

    pub(crate) fn add_window<F, E>(&self, _build: F) -> WindowHandle
    where
        F: FnOnce(&mut Self, &mut Self) -> E,
    {
        let mut windows = self.windows.borrow_mut();
        let handle = WindowHandle {
            id: windows.len() as u64 + 1,
        };
        windows.push(handle);
        handle
    }

    pub(crate) fn windows(&self) -> Vec<WindowHandle> {
        self.windows.borrow().clone()
    }

    pub(crate) fn spawn<F, R>(&self, future: F) -> Task<R>
    where
        F: std::ops::AsyncFnOnce(&mut TestContext) -> R + 'static,
        R: 'static,
    {
        let mut context = self.clone();
        self.scheduler
            .spawn(async move { future(&mut context).await })
    }

    pub(crate) fn on_app_quit<F, Fut>(&self, callback: F)
    where
        F: FnOnce(&mut TestContext) -> Fut + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        let callback: QuitCallback = Box::new(move |cx| Box::pin(callback(cx)));
        self.quit.borrow_mut().push(callback);
    }

    pub(crate) fn quit(&mut self) {
        let callbacks = std::mem::take(&mut *self.quit.borrow_mut());
        for callback in callbacks {
            let mut context = self.clone();
            let future = callback(&mut context);
            self.foreground.block_test(future);
        }
    }
}

impl std::fmt::Debug for TestContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestContext").finish_non_exhaustive()
    }
}
