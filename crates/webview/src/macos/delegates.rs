use std::ptr;

use objc2::{
    AllocAnyThread, ClassType as _, DeclaredClass, MainThreadMarker, MainThreadOnly, define_class,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, ProtocolObject},
};
use objc2_app_kit::{
    NSDeleteFunctionKey, NSDownArrowFunctionKey, NSDragOperation, NSDraggingDestination,
    NSDraggingInfo, NSEndFunctionKey, NSEvent, NSEventModifierFlags, NSEventType, NSF1FunctionKey,
    NSHelpFunctionKey, NSHomeFunctionKey, NSLeftArrowFunctionKey, NSModalResponse,
    NSModalResponseOK, NSModeSwitchFunctionKey, NSOpenPanel, NSPageDownFunctionKey,
    NSPageUpFunctionKey, NSRightArrowFunctionKey, NSUpArrowFunctionKey, NSView,
};
use objc2_foundation::{
    NSArray, NSData, NSError, NSHTTPURLResponse, NSMutableDictionary, NSObjectProtocol, NSString,
    NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKOpenPanelParameters,
    WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController, WKWebView,
    WKWebViewConfiguration, WKWindowFeatures,
};

use crate::{Allowed, IpcRequest, NewWindowResponse, PageLoadEvent, Request, Response};

use super::webview::{eval_pending_scripts, url_from_webview};

pub(super) struct KaganWebViewIvars {
    drag_drop: Allowed,
    host_key_handler: Option<Box<dyn Fn(gpui::Keystroke) -> bool>>,
}

define_class!(
    #[unsafe(super(WKWebView))]
    #[ivars = KaganWebViewIvars]
    pub(super) struct KaganWebView;

    impl KaganWebView {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> Bool {
            let Some(handler) = self.ivars().host_key_handler.as_ref() else {
                return Bool::NO;
            };
            if route_host_key(
                keyboard_in_page(self),
                keystroke_from_event(event),
                handler.as_ref(),
            ) {
                Bool::YES
            } else {
                Bool::NO
            }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accept_first_mouse(&self, _event: &NSEvent) -> Bool {
            Bool::NO
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            if other_mouse_event(self, event, true) {
                return;
            }
            self.mouseDown(event);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            if other_mouse_event(self, event, false) {
                return;
            }
            self.mouseUp(event);
        }
    }

    unsafe impl NSObjectProtocol for KaganWebView {}

    unsafe impl NSDraggingDestination for KaganWebView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.ivars().drag_drop == Allowed::Yes {
                // SAFETY: the drag info is live and the superclass reads it on the main thread.
                return unsafe { msg_send![super(self), draggingEntered: info] };
            }
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.ivars().drag_drop == Allowed::Yes {
                // SAFETY: the drag info is live and the superclass reads it on the main thread.
                let operation: NSDragOperation =
                    unsafe { msg_send![super(self), draggingUpdated: info] };
                return if operation == NSDragOperation::None {
                    NSDragOperation::Copy
                } else {
                    operation
                };
            }
            NSDragOperation::Copy
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> Bool {
            if self.ivars().drag_drop == Allowed::Yes {
                // SAFETY: the drag info is live and the superclass handles it on the main thread.
                return unsafe { msg_send![super(self), performDragOperation: info] };
            }
            Bool::YES
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, info: &ProtocolObject<dyn NSDraggingInfo>) {
            if self.ivars().drag_drop == Allowed::Yes {
                // SAFETY: the drag info is live and the superclass reads it on the main thread.
                let _: () = unsafe { msg_send![super(self), draggingExited: info] };
            }
        }
    }
);

impl KaganWebView {
    pub(super) fn new(
        mtm: MainThreadMarker,
        configuration: &WKWebViewConfiguration,
        drag_drop: Allowed,
        host_key_handler: Option<Box<dyn Fn(gpui::Keystroke) -> bool>>,
    ) -> Retained<Self> {
        let view = mtm.alloc::<Self>().set_ivars(KaganWebViewIvars {
            drag_drop,
            host_key_handler,
        });
        // SAFETY: the view and configuration are live, main-thread objects during initialization.
        unsafe {
            msg_send![super(view), initWithFrame: objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0., 0.), objc2_foundation::NSSize::new(0., 0.)), configuration: configuration]
        }
    }
}

