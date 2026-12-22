use std::rc::Rc;

use gtk::{gio::Cancellable, glib, prelude::*};
use javascriptcore::ValueExt as _;
use webkit2gtk::{
    FileChooserRequestExt as _, LoadEvent, NavigationPolicyDecisionExt as _,
    PermissionRequestExt as _, PolicyDecisionExt as _, PolicyDecisionType,
    ResponsePolicyDecisionExt, ScriptDialogType, SettingsExt as _, URIRequestExt as _,
    URIResponseExt as _, UserContentInjectedFrames, UserContentManager, UserContentManagerExt as _,
    UserScript, UserScriptInjectionTime, WebView, WebViewExt as _,
};

use crate::PageLoadEvent;
use crate::builder::{Allowed, PageHandlers};
use crate::pending::{Eval, Pending};

pub(super) fn configure_settings(webview: &WebView) {
    if let Some(settings) = webkit2gtk::WebViewExt::settings(webview) {
        settings.set_enable_webgl(true);
        settings.set_enable_webaudio(true);
        settings.set_enable_page_cache(true);
        settings.set_allow_modal_dialogs(false);
        settings.set_enable_media_stream(false);
        settings.set_enable_webrtc(false);
        settings.set_javascript_can_open_windows_automatically(false);
        #[cfg(debug_assertions)]
        settings.set_enable_developer_extras(true);
    }
}

pub(super) fn wire(
    webview: &WebView,
    manager: &UserContentManager,
    handlers: PageHandlers,
    initialization_scripts: &[String],
    pending_scripts: Pending,
) {
    let PageHandlers {
        navigation,
        new_window,
        file_dialog,
        page_load,
        termination,
    } = handlers;
    let page_load = page_load.map(Rc::<dyn Fn(PageLoadEvent, String)>::from);
    connect_loads(webview, page_load, pending_scripts);
    if let Some(handler) = navigation {
        webview.connect_decide_policy(move |_view, decision, decision_type| {
            if decision_type != PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(policy) = decision.dynamic_cast_ref::<webkit2gtk::NavigationPolicyDecision>()
            else {
                return false;
            };
            let Some(uri) = navigation_uri(policy) else {
                return false;
            };
            if handler(uri) {
                policy.use_();
            } else {
                policy.ignore();
            }
            true
        });
    }
    if let Some(handler) = termination {
        webview.connect_web_process_terminated(move |_, _| handler());
    }
    if let Some(handler) = new_window {
        webview.connect_create(move |_view, action| {
            let url = action
                .request()
                .and_then(|request| request.uri())
                .map_or_default(|uri| uri.to_string());
            let _ = handler(url);
            None
        });
    }
    webview.connect_permission_request(|_view, request| {
        request.deny();
        true
    });
    webview.connect_script_dialog(|_view, dialog| {
        match dialog.dialog_type() {
            ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => {
                dialog.confirm_set_confirmed(false);
            }
            ScriptDialogType::Prompt => dialog.prompt_set_text(""),
            _ => {}
        }
        true
    });
    webview.connect_run_file_chooser(move |_view, request| {
        if file_dialog == Allowed::No {
            request.cancel();
            true
        } else {
            false
        }
    });
    for script in initialization_scripts {
        add_script(manager, script);
    }
}

fn navigation_uri(policy: &webkit2gtk::NavigationPolicyDecision) -> Option<String> {
    let action = policy.navigation_action()?;
    let request = action.request()?;
    request.uri().map(|uri| uri.to_string())
}

fn connect_loads(
    webview: &WebView,
    page_load_handler: Option<Rc<dyn Fn(PageLoadEvent, String)>>,
    pending_scripts: Pending,
) {
    let changed = page_load_handler.clone();
    webview.connect_load_changed(move |webview, event| {
        let url = webview.uri().map_or_default(|uri| uri.to_string());
        match event {
            LoadEvent::Committed => {
                if let Some(handler) = &changed {
                    handler(PageLoadEvent::Started, url);
                }
                if let Some(scripts) = pending_scripts.take() {
                    for eval in scripts {
                        run_eval(webview, eval);
                    }
                }
            }
            LoadEvent::Finished => {
                if let Some(handler) = &changed {
                    handler(PageLoadEvent::Finished, url);
                }
            }
            _ => {}
        }
    });
    let Some(handler) = page_load_handler else {
        return;
    };
    let failed = handler.clone();
    webview.connect_load_failed(move |_webview, _event, uri, error| {
        if error_is_cancelled(error) {
            return false;
        }
        failed(PageLoadEvent::Failed, uri.to_owned());
        false
    });
    webview.connect_decide_policy(move |_view, decision, decision_type| {
        if decision_type != PolicyDecisionType::Response {
            return false;
        }
        let Some(policy) = decision.dynamic_cast_ref::<webkit2gtk::ResponsePolicyDecision>() else {
            return false;
        };
        let Some(response) = policy.response() else {
            return false;
        };
        let status = u16::try_from(response.status_code()).unwrap_or(0);
        if crate::load::failed_response(status) {
            handler(
                PageLoadEvent::Failed,
                response.uri().map_or_default(|uri| uri.to_string()),
            );
        }
        false
    });
}

pub(super) fn run_eval(webview: &WebView, eval: Eval) {
    let Eval { script, callback } = eval;
    match callback {
        Some(callback) => {
            webview.run_javascript(&script, None::<&Cancellable>, move |result| {
                let value = result
                    .ok()
                    .and_then(|result| result.js_value())
                    .and_then(|value| value.to_json(0))
                    .map_or_default(|value| value.to_string());
                callback(value);
            });
        }
        None => {
            webview.run_javascript(&script, None::<&Cancellable>, |_| {});
        }
    }
}

fn error_is_cancelled(error: &glib::Error) -> bool {
    use glib::error::ErrorDomain as _;
    let code = if let Some(kind) = error.kind::<webkit2gtk::NetworkError>() {
        kind.code()
    } else if let Some(kind) = error.kind::<webkit2gtk::PolicyError>() {
        kind.code()
    } else {
        0
    };
    crate::load::linux_error_is_cancelled(error.domain().as_str().as_str(), code)
}

pub(super) fn add_script(manager: &UserContentManager, script: &str) {
    let script = UserScript::new(
        script,
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    );
    manager.add_script(&script);
}

pub(super) fn connect_drag_block(webview: &WebView) {
    webview.connect_drag_data_received(|_, _, _, _, _, _, _| {});
    webview.connect_drag_motion(|_, _, _, _, _| true);
    webview.connect_drag_drop(|_, _, _, _, _| true);
}
