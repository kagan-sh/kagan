use gtk::cairo::{Format, ImageSurface};
use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt as _};

use crate::CaptureError;
use crate::capture::SnapshotSender;

use super::webview::RawWebView;

impl RawWebView {
    pub(super) fn snapshot(&self, sender: SnapshotSender) -> Result<(), CaptureError> {
        let webview = self.webview.clone();
        webview.snapshot(
            SnapshotRegion::Visible,
            SnapshotOptions::NONE,
            None::<&gtk::gio::Cancellable>,
            move |result| {
                let bytes = result
                    .map_err(|error| CaptureError::Failed(error.to_string()))
                    .and_then(|surface| surface_image(&surface));
                let _ = sender.try_send(bytes);
            },
        );
        Ok(())
    }
}

fn surface_image(surface: &gtk::cairo::Surface) -> Result<Vec<u8>, CaptureError> {
    let image = ImageSurface::try_from(surface.clone()).map_err(|_| CaptureError::Unavailable)?;
    image.flush();
    let width = u32::try_from(image.width()).map_err(|_| CaptureError::Unavailable)?;
    let height = u32::try_from(image.height()).map_err(|_| CaptureError::Unavailable)?;
    let stride = usize::try_from(image.stride()).map_err(|_| CaptureError::Unavailable)?;
    let format = image.format();
    if !matches!(format, Format::ARgb32 | Format::Rgb24) {
        return Err(CaptureError::Unavailable);
    }
    let mut pixels = Vec::new();
    image
        .with_data(|data| {
            pixels.reserve(usize::try_from(height).unwrap_or(0) * stride);
            for y in 0..usize::try_from(height).unwrap_or(0) {
                let row_start = y * stride;
                let row_end = row_start + usize::try_from(width).unwrap_or(0) * 4;
                let row = &data[row_start..row_end];
                for pixel in row.chunks_exact(4) {
                    let (red, green, blue, alpha) = match format {
                        Format::Rgb24 => (pixel[2], pixel[1], pixel[0], 255),
                        _ => {
                            let alpha = u32::from(pixel[3]);
                            let channel = |value: u8| -> u8 {
                                if alpha == 0 {
                                    0
                                } else {
                                    u8::try_from((u32::from(value) * 255 + alpha / 2) / alpha)
                                        .unwrap_or(255)
                                }
                            };
                            (
                                channel(pixel[2]),
                                channel(pixel[1]),
                                channel(pixel[0]),
                                pixel[3],
                            )
                        }
                    };
                    pixels.extend_from_slice(&[red, green, blue, alpha]);
                }
            }
        })
        .map_err(|error| CaptureError::Failed(error.to_string()))?;
    let image =
        image::RgbaImage::from_raw(width, height, pixels).ok_or(CaptureError::Unavailable)?;
    crate::capture::encode_png(&image)
}
