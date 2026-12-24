use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp, Context, Task, WeakEntity};
use kg_domain::PluginId;
use kg_script::{CallId, Response, Script, ScriptError, ScriptErrorKind, thread_cpu_time};

use crate::area::{enter_app, with_app};
use crate::host::PluginHost;
use crate::module::{HostError, HostFuture, HostModule, HostValue};
use crate::runtime::{app_runtime, async_runtime};

pub(crate) const FOREGROUND_WINDOW: Duration = Duration::from_secs(5);
pub(crate) const FOREGROUND_SHARE: f32 = 0.30;
const BUDGET_REASON: &str = "a plugin script ran too long and was stopped; reload it to try again";

enum Delivery {
    Value(CallId, Result<HostValue, HostError>),
    Response(CallId, Result<Response, HostError>),
}

#[derive(Default)]
struct BridgeState {
    deliveries: VecDeque<Delivery>,
}

#[derive(Clone)]
struct DeliverySender {
    deliver: async_channel::Sender<Delivery>,
    wake: async_channel::Sender<()>,
}

impl DeliverySender {
    fn send(&self, delivery: Delivery) {
        let _ = self.deliver.try_send(delivery);
        let _ = self.wake.try_send(());
    }
}

#[derive(Clone)]
pub(crate) struct Bridge {
    state: Rc<RefCell<BridgeState>>,
    sender: DeliverySender,
    incoming: async_channel::Receiver<Delivery>,
}

impl Bridge {
    pub(crate) fn new() -> (Self, async_channel::Receiver<()>) {
        let (wake, wakeup) = async_channel::bounded(1);
        let (deliver, incoming) = async_channel::unbounded();
        (
            Self {
                state: Rc::default(),
                sender: DeliverySender { deliver, wake },
                incoming,
            },
            wakeup,
        )
    }

    #[cfg(test)]
    fn push(&self, delivery: Delivery) {
        self.state.borrow_mut().deliveries.push_back(delivery);
    }

    fn collect(&self) {
        let mut state = self.state.borrow_mut();
        while let Ok(delivery) = self.incoming.try_recv() {
            state.deliveries.push_back(delivery);
        }
    }

    pub(crate) fn resolve_value(&self, call: CallId, future: HostFuture) {
        let sender = self.sender.clone();
        let _ = with_app(move |cx| {
            let runtime = app_runtime(cx);
            runtime
                .spawn(async move {
                    let outcome = future.await;
                    sender.send(Delivery::Value(call, outcome));
                })
                .detach();
        });
    }

    pub(crate) fn resolve_response(
        &self,
        call: CallId,
        future: impl Future<Output = Result<Response, HostError>> + Send + 'static,
    ) {
        let sender = self.sender.clone();
        let _ = with_app(move |cx| {
            let runtime = app_runtime(cx);
            let worker = runtime.clone();
            runtime
                .spawn(async move {
                    let outcome = on_worker(&worker, future).await;
                    sender.send(Delivery::Response(call, outcome));
                })
                .detach();
        });
    }

    fn pop(&self) -> Option<Delivery> {
        self.state.borrow_mut().deliveries.pop_front()
    }
}

impl HostModule {
    pub(crate) fn bind(self, bridge: &Bridge) -> kg_script::HostModule {
        let mut module = kg_script::HostModule::new(self.name);
        for (name, body) in self.functions {
            module = module.function(name, move |args| body(&args));
        }
        for (name, body) in self.async_functions {
            let bridge = bridge.clone();
            module = module.async_function(name, move |args, call| {
                let future = body(&args)?;
                bridge.resolve_value(call, future);
                Ok(())
            });
        }
        if let Some(declarations) = self.declarations {
            module = module.declarations(declarations);
        }
        module
    }
}

async fn on_worker<R: Send + Unpin + 'static>(
    runtime: &kg_core::Runtime,
    future: impl Future<Output = R> + Send + 'static,
) -> R {
    match runtime {
        kg_core::Runtime::Tokio(_) => {
            runtime
                .spawn_blocking(move || futures::executor::block_on(future))
                .await
        }
        kg_core::Runtime::Gpui(executor) => {
            #[cfg(test)]
            if executor.is_test() {
                executor.allow_parking();
                let (sender, receiver) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = sender.send_blocking(futures::executor::block_on(future));
                });
                return receiver.recv().await.expect("the background task ended");
            }
            let _ = executor;
            runtime.spawn(future).await
        }
    }
}

