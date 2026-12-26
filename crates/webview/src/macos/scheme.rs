use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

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

use crate::request::ProtocolHandler;
use crate::{Request, Response};

pub(super) struct KaganSchemeHandlerIvars {
    handler: ProtocolHandler,
    tasks: Rc<RefCell<HashMap<usize, Rc<Cell<bool>>>>>,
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
            let (ns_request, owned) = unsafe {
                let request = task.request();
                let ptr = std::ptr::from_ref(task).cast_mut();
                (request, Retained::retain(ptr))
            };
            let Some((url, request)) = scheme_request(&ns_request) else {
                let error = missing_url_error();
                // SAFETY: the task is live on the main thread.
                unsafe { task.didFailWithError(&error) };
                return;
            };
            let Some(owned) = owned else {
                return;
            };
            let key = std::ptr::from_ref(task) as usize;
            let stopped = Rc::new(Cell::new(false));
            self.ivars().tasks.borrow_mut().insert(key, stopped.clone());
            let tasks = self.ivars().tasks.clone();
            crate::request::spawn_protocol(
                self.ivars().handler.clone(),
                request,
                move |response| {
                    tasks.borrow_mut().remove(&key);
                    if !stopped.get() {
                        respond(&owned, &url, response);
                    }
                },
            );
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _webview: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let key = std::ptr::from_ref(task) as usize;
            if let Some(stopped) = self.ivars().tasks.borrow().get(&key) {
                stopped.set(true);
            }
        }
    }
);

fn missing_url_error() -> Retained<NSError> {
    // SAFETY: constructs an NSError value on the main thread.
    unsafe { NSError::errorWithDomain_code_userInfo(&NSString::from_str("kagan"), 1, None) }
}

pub(crate) fn scheme_request(request: &NSURLRequest) -> Option<(Retained<NSURL>, Request)> {
    let url = request.URL()?;
    let uri = url
        .absoluteString()
        .map_or_else(String::new, |url| url.to_string());
    let method = request
        .HTTPMethod()
        .map_or_else(|| "GET".to_owned(), |method| method.to_string());
    Some((url, Request::new(method, uri)))
}

impl KaganSchemeHandler {
    pub(super) fn new(mtm: MainThreadMarker, handler: ProtocolHandler) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(KaganSchemeHandlerIvars {
            handler,
            tasks: Rc::new(RefCell::new(HashMap::new())),
        });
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
    handler: ProtocolHandler,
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
