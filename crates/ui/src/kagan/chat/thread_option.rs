use crate::kagan::chat::view::ChatView;
use crate::{
    design::{SpaceStep, radius, space},
    theme::TypeScale as _,
    ui_observe::UiObserveExt as _,
    ui_registry::Facts,
};
use gpui::{App, WeakEntity};
use gpui::{
    ElementId, FontWeight, InteractiveElement as _, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use kg_domain::{ThreadOption, ThreadOptionValue, is_approve_all_mode};
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

pub(super) const MODEL: &str = "model";

pub(super) const EFFORT: &str = "thought_level";

pub(super) fn current(option: &ThreadOption) -> ThreadOptionValue {
    option
        .current()
        .cloned()
        .unwrap_or_else(|| ThreadOptionValue {
            value: option.value.clone(),
            name: option.value.clone(),
            description: None,
        })
}

pub(super) fn icon(option: &ThreadOption) -> IconName {
    if option.is_mode() {
        IconName::Bot
    } else if option.is(MODEL) {
        IconName::Cpu
    } else if option.is(EFFORT) {
        IconName::Gauge
    } else {
        IconName::SlidersHorizontal
    }
}

pub(super) fn describe(option: &ThreadOption, current: &ThreadOptionValue) -> String {
    match (&current.description, &option.description) {
        (Some(description), _) | (None, Some(description)) => {
            format!("{}: {}. {description}", option.name, current.name)
        }
        (None, None) => format!("{}: {}", option.name, current.name),
    }
}

const OFF_WORDS: [&str; 3] = ["off", "false", "disabled"];

const ON_WORDS: [&str; 3] = ["on", "true", "enabled"];

pub(super) struct Ends<'a> {
    pub(super) off: &'a ThreadOptionValue,
    pub(super) on: &'a ThreadOptionValue,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Off,
    On,
}

pub(super) fn switch(option: &ThreadOption) -> Option<Ends<'_>> {
    let [first, second] = option.values.as_slice() else {
        return None;
    };
    match (end(first), end(second)) {
        (Some(End::Off), Some(End::On)) => Some(Ends {
            off: first,
            on: second,
        }),
        (Some(End::On), Some(End::Off)) => Some(Ends {
            off: second,
            on: first,
        }),
        _ => None,
    }
}

fn end(value: &ThreadOptionValue) -> Option<End> {
    let words = [value.value.to_lowercase(), value.name.to_lowercase()];
    if words.iter().any(|word| OFF_WORDS.contains(&word.as_str())) {
        Some(End::Off)
    } else if words.iter().any(|word| ON_WORDS.contains(&word.as_str())) {
        Some(End::On)
    } else {
        None
    }
}

pub(super) fn send(
    weak: &WeakEntity<ChatView>,
    option: &str,
    value: &str,
    action: &crate::kagan::PersonAction,
    cx: &mut App,
) {
    weak.update(cx, |this, cx| {
        this.choose(option.to_owned(), value.to_owned(), Some(action), cx);
    })
    .ok();
}

pub(super) fn value_line(
    value: &ThreadOptionValue,
    risky: bool,
    mark: &str,
    cx: &App,
) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let color = if risky {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    let mut line = h_flex()
        .min_w_0()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(value.name.clone()),
        );
    if risky {
        line = line.child(
            div()
                .id(ElementId::Name(mark.to_owned().into()))
                .flex_none()
                .ui_observe_as(Facts::label("Risk", "asks nothing"))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(color),
                ),
        );
    }
    if is_approve_all_mode(&value.value) {
        line = line.child(
            div()
                .id(ElementId::Name(format!("{mark}-pill").into()))
                .flex_none()
                .ui_observe_as(Facts::label("Risk", "No prompts"))
                .px(px(space(SpaceStep::Xs, cx)))
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().warning)
                .type_caption(cx)
                .text_color(cx.theme().warning)
                .child("No prompts"),
        );
    }
    div().flex().flex_col().min_w_0().child(line).when_some(
        value.description.clone(),
        |row, description| {
            row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .text_color(muted)
                    .child(description),
            )
        },
    )
}
