#![forbid(unsafe_code)]

use std::borrow::Cow;

use gpui::{App, AppContext as _, WindowOptions};
use kg_kit::component::ThemeMode;
use kg_phone::{PhoneApp, PhoneThemeId, PhoneThemeSource};

fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../../../assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!(
            "../../../../assets/fonts/Inter-SemiBold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../../assets/fonts/JetBrainsMono-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../../assets/fonts/JetBrainsMono-Bold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../../assets/fonts/InstrumentSerif-Italic.ttf"
        )),
    ];
    let _ = cx.text_system().add_fonts(fonts);
}

fn main() {
    gpui_fast_platform::application()
        .with_assets(kg_ui_shared::brand::Assets)
        .run(|cx| {
            load_fonts(cx);
            kg_kit::init(cx);
            let source = PhoneThemeSource::new(PhoneThemeId::Night, ThemeMode::Dark);
            source.install(cx);
            cx.open_window(WindowOptions::default(), move |window, cx| {
                let source = source.clone();
                let mode = ThemeMode::from(window.appearance());
                source.apply(PhoneThemeId::Night, mode, cx);
                cx.new(|cx| PhoneApp::with_theme(None, Some(source), window, cx))
            })
            .detach();
            cx.activate(true);
        });
}