pub(crate) fn start(
    cx: &mut Context<PluginHost>,
    id: PluginId,
    script: Script,
    bridge: Bridge,
    wakeup: async_channel::Receiver<()>,
) -> Task<()> {
    let script = Rc::new(RefCell::new(script));
    cx.spawn(async move |this, cx| {
        drive(this, cx, &script, &bridge, &wakeup, &id).await;
    })
}

struct Step {
    more: bool,
    error: Option<ScriptError>,
}

async fn drive(
    this: WeakEntity<PluginHost>,
    cx: &mut AsyncApp,
    script: &Rc<RefCell<Script>>,
    bridge: &Bridge,
    wakeup: &async_channel::Receiver<()>,
    id: &PluginId,
) {
    let runtime = async_runtime(cx);
    let mut pending_jobs = true;
    let mut foreground: VecDeque<(Instant, Duration)> = VecDeque::new();
    loop {
        bridge.collect();
        let (step, spent) =
            measure(|| cx.update(|app| step_once(app, script, bridge, &mut pending_jobs)));
        if let Some(error) = step.error {
            script.borrow_mut().clear_timers();
            let kind = error.kind();
            let message = match kind {
                ScriptErrorKind::Budget => BUDGET_REASON.to_owned(),
                _ => error.to_string(),
            };
            let _ = this.update(cx, |host, cx| {
                host.runtime_failed(id, &message, Some(kind), cx);
            });
            return;
        }
        let finished = Instant::now();
        foreground.push_back((finished, spent));
        let active = foreground_active(&mut foreground, finished);
        if active > FOREGROUND_WINDOW.mul_f32(FOREGROUND_SHARE) {
            script.borrow_mut().clear_timers();
            let share = FOREGROUND_SHARE * 100.0;
            let message = format!(
                "a plugin used more than {share:.0}% of the UI thread over the last {} seconds; it was stopped — reload it to try again",
                FOREGROUND_WINDOW.as_secs()
            );
            let _ = this.update(cx, |host, cx| {
                host.runtime_failed(id, &message, None, cx);
            });
            return;
        }
        if step.more {
            runtime.timer(Duration::ZERO).await;
            continue;
        }
        let now = Instant::now();
        let due = script.borrow().next_timer();
        match due {
            None => {
                if wakeup.recv().await.is_err() {
                    return;
                }
            }
            Some(due) if due <= now => {
                runtime.timer(Duration::ZERO).await;
            }
            Some(due) => {
                let duration = due.saturating_duration_since(now);
                let timer = runtime.timer(duration);
                if let futures::future::Either::Left((Err(_), _)) =
                    futures::future::select(pin!(wakeup.recv()), pin!(timer)).await
                {
                    return;
                }
            }
        }
    }
}

fn measure<T>(body: impl FnOnce() -> T) -> (T, Duration) {
    let cpu = thread_cpu_time();
    let started = Instant::now();
    let value = body();
    let spent = cpu
        .zip(thread_cpu_time())
        .map_or_else(|| started.elapsed(), |(from, to)| to.saturating_sub(from));
    (value, spent)
}

fn foreground_active(
    foreground: &mut VecDeque<(Instant, Duration)>,
    finished: Instant,
) -> Duration {
    while foreground
        .front()
        .is_some_and(|(at, _)| finished.saturating_duration_since(*at) > FOREGROUND_WINDOW)
    {
        foreground.pop_front();
    }
    foreground.iter().map(|(_, spent)| *spent).sum()
}

fn step_once(
    app: &mut App,
    script: &Rc<RefCell<Script>>,
    bridge: &Bridge,
    pending_jobs: &mut bool,
) -> Step {
    enter_app(app, || {
        let mut script = script.borrow_mut();
        if let Some(delivery) = bridge.pop() {
            let outcome = match delivery {
                Delivery::Value(call, result) => script.resolve(call, result),
                Delivery::Response(call, result) => script.resolve_response(call, result),
            };
            *pending_jobs = true;
            return Step {
                more: true,
                error: outcome.err(),
            };
        }
        if *pending_jobs {
            return match script.run_pending() {
                Ok(()) => {
                    *pending_jobs = false;
                    Step {
                        more: true,
                        error: None,
                    }
                }
                Err(error) => Step {
                    more: true,
                    error: Some(error),
                },
            };
        }
        let now = Instant::now();
        if script.next_timer().is_some_and(|deadline| deadline <= now) {
            let error = script.fire_timers(now).err();
            *pending_jobs = true;
            return Step { more: true, error };
        }
        Step {
            more: false,
            error: None,
        }
    })
}

#[cfg(test)]
#[path = "engine_test.rs"]
mod engine_test;
