use std::{cell::Cell, path::Path, rc::Rc, sync::mpsc};

use gpui::{Bounds, Pixels};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS, COREWEBVIEW2_COLOR,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT, CreateCoreWebView2EnvironmentWithOptions,
    ICoreWebView2, ICoreWebView2_13, ICoreWebView2_21, ICoreWebView2CompositionController,
    ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Controller3,
    ICoreWebView2Controller4, ICoreWebView2ControllerOptions3, ICoreWebView2Environment,
    ICoreWebView2Environment5, ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions,
    ICoreWebView2Profile2,
};
use webview2_com::{
    BrowserProcessExitedEventHandler, ClearBrowsingDataCompletedHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, CursorChangedEventHandler,
    ExecuteScriptCompletedHandler, ExecuteScriptWithResultCompletedHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_UNEXPECTED, FALSE, HWND, RECT},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::HCURSOR,
        },
    },
    core::{HSTRING, IUnknown, Interface, PCWSTR, PWSTR},
};

use crate::{Allowed, Error, Theme, WebViewBuilder};

use super::handlers::{Wire, configure_settings, wire};
use super::pointer::{self, PagePointer};
use super::protocol::workaround_for_protocol;

const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

pub(super) struct RawWebView {
    hwnd: HWND,
    controller: ICoreWebView2Controller,
    pub(super) webview: ICoreWebView2,
    pub(super) env: ICoreWebView2Environment,
    protocol: Option<String>,
    transparent: bool,
    loading: Rc<Cell<bool>>,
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
            drag_drop,
            incognito,
            data_directory,
            navigation_handler,
            file_dialog,
            initialization_scripts,
            ipc_handler,
            custom_protocol,
            new_window_handler,
            page_load_handler,
            termination_handler,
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
            // SAFETY: the controller is live on this UI thread.
            let _ = unsafe { controller4.SetAllowExternalDrop(matches!(drag_drop, Allowed::Yes)) };
        }
        let loading = Rc::new(Cell::new(false));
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
                file_dialog,
                termination_handler,
                loading: Rc::clone(&loading),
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
            loading,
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

    pub(super) fn is_loading(&self) -> bool {
        self.loading.get()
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

pub(super) fn url_from_webview(webview: &ICoreWebView2) -> windows::core::Result<String> {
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
