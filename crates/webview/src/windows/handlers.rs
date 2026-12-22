use std::{cell::Cell, rc::Rc};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN, ICoreWebView2, ICoreWebView2_4,
    ICoreWebView2Environment, ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2Settings5,
    ICoreWebView2Settings6,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, ContentLoadingEventHandler,
    DownloadStartingEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    WebMessageReceivedEventHandler, take_pwstr,
};
use windows::{
    Win32::Foundation::FALSE,
    core::{HSTRING, Interface as _, PWSTR},
};

use crate::builder::Allowed;
use crate::{Error, IpcRequest, PageLoadEvent};

use super::page::url_from_webview;
use super::protocol::add_protocol;

pub(super) struct Wire {
    pub(super) navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
    pub(super) new_window_handler: Option<Box<dyn Fn(String) -> crate::NewWindowResponse>>,
    pub(super) page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    pub(super) ipc_handler: Option<Box<dyn Fn(IpcRequest)>>,
    pub(super) custom_protocol: Option<crate::request::CustomProtocol>,
    pub(super) initialization_scripts: Vec<String>,
    pub(super) file_dialog: Allowed,
    pub(super) termination_handler: Option<Box<dyn Fn()>>,
    pub(super) loading: Rc<Cell<bool>>,
}

pub(super) fn wire(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    wire: Wire,
) -> Result<(), Error> {
    let Wire {
        navigation_handler,
        new_window_handler,
        page_load_handler,
        ipc_handler,
        custom_protocol,
        initialization_scripts,
        file_dialog,
        termination_handler,
        loading,
    } = wire;
    if let Some(handler) = navigation_handler {
        add_navigation_handler(webview, handler)?;
    }
    if let Some(handler) = new_window_handler {
        add_new_window_handler(webview, handler)?;
    }
    add_page_load_handlers(webview, page_load_handler, loading)?;
    if let Some(handler) = ipc_handler {
        add_ipc(webview, handler)?;
    }
    if let Some((name, handler)) = custom_protocol {
        add_protocol(webview, env, &name, handler)?;
    }
    if file_dialog == Allowed::No {
        add_script(webview, FILE_DIALOG_BLOCK_SCRIPT.to_owned())?;
    }
    for script in initialization_scripts {
        add_script(webview, script)?;
    }
    add_permission_and_download_handlers(webview, termination_handler)?;
    Ok(())
}

const FILE_DIALOG_BLOCK_SCRIPT: &str = "(() => { const isFile = (el) => el instanceof HTMLInputElement && el.type === 'file'; const showPicker = HTMLInputElement.prototype.showPicker; if (showPicker) HTMLInputElement.prototype.showPicker = function (...args) { if (isFile(this)) return; return showPicker.apply(this, args); }; document.addEventListener('click', (event) => { if (isFile(event.target)) { event.preventDefault(); event.stopImmediatePropagation(); } }, true); })();";

