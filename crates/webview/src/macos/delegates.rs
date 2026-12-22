use std::ptr;

use objc2::{
    ClassType as _, DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, NSObject, ProtocolObject},
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSEvent, NSModalResponse,
    NSModalResponseOK, NSOpenPanel,
};
use objc2_foundation::{
    NSArray, NSError, NSHTTPURLResponse, NSObjectProtocol, NSString, NSURL, NSURLResponse,
};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKOpenPanelParameters,
    WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};

use crate::builder::Allowed;
use crate::{IpcRequest, NewWindowResponse, PageLoadEvent};

use super::input::{
    keyboard_in_page, keystroke_from_event, other_mouse_event, route_key_equivalent,
};
use super::page::{eval_pending_scripts, url_from_webview};

pub(super) struct KaganWebViewIvars {
    drag_drop: Allowed,
    pub(super) host_key_handler: Option<Box<dyn Fn(gpui::Keystroke) -> bool>>,
}

define_class!(
    #[unsafe(super(WKWebView))]
    #[ivars = KaganWebViewIvars]
    pub(super) struct KaganWebView;

    impl KaganWebView {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> Bool {
            Bool::new(route_key_equivalent(
                keyboard_in_page(self),
                keystroke_from_event(event),
                self.ivars().host_key_handler.as_deref(),
                || {
                    // SAFETY: the view is a live WKWebView on the main thread and its superclass handles its page's key equivalents.
                    let performed: Bool =
                        unsafe { msg_send![super(self), performKeyEquivalent: event] };
                    performed.as_bool()
                },
            ))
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
                if u16::try_from(status).is_ok_and(crate::load::failed_response) {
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
            report_failure_if_not_cancelled(self, error, webview);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail_navigation(
            &self,
            webview: &WKWebView,
            _navigation: &WKNavigation,
            error: &NSError,
        ) {
            report_failure_if_not_cancelled(self, error, webview);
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
    crate::load::macos_error_is_cancelled(error.code(), &error.domain().to_string())
}

fn report_failure_if_not_cancelled(
    delegate: &KaganNavigationDelegate,
    error: &NSError,
    webview: &WKWebView,
) {
    if !error_is_cancelled(error) {
        report_failure(delegate.ivars().page_load_handler.as_deref(), webview);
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
            // SAFETY: the script message and its frame request are live main-thread objects.
            let (body, url) = unsafe { (message.body(), message.frameInfo().request().URL()) };
            let Ok(body) = body.downcast::<NSString>() else {
                return;
            };
            let Some(uri) = url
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
