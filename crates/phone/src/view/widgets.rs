use std::time::{SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Div, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, Styled, div, px, relative,
};
use kg_domain::{ThreadIndicator, Timestamp, ToolStatus};
use kg_kit::component::input::{Input, Textarea};
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::theme::{Tone, TypeScale as _, added};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::client::ConnectionState;

pub(super) const TAP: f32 = 44.0;
pub(super) const CTA: f32 = 48.0;
pub(super) const HEADER: f32 = 52.0;

pub(super) trait PhoneExt: Styled + Sized {
    fn grow(self) -> Self {
        self.flex_1().min_w_0()
    }
    fn ellipsis(self) -> Self {
        self.overflow_hidden().text_ellipsis().whitespace_nowrap()
    }
    fn ink(self, cx: &App) -> Self {
        self.text_color(cx.theme().foreground)
    }
    fn dim(self, cx: &App) -> Self {
        self.text_color(cx.theme().muted_foreground)
    }
    fn body_ink(self, cx: &App) -> Self {
        self.type_body(cx).text_color(cx.theme().foreground)
    }
    fn cap_dim(self, cx: &App) -> Self {
        self.type_caption(cx)
            .text_color(cx.theme().muted_foreground)
    }
    fn title_ink(self, cx: &App) -> Self {
        self.type_title(cx)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().foreground)
    }
    fn strong(self) -> Self {
        self.font_weight(FontWeight::SEMIBOLD)
    }
    fn line(self) -> Self {
        self.line_height(relative(1.45))
    }
    fn hair_b(self, cx: &App) -> Self {
        self.border_b_1().border_color(cx.theme().border)
    }
    fn hair_t(self, cx: &App) -> Self {
        self.border_t_1().border_color(cx.theme().border)
    }
    fn panel(self, cx: &App) -> Self {
        self.rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
    }
    fn tap(self) -> Self {
        self.min_h(px(TAP)).cursor_pointer()
    }
}

impl PhoneExt for Div {}
impl PhoneExt for Stateful<Div> {}
impl PhoneExt for Input {}
impl PhoneExt for Textarea {}

pub(super) fn icon(name: IconName, size: f32, color: Hsla) -> Icon {
    Icon::new(name).with_size(px(size)).text_color(color)
}

pub(super) fn icon_action(id: &'static str, glyph: IconName, label: &'static str) -> Button {
    Button::quiet(id, "")
        .icon(glyph)
        .accessible_name(label)
        .square(TAP)
}

pub(super) fn clear_button(
    id: &'static str,
    label: &'static str,
    cx: &App,
) -> Observed<Stateful<Div>> {
    h_flex()
        .id(id)
        .size(px(TAP))
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .ui_observe_as(Facts::button(label))
        .child(
            h_flex()
                .size(px(20.0))
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(cx.theme().border.opacity(0.65))
                .child(icon(IconName::X, 12.0, cx.theme().foreground)),
        )
}

pub(super) fn soft_search_field(input: Input, clear: Option<AnyElement>, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .min_h(px(TAP))
        .pl(px(12.0))
        .pr(px(2.0))
        .gap(px(6.0))
        .items_center()
        .rounded(px(12.0))
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border.opacity(0.65))
        .child(icon(IconName::Search, 15.0, cx.theme().muted_foreground))
        .child(
            div()
                .grow()
                .child(input.appearance(false).bordered(false).body_ink(cx)),
        )
        .when_some(clear, gpui::ParentElement::child)
        .into_any_element()
}

#[must_use]
pub(crate) const fn status_icon_name(indicator: ThreadIndicator) -> IconName {
    match indicator {
        ThreadIndicator::Needs => IconName::CircleAlert,
        ThreadIndicator::Working => IconName::Loader,
        ThreadIndicator::Failed => IconName::OctagonX,
        ThreadIndicator::Unread => IconName::CircleDot,
        ThreadIndicator::Idle => IconName::CircleCheck,
        ThreadIndicator::Ended => IconName::Minus,
    }
}

