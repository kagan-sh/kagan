use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures::channel::{mpsc, oneshot};
use serde_json::Value;

use super::wire;
use crate::thread::acp::seen::Unread;
use crate::thread::acp::transport;

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

pub(super) struct Rpc {
    outbound: mpsc::UnboundedSender<Value>,
    pub(super) pending: Pending,
    next: Arc<AtomicU64>,
}

impl Rpc {
    pub(super) fn new(outbound: mpsc::UnboundedSender<Value>) -> Self {
        Self {
            outbound,
            pending: Arc::new(Mutex::new(HashMap::new())),
            next: Arc::new(AtomicU64::new(1)),
        }
    }
}

impl Rpc {
    fn send_value(&self, value: Value) -> Result<(), String> {
        self.outbound
            .unbounded_send(value)
            .map_err(|_| "the agent ended".to_owned())
    }

    fn command_value(command: wire::Command, id: Option<String>) -> Result<Value, String> {
        let mut value = serde_json::to_value(command)
            .map_err(|error| format!("could not encode a Pi command: {error}"))?;
        if let Some(id) = id
            && let Some(object) = value.as_object_mut()
        {
            object.insert("id".to_owned(), Value::String(id));
        }
        Ok(value)
    }

    fn next_id(&self) -> String {
        format!("kg-{}", self.next.fetch_add(1, Ordering::Relaxed))
    }

    pub(super) async fn request(&self, command: wire::Command) -> Result<Value, String> {
        let response = self.start(command)?;
        response
            .await
            .map_err(|_| "the agent ended".to_owned())
            .and_then(|result| result)
    }

    pub(super) fn start(
        &self,
        command: wire::Command,
    ) -> Result<oneshot::Receiver<Result<Value, String>>, String> {
        let id = self.next_id();
        let value = Self::command_value(command, Some(id.clone()))?;
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| "Pi connection state is unavailable".to_owned())?;
            pending.insert(id.clone(), tx);
        }
        if let Err(error) = self.send_value(value) {
            if let Ok(mut pending) = self.pending.lock() {
                pending.remove(&id);
            }
            return Err(error);
        }
        Ok(rx)
    }

    pub(super) fn send_forget(&self, command: wire::Command) -> Result<(), String> {
        let value = Self::command_value(command, Some(self.next_id()))?;
        self.send_value(value)
    }

    pub(super) fn send_raw(&self, command: wire::Command) -> Result<(), String> {
        let value = Self::command_value(command, None)?;
        self.send_value(value)
    }
}

pub(super) fn write_commands(
    mut input: impl transport::Input,
    mut written: mpsc::UnboundedReceiver<Value>,
) {
    use futures::StreamExt as _;
    while let Some(command) = futures::executor::block_on(written.next()) {
        let Ok(mut line) = serde_json::to_string(&command) else {
            continue;
        };
        line.push('\n');
        if !input.write_line(line.as_bytes()) {
            return;
        }
    }
}

pub(super) async fn read_records(
    lines: async_channel::Receiver<String>,
    records: async_channel::Sender<wire::Record>,
    pending: Pending,
) {
    let mut unread = Unread::default();
    while let Ok(line) = lines.recv().await {
        let Some(record) = wire::parse(&line) else {
            continue;
        };
        match record {
            wire::Record::Response(response) => {
                let Some(id) = response.id.clone() else {
                    if let Some(error) = response.error {
                        unread.once("parse", || error);
                    }
                    continue;
                };
                let waiter = pending
                    .lock()
                    .ok()
                    .and_then(|mut pending| pending.remove(&id));
                if let Some(waiter) = waiter {
                    let result = if response.success {
                        Ok(response.data)
                    } else {
                        Err(response.error.unwrap_or_else(|| "the agent refused".into()))
                    };
                    let _ = waiter.send(result);
                }
            }
            record => {
                if records.send(record).await.is_err() {
                    break;
                }
            }
        }
    }
    let waiters = pending
        .lock()
        .map_or_default(|mut pending| std::mem::take(&mut *pending));
    for (_, waiter) in waiters {
        let _ = waiter.send(Err("the agent ended".into()));
    }
}
