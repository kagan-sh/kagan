use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px,
    uniform_list,
};

use super::super::{ChatView, option_menu};
use super::{Choice, Kind, Line, Picker, Trigger};
use crate::design::{self, SpaceStep, control_height, geometry::composer as geo, radius, space};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const SHOWN: usize = geo::PICKER_ROWS as usize;
const NO_COMMAND: &str = "No command matches.";
const NO_FILE: &str = "No file matches.";

pub(crate) fn card(
    view: &ChatView,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let picker = view.picker.as_ref()?;
    let count =
        (!picker.search.query.is_empty() || picker.lines.len() > SHOWN).then(|| count(picker, cx));
    let body = if picker.lines.is_empty() {
        let text = match picker.trigger {
            Trigger::Command if picker.search.all.is_empty() => "This agent offers no commands.",
            Trigger::Command => NO_COMMAND,
            Trigger::File => NO_FILE,
        };
        nothing(text, cx)
    } else {
        let rows = weak.clone();
        uniform_list(
            "chat-picker-list",
            picker.lines.len(),
            move |range, _window, cx| {
                range
                    .filter_map(|index| {
                        let (line, choice, selected) = rows
                            .read_with(cx, |view, _| view.picker_line(index))
                            .ok()??;
                        Some(match (line, choice) {
                            (Line::Header(group), _) => header(group, cx),
                            (Line::Note(text), _) => note(text, cx),
                            (Line::Row(index), Some(choice)) => {
                                row(&choice, selected, index, &rows, cx)
                            }
                            (Line::Row(_), None) => return None,
                        })
                    })
                    .collect::<Vec<AnyElement>>()
            },
        )
        .flex_none()
        .h(px((f32::from(
            u16::try_from(picker.lines.len()).unwrap_or(u16::MAX),
        ) * geo::PICKER_ROW)
            .min(geo::PICKER_LIST)))
        .track_scroll(&picker.scroll)
        .into_any_element()
    };
    let mut children = Vec::new();
    children.extend(count);
    children.push(body);
    Some(option_menu::overlay("chat-picker-overlay", cx, children))
}

fn count(picker: &Picker, cx: &App) -> AnyElement {
    let text = if picker.search.query.is_empty() {
        let shown = picker
            .lines
            .iter()
            .take(SHOWN)
            .filter(|line| matches!(line, Line::Row(_)))
            .count();
        let noun = match picker.trigger {
            Trigger::Command => "commands",
            Trigger::File => "mentions",
        };
        format!("{} {noun}, {shown} shown", picker.search.all.len())
    } else {
        format!(
            "{} of {}",
            picker.search.matches.len(),
            picker.search.all.len()
        )
    };
    option_menu::count_line("chat-picker-count", "Count", text, cx)
}

fn nothing(text: &'static str, cx: &App) -> AnyElement {
    div()
        .id("chat-picker-empty")
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .py(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// Keeps the uniform_list row height assumed of every line.
fn note(text: &'static str, cx: &App) -> AnyElement {
    div()
        .id("chat-picker-empty")
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .h(px(geo::PICKER_ROW))
        .w_full()
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn header(group: &'static str, cx: &App) -> AnyElement {
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-picker-group-{}", group.to_lowercase()).into(),
        ))
        .ui_observe_as(Facts::label(group.to_owned(), group.to_owned()))
        .h(px(geo::PICKER_ROW))
        .w_full()
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .type_caption(cx)
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(group)
        .into_any_element()
}

fn row(
    choice: &Choice,
    selected: bool,
    index: usize,
    weak: &WeakEntity<ChatView>,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let label = SharedString::from(choice.label.clone());
    let mut tip = choice.label.clone();
    for part in [&choice.detail, &choice.hint].into_iter().flatten() {
        tip.push_str(" · ");
        tip.push_str(part);
    }
    let clicked = weak.clone();
    let observed = choice.label.clone();
    let name = choice.label.clone();
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-{}-row-{}", choice.kind.prefix(), choice.key).into(),
        ))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .h(px(geo::PICKER_ROW))
        .w_full()
        .overflow_hidden()
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .when(selected, |row| row.bg(cx.theme().sidebar_accent))
        .when(!selected, |row| {
            row.hover(|row| row.bg(cx.theme().list_hover))
        })
        .on_click(move |_, window, cx| {
            _ = clicked.update(cx, |this, cx| this.pick_index(index, window, cx));
        })
        .child(Icon::new(choice.kind.icon()).xsmall().text_color(muted))
        .child(
            div()
                .id(gpui_kit::ElementId::Name(
                    format!("chat-{}-name-{}", choice.kind.prefix(), choice.key).into(),
                ))
                .ui_observe_as(Facts::label(name.clone(), name))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .children(choice.detail.clone().map(|detail| {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .text_color(muted)
                .child(detail)
        }))
        .when(choice.detail.is_none(), |row| row.child(div().flex_1()))
        .children(
            choice
                .badge
                .map(|text| kind_badge(choice.kind, &choice.key, text, selected, cx)),
        )
        .children(choice.hint.clone().map(|hint| {
            div()
                .id(gpui_kit::ElementId::Name(
                    format!("chat-{}-hint-{}", choice.kind.prefix(), choice.key).into(),
                ))
                .ui_observe_as(Facts::label(hint.clone(), hint.clone()))
                // The agent's hint gives way before the command's name: it is cut at PICKER_HINT.
                .max_w(px(geo::PICKER_HINT))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .text_color(muted)
                .child(hint)
        }))
        .children(selected.then(|| {
            design::choice::check(
                format!("chat-{}-check-{}", choice.kind.prefix(), choice.key),
                cx,
            )
        }))
        .ui_observe_as(Facts {
            role: Role::MenuItem,
            selected: Some(selected),
            ..Facts::button(observed)
        })
        .into_any_element()
}

fn kind_badge(kind: Kind, key: &str, text: &'static str, selected: bool, cx: &App) -> AnyElement {
    h_flex()
        .id(gpui_kit::ElementId::Name(
            format!("chat-{}-badge-{key}", kind.prefix()).into(),
        ))
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .flex_none()
        .items_center()
        .h(px(control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        // The picked row is filled with the badge's own token, so the badge takes the window's
        // fill there to keep its pill.
        .bg(if selected {
            cx.theme().background
        } else {
            cx.theme().secondary
        })
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
