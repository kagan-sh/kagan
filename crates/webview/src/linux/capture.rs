use gtk::cairo::{Format, ImageSurface};
use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt as _};

use crate::CaptureError;
use crate::capture::{Captured, SnapshotSender};

use super::webview::RawWebView;

impl RawWebView {
    pub(super) fn snapshot(&self, sender: SnapshotSender) {
        let webview = self.webview.clone();
        webview.snapshot(
            SnapshotRegion::Visible,
            SnapshotOptions::NONE,
            None::<&gtk::gio::Cancellable>,
            move |result| {
                let captured = result
                    .map_err(|error| CaptureError::Failed(error.to_string()))
                    .and_then(|surface| surface_image(&surface))
                    .map(Captured::Rgba);
                let _ = sender.try_send(captured);
            },
        );
    }
}

fn surface_image(surface: &gtk::cairo::Surface) -> Result<crate::Image, CaptureError> {
    let image = ImageSurface::try_from(surface.clone()).map_err(|_| CaptureError::Unavailable)?;
    image.flush();
    let width = u32::try_from(image.width()).map_err(|_| CaptureError::Unavailable)?;
    let height = u32::try_from(image.height()).map_err(|_| CaptureError::Unavailable)?;
    let stride = usize::try_from(image.stride()).map_err(|_| CaptureError::Unavailable)?;
    let format = image.format();
    if !matches!(format, Format::ARgb32 | Format::Rgb24) {
        return Err(CaptureError::Unavailable);
    }
    let row_bytes = usize::try_from(width)
        .ok()
        .and_then(|width| width.checked_mul(4))
        .ok_or(CaptureError::Unavailable)?;
    if stride < row_bytes {
        return Err(CaptureError::Unavailable);
    }
    let height_usize = usize::try_from(height).map_err(|_| CaptureError::Unavailable)?;
    let expected = height_usize
        .checked_mul(row_bytes)
        .ok_or(CaptureError::Unavailable)?;
    let mut pixels = Vec::new();
    pixels.reserve(expected);
    image
        .with_data(|data| {
            for y in 0..height_usize {
                let row_start = y * stride;
                let Some(row_end) = row_start.checked_add(row_bytes) else {
                    return;
                };
                let Some(row) = data.get(row_start..row_end) else {
                    return;
                };
                for pixel in row.as_chunks::<4>().0 {
                    let (red, green, blue, alpha) = if format == Format::Rgb24 {
                        (pixel[2], pixel[1], pixel[0], 255)
                    } else {
                        let alpha = u32::from(pixel[3]);
                        let channel = |value: u8| -> u8 {
                            (u32::from(value) * 255 + alpha / 2)
                                .checked_div(alpha)
                                .map_or(0, |ratio| u8::try_from(ratio).unwrap_or(255))
                        };
                        (
                            channel(pixel[2]),
                            channel(pixel[1]),
                            channel(pixel[0]),
                            pixel[3],
                        )
                    };
                    pixels.extend_from_slice(&[red, green, blue, alpha]);
                }
            }
        })
        .map_err(|error| CaptureError::Failed(error.to_string()))?;
    if pixels.len() != expected {
        return Err(CaptureError::Unavailable);
    }
    image::RgbaImage::from_raw(width, height, pixels).ok_or(CaptureError::Unavailable)
}
