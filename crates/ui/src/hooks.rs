use gpui::App;
use kg_kit::component::ActiveTheme as _;

pub(crate) fn install(cx: &mut App) {
    kg_plugins::set_host_theme(cx, |cx| {
        if cx.theme().is_dark() {
            kg_plugins::HostTheme::Dark
        } else {
            kg_plugins::HostTheme::Light
        }
    });
    #[cfg(target_os = "macos")]
    kg_plugins::set_store_remover(cx, |id, done| {
        kg_webview::remove_data_store(&id, move |result| {
            done(match result {
                Ok(()) => kg_plugins::StoreRemoveResult::Removed,
                Err(kg_webview::Error::DataStoreInUse) => kg_plugins::StoreRemoveResult::InUse,
                Err(error) => kg_plugins::StoreRemoveResult::Failed(error.to_string()),
            });
        });
    });
}
