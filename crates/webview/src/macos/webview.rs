use std::cell::RefCell;

use block2::RcBlock;
use objc2::{
    AllocAnyThread, MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSColor, NSTitlebarSeparatorStyle, NSView,
};
use objc2_foundation::{
    NSDate, NSError, NSJSONSerialization, NSJSONWritingOptions, NSNumber,
    NSObjectNSKeyValueCoding as _, NSProcessInfo, NSString, NSURL, NSURLRequest,
    NSUTF8StringEncoding, NSUUID, ns_string,
};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKUserContentController, WKUserScript, WKUserScriptInjectionTime,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::pending::{Eval, Pending};
use crate::{Error, Theme, WebViewBuilder};

use super::delegates::{
    KaganNavigationDelegate, KaganScriptMessageHandler, KaganUIDelegate, KaganWebView,
    make_scheme_handler,
};

pub(super) struct RawWebView {
    pub(super) webview: Retained<KaganWebView>,
    manager: Retained<WKUserContentController>,
    window_view: *mut NSView,
    transparent: bool,
    pending_scripts: Pending,
    ipc_delegate: Option<Retained<KaganScriptMessageHandler>>,
    _navigation_delegate: Retained<KaganNavigationDelegate>,
    _ui_delegate: Retained<KaganUIDelegate>,
    _scheme_handler: Option<Retained<super::delegates::KaganSchemeHandler>>,
}

