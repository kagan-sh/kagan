#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use kg_domain::OpError;
use std::path::Path;

// The image is staged beside the destination and renamed over it only once it is written, as the
// window capture does, so an older file is never reported as the new capture.
pub(crate) fn write_png(image: &image::RgbaImage, path: &Path) -> Result<(), OpError> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(folder)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let staged = folder.join(format!("kg-capture-{}-{nanos}.png", std::process::id()));
    let written = image
        .save_with_format(&staged, image::ImageFormat::Png)
        .map_err(|error| OpError::Failed(error.to_string()));
    if written.is_err() {
        let _ = std::fs::remove_file(&staged); // Best effort: the error to report is `written`.
        return written;
    }
    std::fs::rename(&staged, path).map_err(OpError::from)
}