fn keystroke_from_event(event: &NSEvent) -> Option<gpui::Keystroke> {
    if event.r#type() != NSEventType::KeyDown {
        return None;
    }
    let characters = event.charactersIgnoringModifiers()?.to_string();
    let first = characters.chars().next()?;
    let code = u32::from(first as u16);
    let mut modifiers = modifiers(event.modifierFlags());
    if (NSUpArrowFunctionKey..=NSModeSwitchFunctionKey).contains(&code) {
        modifiers.function = false;
    }
    Some(key_from_parts(&characters, modifiers, code))
}

pub(crate) fn key_from_parts(
    characters: &str,
    modifiers: gpui::Modifiers,
    code: u32,
) -> gpui::Keystroke {
    let key = match named_key(code) {
        Some(key) => key.to_owned(),
        None => characters
            .chars()
            .next()
            .map_or_else(String::new, |key| crate::unshifted_char(key).to_string()),
    };
    gpui::Keystroke {
        modifiers,
        key,
        key_char: None,
    }
}

const FUNCTION_KEYS: [&str; 35] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13", "f14", "f15",
    "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24", "f25", "f26", "f27", "f28",
    "f29", "f30", "f31", "f32", "f33", "f34", "f35",
];
const KEY_UP: u32 = NSUpArrowFunctionKey;
const KEY_DOWN: u32 = NSDownArrowFunctionKey;
const KEY_LEFT: u32 = NSLeftArrowFunctionKey;
const KEY_RIGHT: u32 = NSRightArrowFunctionKey;
const KEY_PAGE_UP: u32 = NSPageUpFunctionKey;
const KEY_PAGE_DOWN: u32 = NSPageDownFunctionKey;
const KEY_HOME: u32 = NSHomeFunctionKey;
const KEY_END: u32 = NSEndFunctionKey;
const KEY_DELETE: u32 = NSDeleteFunctionKey;
const KEY_INSERT: u32 = NSHelpFunctionKey;

fn named_key(code: u32) -> Option<&'static str> {
    if let Some(index) = code.checked_sub(NSF1FunctionKey)
        && let Some(key) = FUNCTION_KEYS.get(index as usize)
    {
        return Some(key);
    }
    Some(match code {
        0x03 | 0x0a | 0x0d => "enter",
        0x09 | 0x19 => "tab",
        0x08 | 0x7f => "backspace",
        0x1b => "escape",
        0x20 => "space",
        KEY_UP => "up",
        KEY_DOWN => "down",
        KEY_LEFT => "left",
        KEY_RIGHT => "right",
        KEY_PAGE_UP => "pageup",
        KEY_PAGE_DOWN => "pagedown",
        KEY_HOME => "home",
        KEY_END => "end",
        KEY_DELETE => "delete",
        KEY_INSERT => "insert",
        _ => return None,
    })
}

fn other_mouse_event(view: &KaganWebView, event: &NSEvent, down: bool) -> bool {
    let expected = if down {
        NSEventType::OtherMouseDown
    } else {
        NSEventType::OtherMouseUp
    };
    if event.r#type() != expected {
        return false;
    }
    let back = match event.buttonNumber() {
        3 => true,
        4 => false,
        _ => return false,
    };
    let script = mouse_button_script(view, event, down, back);
    // SAFETY: the view is a live WKWebView on the main thread and the script is a valid NSString.
    unsafe {
        view.evaluateJavaScript_completionHandler(&NSString::from_str(&script), None);
    }
    true
}