impl RawWebView {
    pub(super) fn build(
        builder: WebViewBuilder,
        window: &impl HasWindowHandle,
    ) -> Result<Self, Error> {
        let ns_view = match window.window_handle().map_err(Error::io)?.as_raw() {
            RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr().cast::<NSView>(),
            _ => return Err(Error::UnsupportedWindowHandle),
        };
        let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
        let builder = builder;
        let WebViewBuilder {
            url,
            html,
            transparent,
            background_color,
            drag_drop,
            incognito,
            data_directory: _,
            data_store_identifier,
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

        let version = NSProcessInfo::processInfo().operatingSystemVersion();
        let background = crate::painted_background(transparent, background_color);
        let config = create_configuration(
            mtm,
            version,
            &ConfigOptions {
                background,
                incognito,
                data_store_identifier,
            },
        );
        let scheme_handler = custom_protocol
            .map(|(name, handler)| make_scheme_handler(&name, handler, &config, mtm));
        // SAFETY: the configuration is live on the main thread.
        let manager = unsafe { config.userContentController() };
        let ipc_delegate = ipc_handler.map(|ipc_handler| {
            let delegate = KaganScriptMessageHandler::new(mtm, ipc_handler);
            // SAFETY: the manager and delegate are live main-thread objects.
            unsafe {
                manager.addScriptMessageHandler_name(
                    ProtocolObject::from_ref(&*delegate),
                    ns_string!("ipc"),
                );
            }
            delegate
        });
        add_initialization_scripts(
            mtm,
            &manager,
            &initialization_scripts,
            ipc_delegate.is_some(),
        );

        let webview = KaganWebView::new(mtm, &config, drag_drop, host_key_handler);
        paint_background(&webview, version, background);
        let pending_scripts = Pending::new();
        let navigation_delegate = KaganNavigationDelegate::new(
            mtm,
            navigation_handler,
            page_load_handler,
            termination_handler,
            pending_scripts.clone(),
        );
        let ui_delegate = KaganUIDelegate::new(mtm, file_dialog, new_window_handler);
        // SAFETY: the webview and delegates are live main-thread objects.
        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*navigation_delegate)));
            webview.setUIDelegate(Some(ProtocolObject::from_ref(&*ui_delegate)));
            webview.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
            webview.setAllowsBackForwardNavigationGestures(false);
            webview.setAllowsLinkPreview(true);
        }

        let raw = Self {
            webview,
            manager,
            window_view: ns_view,
            transparent,
            pending_scripts,
            ipc_delegate,
            _navigation_delegate: navigation_delegate,
            _ui_delegate: ui_delegate,
            _scheme_handler: scheme_handler,
        };

        // SAFETY: the AppKit view belongs to the GPUI window on the main thread.
        unsafe {
            let parent = &*ns_view;
            parent.addSubview(&raw.webview);
            if let Some(ns_window) = parent.window() {
                ns_window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
            }
        }
        if let Some(url) = url {
            raw.load_url(&url);
        } else if let Some(html) = html {
            raw.load_html(&html);
        }
        Ok(raw)
    }

    pub(super) fn load_url(&self, url: &str) {
        let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return;
        };
        let request = NSURLRequest::requestWithURL(&ns_url);
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.loadRequest(&request) };
    }

    pub(super) fn load_html(&self, html: &str) {
        // SAFETY: the webview is live on the main thread.
        unsafe {
            self.webview
                .loadHTMLString_baseURL(&NSString::from_str(html), None);
        }
    }

    fn require_window(&self) -> Result<(), Error> {
        if self.webview.window().is_some() {
            Ok(())
        } else {
            Err(crate::not_attached())
        }
    }

    raw_eval_method!();

    pub(super) fn url(&self) -> String {
        url_from_webview(&self.webview).unwrap_or_default()
    }

    pub(super) fn zoom(&self, zoom: f64) -> Result<(), Error> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(Error::io("the page zoom must be positive"));
        }
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.setPageZoom(zoom) };
        Ok(())
    }

    pub(super) fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        // SAFETY: the appearance names are static main-thread strings.
        let name = unsafe {
            match theme {
                Theme::Dark => NSAppearanceNameDarkAqua,
                Theme::Light => NSAppearanceNameAqua,
            }
        };
        let appearance = NSAppearance::appearanceNamed(name)
            .ok_or_else(|| Error::io("the appearance is unavailable"))?;
        self.webview.setAppearance(Some(&appearance));
        Ok(())
    }

    pub(super) fn set_background_color(&self, color: [u8; 4]) -> Result<(), Error> {
        self.require_window()?;
        paint_background(
            &self.webview,
            NSProcessInfo::processInfo().operatingSystemVersion(),
            crate::painted_background(self.transparent, Some(color)),
        );
        Ok(())
    }

    pub(super) fn reload(&self) -> Result<(), Error> {
        self.require_window()?;
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.reload() };
        Ok(())
    }

    pub(super) fn go_back(&self) -> Result<(), Error> {
        self.require_window()?;
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.goBack() };
        Ok(())
    }

    pub(super) fn go_forward(&self) -> Result<(), Error> {
        self.require_window()?;
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.goForward() };
        Ok(())
    }

    pub(super) fn clear_all_browsing_data(&self) -> Result<(), Error> {
        let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
        // SAFETY: the data store, configuration and date are live main-thread objects.
        unsafe {
            let data_store = self.webview.configuration().websiteDataStore();
            let types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
            let date = NSDate::dateWithTimeIntervalSince1970(0.0);
            let handler = RcBlock::new(|| {});
            data_store.removeDataOfTypes_modifiedSince_completionHandler(&types, &date, &handler);
        }
        Ok(())
    }

    pub(super) fn set_visible(&self, visible: bool) {
        self.webview.setHidden(!visible);
    }

    pub(super) fn focus(&self) -> Result<(), Error> {
        self.require_window()?;
        if let Some(window) = self.webview.window() {
            let _ = window.makeFirstResponder(Some(&self.webview));
        }
        Ok(())
    }

    pub(super) fn is_loading(&self) -> bool {
        // SAFETY: the webview is live on the main thread.
        unsafe { self.webview.isLoading() }
    }

    pub(super) fn window_view(&self) -> &NSView {
        // SAFETY: the GPUI window view outlives its webviews.
        unsafe { &*self.window_view }
    }

    pub(super) fn parent_view(&self) -> Option<Retained<NSView>> {
        // SAFETY: called on the main thread while the webview may be attached.
        unsafe { self.webview.superview() }
    }

    pub(super) fn set_frame(&self, frame: objc2_foundation::NSRect) {
        self.webview.setFrame(frame);
    }

    pub(super) fn set_document_bounds(&self, bounds: gpui::Bounds<gpui::Pixels>, _scale: f32) {
        let x = f64::from(bounds.origin.x);
        let y = f64::from(bounds.origin.y);
        let width = f64::from(bounds.size.width);
        let height = f64::from(bounds.size.height);
        // SAFETY: the webview and its parent view are live main-thread objects.
        unsafe {
            let Some(parent) = self.webview.superview() else {
                return;
            };
            let frame = parent.frame();
            let y = if parent.isFlipped() {
                y
            } else {
                frame.size.height - y - height
            };
            self.webview.setFrame(objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(x, y),
                objc2_foundation::NSSize::new(width, height),
            ));
        }
    }

    pub(super) fn release_keyboard(&self) -> Result<(), Error> {
        self.require_window()?;
        super::delegates::release_keyboard(&self.webview, self.window_view());
        Ok(())
    }

    pub(super) fn set_window_attached(&self, parent: &NSView) {
        parent.addSubview(&self.webview);
    }

    pub(super) fn page_for_clicks(&self) -> Retained<WKWebView> {
        self.webview.clone().into_super()
    }
}

