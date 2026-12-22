use std::cell::RefCell;

use block2::RcBlock;
use objc2::{AllocAnyThread as _, runtime::AnyObject};
use objc2_foundation::{
    NSError, NSJSONSerialization, NSJSONWritingOptions, NSString, NSUTF8StringEncoding,
};
use objc2_web_kit::WKWebView;

use crate::pending::{Eval, Pending};

pub(super) fn run_eval(webview: &WKWebView, eval: Eval) {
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
