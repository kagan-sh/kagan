#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::time::Duration;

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
    let (open_urls_tx, open_urls_rx) = async_channel::unbounded::<Vec<String>>();
    let app = gpui_fast_platform::application().with_assets(kg_ui_shared::brand::Assets);
    app.on_open_urls(move |urls| {
        let _ = open_urls_tx.try_send(urls);
    });
    app.run(move |cx| {
        load_fonts(cx);
        kg_kit::init(cx);
        let source = PhoneThemeSource::new(PhoneThemeId::Night, ThemeMode::Dark);
        source.install(cx);
        let rx = open_urls_rx.clone();
        let options = WindowOptions {
            low_power_frame_interval: Some(Duration::from_micros(16_667)),
            ..WindowOptions::default()
        };
        cx.open_window(options, move |window, cx| {
            let source = source.clone();
            let mode = ThemeMode::from(window.appearance());
            source.apply(PhoneThemeId::Night, mode, cx);
            cx.new(|cx| {
                let mut app = PhoneApp::with_theme(None, Some(source), window, cx);
                app.bind_open_urls(rx.clone(), window, cx);
                app.enable_keychain_persistence(cx);
                app
            })
        })
        .detach();
        cx.activate(true);
    });
}
