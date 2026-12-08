use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::Role;

use super::super::part::MessageMark;
use super::{ChatView, visible};
use crate::design::{self, Diamond, SpaceStep, TypeScale as _, fixed, radius, space};
use crate::theme::mono_width;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The ledger's card: its search, its list, and the row the keyboard stands on.
pub(super) fn card(
    chat: &ChatView,
    weak: &WeakEntity<ChatView>,
    active: Option<u64>,
    width: f32,
    height: f32,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if chat.meridian.open.is_none() || width <= 0. {
        return None;
    }
    let gap = space(SpaceStep::Sm, cx);
    let inset = space(SpaceStep::Sm, cx);
    let cap = (height - 2. * inset).min(fixed::LEDGER_MAX);
    let list_cap = (cap - fixed::FORM_CONTROL_HEIGHT - 3. * gap).max(design::ROW_ONE_LINE);
    let search = design::search_field(
        "chat-ledger-search",
        "Filter messages",
        &chat.meridian.search,
        window,
        cx,
    );
    Some(
        design::popover::card("chat-ledger", design::popover::Width::At(width), cx)
            .absolute()
            .top(px(inset))
            .right(px(fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND + gap))
            .max_h(px(cap))
            .ui_observe_as(Facts::label("Message ledger", "open"))
            .child(search)
            .child(list(chat, weak, active, list_cap, gap, cx))
            .into_any_element(),
    )
}

fn list(
    chat: &ChatView,
    weak: &WeakEntity<ChatView>,
    active: Option<u64>,
    cap: f32,
    gap: f32,
    cx: &App,
) -> AnyElement {
    let query = chat.meridian.search.read(cx).value().to_lowercase();
    let visible = visible(chat, &query);
    let rows: Vec<AnyElement> = if visible.is_empty() {
        vec![
            div()
                .id("chat-ledger-empty")
                .ui_observe_as(Facts::label("No messages match", "No messages match"))
                .h(px(design::ROW_ONE_LINE))
                .flex()
                .items_center()
                .px(px(gap))
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child("No messages match.")
                .into_any_element(),
        ]
    } else {
        visible
            .into_iter()
            .map(|(_, mark)| {
                let picked = chat.meridian.selected == Some(mark.key);
                row(mark, active, picked, weak, cx)
            })
            .collect()
    };
    div()
        .id("chat-ledger-list")
        .ui_container()
        .mt(px(gap))
        .max_h(px(cap))
        .overflow_y_scroll()
        .track_scroll(&chat.meridian.scroll)
        .children(rows)
        .into_any_element()
}

fn row(
    mark: &MessageMark,
    active: Option<u64>,
    picked: bool,
    weak: &WeakEntity<ChatView>,
    cx: &App,
) -> AnyElement {
    let user = mark.role == Role::User;
    let line = mark.line.clone();
    let name = SharedString::from(format!("{}: {line}", if user { "You" } else { "Agent" }));
    let fill = if active == Some(mark.key) {
        cx.theme().sidebar_accent
    } else if picked {
        cx.theme().list_hover
    } else {
        cx.theme().popover
    };
    let ink = if user {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    let key = mark.key;
    let active = active == Some(key);
    let weak = weak.clone();
    let tooltip = name.clone();
    let mono = cx.theme().mono_font_family.clone();
    div()
        .id(ElementId::Name(format!("chat-ledger-row-{key}").into()))
        .h(px(design::ROW_ONE_LINE))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        .bg(fill)
        .cursor_pointer()
        .when(!active, |row| {
            row.hover(|row| row.bg(cx.theme().list_hover))
        })
        .ui_observe_as(Facts {
            selected: Some(picked),
            ..Facts::button(name)
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, window, cx| {
            _ = weak.update(cx, |this, cx| this.meridian_jump(key, window, cx));
        })
        .child(
            div()
                .id(ElementId::Name(format!("chat-ledger-time-{key}").into()))
                .ui_container()
                .flex_shrink_0()
                .w(px(mono_width(5, cx)))
                .font_family(mono)
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(super::super::message::clock(mark.at)),
        )
        .child(if user {
            Diamond::Yours.mark(fixed::MERIDIAN_TICK, cx)
        } else {
            Diamond::Agent.mark(fixed::MERIDIAN_TICK, cx)
        })
        .child(
            div()
                .id(ElementId::Name(format!("chat-ledger-text-{key}").into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .type_body(cx)
                .text_color(ink)
                .child(line),
        )
        .into_any_element()
}
