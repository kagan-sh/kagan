#[cfg(not(target_os = "linux"))]
use crate::area::with_app;
use crate::module::{HostArguments, HostError, HostValue};
use kg_domain::PluginId;

#[cfg(not(target_os = "linux"))]
use crate::PluginHost;

const CAP: usize = 8 * 1024 * 1024;

pub(crate) fn write(plugin: &PluginId, arguments: &HostArguments) -> Result<HostValue, HostError> {
    let bytes = png(arguments.string(0)?)?;
    write_png(plugin, bytes)
}

#[cfg(target_os = "linux")]
fn write_png(_plugin: &PluginId, _bytes: Vec<u8>) -> Result<HostValue, HostError> {
    Err(HostError::new(
        "png clipboard is not available on this platform",
    ))
}

#[cfg(not(target_os = "linux"))]
fn write_png(plugin: &PluginId, bytes: Vec<u8>) -> Result<HostValue, HostError> {
    let plugin = plugin.clone();
    with_app(|cx| {
        let allowed = PluginHost::try_global(cx)
            .is_some_and(|host| host.read(cx).allows_clipboard_write(&plugin));
        if !allowed {
            return Err(HostError::new("clipboard write is not granted"));
        }
        let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, bytes);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&image));
        Ok(HostValue::Null)
    })?
}

fn png(text: &str) -> Result<Vec<u8>, HostError> {
    // Padding makes `len / 4 * 3` up to two bytes above the decoded length.
    if text.len() / 4 * 3 > CAP.saturating_add(2) {
        return Err(HostError::new("png is over 8 MiB"));
    }
    let bytes = decode(text)?;
    if bytes.len() > CAP {
        return Err(HostError::new("png is over 8 MiB"));
    }
    if bytes.len() < 8 || bytes[..8] != [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'] {
        return Err(HostError::new("clipboard image must be a png"));
    }
    Ok(bytes)
}

fn decode(text: &str) -> Result<Vec<u8>, HostError> {
    kg_domain::base64::decode(text).map_err(|_| HostError::new("png must be base64"))
}

#[cfg(not(target_os = "linux"))]
impl PluginHost {
    #[must_use]
    pub(crate) fn allows_clipboard_write(&self, id: &PluginId) -> bool {
        self.active
            .get(id)
            .is_some_and(|active| active.grant.powers.clipboard.write)
    }
}

#[cfg(test)]
#[path = "clipboard_test.rs"]
mod tests;