fn mouse_button_script(view: &KaganWebView, event: &NSEvent, down: bool, back: bool) -> String {
    let name = if down { "mousedown" } else { "mouseup" };
    let button = if back { 3 } else { 4 };
    let flags = event.modifierFlags();
    let window_point = event.locationInWindow();
    let view_point = view.convertPoint_fromView(window_point, None);
    let frame = view.frame();
    let flipped = view.isFlipped();
    let top_down = if flipped {
        view_point.y
    } else {
        frame.size.height - view_point.y
    };
    // SAFETY: the view is a live WKWebView on the main thread.
    let zoom = match unsafe { view.pageZoom() } {
        zoom if zoom > 0.0 => zoom,
        _ => 1.0,
    };
    let x = view_point.x / zoom;
    let y = top_down / zoom;
    // SAFETY: AppKit is queried on the main thread.
    let buttons = NSEvent::pressedMouseButtons();
    format!(
        r#"(() => {{
            const el = document.elementFromPoint({x},{y}) ?? document.documentElement;
            const ev = new MouseEvent('{name}', {{
                view: window, button: {button}, buttons: {buttons}, x: {x}, y: {y},
                bubbles: true, detail: {detail}, cancelBubble: false, cancelable: true,
                clientX: {x}, clientY: {y}, composed: true, layerX: {x}, layerY: {y},
                pageX: {x}, pageY: {y}, screenX: window.screenX + {x}, screenY: window.screenY + {y},
                ctrlKey: {ctrl}, metaKey: {meta}, shiftKey: {shift}, altKey: {alt},
            }});
            el.dispatchEvent(ev);
            if (!ev.defaultPrevented && "{name}" === "mouseup") {{
                if (ev.button === 3) window.history.back();
                if (ev.button === 4) window.history.forward();
            }}
        }})()"#,
        detail = event.clickCount(),
        ctrl = flags.contains(NSEventModifierFlags::Control),
        meta = flags.contains(NSEventModifierFlags::Command),
        shift = flags.contains(NSEventModifierFlags::Shift),
        alt = flags.contains(NSEventModifierFlags::Option),
    )
}

