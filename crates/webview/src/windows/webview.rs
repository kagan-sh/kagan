use std::{path::Path, rc::Rc, sync::mpsc};

use gpui::{Bounds, Pixels};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS, COREWEBVIEW2_COLOR,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PERMISSION_KIND,
    COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
    COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT, COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_4, ICoreWebView2_13,
    ICoreWebView2_21, ICoreWebView2_22, ICoreWebView2CompositionController,
    ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Controller3,
    ICoreWebView2Controller4, ICoreWebView2ControllerOptions3, ICoreWebView2Environment,
    ICoreWebView2Environment5, ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions,
    ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2Profile2, ICoreWebView2Settings5,
    ICoreWebView2Settings6, ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, BrowserProcessExitedEventHandler,
    ClearBrowsingDataCompletedHandler, ContentLoadingEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, CursorChangedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler,
    ExecuteScriptWithResultCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_UNEXPECTED, FALSE, HWND, RECT},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IStream},
        UI::{
            HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::SetFocus, Shell::SHCreateMemStream,
            WindowsAndMessaging::HCURSOR,
        },
    },
    core::{HSTRING, IUnknown, Interface, PCWSTR, PWSTR},
};

use crate::{Error, IpcRequest, PageLoadEvent, Request, Response, Theme, WebViewBuilder};

use super::pointer::{self, PagePointer};

const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

pub(super) struct RawWebView {
    hwnd: HWND,
    controller: ICoreWebView2Controller,
    pub(super) webview: ICoreWebView2,
    pub(super) env: ICoreWebView2Environment,
    protocol: Option<String>,
    transparent: bool,
}

impl RawWebView {
    pub(super) fn build(
        builder: WebViewBuilder,
        parent: HWND,
        root_visual: &IUnknown,
    ) -> Result<Self, Error> {
        // SAFETY: COM is initialized as an STA on this UI thread; a repeated call returns S_FALSE.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let WebViewBuilder {
            url,
            html,
            transparent,
            background_color,
            drag_drop: _,
            incognito,
            data_directory,
            navigation_handler,
            file_dialog: _,
            initialization_scripts,
            ipc_handler,
            custom_protocol,
            new_window_handler,
            page_load_handler,
            termination_handler: _,
            host_key_handler,
        } = builder;
        let protocol = custom_protocol.as_ref().map(|(name, _)| name.clone());
        let env = create_environment(data_directory.as_deref())?;
        let background = crate::painted_background(transparent, background_color);
        let controller =
            create_composition_controller(parent, &env, incognito, background, root_visual)?;
        // SAFETY: the controller is live on this UI thread.
        let webview = unsafe { controller.CoreWebView2() }.map_err(Error::io)?;
        configure_settings(&webview)?;
        if let Some(handler) = host_key_handler {
            super::keys::add_host_key_handler(&controller, handler)?;
        }
        if let Ok(controller4) = controller.cast::<ICoreWebView2Controller4>() {
            // SAFETY: file drops are blocked for every page.
            let _ = unsafe { controller4.SetAllowExternalDrop(false) };
        }
        wire(
            &webview,
            &env,
            Wire {
                navigation_handler,
                new_window_handler,
                page_load_handler,
                ipc_handler,
                custom_protocol,
                initialization_scripts,
            },
        )?;
        if let Some(url) = url {
            let url = workaround_for_protocol(&url, protocol.as_deref());
            // SAFETY: the webview is live on this UI thread.
            unsafe { webview.Navigate(&HSTRING::from(url)) }.map_err(Error::io)?;
        } else if let Some(html) = html {
            // SAFETY: the webview is live on this UI thread.
            unsafe { webview.NavigateToString(&HSTRING::from(html)) }.map_err(Error::io)?;
        }
        let view = Self {
            hwnd: parent,
            controller,
            webview,
            env,
            protocol,
            transparent,
        };
        // SAFETY: the controller belongs to this page and is live.
        unsafe {
            view.controller.SetIsVisible(true).map_err(Error::io)?;
            let _ = view
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
        Ok(view)
    }

    pub(super) fn url(&self) -> String {
        url_from_webview(&self.webview).unwrap_or_default()
    }

    pub(super) fn eval(
        &self,
        js: &str,
        callback: Option<Box<dyn FnOnce(String) + Send>>,
    ) -> Result<(), Error> {
        let callback = callback.unwrap_or_else(|| Box::new(|_| {}));
        execute_script(&self.webview, js, callback).map_err(Error::io)
    }

