use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_21};
use webview2_com::{
    ExecuteScriptCompletedHandler, ExecuteScriptWithResultCompletedHandler, take_pwstr,
};
use windows::Win32::Foundation::FALSE;
use windows::core::{HSTRING, Interface, PWSTR};

pub(super) fn execute_script(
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
