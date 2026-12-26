use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    ICoreWebView2, ICoreWebView2_22, ICoreWebView2Environment,
    ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{WebResourceRequestedEventHandler, take_pwstr};
use windows::{
    Win32::{System::Com::IStream, UI::Shell::SHCreateMemStream},
    core::{HSTRING, Interface as _, PWSTR},
};

use crate::request::ProtocolHandler;
use crate::{Error, Request, Response};

pub(super) fn add_protocol(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    name: &str,
    handler: ProtocolHandler,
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
    let scheme = name.to_owned();
    let env = env.clone();
    let mut token = 0i64;
    let requested = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let Some(request) = request_from_args(&args, &scheme)? else {
            return Ok(());
        };
        // SAFETY: the event args are live on this UI thread and the deferral keeps them alive.
        let deferral = unsafe { args.GetDeferral()? };
        let env = env.clone();
        crate::request::spawn_protocol(handler.clone(), request, move |response| {
            let _ = set_response(&args, &env, &response);
            // SAFETY: the deferral belongs to this event and is completed once.
            let _ = unsafe { deferral.Complete() };
        });
        Ok(())
    }));
    // SAFETY: the webview is live and AddRefs this handler for its lifetime.
    unsafe {
        webview
            .add_WebResourceRequested(&requested, &raw mut token)
            .map_err(Error::io)?;
    }
    Ok(())
}

fn request_from_args(
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    scheme: &str,
) -> windows::core::Result<Option<Request>> {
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
        return Ok(None);
    }
    Ok(Some(Request::new(method, revert_uri(&uri, scheme))))
}

fn set_response(
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    env: &ICoreWebView2Environment,
    response: &Response,
) -> windows::core::Result<()> {
    let mut headers = String::new();
    for (key, value) in &response.headers {
        let _ = std::fmt::Write::write_fmt(&mut headers, format_args!("{key}: {value}\r\n"));
    }
    // SAFETY: the environment, event args, byte slice and stream are live on this UI thread.
    unsafe {
        let stream: Option<IStream> = if response.body.is_empty() {
            None
        } else {
            SHCreateMemStream(Some(response.body.as_slice()))
        };
        let web_response = env.CreateWebResourceResponse(
            stream.as_ref(),
            i32::from(response.status),
            &HSTRING::from(reason(response.status)),
            &HSTRING::from(headers),
        )?;
        args.SetResponse(&web_response)?;
    }
    Ok(())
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
