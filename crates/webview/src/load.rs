#[cfg(any(target_os = "linux", test))]
pub(crate) use linux_load::error_is_cancelled as linux_error_is_cancelled;
#[cfg(any(target_os = "macos", test))]
pub(crate) use macos_load::error_is_cancelled as macos_error_is_cancelled;
#[cfg(any(target_os = "windows", test))]
pub(crate) use windows_load::failure as windows_failure;

pub(crate) fn failed_response(status: u16) -> bool {
    (500..600).contains(&status)
}

#[cfg(any(target_os = "macos", test))]
mod macos_load {
    #[cfg(target_os = "macos")]
    const CANCELLED_CODE: isize = objc2_foundation::NSURLErrorCancelled;
    #[cfg(not(target_os = "macos"))]
    const CANCELLED_CODE: isize = -999;

    pub(crate) fn error_is_cancelled(code: isize, domain: &str) -> bool {
        code == CANCELLED_CODE && domain == "NSURLErrorDomain"
    }
}

#[cfg(any(target_os = "linux", test))]
mod linux_load {
    pub(crate) fn error_is_cancelled(domain: &str, code: i32) -> bool {
        matches!(
            (domain, code),
            ("WebKitNetworkError", 302) | ("WebKitPolicyError", 102)
        )
    }
}

#[cfg(any(target_os = "windows", test))]
mod windows_load {
    #[cfg(target_os = "windows")]
    const CANCELLED: [i32; 2] = [
        webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED.0,
        webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED.0,
    ];
    #[cfg(not(target_os = "windows"))]
    const CANCELLED: [i32; 2] = [14, 9];

    pub(crate) fn failure(success: bool, status: Option<u16>, error_status: i32) -> bool {
        match status.filter(|&status| status != 0) {
            Some(status) => super::failed_response(status),
            None => !success && !CANCELLED.contains(&error_status),
        }
    }
}