pub(super) struct KaganNavigationDelegateIvars {
    pub(super) navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
    pub(super) page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    pub(super) termination_handler: Option<Box<dyn Fn()>>,
    pub(super) pending_scripts: crate::pending::Pending,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KaganNavigationDelegateIvars]
    pub(super) struct KaganNavigationDelegate;

    unsafe impl NSObjectProtocol for KaganNavigationDelegate {}

    unsafe impl WKNavigationDelegate for KaganNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy_for_navigation_action(
            &self,
            _webview: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: the delegate method runs on the main thread with live objects.
            let request = unsafe { action.request() };
            let url = request
                .URL()
                .and_then(|url| url.absoluteString())
                .map(|url| url.to_string());
            let Some(url) = url else {
                handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            };
            // SAFETY: the action is a live WKNavigationAction on the main thread.
            if unsafe { action.shouldPerformDownload() } {
                handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }
            let allow = self
                .ivars()
                .navigation_handler
                .as_ref()
                .is_none_or(|handler| handler(url));
            let policy = if allow {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            };
            handler.call((policy,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_policy_for_navigation_response(
            &self,
            webview: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: the delegate method runs on the main thread with live objects.
            let (can_show, url_response) =
                unsafe { (response.canShowMIMEType(), response.response()) };
            if let Some(http) = url_response.downcast_ref::<NSHTTPURLResponse>() {
                let status = http.statusCode();
                if u16::try_from(status).is_ok_and(crate::failed_response) {
                    report_failure(self.ivars().page_load_handler.as_deref(), webview);
                }
            }
            let allow = can_show && !is_attachment(&url_response);
            let policy = if allow {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            };
            handler.call((policy,));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional_navigation(
            &self,
            webview: &WKWebView,
            _navigation: &WKNavigation,
            error: &NSError,
        ) {
            report_failure_if_not_cancelled(
                self.ivars().page_load_handler.as_deref(),
                error,
                webview,
            );
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail_navigation(
            &self,
            webview: &WKWebView,
            _navigation: &WKNavigation,
            error: &NSError,
        ) {
            report_failure_if_not_cancelled(
                self.ivars().page_load_handler.as_deref(),
                error,
                webview,
            );
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit_navigation(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let url = url_from_webview(webview).unwrap_or_default();
            if let Some(handler) = &self.ivars().page_load_handler {
                handler(PageLoadEvent::Started, url);
            }
            eval_pending_scripts(webview, &self.ivars().pending_scripts);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish_navigation(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let url = url_from_webview(webview).unwrap_or_default();
            if let Some(handler) = &self.ivars().page_load_handler {
                handler(PageLoadEvent::Finished, url);
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn web_content_process_did_terminate(&self, _webview: &WKWebView) {
            if let Some(handler) = &self.ivars().termination_handler {
                handler();
            }
        }
    }
);

fn error_is_cancelled(error: &NSError) -> bool {
    crate::macos_error_is_cancelled(error.code(), &error.domain().to_string())
}

fn report_failure_if_not_cancelled(
    handler: Option<&dyn Fn(PageLoadEvent, String)>,
    error: &NSError,
    webview: &WKWebView,
) {
    if !error_is_cancelled(error) {
        report_failure(handler, webview);
    }
}

fn report_failure(handler: Option<&dyn Fn(PageLoadEvent, String)>, webview: &WKWebView) {
    if let Some(handler) = handler {
        handler(
            PageLoadEvent::Failed,
            url_from_webview(webview).unwrap_or_default(),
        );
    }
}

impl KaganNavigationDelegate {
    pub(super) fn new(
        mtm: MainThreadMarker,
        navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
        page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
        termination_handler: Option<Box<dyn Fn()>>,
        pending_scripts: crate::pending::Pending,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(KaganNavigationDelegateIvars {
            navigation_handler,
            page_load_handler,
            termination_handler,
            pending_scripts,
        });
        // SAFETY: NSObject initialization on the main thread.
        unsafe { msg_send![super(delegate), init] }
    }
}

fn is_attachment(response: &NSURLResponse) -> bool {
    let Some(response) = response.downcast_ref::<NSHTTPURLResponse>() else {
        return false;
    };
    let headers = response.allHeaderFields();
    headers
        .objectForKey(objc2_foundation::ns_string!("Content-Disposition"))
        .and_then(|value| value.downcast::<NSString>().ok())
        .is_some_and(|value| {
            value
                .to_string()
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"))
        })
}

pub(super) struct KaganUIDelegateIvars {
    pub(super) file_dialog: Allowed,
    pub(super) new_window_handler: Option<Box<dyn Fn(String) -> NewWindowResponse>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KaganUIDelegateIvars]
    pub(super) struct KaganUIDelegate;

    unsafe impl NSObjectProtocol for KaganUIDelegate {}

    unsafe impl WKUIDelegate for KaganUIDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        unsafe fn create_web_view(
            &self,
            _webview: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: the delegate method runs on the main thread with live objects.
            let url = unsafe { action.request() }
                .URL()
                .and_then(|url| url.absoluteString())
                .map_or_else(String::new, |url| url.to_string());
            if let Some(handler) = &self.ivars().new_window_handler {
                let _ = handler(url);
            }
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn request_media_capture_permission(
            &self,
            _webview: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _capture_type: WKMediaCaptureType,
            decision_handler: &block2::Block<dyn Fn(WKPermissionDecision)>,
        ) {
            decision_handler.call((WKPermissionDecision::Deny,));
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn run_file_upload_panel(
            &self,
            _webview: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            handler: &block2::Block<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            if self.ivars().file_dialog == Allowed::No {
                handler.call((ptr::null_mut(),));
                return;
            }
            // SAFETY: AppKit panel creation runs on the main thread.
            let open_panel: Option<Retained<NSOpenPanel>> =
                unsafe { msg_send![NSOpenPanel::class(), openPanel] };
            let Some(open_panel) = open_panel else {
                handler.call((ptr::null_mut(),));
                return;
            };
            open_panel.setCanChooseFiles(true);
            // SAFETY: the open-panel parameters are live main-thread objects.
            let (allows_multiple, allows_directories) = unsafe {
                (
                    parameters.allowsMultipleSelection(),
                    parameters.allowsDirectories(),
                )
            };
            open_panel.setAllowsMultipleSelection(allows_multiple);
            open_panel.setCanChooseDirectories(allows_directories);
            let ok: NSModalResponse = open_panel.runModal();
            if ok == NSModalResponseOK {
                let urls = open_panel.URLs();
                handler.call((Retained::as_ptr(&urls).cast_mut(),));
            } else {
                handler.call((ptr::null_mut(),));
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_javascript_alert(
            &self,
            _webview: &WKWebView,
            _message: &NSString,
            _frame: &WKFrameInfo,
            handler: &block2::Block<dyn Fn()>,
        ) {
            handler.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_javascript_confirm(
            &self,
            _webview: &WKWebView,
            _message: &NSString,
            _frame: &WKFrameInfo,
            handler: &block2::Block<dyn Fn(Bool)>,
        ) {
            handler.call((Bool::NO,));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn run_javascript_prompt(
            &self,
            _webview: &WKWebView,
            _prompt: &NSString,
            _default_text: Option<&NSString>,
            _frame: &WKFrameInfo,
            handler: &block2::Block<dyn Fn(*mut NSString)>,
        ) {
            handler.call((ptr::null_mut(),));
        }
    }
);

impl KaganUIDelegate {
    pub(super) fn new(
        mtm: MainThreadMarker,
        file_dialog: Allowed,
        new_window_handler: Option<Box<dyn Fn(String) -> NewWindowResponse>>,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(KaganUIDelegateIvars {
            file_dialog,
            new_window_handler,
        });
        // SAFETY: NSObject initialization on the main thread.
        unsafe { msg_send![super(delegate), init] }
    }
}

pub(super) struct KaganScriptMessageHandlerIvars {
    ipc_handler: Box<dyn Fn(IpcRequest)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KaganScriptMessageHandlerIvars]
    pub(super) struct KaganScriptMessageHandler;

    unsafe impl NSObjectProtocol for KaganScriptMessageHandler {}

    unsafe impl WKScriptMessageHandler for KaganScriptMessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: the script message is a live main-thread object.
            let body = unsafe { message.body() };
            let Ok(body) = body.downcast::<NSString>() else {
                return;
            };
            // SAFETY: the script message's frame request and URL are live main-thread objects.
            let Some(uri) = unsafe { message.frameInfo().request() }
                .URL()
                .and_then(|url| url.absoluteString())
                .map(|url| url.to_string())
            else {
                return;
            };
            (self.ivars().ipc_handler)(IpcRequest::new(uri, body.to_string()));
        }
    }
);

impl KaganScriptMessageHandler {
    pub(super) fn new(
        mtm: MainThreadMarker,
        ipc_handler: Box<dyn Fn(IpcRequest)>,
    ) -> Retained<Self> {
        let delegate = mtm
            .alloc::<Self>()
            .set_ivars(KaganScriptMessageHandlerIvars { ipc_handler });
        // SAFETY: NSObject initialization on the main thread.
        unsafe { msg_send![super(delegate), init] }
    }
}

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

pub(crate) fn scheme_response(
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

pub(super) struct PageClicks {
    monitor: Retained<AnyObject>,
}

impl Drop for PageClicks {
    fn drop(&mut self) {
        // SAFETY: the monitor came from addLocalMonitorForEventsMatchingMask:handler:.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

pub(super) fn forward_mouse_down(
    page: Retained<WKWebView>,
    focus_handle: gpui::FocusHandle,
    forward_input: bool,
    window: &gpui::Window,
    cx: &gpui::App,
) -> Option<PageClicks> {
    let handle = window.window_handle();
    let cx = cx.to_async();
    let pressed = std::cell::Cell::new(0u64);
    let block = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a valid event and runs local monitors on the main thread.
        let ns_event = unsafe { event.as_ref() };
        if let Some((input, focus)) = page_input(&page, ns_event, forward_input, &pressed) {
            let focus_handle = focus.then(|| focus_handle.clone());
            cx.spawn(async move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        if let Some(input) = input {
                            window.dispatch_event(input, cx);
                        }
                        if let Some(focus_handle) = focus_handle {
                            window.focus(&focus_handle, cx);
                        }
                    })
                    .ok();
            })
            .detach();
        }
        event.as_ptr()
    });
    let mask = objc2_app_kit::NSEventMask::LeftMouseDown
        | objc2_app_kit::NSEventMask::RightMouseDown
        | objc2_app_kit::NSEventMask::OtherMouseDown
        | objc2_app_kit::NSEventMask::LeftMouseUp
        | objc2_app_kit::NSEventMask::RightMouseUp
        | objc2_app_kit::NSEventMask::OtherMouseUp;
    // SAFETY: the handler returns the event it was given, which AppKit keeps alive.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) }?;
    Some(PageClicks { monitor })
}

fn page_input(
    page: &WKWebView,
    event: &NSEvent,
    forward_input: bool,
    pressed: &std::cell::Cell<u64>,
) -> Option<(Option<gpui::PlatformInput>, bool)> {
    let (button, down) = match event.r#type() {
        NSEventType::LeftMouseDown => (gpui::MouseButton::Left, true),
        NSEventType::RightMouseDown => (gpui::MouseButton::Right, true),
        NSEventType::OtherMouseDown => (gpui::MouseButton::Middle, true),
        NSEventType::LeftMouseUp => (gpui::MouseButton::Left, false),
        NSEventType::RightMouseUp => (gpui::MouseButton::Right, false),
        NSEventType::OtherMouseUp => (gpui::MouseButton::Middle, false),
        _ => return None,
    };
    let bit = u32::try_from(event.buttonNumber())
        .ok()
        .and_then(|number| 1u64.checked_shl(number))
        .unwrap_or(0);
    let mtm = MainThreadMarker::new()?;
    let window = event.window(mtm)?;
    let page_window = page.window()?;
    if !std::ptr::eq(Retained::as_ptr(&page_window), Retained::as_ptr(&window)) {
        return None;
    }
    let content = window.contentView()?;
    let location = event.locationInWindow();
    if down {
        // SAFETY: runs on the main thread; the content view has a frame view superview.
        let frame = unsafe { content.superview() };
        let in_frame = frame.map_or(location, |frame| {
            frame.convertPoint_fromView(location, None)
        });
        if !content.hitTest(in_frame)?.isDescendantOf(page) {
            return None;
        }
        if !forward_input {
            return Some((None, true));
        }
        pressed.set(pressed.get() | bit);
    } else {
        if !forward_input || pressed.get() & bit == 0 {
            return None;
        }
        pressed.set(pressed.get() & !bit);
    }
    let local = content.convertPoint_fromView(location, None);
    let y = if content.isFlipped() {
        local.y
    } else {
        content.frame().size.height - local.y
    };
    let position = gpui::point(gpui::Pixels::from(local.x), gpui::Pixels::from(y));
    let modifiers = modifiers(event.modifierFlags());
    let click_count = event.clickCount().max(1).cast_unsigned();
    let input = if down {
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        })
    } else {
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        })
    };
    Some((Some(input), down))
}

fn modifiers(flags: NSEventModifierFlags) -> gpui::Modifiers {
    gpui::Modifiers {
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        platform: flags.contains(NSEventModifierFlags::Command),
        function: flags.contains(NSEventModifierFlags::Function),
    }
}

fn keyboard_in_page(page: &WKWebView) -> bool {
    page.window()
        .and_then(|window| window.firstResponder())
        .is_some_and(|responder| {
            responder
                .downcast_ref::<NSView>()
                .is_some_and(|view| view.isDescendantOf(page))
        })
}

pub(crate) fn route_host_key(
    keyboard_in_page: bool,
    keystroke: Option<gpui::Keystroke>,
    handler: &dyn Fn(gpui::Keystroke) -> bool,
) -> bool {
    keyboard_in_page && keystroke.is_some_and(handler)
}

pub(super) fn release_keyboard(page: &WKWebView, parent_view: &NSView) {
    if keyboard_in_page(page) {
        // SAFETY: `page` has a window and `parent_view` is its window content view.
        if let Some(window) = page.window() {
            let _ = window.makeFirstResponder(Some(parent_view));
        }
    }
}

pub(super) fn perform_edit_command(page: &WKWebView, command: objc2::runtime::Sel) {
    if page.respondsToSelector(command) {
        // SAFETY: the page responds to an NSResponder edit action taking a sender.
        let _: *mut AnyObject = unsafe {
            objc2::msg_send![page, performSelector: command, withObject: None::<&AnyObject>]
        };
    }
}
