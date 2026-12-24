use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::rc::Rc;

use crate::module::{HostError, HostFuture, HostModule, HostValue};
use crate::runtime::context::with_app;
use crate::runtime::host::handle::PluginHostHandle;
use kg_script::{CallId, Response};

pub(crate) enum Delivery {
    Value(CallId, Result<HostValue, HostError>),
    Response(CallId, Result<Response, HostError>),
}

#[derive(Default)]
pub(crate) struct BridgeState {
    pub(crate) deliveries: VecDeque<Delivery>,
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
    pub(crate) state: Rc<RefCell<BridgeState>>,
    sender: DeliverySender,
    incoming: async_channel::Receiver<Delivery>,
    id: kg_domain::PluginId,
    generation: u64,
}

impl Bridge {
    pub(crate) fn new(
        id: kg_domain::PluginId,
        generation: u64,
    ) -> (Self, async_channel::Receiver<()>) {
        let (wake, wakeup) = async_channel::bounded(1);
        let (deliver, incoming) = async_channel::unbounded();
        (
            Self {
                state: Rc::default(),
                sender: DeliverySender { deliver, wake },
                incoming,
                id,
                generation,
            },
            wakeup,
        )
    }

    pub(crate) fn with_live<R>(&self, work: impl FnOnce() -> R) -> Result<R, HostError> {
        crate::runtime::tasks::with_live(&self.id, self.generation, work)
    }

    #[cfg(test)]
    pub(crate) fn push(&self, delivery: Delivery) {
        self.state.borrow_mut().deliveries.push_back(delivery);
    }

    pub(crate) fn collect(&self) {
        let mut state = self.state.borrow_mut();
        while let Ok(delivery) = self.incoming.try_recv() {
            state.deliveries.push_back(delivery);
        }
    }

    pub(crate) fn resolve_value(&self, call: CallId, future: HostFuture) {
        let sender = self.sender.clone();
        let Ok(runtime) = with_app(PluginHostHandle::runtime) else {
            return;
        };
        runtime
            .spawn(async move {
                let outcome = future.await;
                sender.send(Delivery::Value(call, outcome));
            })
            .detach();
    }

    pub(crate) fn resolve_response(
        &self,
        call: CallId,
        future: impl Future<Output = Result<Response, HostError>> + Send + 'static,
    ) {
        let sender = self.sender.clone();
        let Ok(runtime) = with_app(PluginHostHandle::runtime) else {
            return;
        };
        let worker = runtime.clone();
        runtime
            .spawn(async move {
                let outcome = on_worker(&worker, future).await;
                sender.send(Delivery::Response(call, outcome));
            })
            .detach();
    }

    pub(crate) fn pop(&self) -> Option<Delivery> {
        self.state.borrow_mut().deliveries.pop_front()
    }
}

impl HostModule {
    pub(crate) fn bind(self, bridge: &Bridge) -> kg_script::HostModule {
        let mut module = kg_script::HostModule::new(self.name);
        for (name, body) in self.functions {
            let bridge = bridge.clone();
            module = module.function(name, move |args| {
                bridge.with_live(|| ())?;
                body(&args)
            });
        }
        for (name, body) in self.async_functions {
            let bridge = bridge.clone();
            module = module.async_function(name, move |args, call| {
                bridge.with_live(|| {
                    let future = body(&args)?;
                    bridge.resolve_value(call, future);
                    Ok(())
                })?
            });
        }
        if let Some(declarations) = self.declarations {
            module = module.declarations(declarations);
        }
        module
    }
}

pub(crate) async fn on_worker<R: Send + Unpin + 'static>(
    runtime: &kg_core::Runtime,
    future: impl Future<Output = R> + Send + 'static,
) -> R {
    if runtime.is_tokio() {
        runtime
            .spawn_blocking(move || futures::executor::block_on(future))
            .await
    } else {
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = sender.send_blocking(futures::executor::block_on(future));
        });
        match receiver.recv().await {
            Ok(result) => result,
            Err(error) => panic!("the background task ended: {error}"),
        }
    }
}
