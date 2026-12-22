use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

use crate::Error;

pub(super) fn raw_hwnd(window: &Window) -> Result<HWND, Error> {
    let handle = HasWindowHandle::window_handle(window).map_err(Error::io)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err(Error::UnsupportedWindowHandle);
    };
    Ok(HWND(handle.hwnd.get() as _))
}