fn add_navigation_handler(
    webview: &ICoreWebView2,
    callback: Box<dyn Fn(String) -> bool>,
) -> Result<(), Error> {
    let callback = Rc::<dyn Fn(String) -> bool>::from(callback);
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the navigation event args are live on this UI thread.
        let cancel = unsafe {
            let mut uri = PWSTR::null();
            args.Uri(&raw mut uri)?;
            !callback(take_pwstr(uri))
        };
        // SAFETY: the event args are live on this UI thread.
        unsafe { args.SetCancel(cancel)? };
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the webview is live and AddRefs this handler for its lifetime.
    unsafe {
        webview
            .add_NavigationStarting(&handler, &raw mut token)
            .map_err(Error::io)?;
        webview
            .add_FrameNavigationStarting(&handler, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn add_new_window_handler(
    webview: &ICoreWebView2,
    handler: Box<dyn Fn(String) -> crate::NewWindowResponse>,
) -> Result<(), Error> {
    let handler = Rc::<dyn Fn(String) -> crate::NewWindowResponse>::from(handler);
    let event = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the new-window event args are live on this UI thread.
        unsafe {
            let mut uri = PWSTR::null();
            args.Uri(&raw mut uri)?;
            let _ = handler(take_pwstr(uri));
            args.SetHandled(true)?;
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the webview is live and AddRefs this handler for its lifetime.
    unsafe {
        webview
            .add_NewWindowRequested(&event, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn add_page_load_handlers(
    webview: &ICoreWebView2,
    handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    loading: Rc<Cell<bool>>,
) -> Result<(), Error> {
    let handler = handler.map(Rc::<dyn Fn(PageLoadEvent, String)>::from);
    let started_handler = handler.clone();
    let loading_started = Rc::clone(&loading);
    let started = ContentLoadingEventHandler::create(Box::new(move |webview, _| {
        loading_started.set(true);
        let Some(webview) = webview else {
            return Ok(());
        };
        let url = url_from_webview(&webview)?;
        if let Some(handler) = &started_handler {
            handler(PageLoadEvent::Started, url);
        }
        Ok(())
    }));
    let loading_completed = loading;
    let completed = NavigationCompletedEventHandler::create(Box::new(move |webview, args| {
        loading_completed.set(false);
        let Some(handler) = &handler else {
            return Ok(());
        };
        let Some(webview) = webview else {
            return Ok(());
        };
        let url = url_from_webview(&webview)?;
        let (success, status, error) = match args.as_ref() {
            Some(args) => {
                let mut ok = FALSE;
                let mut code = 0;
                let mut error = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                // SAFETY: the completed event args are live on this UI thread.
                unsafe {
                    let success = args.IsSuccess(&raw mut ok).is_ok() && ok.as_bool();
                    let _ = args.WebErrorStatus(&raw mut error);
                    let status = args
                        .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                        .ok()
                        .and_then(|args| args.HttpStatusCode(&raw mut code).ok())
                        .and_then(|()| u16::try_from(code).ok());
                    (success, status, error.0)
                }
            }
            None => (true, None, COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN.0),
        };
        handler(
            if crate::load::windows_failure(success, status, error) {
                PageLoadEvent::Failed
            } else {
                PageLoadEvent::Finished
            },
            url,
        );
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the webview is live and AddRefs these handlers for its lifetime.
    unsafe {
        webview
            .add_ContentLoading(&started, &raw mut token)
            .map_err(Error::io)?;
        webview
            .add_NavigationCompleted(&completed, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

pub(super) fn configure_settings(webview: &ICoreWebView2) -> Result<(), Error> {
    // SAFETY: the webview and its settings are live on this UI thread.
    unsafe {
        let settings = webview.Settings().map_err(Error::io)?;
        settings.SetIsStatusBarEnabled(false).map_err(Error::io)?;
        settings.SetIsZoomControlEnabled(false).map_err(Error::io)?;
        settings
            .SetAreDevToolsEnabled(cfg!(debug_assertions))
            .map_err(Error::io)?;
        settings.SetIsScriptEnabled(true).map_err(Error::io)?;
        if let Ok(settings5) = settings.cast::<ICoreWebView2Settings5>() {
            settings5.SetIsPinchZoomEnabled(false).map_err(Error::io)?;
        }
        if let Ok(settings6) = settings.cast::<ICoreWebView2Settings6>() {
            settings6
                .SetIsSwipeNavigationEnabled(false)
                .map_err(Error::io)?;
        }
    }
    Ok(())
}

fn add_permission_and_download_handlers(
    webview: &ICoreWebView2,
    termination_handler: Option<Box<dyn Fn()>>,
) -> Result<(), Error> {
    let termination = termination_handler.map(|handler| {
        ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // SAFETY: the process-failed event args are live on this UI thread.
            unsafe { args.ProcessFailedKind(&raw mut kind)? };
            if matches!(
                kind,
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
            ) {
                handler();
            }
            Ok(())
        }))
    });
    let permission = PermissionRequestedEventHandler::create(Box::new(|_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the permission event args are live on this UI thread.
        unsafe {
            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&raw mut kind)?;
            if kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA
                || kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE
            {
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
            }
        }
        Ok(())
    }));
    let download = DownloadStartingEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            // SAFETY: the download event args are live on this UI thread.
            unsafe { args.SetCancel(true)? };
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the webview is live and AddRefs these handlers for its lifetime.
    unsafe {
        webview
            .add_PermissionRequested(&permission, &raw mut token)
            .map_err(Error::io)?;
        webview
            .cast::<ICoreWebView2_4>()
            .map_err(Error::io)?
            .add_DownloadStarting(&download, &raw mut token)
            .map_err(Error::io)?;
        if let Some(termination) = &termination {
            webview
                .add_ProcessFailed(termination, &raw mut token)
                .map_err(Error::io)?;
        }
    }
    Ok(())
}

fn add_ipc(webview: &ICoreWebView2, handler: Box<dyn Fn(IpcRequest)>) -> Result<(), Error> {
    add_script(
        webview,
        "Object.defineProperty(window, 'ipc', { value: Object.freeze({ postMessage: s => window.chrome.webview.postMessage(s) }) });".to_owned(),
    )?;
    let mut token = 0i64;
    let received = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the web-message event args are live on this UI thread.
        let (uri, body) = unsafe {
            let mut uri = PWSTR::null();
            args.Source(&raw mut uri)?;
            let mut body = PWSTR::null();
            args.TryGetWebMessageAsString(&raw mut body)?;
            (take_pwstr(uri), take_pwstr(body))
        };
        handler(IpcRequest::new(uri, body));
        Ok(())
    }));
    // SAFETY: the webview is live and AddRefs this handler for its lifetime.
    unsafe {
        webview
            .add_WebMessageReceived(&received, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn add_script(webview: &ICoreWebView2, script: String) -> Result<(), Error> {
    let webview = webview.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // SAFETY: the webview is live on this UI thread.
            unsafe {
                webview
                    .AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler)
                    .map_err(Into::into)
            }
        }),
        Box::new(|error, _| error),
    )
    .map_err(Error::io)
}
