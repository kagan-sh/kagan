use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Context, Task};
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
        self.spawn(future, move |outcome| Delivery::Response(call, outcome));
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

    fn take(&self) -> Vec<Delivery> {
        self.state.borrow_mut().deliveries.drain(..).collect()
    }
}

pub(crate) struct Runtime {
    _driver: Task<()>,
}

impl Runtime {
    pub(crate) fn start(
        cx: &mut Context<PluginHost>,
        id: PluginId,
        data_dir: std::path::PathBuf,
        script: Script,
        bridge: Bridge,
        wakeup: async_channel::Receiver<()>,
    ) -> Self {
        let script = Rc::new(RefCell::new(script));
        let driver = cx.spawn(async move |_, cx| {
            drive(cx, &script, &bridge, &wakeup, &data_dir, &id).await;
        });
        Self { _driver: driver }
    }
}

enum Wake {
    Closed,
    Signal,
    Timer(Instant),
}

async fn drive(
    cx: &mut AsyncApp,
    script: &Rc<RefCell<Script>>,
    bridge: &Bridge,
    wakeup: &async_channel::Receiver<()>,
    data_dir: &std::path::Path,
    id: &PluginId,
) {
    loop {
        let action = cx.update(|app| step(app, script, bridge, data_dir, id, None));
        if action == Action::Retry {
            continue;
        }
        let now = Instant::now();
        let due = script.borrow().next_timer();
        let wake = match due {
            None => match wakeup.recv().await {
                Ok(()) => Wake::Signal,
                Err(_) => Wake::Closed,
            },
            Some(due) if due <= now => {
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
                Wake::Timer(due)
            }
            Some(due) => {
                let duration = due.saturating_duration_since(now);
                let timer = cx.background_executor().timer(duration);
                match futures::future::select(pin!(wakeup.recv()), pin!(timer)).await {
                    futures::future::Either::Left((Ok(()), _)) => Wake::Signal,
                    futures::future::Either::Left((Err(_), _)) => Wake::Closed,
                    futures::future::Either::Right(((), _)) => Wake::Timer(due),
                }
            }
        };
        match wake {
            Wake::Closed => return,
            Wake::Signal => {}
            Wake::Timer(due) => {
                let _ = cx.update(|app| step(app, script, bridge, data_dir, id, Some(due)));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Wait,
    Retry,
}

fn step(
    app: &mut App,
    script: &Rc<RefCell<Script>>,
    bridge: &Bridge,
    data_dir: &std::path::Path,
    id: &PluginId,
    now: Option<Instant>,
) -> Action {
    enter_app(app, || {
        let mut deliveries = Some(bridge.take());
        let mut script = script.borrow_mut();
        let mut retry = false;
        let now = || now.unwrap_or_else(Instant::now);
        for _ in 0..64 {
            for delivery in deliveries.take().unwrap_or_default() {
                let outcome = match delivery {
                    Delivery::Value(call, result) => script
                        .resolve(call, result)
                        .map_err(|error| error.to_string()),
                    Delivery::Response(call, result) => script
                        .resolve_response(call, result)
                        .map_err(|error| error.to_string()),
                };
                if let Err(error) = outcome {
                    note(data_dir, id, &error);
                    retry = true;
                }
            }
            match script.run_pending() {
                Ok(()) => {}
                Err(error) => {
                    note(data_dir, id, &error.to_string());
                    retry = true;
                    break;
                }
            }
            let mut fired = false;
            for _ in 0..64 {
                let at = now();
                let due = script.next_timer().is_some_and(|deadline| deadline <= at);
                if !due {
                    break;
                }
                match script.fire_timers(at) {
                    Ok(()) => fired = true,
                    Err(error) => {
                        note(data_dir, id, &error.to_string());
                        retry = true;
                        break;
                    }
                }
            }
            if !fired {
                break;
            }
        }
        if retry { Action::Retry } else { Action::Wait }
    })
}

fn note(data_dir: &std::path::Path, id: &PluginId, message: &str) {
    let _ = crate::log(data_dir, id, crate::Level::Warn, message);
}
