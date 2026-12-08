//! One scrolling list with the Meridian's scroll line: the rows end before a six-point gutter, and
//! a two-point thumb sits in it, three points under the pointer.

use gpui_kit::component::InteractiveElementExt as _;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::fixed;
use crate::ui_observe::UiObserveExt as _;

pub(crate) fn scroll_port(
    id: &str,
    rows_id: &str,
    bar_id: &str,
    lines: Vec<AnyElement>,
    scroll: &ScrollHandle,
    cx: &App,
) -> impl IntoElement {
    let gutter = fixed::SCROLL_GUTTER;
    div()
        .id(id.to_owned())
        .ui_container()
        .w_full()
        .overflow_hidden()
        .min_h_0()
        .flex_1()
        .child(
            div()
                .relative()
                .size_full()
                .child(
                    v_flex()
                        .id(rows_id.to_owned())
                        .size_full()
                        .pr(px(gutter))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .lock_scroll_axis()
                        .ui_container()
                        .children(lines),
                )
                .child(
                    div()
                        .id(format!("{id}-strip"))
                        .ui_container()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(gutter))
                        .child(
                            Scrollbar::vertical(scroll)
                                .id(bar_id.to_owned())
                                .mode(ScrollbarMode::Scrolling)
                                .viewport_from_layout()
                                .styles(|styles| {
                                    let track = gpui_kit::transparent_black();
                                    let thumb = fixed::SCROLL_THUMB;
                                    let hover = fixed::SCROLL_THUMB_HOVER;
                                    styles
                                        .track(|line| line.bg(track).width(px(gutter)))
                                        .track_hover(|line| line.bg(track))
                                        .track_active(|line| line.bg(track))
                                        .thumb(|line| {
                                            line.bg(cx.theme().scrollbar_thumb)
                                                .width(px(thumb))
                                                .inset(px((gutter - thumb) / 2.))
                                                .radius(px(thumb / 2.))
                                        })
                                        .thumb_hover(|line| {
                                            line.bg(cx.theme().scrollbar_thumb_hover)
                                                .width(px(hover))
                                                .inset(px((gutter - hover) / 2.))
                                                .radius(px(hover / 2.))
                                        })
                                        .thumb_active(|line| {
                                            line.bg(cx.theme().scrollbar_thumb_hover)
                                                .width(px(hover))
                                                .inset(px((gutter - hover) / 2.))
                                                .radius(px(hover / 2.))
                                        })
                                }),
                        ),
                ),
        )
}