    pub(super) fn load_url(&self, url: &str) -> Result<(), Error> {
        let url = workaround_for_protocol(url, self.protocol.as_deref());
        // SAFETY: the webview is live on this UI thread.
        unsafe { self.webview.Navigate(&HSTRING::from(url)) }.map_err(Error::io)
    }

    pub(super) fn load_html(&self, html: &str) -> Result<(), Error> {
        // SAFETY: the webview is live on this UI thread.
        unsafe { self.webview.NavigateToString(&HSTRING::from(html)) }.map_err(Error::io)
    }

    pub(super) fn reload(&self) -> Result<(), Error> {
        // SAFETY: the webview is live on this UI thread.
        unsafe { self.webview.Reload() }.map_err(Error::io)
    }

    pub(super) fn go_back(&self) -> Result<(), Error> {
        // SAFETY: the webview is live on this UI thread.
        unsafe { self.webview.GoBack() }.map_err(Error::io)
    }

    pub(super) fn go_forward(&self) -> Result<(), Error> {
        // SAFETY: the webview is live on this UI thread.
        unsafe { self.webview.GoForward() }.map_err(Error::io)
    }

    pub(super) fn clear_all_browsing_data(&self) -> Result<(), Error> {
        // SAFETY: the webview is live on this UI thread.
        unsafe {
            self.webview
                .cast::<ICoreWebView2_13>()
                .map_err(Error::io)?
                .Profile()
                .map_err(Error::io)?
                .cast::<ICoreWebView2Profile2>()
                .map_err(Error::io)?
                .ClearBrowsingDataAll(&ClearBrowsingDataCompletedHandler::create(Box::new(|_| {
                    Ok(())
                })))
                .map_err(Error::io)
        }
    }

    pub(super) fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        let scheme = match theme {
            Theme::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            Theme::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        };
        // SAFETY: the webview is live on this UI thread.
        unsafe {
            self.webview
                .cast::<ICoreWebView2_13>()
                .map_err(Error::io)?
                .Profile()
                .map_err(Error::io)?
                .SetPreferredColorScheme(scheme)
                .map_err(Error::io)
        }
    }

    pub(super) fn set_zoom(&self, zoom: f64) -> Result<(), Error> {
        // SAFETY: the controller is live on this UI thread.
        unsafe { self.controller.SetZoomFactor(zoom) }.map_err(Error::io)
    }

    pub(super) fn set_background_color(&self, color: [u8; 4]) -> Result<(), Error> {
        apply_controller_background(
            &self.controller,
            crate::painted_background(self.transparent, Some(color)),
        )
    }

    pub(super) fn set_visible(&self, visible: bool) -> Result<(), Error> {
        // SAFETY: the controller is live on this UI thread.
        unsafe { self.controller.SetIsVisible(visible) }.map_err(Error::io)
    }

    pub(super) fn focus(&self) -> Result<(), Error> {
        // SAFETY: the controller is live on this UI thread.
        unsafe {
            self.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        }
        .map_err(Error::io)
    }

    pub(super) fn release_keyboard(&self) -> Result<(), Error> {
        // SAFETY: the parent window belongs to the UI thread.
        unsafe { SetFocus(Some(self.hwnd)) }
            .map(|_| ())
            .map_err(Error::io)
    }

    pub(super) fn set_bounds(&self, bounds: Bounds<Pixels>) -> Result<(), Error> {
        // SAFETY: the parent window is live on this UI thread.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let scale = f64::from(dpi) / 96.0;
        let scale_factor = f32::from(u16::try_from(dpi).unwrap_or(96)) / 96.0;
        let size = bounds.size.to_device_pixels(scale_factor);
        // SAFETY: the controller is live on this UI thread.
        unsafe {
            if let Ok(controller3) = self.controller.cast::<ICoreWebView2Controller3>() {
                controller3
                    .SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)
                    .map_err(Error::io)?;
                controller3
                    .SetRasterizationScale(scale)
                    .map_err(Error::io)?;
            }
            self.controller
                .SetBounds(RECT {
                    top: 0,
                    left: 0,
                    right: size.width.0,
                    bottom: size.height.0,
                })
                .map_err(Error::io)
        }
    }

    pub(super) fn set_root_visual(&self, visual: &IUnknown) -> Result<(), Error> {
        // SAFETY: the composition controller and visual are live on this UI thread.
        unsafe {
            self.controller
                .cast::<ICoreWebView2CompositionController>()
                .map_err(Error::io)?
                .SetRootVisualTarget(visual)
                .map_err(Error::io)
        }
    }

    pub(super) fn on_cursor_changed(
        &self,
        handler: Box<dyn Fn(Option<*mut std::ffi::c_void>) + 'static>,
    ) -> Result<(), Error> {
        let composition = self
            .controller
            .cast::<ICoreWebView2CompositionController>()
            .map_err(Error::io)?;
        let mut token = 0i64;
        // SAFETY: the composition controller is live and AddRefs the event handler.
        unsafe {
            composition
                .add_CursorChanged(
                    &CursorChangedEventHandler::create(Box::new(move |sender, _| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let mut cursor = HCURSOR::default();
                        sender.Cursor(&raw mut cursor)?;
                        handler(if cursor.is_invalid() {
                            None
                        } else {
                            Some(cursor.0)
                        });
                        Ok(())
                    })),
                    &raw mut token,
                )
                .map_err(Error::io)
        }
    }

    pub(super) fn send_pointer(&self, event: PagePointer) -> Result<(), Error> {
        pointer::send_pointer(&self.controller, event)
    }

    pub(super) fn browser_process_exited(
        &self,
    ) -> Result<(mpsc::Receiver<()>, ICoreWebView2Environment), Error> {
        let (tx, rx) = mpsc::channel();
        let env = self.env.clone();
        let env5 = env.cast::<ICoreWebView2Environment5>().map_err(Error::io)?;
        let mut token = 0i64;
        // SAFETY: env is this page's environment and the handler sends once on exit.
        unsafe {
            env5.add_BrowserProcessExited(
                &BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(());
                    Ok(())
                })),
                &raw mut token,
            )
            .map_err(Error::io)?;
        }
        Ok((rx, env))
    }

    pub(super) fn quiet_dialogs(&self) -> Result<(), Error> {
        // SAFETY: the webview and its settings are live on this UI thread.
        unsafe {
            self.webview
                .Settings()
                .map_err(Error::io)?
                .SetAreDefaultScriptDialogsEnabled(false)
                .map_err(Error::io)
        }
    }
}