fn paint_background(
    webview: &KaganWebView,
    version: objc2_foundation::NSOperatingSystemVersion,
    background: Option<[u8; 4]>,
) {
    let Some([red, green, blue, alpha]) = background.filter(|_| version.majorVersion >= 12) else {
        return;
    };
    // SAFETY: the webview is live on the main thread; underPageBackgroundColor is macOS 12+.
    unsafe {
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(red) / 255.0,
            f64::from(green) / 255.0,
            f64::from(blue) / 255.0,
            f64::from(alpha) / 255.0,
        );
        webview.setUnderPageBackgroundColor(Some(&color));
    }
}

pub(crate) fn disables_draws_background(background: Option<[u8; 4]>) -> bool {
    background.is_some()
}

struct ConfigOptions {
    background: Option<[u8; 4]>,
    incognito: bool,
    data_store_identifier: Option<[u8; 16]>,
}

fn create_configuration(
    mtm: MainThreadMarker,
    version: objc2_foundation::NSOperatingSystemVersion,
    options: &ConfigOptions,
) -> Retained<WKWebViewConfiguration> {
    // SAFETY: the configuration is created on the main thread.
    let config = unsafe { WKWebViewConfiguration::new(mtm) };
    // SAFETY: the data-store constructors are main-thread APIs.
    let data_store = unsafe {
        if options.incognito {
            WKWebsiteDataStore::nonPersistentDataStore(mtm)
        } else if version.majorVersion >= 14 {
            if let Some(identifier) = options.data_store_identifier {
                WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), mtm)
            } else {
                WKWebsiteDataStore::defaultDataStore(mtm)
            }
        } else {
            WKWebsiteDataStore::defaultDataStore(mtm)
        }
    };
    // SAFETY: the configuration is live on the main thread.
    unsafe {
        config.setWebsiteDataStore(&data_store);
        let preferences = config.preferences();
        let yes = NSNumber::numberWithBool(true);
        preferences.setValue_forKey(
            Some(&yes),
            ns_string!("allowsPictureInPictureMediaPlayback"),
        );
        preferences.setValue_forKey(Some(&yes), ns_string!("tabFocusesLinks"));
        if disables_draws_background(options.background) {
            let no = NSNumber::numberWithBool(false);
            config.setValue_forKey(Some(&no), ns_string!("drawsBackground"));
        }
        if version.majorVersion > 12 || (version.majorVersion == 12 && version.minorVersion >= 3) {
            preferences.setElementFullscreenEnabled(true);
        }
        config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::None);
    }
    config
}

