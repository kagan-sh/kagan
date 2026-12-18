use gtk::{gio, glib, prelude::*};
use webkit2gtk::{
    SecurityManagerExt as _, URISchemeRequest, URISchemeRequestExt as _, URISchemeResponse,
    URISchemeResponseExt as _, UserContentManager, UserContentManagerExt as _, WebContext,
    WebContextExt as _, WebView, WebViewExt as _,
};

use crate::{Error, IpcRequest, Request, Response};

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

pub(super) fn register_protocol(
    context: &WebContext,
    name: &str,
    handler: Box<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<(), Error> {
    let security_manager = context
        .security_manager()
        .ok_or_else(|| Error::io("the page context has no security manager"))?;
    security_manager.register_uri_scheme_as_secure(name);
    context.register_uri_scheme(name, move |request| {
        respond_protocol(request, &*handler);
    });
    Ok(())
}

fn respond_protocol(
    request: &URISchemeRequest,
    handler: &(dyn Fn(Request) -> Response + Send + Sync),
) {
    let Some(uri) = request.uri() else {
        let mut error = glib::Error::new(glib::FileError::Exist, "Could not get uri.");
        request.finish_error(&mut error);
        return;
    };
    let method = request
        .http_method()
        .map_or_else(|| "GET".to_owned(), |method| method.to_string());
    let response = handler(Request::new(method, uri.to_string()));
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
