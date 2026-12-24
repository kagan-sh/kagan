use gpui::App;
use kg_kit::component::ActiveTheme as _;

pub(crate) fn install(cx: &mut App) {
    let dispatch = crate::plugins::install_dispatch(cx);
    kg_plugins::set_host_theme(if cx.theme().is_dark() {
        kg_plugins::HostTheme::Dark
    } else {
        kg_plugins::HostTheme::Light
    });
    kg_plugins::set_store_remover(cx, move |id, done| {
        crate::plugins::dispatch_remove_store(&dispatch, id, done);
    });
}
