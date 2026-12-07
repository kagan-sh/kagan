use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::ROW;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;

pub(super) fn strip_log(rows: Vec<(u64, SharedString)>, cx: &App) -> impl IntoElement + use<> {
    let rows: Vec<AnyElement> = if rows.is_empty() {
        vec![
            div()
                .id("activity-empty")
                .aria_label("Nothing has happened yet.")
                .ui_container()
                .flex_none()
                .h(px(ROW))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Nothing has happened yet.")
                .into_any_element(),
        ]
    } else {
        rows.into_iter()
            .map(|(seq, line)| {
                h_flex()
                    .id(ElementId::Name(format!("activity-row-{seq}").into()))
                    .aria_label(line.clone())
                    .ui_container()
                    .flex_none()
                    .h(px(ROW))
                    .min_w_0()
                    .items_center()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(div().min_w_0().text_ellipsis().child(line))
                    .into_any_element()
            })
            .collect()
    };
    v_flex()
        .id("activity-log")
        .ui_container()
        .flex_none()
        .h(px(f32::from(super::ROWS) * ROW))
        .min_h_0()
        .overflow_hidden()
        .children(rows)
}
