use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::PluginId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _};

use crate::kagan::sidebar::state::Mark;
use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(in crate::kagan::sidebar) fn mark(mark: &Mark, id: &str, cx: &App) -> AnyElement {
    match mark {
        Mark::Icon(icon) => div()
            .flex_shrink(0.)
            .w(px(fixed::MARK_SLOT))
            .h(px(fixed::MARK_SLOT))
            .flex()
            .items_center()
            .justify_center()
            .child(icon.as_ref().clone().small())
            .into_any_element(),
        // The program card's letter mark: the plugin's initial on a `line` square, never a
        // glyph another plugin also draws.
        Mark::Letter(letter) => div()
            .id(ElementId::Name(format!("{id}-initial").into()))
            .ui_container()
            .aria_label(letter.clone())
            .flex_shrink(0.)
            .w(px(fixed::MARK_SLOT))
            .h(px(fixed::MARK_SLOT))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius(cx) / 2.))
            .bg(cx.theme().border)
            .text_color(cx.theme().foreground)
            .type_caption(cx)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(letter.clone())
            .into_any_element(),
    }
}

pub(super) fn empty_row(cx: &App) -> AnyElement {
    div()
        .id("plugins-shelf-empty")
        .flex_shrink(0.)
        .w_full()
        .h(px(row_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .ui_observe_as(Facts::label("Plugins", "No plugins yet."))
        .child("No plugins yet.")
        .into_any_element()
}

// A plugin with a pack icon draws it. One without keeps its name: the first letter of its title,
// so it never draws another plugin's mark.
pub(super) fn plugin_mark(plugin: &PluginId, panel: &str, title: &str, cx: &App) -> Mark {
    #[cfg(feature = "desktop")]
    let icon = kg_plugins::PluginHost::try_global(cx).and_then(|host| {
        let host = host.read(cx);
        let panel = host
            .panel_icon(plugin, panel)
            .and_then(|rel| host.asset_icon(plugin, rel));
        let bytes = panel.or_else(|| host.icon(plugin))?;
        Some(Icon::default().data(bytes))
    });
    #[cfg(not(feature = "desktop"))]
    let icon: Option<Icon> = {
        let _ = (plugin, panel, cx);
        None
    };
    if let Some(icon) = icon {
        return Mark::Icon(Box::new(icon));
    }
    let letter = title
        .chars()
        .find(|letter| letter.is_alphanumeric())
        .map_or_default(|letter| letter.to_uppercase().to_string());
    Mark::Letter(letter.into())
}