pub(super) fn status_glyph(indicator: ThreadIndicator, color: Hsla, cx: &App) -> AnyElement {
    let inner = if indicator == ThreadIndicator::Working {
        Tone::Busy.mark(cx)
    } else {
        icon(status_icon_name(indicator), 16.0, color).into_any_element()
    };
    h_flex()
        .size(px(20.0))
        .flex_none()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

pub(super) fn connection_status_badge(
    state: &ConnectionState,
    cx: &App,
) -> (IconName, Hsla, &'static str) {
    match state {
        ConnectionState::Connected { .. } => (IconName::CircleCheck, added(cx), "Connected"),
        ConnectionState::Connecting => (IconName::Loader, cx.theme().warning, "Connecting…"),
        ConnectionState::Reconnecting { .. } => {
            (IconName::RotateCw, cx.theme().warning, "Reconnecting…")
        }
        ConnectionState::Failed(_) => (IconName::CircleAlert, cx.theme().danger, "Failed"),
        ConnectionState::Disconnected => (
            IconName::CircleStop,
            cx.theme().muted_foreground,
            "Disconnected",
        ),
    }
}

pub(super) fn tab_facts(label: String, selected: bool) -> Facts {
    Facts {
        selected: Some(selected),
        ..Facts::button(label)
    }
}

pub(super) fn badge_mark(count: usize, cx: &App) -> AnyElement {
    h_flex()
        .min_w(px(18.0))
        .h(px(18.0))
        .px(px(5.0))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(cx.theme().warning)
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(cx.theme().warning_foreground)
                .child(count.to_string()),
        )
        .into_any_element()
}

pub(super) fn count_pill(count: usize, cx: &App) -> AnyElement {
    h_flex()
        .min_w(px(22.0))
        .h(px(20.0))
        .px(px(7.0))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(cx.theme().muted)
        .child(div().cap_dim(cx).strong().child(count.to_string()))
        .into_any_element()
}

pub(super) fn filter_chip(
    id: String,
    label: String,
    selected: bool,
    highlight: bool,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let (fill, ink) = if selected {
        (cx.theme().action, cx.theme().primary_foreground)
    } else if highlight {
        (cx.theme().warning.opacity(0.16), cx.theme().warning)
    } else {
        (cx.theme().muted, cx.theme().foreground)
    };
    h_flex()
        .id(ElementId::Name(id.into()))
        .flex_none()
        .min_h(px(TAP))
        .py(px(5.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(tab_facts(label.clone(), selected))
        .child(
            h_flex()
                .h(px(34.0))
                .px(px(14.0))
                .rounded_full()
                .bg(fill)
                .items_center()
                .justify_center()
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(ink)
                        .whitespace_nowrap()
                        .child(label),
                ),
        )
}

fn circle_mark(inner: AnyElement, cx: &App) -> AnyElement {
    div()
        .mb(px(8.0))
        .size(px(56.0))
        .rounded_full()
        .bg(cx.theme().muted)
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

pub(super) fn center_panel(
    inner: AnyElement,
    title: &'static str,
    message: String,
    actions: Vec<AnyElement>,
    id: &'static str,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(24.0))
        .gap(px(16.0))
        .text_center()
        .child(circle_mark(inner, cx))
        .child(
            v_flex()
                .items_center()
                .gap(px(8.0))
                .child(div().title_ink(cx).child(title))
                .child(
                    div()
                        .max_w(px(300.0))
                        .body_ink(cx)
                        .line()
                        .dim(cx)
                        .child(message),
                ),
        )
        .when(!actions.is_empty(), |col| {
            col.child(
                v_flex()
                    .w_full()
                    .max_w(px(320.0))
                    .gap(px(8.0))
                    .children(actions),
            )
        })
        .into_any_element()
}

pub(super) fn empty_state(
    id: &'static str,
    glyph: IconName,
    title: &'static str,
    message: &'static str,
    cx: &App,
) -> AnyElement {
    let inner = icon(glyph, 24.0, cx.theme().muted_foreground).into_any_element();
    center_panel(inner, title, message.to_owned(), Vec::new(), id, cx)
}

pub(super) fn loading_state(
    id: &'static str,
    title: &'static str,
    message: &'static str,
    cx: &App,
) -> AnyElement {
    center_panel(
        Tone::Busy.mark(cx),
        title,
        message.to_owned(),
        Vec::new(),
        id,
        cx,
    )
}

pub(super) fn field_error(id: impl Into<SharedString>, message: &str, cx: &App) -> AnyElement {
    let danger = cx.theme().danger;
    h_flex()
        .id(ElementId::Name(id.into()))
        .gap(px(6.0))
        .items_start()
        .child(icon(IconName::CircleAlert, 15.0, danger))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .line()
                .text_color(danger)
                .child(message.to_owned()),
        )
        .into_any_element()
}

pub(super) fn meta_pair(label: &'static str, value: &str, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .gap(px(8.0))
        .items_center()
        .child(div().cap_dim(cx).child(label))
        .child(
            div()
                .grow()
                .type_caption(cx)
                .strong()
                .ink(cx)
                .text_right()
                .ellipsis()
                .child(value.to_owned()),
        )
        .into_any_element()
}

pub(super) fn section_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .px(px(4.0))
        .cap_dim(cx)
        .strong()
        .child(label)
        .into_any_element()
}

