use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Context, Task, WeakEntity};
use kg_domain::PluginId;
use kg_script::{CallId, Response, Script};

use crate::area::{enter_app, with_app};
use crate::host::PluginHost;
use crate::module::{HostError, HostFuture, HostValue};

enum Delivery {
    Value(CallId, Result<HostValue, HostError>),
    Response(CallId, Result<Response, HostError>),
}

#[derive(Default)]
struct BridgeState {
    deliveries: VecDeque<Delivery>,
}

#[derive(Clone)]
pub(crate) struct Bridge {
    state: Rc<RefCell<BridgeState>>,
    wake: async_channel::Sender<()>,
}

impl Bridge {
    pub(crate) fn new() -> (Self, async_channel::Receiver<()>) {
        let (wake, wakeup) = async_channel::unbounded();
        (
            Self {
                state: Rc::default(),
                wake,
            },
            wakeup,
        )
    }

    fn push(&self, delivery: Delivery) {
        self.state.borrow_mut().deliveries.push_back(delivery);
        let _ = self.wake.try_send(());
    }

    pub(crate) fn resolve_value(&self, call: CallId, future: HostFuture) {
        self.spawn(future, move |outcome| Delivery::Value(call, outcome));
    }

    pub(crate) fn resolve_response(
        &self,
        call: CallId,
        future: impl Future<Output = Result<Response, HostError>> + Send + 'static,
    ) {
        let bridge = self.clone();
        let _ = with_app(move |cx| {
            let background = cx.background_executor().clone();
            cx.foreground_executor()
                .spawn(async move {
                    let outcome = on_worker(&background, future).await;
                    bridge.push(Delivery::Response(call, outcome));
                })
                .detach();
        });
    }

    fn spawn<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T, HostError>> + Send + 'static,
        deliver: impl FnOnce(Result<T, HostError>) -> Delivery + 'static,
    ) {
        let bridge = self.clone();
        let _ = with_app(move |cx| {
            let background = cx.background_executor().clone();
            cx.foreground_executor()
                .spawn(async move {
                    let outcome = background.spawn(future).await;
                    bridge.push(deliver(outcome));
                })
                .detach();
        });
    }

    fn pop(&self) -> Option<Delivery> {
        self.state.borrow_mut().deliveries.pop_front()
    }
}

async fn on_worker<R: Send + 'static>(
    background: &gpui_kit::BackgroundExecutor,
    future: impl Future<Output = R> + Send + 'static,
) -> R {
    #[cfg(test)]
    {
        if background.is_test() {
            background.allow_parking();
            let (sender, receiver) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = sender.send_blocking(futures::executor::block_on(future));
            });
            return receiver.recv().await.expect("the background task ended");
        }
    }
    background.spawn(future).await
}

pub(crate) struct Runtime {
    _driver: Task<()>,
}

impl Runtime {
    pub(crate) fn start(
        cx: &mut Context<PluginHost>,
        id: PluginId,
        script: Script,
        bridge: Bridge,
        wakeup: async_channel::Receiver<()>,
    ) -> Self {
        let script = Rc::new(RefCell::new(script));
        let driver = cx.spawn(async move |this, cx| {
            drive(this, cx, &script, &bridge, &wakeup, &id).await;
        });
        Self { _driver: driver }
    }
}

struct Step {
    more: bool,
    error: Option<String>,
}

async fn drive(
    this: WeakEntity<PluginHost>,
    cx: &mut AsyncApp,
    script: &Rc<RefCell<Script>>,
    bridge: &Bridge,
    wakeup: &async_channel::Receiver<()>,
    id: &PluginId,
) {
    let mut pending_jobs = true;
    loop {
        let step = cx.update(|app| step_once(app, script, bridge, &mut pending_jobs));
        if let Some(message) = step.error {
            script.borrow_mut().clear_timers();
            let _ = this.update(cx, |host, cx| host.runtime_failed(id, &message, cx));
        }
        if step.more {
            cx.background_executor().timer(Duration::ZERO).await;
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
                cx.background_executor().timer(Duration::ZERO).await;
            }
            Some(due) => {
                let duration = due.saturating_duration_since(now);
                let timer = cx.background_executor().timer(duration);
                if let futures::future::Either::Left((Err(_), _)) =
                    futures::future::select(pin!(wakeup.recv()), pin!(timer)).await
                {
                    return;
                }
            }
        }
    }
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
                Delivery::Value(call, result) => script
                    .resolve(call, result)
                    .map_err(|error| error.to_string()),
                Delivery::Response(call, result) => script
                    .resolve_response(call, result)
                    .map_err(|error| error.to_string()),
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
                    error: Some(error.to_string()),
                },
            };
        }
        let now = Instant::now();
        if script.next_timer().is_some_and(|deadline| deadline <= now) {
            let error = script.fire_timers(now).err().map(|error| error.to_string());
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