fn add_initialization_scripts(
    mtm: MainThreadMarker,
    manager: &WKUserContentController,
    scripts: &[String],
    ipc: bool,
) {
    if ipc {
        add_script(
            mtm,
            manager,
            "Object.defineProperty(window, 'ipc', { value: Object.freeze({ postMessage: function(s) { window.webkit.messageHandlers.ipc.postMessage(s) } }) });",
        );
    }
    for script in scripts {
        add_script(mtm, manager, script);
    }
}

fn add_script(mtm: MainThreadMarker, manager: &WKUserContentController, script: &str) {
    // SAFETY: the script is created on the main thread.
    let script = unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            WKUserScript::alloc(mtm),
            &NSString::from_str(script),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
        )
    };
    // SAFETY: the manager and script are live main-thread objects.
    unsafe { manager.addUserScript(&script) };
}

fn run_eval(webview: &WKWebView, eval: Eval) {
    let Eval { script, callback } = eval;
    let script = NSString::from_str(&script);
    match callback {
        Some(callback) => {
            let callback = RefCell::new(Some(callback));
            let handler = RcBlock::new(move |value: *mut AnyObject, _error: *mut NSError| {
                let mut result = String::new();
                if !value.is_null() {
                    // SAFETY: WebKit passes a live object pointer to the completion handler.
                    let object = unsafe { &*value };
                    // SAFETY: the object may be any JSON value and the call runs on the main thread.
                    let data = unsafe {
                        NSJSONSerialization::dataWithJSONObject_options_error(
                            object,
                            NSJSONWritingOptions::FragmentsAllowed,
                        )
                    }
                    .ok();
                    if let Some(data) = data {
                        let string = NSString::initWithData_encoding(
                            NSString::alloc(),
                            &data,
                            NSUTF8StringEncoding,
                        );
                        if let Some(string) = string {
                            result = string.to_string();
                        }
                    }
                }
                if let Some(callback) = callback.borrow_mut().take() {
                    callback(result);
                }
            });
            // SAFETY: the webview is live on the main thread; the block stays alive for the call.
            unsafe {
                webview.evaluateJavaScript_completionHandler(&script, Some(&handler));
            }
        }
        None => {
            // SAFETY: the webview is live on the main thread.
            unsafe {
                webview.evaluateJavaScript_completionHandler(&script, None);
            }
        }
    }
}

pub(super) fn eval_pending_scripts(webview: &WKWebView, pending_scripts: &Pending) {
    let scripts = pending_scripts.take();
    if let Some(scripts) = scripts {
        for eval in scripts {
            run_eval(webview, eval);
        }
    }
}

pub(super) fn url_from_webview(webview: &WKWebView) -> Option<String> {
    // SAFETY: the webview is queried on the main thread.
    let url = unsafe { webview.URL() }?;
    url.absoluteString().map(|url| url.to_string())
}

impl Drop for RawWebView {
    fn drop(&mut self) {
        // SAFETY: the manager and webview are live main-thread objects during drop.
        unsafe {
            if self.ipc_delegate.is_some() {
                self.manager
                    .removeScriptMessageHandlerForName(ns_string!("ipc"));
            }
            self.webview.removeFromSuperview();
        }
    }
}

pub(crate) fn remove_data_store(
    identifier: &[u8; 16],
    done: impl FnOnce(Result<(), Error>) + Send + 'static,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        done(Err(Error::NotMainThread));
        return;
    };
    let identifier = NSUUID::from_bytes(*identifier);
    let callback = RefCell::new(Some(done));
    let block = RcBlock::new(move |error: *mut NSError| {
        let result = if error.is_null() {
            Ok(())
        } else {
            Err(Error::DataStoreInUse)
        };
        if let Some(callback) = callback.borrow_mut().take() {
            callback(result);
        }
    });
    // SAFETY: the identifier and block are live main-thread objects.
    unsafe {
        WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
            &identifier,
            &block,
            mtm,
        );
    }
}
