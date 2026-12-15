use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::wire::{
    CancelNotification, ContentBlock, PromptRequest, PromptResponse, RequestPermissionRequest,
    SessionNotification,
};

const JSONRPC: &str = "2.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ErrorCode(pub(super) i32);

impl ErrorCode {
    pub(super) const METHOD_NOT_FOUND: Self = Self(-32601);
    pub(super) const INVALID_PARAMS: Self = Self(-32602);
    pub(super) const INTERNAL_ERROR: Self = Self(-32603);
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            -32700 => "Parse error",
            -32600 => "Invalid request",
            -32601 => "Method not found",
            -32602 => "Invalid params",
            -32603 => "Internal error",
            -32800 => "Request cancelled",
            _ => "Unknown error",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RpcError {
    pub(super) code: ErrorCode,
    pub(super) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) data: Option<Value>,
}

impl RpcError {
    pub(super) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub(super) fn method_not_found() -> Self {
        Self::new(ErrorCode::METHOD_NOT_FOUND, "Method not found")
    }

    pub(super) fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::INVALID_PARAMS, message)
    }

    pub(super) fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::INTERNAL_ERROR, message)
    }

    pub(super) fn incoming_closed(method: &str) -> Self {
        let mut error = Self::internal("Incoming transport closed");
        error.data = Some(json!({
            "reason": "incoming_transport_closed",
            "method": method,
        }));
        error
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "{}", self.code.0)?;
        } else {
            f.write_str(&self.message)?;
        }
        if let Some(data) = &self.data {
            let pretty = serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string());
            write!(f, ": {pretty}")?;
        }
        Ok(())
    }
}

