use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, Weak};

use gtk::{gio, glib, prelude::*};
use webkit2gtk::{
    SecurityManagerExt as _, URISchemeRequest, URISchemeRequestExt as _, URISchemeResponse,
    URISchemeResponseExt as _, UserContentManager, UserContentManagerExt as _, WebContext,
    WebContextExt as _, WebView, WebViewExt as _,
};

use crate::request::ProtocolHandler;
use crate::{Error, IpcRequest, Request, Response};

type Handler = dyn Fn(Request) -> Response + Send + Sync;
type Routes = Mutex<BTreeMap<(String, String), Vec<Weak<Handler>>>>;

static ROUTES: OnceLock<Routes> = OnceLock::new();

fn routes() -> &'static Routes {
    ROUTES.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub(super) fn register_route(scheme: &str, origin: Option<&str>, handler: &ProtocolHandler) {
    let mut routes = routes()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let entries = routes
        .entry((scheme.to_owned(), origin.unwrap_or_default().to_owned()))
        .or_default();
    entries.retain(|weak| weak.strong_count() > 0);
    entries.push(std::sync::Arc::downgrade(handler));
}

fn route(scheme: &str, uri: &str) -> Option<ProtocolHandler> {
    let origin = crate::request::origin_of(uri).unwrap_or_default();
    let mut routes = routes()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let entries = routes.get_mut(&(scheme.to_owned(), origin.to_owned()))?;
    entries.retain(|weak| weak.strong_count() > 0);
    entries.iter().rev().find_map(std::sync::Weak::upgrade)
}

pub(super) fn ipc_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "{:x}-{:x}-{:x}",
        std::process::id(),
        nanos,
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub(super) fn ipc_shim(token: &str) -> String {
    format!(
        "Object.defineProperty(window, 'ipc', {{ value: Object.freeze({{ postMessage: function(x) {{ if (window.top !== window) return; window.webkit.messageHandlers['ipc'].postMessage('{token}\\n' + x) }} }}) }})"
    )
}

pub(crate) fn ipc_body(value: &str, token: &str) -> Option<String> {
    value
        .strip_prefix(token)?
        .strip_prefix('\n')
        .map(str::to_owned)
}

fn register_scheme<F>(context: &WebContext, name: &str, callback: F) -> Result<(), Error>
where
    F: Fn(&URISchemeRequest) + 'static,
{
    let security_manager = context
        .security_manager()
        .ok_or_else(|| Error::io("the page context has no security manager"))?;
    security_manager.register_uri_scheme_as_secure(name);
    context.register_uri_scheme(name, callback);
    Ok(())
}

pub(super) fn register_protocol(
    context: &WebContext,
    name: &str,
    handler: ProtocolHandler,
) -> Result<(), Error> {
    register_scheme(context, name, move |request| {
        respond_protocol(request, &handler);
    })
}

pub(super) fn register_shared_protocol(context: &WebContext, name: &str) -> Result<(), Error> {
    let scheme = name.to_owned();
    register_scheme(context, name, move |request| {
        let Some(uri) = request.uri() else {
            finish_uri_error(request);
            return;
        };
        let Some(handler) = route(&scheme, uri.as_ref()) else {
            finish_protocol(request, &Response::new(404, Vec::new(), Vec::new()));
            return;
        };
        respond_protocol(request, &handler);
    })
}

fn respond_protocol(request: &URISchemeRequest, handler: &ProtocolHandler) {
    let Some(uri) = request.uri() else {
        finish_uri_error(request);
        return;
    };
    let method = request
        .http_method()
        .map_or_else(|| "GET".to_owned(), |method| method.to_string());
    let request = request.clone();
    crate::request::spawn_protocol(
        handler.clone(),
        Request::new(method, uri.to_string()),
        move |response| finish_protocol(&request, &response),
    );
}

fn finish_uri_error(request: &URISchemeRequest) {
    let mut error = glib::Error::new(glib::FileError::Exist, "Could not get uri.");
    request.finish_error(&mut error);
}

fn finish_protocol(request: &URISchemeRequest, response: &Response) {
    let length = i64::try_from(response.body.len()).unwrap_or(i64::MAX);
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(&response.body));
    let scheme_response = URISchemeResponse::new(&stream, length);
    scheme_response.set_status(u32::from(response.status), None);
    if let Some(content_type) = response.header("Content-Type") {
        scheme_response.set_content_type(content_type);
    }
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    for (name, value) in &response.headers {
        headers.append(name, value);
    }
    scheme_response.set_http_headers(headers);
    request.finish_with_response(&scheme_response);
}

pub(super) fn attach_ipc(
    webview: &WebView,
    manager: &UserContentManager,
    handler: Box<dyn Fn(IpcRequest)>,
    token: String,
) {
    let weak = webview.downgrade();
    manager.connect_script_message_received(None, move |_manager, message| {
        let Some(webview) = weak.upgrade() else {
            return;
        };
        let Some(value) = message.js_value() else {
            return;
        };
        let Some(body) = ipc_body(&value.to_string(), &token) else {
            return;
        };
        let uri = webview.uri().map_or_default(|uri| uri.to_string());
        handler(IpcRequest::new(uri, body));
    });
    manager.register_script_message_handler("ipc");
}
