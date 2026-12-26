use std::sync::Arc;

use gpui::AppContext as _;

#[derive(Debug)]
pub struct Request {
    method: String,
    uri: String,
}

impl Request {
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub(crate) fn new(method: impl Into<String>, uri: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            uri: uri.into(),
        }
    }
}

#[derive(Debug)]
pub struct IpcRequest {
    uri: String,
    body: String,
}

impl IpcRequest {
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    #[must_use]
    pub fn into_body(self) -> String {
        self.body
    }

    pub(crate) fn new(uri: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            body: body.into(),
        }
    }
}

#[derive(Debug)]
pub struct Response {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Response {
    #[must_use]
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub(crate) type ProtocolHandler = Arc<dyn Fn(Request) -> Response + Send + Sync>;

pub(crate) type CustomProtocol = (String, ProtocolHandler);

#[cfg(any(target_os = "linux", test))]
pub(crate) fn origin_of(uri: &str) -> Option<&str> {
    let (_, rest) = uri.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    (end > 0).then_some(&rest[..end])
}

thread_local! {
    static DISPATCHER: std::cell::RefCell<Option<gpui::AsyncApp>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn set_dispatcher(cx: gpui::AsyncApp) {
    DISPATCHER.with(|slot| *slot.borrow_mut() = Some(cx));
}

pub(crate) fn spawn_protocol(
    handler: ProtocolHandler,
    request: Request,
    done: impl FnOnce(Response) + 'static,
) {
    let Some(cx) = DISPATCHER.with(|slot| slot.borrow().clone()) else {
        done(handler(request));
        return;
    };
    let work = cx.background_spawn(async move { handler(request) });
    cx.spawn(async move |_| {
        let response = work.await;
        done(response);
    })
    .detach();
}
