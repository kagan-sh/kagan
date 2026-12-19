use std::fmt;

use gpui::{BackgroundExecutor, Bounds, Pixels, Task};

pub type Image = image::RgbaImage;

pub(crate) type SnapshotSender = async_channel::Sender<Result<Captured, CaptureError>>;

#[derive(Debug)]
pub(crate) enum Captured {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    Png(Vec<u8>),
    #[cfg(target_os = "linux")]
    Rgba(Image),
}

impl Captured {
    #[cfg(target_os = "linux")]
    fn into_image(self) -> Image {
        match self {
            Self::Rgba(image) => image,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn into_image(self) -> Result<Image, CaptureError> {
        match self {
            Self::Png(bytes) => decode_png(&bytes),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    Unavailable,
    NotMainThread,
    Failed(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("page pixels unavailable"),
            Self::NotMainThread => f.write_str("the page must be captured on the main thread"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CaptureError {}

#[cfg(any(not(target_os = "linux"), test))]
pub(crate) fn decode_png(bytes: &[u8]) -> Result<Image, CaptureError> {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(image::DynamicImage::into_rgba8)
        .map_err(|error| CaptureError::Failed(error.to_string()))
}

#[cfg(test)]
pub(crate) fn encode_png(image: &Image) -> Result<Vec<u8>, CaptureError> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(|error| CaptureError::Failed(error.to_string()))?;
    Ok(bytes)
}

pub(crate) fn capture_task(
    executor: &BackgroundExecutor,
    start: impl FnOnce(SnapshotSender) -> Result<(), CaptureError>,
) -> Task<Result<Image, CaptureError>> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Err(error) = start(sender.clone()) {
        return Task::ready(Err(error));
    }
    let clock = executor.clone();
    let expiry = sender;
    executor
        .spawn(async move {
            clock.timer(std::time::Duration::from_secs(10)).await;
            let _ = expiry.try_send(Err(CaptureError::Unavailable));
        })
        .detach();
    executor.spawn(async move {
        let captured = receiver
            .recv()
            .await
            .map_err(|_| CaptureError::Unavailable)?;
        #[cfg(target_os = "linux")]
        {
            captured.map(Captured::into_image)
        }
        #[cfg(not(target_os = "linux"))]
        {
            captured.and_then(Captured::into_image)
        }
    })
}

pub fn composite(
    scene: &mut Image,
    page: &Image,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    scale: f32,
) {
    if scale <= 0.0 || page.width() == 0 || page.height() == 0 {
        return;
    }
    let target = bounds.to_device_pixels(scale);
    let clip = clip.to_device_pixels(scale);
    let left = i64::from(target.origin.x.0);
    let top = i64::from(target.origin.y.0);
    let right = left + i64::from(target.size.width.0);
    let bottom = top + i64::from(target.size.height.0);
    let clip_left = i64::from(clip.origin.x.0);
    let clip_top = i64::from(clip.origin.y.0);
    let clip_right = clip_left + i64::from(clip.size.width.0);
    let clip_bottom = clip_top + i64::from(clip.size.height.0);
    let x0 = left.max(clip_left).max(0);
    let y0 = top.max(clip_top).max(0);
    let x1 = right.min(clip_right).min(i64::from(scene.width()));
    let y1 = bottom.min(clip_bottom).min(i64::from(scene.height()));
    let width = right - left;
    let height = bottom - top;
    if x1 <= x0 || y1 <= y0 || width <= 0 || height <= 0 {
        return;
    }
    let width = u32::try_from(width).unwrap_or(u32::MAX);
    let height = u32::try_from(height).unwrap_or(u32::MAX);
    let resized;
    let source = if page.width() == width && page.height() == height {
        page
    } else {
        resized =
            image::imageops::resize(page, width, height, image::imageops::FilterType::Triangle);
        &resized
    };
    for y in y0..y1 {
        for x in x0..x1 {
            let sx = u32::try_from(x - left).unwrap_or(0);
            let sy = u32::try_from(y - top).unwrap_or(0);
            let source_pixel = *source.get_pixel(sx, sy);
            if source_pixel.0[3] == 0 {
                continue;
            }
            let destination =
                scene.get_pixel_mut(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0));
            blend(destination, source_pixel);
        }
    }
}

fn blend(destination: &mut image::Rgba<u8>, source: image::Rgba<u8>) {
    let alpha = u32::from(source.0[3]);
    if alpha == 255 {
        *destination = source;
        return;
    }
    let under = u32::from(destination.0[3]);
    let inverse = 255 - alpha;
    let out_alpha = alpha + (under * inverse + 127) / 255;
    if out_alpha == 0 {
        *destination = image::Rgba([0, 0, 0, 0]);
        return;
    }
    let mut pixel = [0u8; 4];
    for channel in 0..3 {
        let mixed = u32::from(source.0[channel]) * alpha
            + (u32::from(destination.0[channel]) * under * inverse + 127) / 255;
        pixel[channel] = u8::try_from((mixed + out_alpha / 2) / out_alpha).unwrap_or(255);
    }
    pixel[3] = u8::try_from(out_alpha).unwrap_or(255);
    *destination = image::Rgba(pixel);
}