impl std::error::Error for RpcError {}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum RequestId {
    Null,
    Number(i64),
    Str(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Message {
    Request {
        id: RequestId,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
}

impl Message {
    pub(super) fn to_json(&self) -> Option<String> {
        let value = match self {
            Self::Request { id, method, params } => {
                json!({ "jsonrpc": JSONRPC, "id": id, "method": method, "params": params })
            }
            Self::Notification { method, params } => {
                json!({ "jsonrpc": JSONRPC, "method": method, "params": params })
            }
            Self::Response { id, result } => match result {
                Ok(result) => json!({ "jsonrpc": JSONRPC, "id": id, "result": result }),
                Err(error) => json!({ "jsonrpc": JSONRPC, "id": id, "error": error }),
            },
        };
        serde_json::to_string(&value).ok()
    }
}

pub(super) fn parse(line: &str) -> Option<Message> {
    let value: Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC) {
        return None;
    }
    let method = object.get("method").and_then(Value::as_str);
    let id = object.get("id");
    let result = object.get("result");
    let error = object.get("error");
    if let Some(method) = method {
        if result.is_some() || error.is_some() {
            return None;
        }
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        let method = method.to_owned();
        return match id {
            Some(id) => Some(Message::Request {
                id: serde_json::from_value(id.clone()).ok()?,
                method,
                params,
            }),
            None => Some(Message::Notification { method, params }),
        };
    }
    let id = serde_json::from_value(id?.clone()).ok()?;
    match (result, error) {
        (Some(result), None) => Some(Message::Response {
            id,
            result: Ok(result.clone()),
        }),
        (None, Some(error)) => Some(Message::Response {
            id,
            result: Err(serde_json::from_value(error.clone()).ok()?),
        }),
        _ => None,
    }
}

#[derive(Default)]
struct PendingState {
    closed: bool,
    waiters: HashMap<RequestId, Waiter>,
}

enum Waiter {
    Request {
        method: String,
        tx: oneshot::Sender<Result<Value, RpcError>>,
    },
    Prompt,
}

#[derive(Clone)]
pub(super) struct Connection {
    outbound: mpsc::UnboundedSender<Message>,
    pending: Arc<Mutex<PendingState>>,
    next_id: Arc<AtomicU64>,
}

impl Connection {
    fn next_id(&self) -> RequestId {
        RequestId::Number(self.next_id.fetch_add(1, Ordering::Relaxed).cast_signed())
    }

    fn send(&self, message: Message) -> Result<(), RpcError> {
        self.outbound
            .unbounded_send(message)
            .map_err(|_| RpcError::internal("the connection is closed"))
    }

    fn params(params: impl Serialize) -> Result<Value, RpcError> {
        serde_json::to_value(params)
            .map_err(|error| RpcError::internal(format!("could not encode params: {error}")))
    }

    pub(super) async fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: impl Serialize,
    ) -> Result<T, RpcError> {
        let value = self.request_value(method, params).await?;
        serde_json::from_value(value).map_err(|error| {
            RpcError::new(
                ErrorCode::INTERNAL_ERROR,
                format!("the agent sent a bad answer to {method}: {error}"),
            )
        })
    }

    pub(super) async fn request_value(
        &self,
        method: &str,
        params: impl Serialize,
    ) -> Result<Value, RpcError> {
        let params = Self::params(params)?;
        let id = self.next_id();
        let (tx, rx) = oneshot::channel();
        {
            let Ok(mut state) = self.pending.lock() else {
                return Err(RpcError::internal("connection state is unavailable"));
            };
            if state.closed {
                return Err(RpcError::incoming_closed(method));
            }
            state.waiters.insert(
                id.clone(),
                Waiter::Request {
                    method: method.to_owned(),
                    tx,
                },
            );
        }
        let sent = self.send(Message::Request {
            id: id.clone(),
            method: method.to_owned(),
            params,
        });
        if let Err(error) = sent {
            if let Ok(mut state) = self.pending.lock() {
                state.waiters.remove(&id);
            }
            return Err(error);
        }
        match rx.await {
            Ok(result) => result,
            Err(_) => Err(RpcError::incoming_closed(method)),
        }
    }

    pub(super) fn notify(&self, method: &str, params: impl Serialize) -> Result<(), RpcError> {
        let params = Self::params(params)?;
        self.send(Message::Notification {
            method: method.to_owned(),
            params,
        })
    }

    pub(super) fn prompt(
        &self,
        session_id: &str,
        prompt: Vec<ContentBlock>,
    ) -> Result<(), RpcError> {
        let params = Self::params(PromptRequest {
            session_id: session_id.to_owned(),
            prompt,
        })?;
        let id = self.next_id();
        {
            let Ok(mut state) = self.pending.lock() else {
                return Err(RpcError::internal("connection state is unavailable"));
            };
            if state.closed {
                return Err(RpcError::incoming_closed("session/prompt"));
            }
            state.waiters.insert(id.clone(), Waiter::Prompt);
        }
        if let Err(error) = self.send(Message::Request {
            id: id.clone(),
            method: "session/prompt".to_owned(),
            params,
        }) {
            if let Ok(mut state) = self.pending.lock() {
                state.waiters.remove(&id);
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn cancel(&self, session_id: &str) -> Result<(), RpcError> {
        self.notify(
            "session/cancel",
            CancelNotification {
                session_id: session_id.to_owned(),
            },
        )
    }
}

pub(super) struct Responder {
    id: RequestId,
    outbound: mpsc::UnboundedSender<Message>,
}

impl Responder {
    pub(super) fn respond(self, response: impl Serialize) -> Result<(), RpcError> {
        let value = serde_json::to_value(response)
            .map_err(|error| RpcError::internal(format!("could not encode response: {error}")))?;
        self.outbound
            .unbounded_send(Message::Response {
                id: self.id,
                result: Ok(value),
            })
            .map_err(|_| RpcError::internal("the connection is closed"))
    }

    pub(super) fn respond_error(self, error: RpcError) -> Result<(), RpcError> {
        self.outbound
            .unbounded_send(Message::Response {
                id: self.id,
                result: Err(error),
            })
            .map_err(|_| RpcError::internal("the connection is closed"))
    }
}

pub(super) enum SessionEvent {
    Notification(SessionNotification),
    Request(RequestPermissionRequest, Responder),
    UnknownRequest {
        method: String,
        responder: Responder,
    },
    PromptResponse(Result<PromptResponse, RpcError>),
}

pub(super) fn link(
    inbound: mpsc::UnboundedReceiver<Message>,
    outbound: mpsc::UnboundedSender<Message>,
) -> (
    Connection,
    mpsc::UnboundedReceiver<SessionEvent>,
    impl Future<Output = ()> + Send + 'static,
) {
    let pending = Arc::new(Mutex::new(PendingState::default()));
    let connection = Connection {
        outbound: outbound.clone(),
        pending: Arc::clone(&pending),
        next_id: Arc::new(AtomicU64::new(1)),
    };
    let (session_tx, session_rx) = mpsc::unbounded();
    let driver = drive(inbound, outbound, session_tx, pending);
    (connection, session_rx, driver)
}

async fn drive(
    mut inbound: mpsc::UnboundedReceiver<Message>,
    outbound: mpsc::UnboundedSender<Message>,
    session_tx: mpsc::UnboundedSender<SessionEvent>,
    pending: Arc<Mutex<PendingState>>,
) {
    while let Some(message) = inbound.next().await {
        match message {
            Message::Response { id, result } => {
                let waiter = match pending.lock() {
                    Ok(mut state) => state.waiters.remove(&id),
                    Err(_) => None,
                };
                let Some(waiter) = waiter else {
                    continue;
                };
                match waiter {
                    Waiter::Request { tx, .. } => {
                        let _ = tx.send(result);
                    }
                    Waiter::Prompt => {
                        let response = result.and_then(|value| {
                            serde_json::from_value::<PromptResponse>(value).map_err(|error| {
                                RpcError::new(
                                    ErrorCode::INTERNAL_ERROR,
                                    format!("the agent sent a bad prompt answer: {error}"),
                                )
                            })
                        });
                        let _ = session_tx.unbounded_send(SessionEvent::PromptResponse(response));
                    }
                }
            }
            Message::Notification { method, params } => {
                if method == "session/update" {
                    match serde_json::from_value::<SessionNotification>(params) {
                        Ok(notification) => {
                            let _ =
                                session_tx.unbounded_send(SessionEvent::Notification(notification));
                        }
                        Err(_) => {
                            eprintln!("kg: the agent sent a message kagan could not read");
                        }
                    }
                }
            }
            Message::Request { id, method, params } => {
                let responder = Responder {
                    id,
                    outbound: outbound.clone(),
                };
                if method == "session/request_permission" {
                    if let Ok(request) = serde_json::from_value::<RequestPermissionRequest>(params)
                    {
                        let _ =
                            session_tx.unbounded_send(SessionEvent::Request(request, responder));
                    } else {
                        eprintln!("kg: the agent sent a request kagan could not read");
                        let _ = responder
                            .respond_error(RpcError::invalid_params("invalid permission request"));
                    }
                } else {
                    let _ = session_tx
                        .unbounded_send(SessionEvent::UnknownRequest { method, responder });
                }
            }
        }
    }
    let waiters = match pending.lock() {
        Ok(mut state) => {
            state.closed = true;
            std::mem::take(&mut state.waiters)
        }
        Err(_) => HashMap::new(),
    };
    for (_, waiter) in waiters {
        match waiter {
            Waiter::Request { method, tx } => {
                let _ = tx.send(Err(RpcError::incoming_closed(&method)));
            }
            Waiter::Prompt => {
                let _ = session_tx.unbounded_send(SessionEvent::PromptResponse(Err(
                    RpcError::incoming_closed("session/prompt"),
                )));
            }
        }
    }
}

#[cfg(test)]
#[path = "proto_test.rs"]
mod tests;