impl Drop for RawWebView {
    fn drop(&mut self) {
        // SAFETY: the controller belongs to this page and closes on the UI thread.
        let _ = unsafe { self.controller.Close() };
    }
}

struct Wire {
    navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
    new_window_handler: Option<Box<dyn Fn(String) -> crate::NewWindowResponse>>,
    page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    ipc_handler: Option<Box<dyn Fn(IpcRequest)>>,
    custom_protocol: Option<crate::CustomProtocol>,
    initialization_scripts: Vec<String>,
}

fn wire(webview: &ICoreWebView2, env: &ICoreWebView2Environment, wire: Wire) -> Result<(), Error> {
    let Wire {
        navigation_handler,
        new_window_handler,
        page_load_handler,
        ipc_handler,
        custom_protocol,
        initialization_scripts,
    } = wire;
    if let Some(handler) = navigation_handler {
        add_navigation_handler(webview, handler)?;
    }
    if let Some(handler) = new_window_handler {
        add_new_window_handler(webview, handler)?;
    }
    if let Some(handler) = page_load_handler {
        add_page_load_handlers(webview, handler)?;
    }
    if let Some(handler) = ipc_handler {
        add_ipc(webview, handler)?;
    }
    if let Some((name, handler)) = custom_protocol {
        add_protocol(webview, env, &name, handler)?;
    }
    for script in initialization_scripts {
        add_script(webview, script)?;
    }
    add_permission_and_download_handlers(webview)?;
    Ok(())
}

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
        let uri = unsafe {
            let mut uri = PWSTR::null();
            args.Uri(&raw mut uri)?;
            take_pwstr(uri)
        };
        let _ = handler(uri);
        // SAFETY: the event args are live on this UI thread.
        unsafe { args.SetHandled(true)? };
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
    handler: Box<dyn Fn(PageLoadEvent, String)>,
) -> Result<(), Error> {
    let handler = Rc::<dyn Fn(PageLoadEvent, String)>::from(handler);
    let started = Rc::clone(&handler);
    let loading = ContentLoadingEventHandler::create(Box::new(move |webview, _| {
        let Some(webview) = webview else {
            return Ok(());
        };
        let url = url_from_webview(&webview)?;
        started(PageLoadEvent::Started, url);
        Ok(())
    }));
    let completed = NavigationCompletedEventHandler::create(Box::new(move |webview, args| {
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
            if crate::windows_failure(success, status, error) {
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
            .add_ContentLoading(&loading, &raw mut token)
            .map_err(Error::io)?;
        webview
            .add_NavigationCompleted(&completed, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn configure_settings(webview: &ICoreWebView2) -> Result<(), Error> {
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

fn add_permission_and_download_handlers(webview: &ICoreWebView2) -> Result<(), Error> {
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

fn add_protocol(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    name: &str,
    handler: crate::ProtocolHandler,
) -> Result<(), Error> {
    let filter = HSTRING::from(format!("http://{name}.*"));
    // SAFETY: the webview is live on this UI thread.
    unsafe {
        match webview.cast::<ICoreWebView2_22>() {
            Ok(webview22) => webview22
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
                .map_err(Error::io)?,
            Err(_) => webview
                .AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                .map_err(Error::io)?,
        }
    }
    let handler = Rc::<dyn Fn(Request) -> Response + Send + Sync>::from(handler);
    let scheme = name.to_owned();
    let env = env.clone();
    let mut token = 0i64;
    let requested = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        respond_protocol(&args, &env, &scheme, &*handler)
    }));
    // SAFETY: the webview is live and AddRefs this handler for its lifetime.
    unsafe {
        webview
            .add_WebResourceRequested(&requested, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn respond_protocol(
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    env: &ICoreWebView2Environment,
    scheme: &str,
    handler: &(dyn Fn(Request) -> Response + Send + Sync),
) -> windows::core::Result<()> {
    // SAFETY: the resource event args and request are live on this UI thread.
    let (_webview_request, uri, method) = unsafe {
        let webview_request = args.Request()?;
        let mut uri = PWSTR::null();
        webview_request.Uri(&raw mut uri)?;
        let mut method = PWSTR::null();
        webview_request.Method(&raw mut method)?;
        (webview_request, take_pwstr(uri), take_pwstr(method))
    };
    if !is_workaround_uri(&uri, scheme) {
        return Ok(());
    }
    let request = Request::new(method, revert_uri(&uri, scheme));
    let response = handler(request);
    let mut headers = String::new();
    for (key, value) in &response.headers {
        let _ = std::fmt::Write::write_fmt(&mut headers, format_args!("{key}: {value}\r\n"));
    }
    let stream: Option<IStream> = if response.body.is_empty() {
        None
    } else {
        // SAFETY: the byte slice lives until CreateWebResourceResponse copies it into the stream.
        unsafe { SHCreateMemStream(Some(response.body.as_slice())) }
    };
    // SAFETY: the environment is live on this UI thread.
    let web_response = unsafe {
        env.CreateWebResourceResponse(
            stream.as_ref(),
            i32::from(response.status),
            &HSTRING::from(reason(response.status)),
            &HSTRING::from(headers),
        )
    }?;
    // SAFETY: the event args are live on this UI thread.
    unsafe { args.SetResponse(&web_response)? };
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

fn execute_script(
    webview: &ICoreWebView2,
    js: &str,
    callback: Box<dyn FnOnce(String) + Send>,
) -> windows::core::Result<()> {
    let js = HSTRING::from(js);
    // SAFETY: the webview is live on this UI thread.
    unsafe {
        if let Ok(webview21) = webview.cast::<ICoreWebView2_21>() {
            webview21.ExecuteScriptWithResult(
                &js,
                &ExecuteScriptWithResultCompletedHandler::create(Box::new(move |error, result| {
                    let Some(result) = result else {
                        return error;
                    };
                    let mut succeeded = FALSE;
                    if result.Succeeded(&raw mut succeeded).is_ok() && succeeded.as_bool() {
                        let mut json = PWSTR::null();
                        let _ = result.ResultAsJson(&raw mut json);
                        callback(take_pwstr(json));
                    } else {
                        callback(String::new());
                    }
                    Ok(())
                })),
            )
        } else {
            webview.ExecuteScript(
                &js,
                &ExecuteScriptCompletedHandler::create(Box::new(move |_, result| {
                    callback(result);
                    Ok(())
                })),
            )
        }
    }
}

fn url_from_webview(webview: &ICoreWebView2) -> windows::core::Result<String> {
    let mut source = PWSTR::null();
    // SAFETY: the webview is live on this UI thread.
    unsafe { webview.Source(&raw mut source)? };
    Ok(take_pwstr(source))
}

fn create_environment(data_directory: Option<&Path>) -> Result<ICoreWebView2Environment, Error> {
    let (tx, rx) = mpsc::channel();
    let data_directory = match data_directory {
        Some(path) => HSTRING::from(path),
        None => HSTRING::default(),
    };
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the options object is used only on this UI thread.
    unsafe {
        options.set_additional_browser_arguments(BROWSER_ARGS.to_owned());
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &data_directory,
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |error_code, environment| {
                    let result = (|| {
                        error_code?;
                        environment.ok_or_else(|| windows::core::Error::from(E_UNEXPECTED))
                    })()
                    .map_err(Error::io);
                    let _ = tx.send(result);
                    Ok(())
                },
            )),
        )
        .map_err(Error::io)?;
    }
    webview2_com::wait_with_pump(rx).map_err(Error::io)?
}

fn background_rgba([red, green, blue, alpha]: [u8; 4]) -> COREWEBVIEW2_COLOR {
    COREWEBVIEW2_COLOR {
        R: red,
        G: green,
        B: blue,
        A: if alpha == 0 { 0 } else { 255 },
    }
}

fn apply_controller_background(
    controller: &ICoreWebView2Controller,
    background: Option<[u8; 4]>,
) -> Result<(), Error> {
    let Some(color) = background else {
        return Ok(());
    };
    // SAFETY: the controller is live and background color is a controller property.
    unsafe {
        if let Ok(controller2) = controller.cast::<ICoreWebView2Controller2>() {
            controller2
                .SetDefaultBackgroundColor(background_rgba(color))
                .map_err(Error::io)?;
        }
    }
    Ok(())
}

fn create_composition_controller(
    parent: HWND,
    env: &ICoreWebView2Environment,
    incognito: bool,
    background: Option<[u8; 4]>,
    root_visual: &IUnknown,
) -> Result<ICoreWebView2Controller, Error> {
    let (tx, rx) = mpsc::channel();
    let env10 = env
        .cast::<ICoreWebView2Environment10>()
        .map_err(Error::io)?;
    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let result = (|| {
                error_code?;
                controller.ok_or_else(|| windows::core::Error::from(E_UNEXPECTED))
            })()
            .map_err(Error::io);
            let _ = tx.send(result);
            Ok(())
        },
    ));
    // SAFETY: the environment and options are live on this UI thread.
    unsafe {
        let options = env10
            .CreateCoreWebView2ControllerOptions()
            .map_err(Error::io)?;
        if let Some(color) = background
            && let Ok(options3) = options.cast::<ICoreWebView2ControllerOptions3>()
        {
            options3
                .SetDefaultBackgroundColor(background_rgba(color))
                .map_err(Error::io)?;
        }
        options
            .SetIsInPrivateModeEnabled(incognito)
            .map_err(Error::io)?;
        env10
            .CreateCoreWebView2CompositionControllerWithOptions(parent, &options, &handler)
            .map_err(Error::io)?;
    }
    let composition = webview2_com::wait_with_pump(rx).map_err(Error::io)??;
    // SAFETY: the root visual is the caller's live composition visual.
    unsafe { composition.SetRootVisualTarget(root_visual) }.map_err(Error::io)?;
    let controller = composition
        .cast::<ICoreWebView2Controller>()
        .map_err(Error::io)?;
    apply_controller_background(&controller, background)?;
    Ok(controller)
}

pub(crate) fn workaround_for_protocol(url: &str, protocol: Option<&str>) -> String {
    let Some(protocol) = protocol else {
        return url.to_owned();
    };
    if url.starts_with(&format!("{protocol}://")) {
        workaround_uri(url, protocol)
    } else {
        url.to_owned()
    }
}

fn workaround_uri(uri: &str, scheme: &str) -> String {
    uri.replacen(&format!("{scheme}://"), &format!("http://{scheme}."), 1)
}

pub(crate) fn is_workaround_uri(uri: &str, scheme: &str) -> bool {
    uri.starts_with(&format!("http://{scheme}."))
}

pub(crate) fn revert_uri(uri: &str, scheme: &str) -> String {
    uri.replacen(&format!("http://{scheme}."), &format!("{scheme}://"), 1)
}

pub(crate) fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        201 => "Created",
        202 => "Accepted",
        203 => "Non Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => "OK",
    }
}
