#[cfg(target_os = "linux")]
use std::sync::{Arc, OnceLock};

pub use kg_ui_shared::brand::{Assets, app_icon, ringed_mark};

// Desktop id for the Linux window. Matches the notification identity.
#[cfg(target_os = "linux")]
const APP_ID: &str = "kagan.kg";

// GPUI writes `icon` as `_NET_WM_ICON` on X11 only. Wayland sets `app_id`
// and has no window-icon call. A `.desktop` file would supply that icon,
// and a packaged `.app` or `.desktop` entry is a follow-up.
#[must_use]
pub fn prepare_window(options: gpui::WindowOptions, cx: &gpui::App) -> gpui::WindowOptions {
    let mut options = options;
    crate::presentation::apply(&mut options, cx);
    #[cfg(target_os = "linux")]
    {
        let mut options = options;
        if options.app_id.is_none() {
            options.app_id = Some(APP_ID.to_owned());
        }
        if options.icon.is_none() {
            options.icon = window_icon();
        }
        options
    }
    #[cfg(not(target_os = "linux"))]
    {
        options
    }
}

#[cfg(target_os = "linux")]
fn window_icon() -> Option<Arc<image::RgbaImage>> {
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        let png = include_bytes!("../../../assets/brand/png/kagan-app-icon-256.png");
        match image::load_from_memory(png) {
            Ok(image) => Some(Arc::new(image.into_rgba8())),
            Err(error) => {
                kg_core::log::error(format_args!(
                    "the window icon could not be decoded: {error}"
                ));
                None
            }
        }
    })
    .clone()
}
