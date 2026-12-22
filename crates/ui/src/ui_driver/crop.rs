#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowRect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClientCrop {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

// `PrintWindow` paints the whole window rect, frame included; page bounds are client coordinates.
#[cfg(any(target_os = "windows", test))]
pub(super) fn client_crop(
    window: WindowRect,
    client_origin: (i32, i32),
    client_size: (i32, i32),
) -> Option<ClientCrop> {
    let window_width = i64::from(window.right) - i64::from(window.left);
    let window_height = i64::from(window.bottom) - i64::from(window.top);
    let x = i64::from(client_origin.0) - i64::from(window.left);
    let y = i64::from(client_origin.1) - i64::from(window.top);
    let width = i64::from(client_size.0);
    let height = i64::from(client_size.1);
    if x < 0
        || y < 0
        || width <= 0
        || height <= 0
        || x + width > window_width
        || y + height > window_height
    {
        return None;
    }
    Some(ClientCrop {
        x: u32::try_from(x).ok()?,
        y: u32::try_from(y).ok()?,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
    })
}