pub(super) fn grouped(id: &'static str, children: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .flex_none()
        .w_full()
        .panel(cx)
        .overflow_hidden()
        .children(children)
        .into_any_element()
}

pub(super) fn stacked(items: Vec<AnyElement>, cx: &App) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            out.push(
                div()
                    .flex_none()
                    .w_full()
                    .h(px(1.0))
                    .bg(cx.theme().border)
                    .into_any_element(),
            );
        }
        out.push(item);
    }
    out
}

pub(super) fn settings_row(
    id: impl Into<SharedString>,
    title: &'static str,
    leading: Option<(IconName, Hsla)>,
    destructive: bool,
    chevron: bool,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let color = if destructive {
        cx.theme().danger
    } else {
        cx.theme().foreground
    };
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .min_h(px(CTA))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(title))
        .when_some(leading, |row, (glyph, tint)| {
            row.child(icon(glyph, 16.0, tint))
        })
        .child(
            div()
                .grow()
                .body_ink(cx)
                .ellipsis()
                .text_color(color)
                .child(title),
        )
        .when(chevron, |row| {
            row.child(icon(
                IconName::ChevronRight,
                15.0,
                cx.theme().muted_foreground,
            ))
        })
}

pub(super) fn tool_status_glyph(status: Option<ToolStatus>, cx: &App) -> AnyElement {
    match status {
        Some(ToolStatus::Completed) => {
            icon(IconName::CircleCheck, 15.0, added(cx)).into_any_element()
        }
        Some(ToolStatus::Failed) => {
            icon(IconName::CircleAlert, 15.0, cx.theme().danger).into_any_element()
        }
        Some(ToolStatus::Interrupted) => {
            icon(IconName::CircleStop, 15.0, cx.theme().muted_foreground).into_any_element()
        }
        Some(ToolStatus::InProgress | ToolStatus::Pending) => Tone::Busy.mark(cx),
        None => icon(IconName::Wrench, 15.0, cx.theme().muted_foreground).into_any_element(),
    }
}

pub(crate) fn status_word(indicator: ThreadIndicator) -> &'static str {
    match indicator {
        ThreadIndicator::Needs => "Needs you",
        ThreadIndicator::Working => "Working",
        ThreadIndicator::Failed => "Failed",
        ThreadIndicator::Unread => "Unread",
        ThreadIndicator::Idle => "Idle",
        ThreadIndicator::Ended => "Ended",
    }
}

pub(crate) fn normalize_paste(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn step_count_label(count: usize) -> String {
    if count == 1 {
        "1 step".to_owned()
    } else {
        format!("{count} steps")
    }
}

pub(crate) fn one_line_preview(text: &str, max_chars: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(crate) fn truncate_block(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

pub(crate) fn recency(at: Timestamp, now: i64) -> String {
    if at.0 <= 0 {
        return String::new();
    }
    let age = now.saturating_sub(at.0).max(0);
    if age < 60_000 {
        "now".into()
    } else if age < 3_600_000 {
        format!("{}m ago", age / 60_000)
    } else if age < 86_400_000 {
        format!("{}h ago", age / 3_600_000)
    } else {
        format!("{}d ago", age / 86_400_000)
    }
}
