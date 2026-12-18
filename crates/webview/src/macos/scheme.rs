use objc2::{
    AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, ProtocolObject},
};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableDictionary, NSObjectProtocol, NSString, NSURL,
    NSURLRequest,
};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration};

use crate::{Request, Response};

pub(super) struct KaganSchemeHandlerIvars {
    handler: Box<dyn Fn(Request) -> Response + Send + Sync>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KaganSchemeHandlerIvars]
    pub(super) struct KaganSchemeHandler;

    unsafe impl NSObjectProtocol for KaganSchemeHandler {}

    unsafe impl WKURLSchemeHandler for KaganSchemeHandler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _webview: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // SAFETY: the task method runs on the main thread with a live task.
            let request = unsafe { task.request() };
            start_scheme_task(
                &*self.ivars().handler,
                &request,
                |url, response| respond(task, &url, response),
                |error| {
                    // SAFETY: the task is live on the main thread.
                    unsafe { task.didFailWithError(&error) };
                },
            );
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _webview: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }
);

pub(crate) fn start_scheme_task(
    handler: &(dyn Fn(Request) -> Response + Send + Sync),
    request: &NSURLRequest,
    on_response: impl FnOnce(Retained<NSURL>, Response),
    on_failure: impl FnOnce(Retained<NSError>),
) {
    match scheme_response(handler, request) {
        Ok((url, response)) => on_response(url, response),
        Err(error) => on_failure(error),
    }
}

fn missing_url_error() -> Retained<NSError> {
    // SAFETY: constructs an NSError value on the main thread.
    unsafe { NSError::errorWithDomain_code_userInfo(&NSString::from_str("kagan"), 1, None) }
}

fn scheme_response(
    handler: &(dyn Fn(Request) -> Response + Send + Sync),
    request: &NSURLRequest,
) -> Result<(Retained<NSURL>, Response), Retained<NSError>> {
    let Some(url) = request.URL() else {
        return Err(missing_url_error());
    };
    let uri = url
        .absoluteString()
        .map_or_else(String::new, |url| url.to_string());
    let method = request
        .HTTPMethod()
        .map_or_else(|| "GET".to_owned(), |method| method.to_string());
    Ok((url, handler(Request::new(method, uri))))
}

impl KaganSchemeHandler {
    pub(super) fn new(
        mtm: MainThreadMarker,
        handler: Box<dyn Fn(Request) -> Response + Send + Sync>,
    ) -> Retained<Self> {
        let delegate = mtm
            .alloc::<Self>()
            .set_ivars(KaganSchemeHandlerIvars { handler });
        // SAFETY: NSObject initialization on the main thread.
        unsafe { msg_send![super(delegate), init] }
    }
}

pub(crate) fn response_headers(response: &Response) -> Vec<(String, String)> {
    let has = |name: &str| {
        response
            .headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    };
    let mut headers = response.headers.clone();
    if !has("Content-Length") {
        headers.push(("Content-Length".to_owned(), response.body.len().to_string()));
    }
    if !has("Content-Type") {
        headers.push((
            "Content-Type".to_owned(),
            "application/octet-stream".to_owned(),
        ));
    }
    headers
}

fn respond(task: &ProtocolObject<dyn WKURLSchemeTask>, url: &NSURL, response: Response) {
    let headers = NSMutableDictionary::<NSString, NSString>::new();
    for (name, value) in response_headers(&response) {
        let key = NSString::from_str(&name);
        let value = NSString::from_str(&value);
        headers.insert(&*key, &*value);
    }
    let status = isize::try_from(response.status).unwrap_or(500);
    let Some(http) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        url,
        status,
        Some(&NSString::from_str("HTTP/1.1")),
        Some(&headers),
    ) else {
        return;
    };
    let data = NSData::from_vec(response.body);
    // SAFETY: the scheme task and constructed response are live main-thread objects.
    unsafe {
        task.didReceiveResponse(&http);
        task.didReceiveData(&data);
        task.didFinish();
    }
}

pub(super) fn make_scheme_handler(
    name: &str,
    handler: Box<dyn Fn(Request) -> Response + Send + Sync>,
    configuration: &WKWebViewConfiguration,
    mtm: MainThreadMarker,
) -> Retained<KaganSchemeHandler> {
    let handler = KaganSchemeHandler::new(mtm, handler);
    // SAFETY: both objects are live main-thread objects.
    unsafe {
        configuration.setURLSchemeHandler_forURLScheme(
            Some(ProtocolObject::from_ref(&*handler)),
            &NSString::from_str(name),
        );
    }
    handler
}
