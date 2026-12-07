//! The card one list draws: its count, its group headers and its rows.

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
use crate::design;
use crate::theme::{TypeScale as _, control_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const ROW: f32 = 28.;
// The rows the card shows before it scrolls.
const ROWS: u8 = 10;
// The list's cap: the rows it shows, which is the frame's less the count line and the inset at
// each end.
const LIST: f32 = ROW * ROWS as f32;
// The lines a capped list holds, for the count line's "shown".
const SHOWN: usize = ROWS as usize;
// The card's own frame leaves at least this much for its rows.
const _: () = assert!(LIST <= option_menu::HEIGHT);
// The agent's hint gives way before the command's name: it is cut at this width.
const HINT: f32 = 160.;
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
        // The rows have one height, so the list's own height is known: they stack to their count,
        // capped at the card's, and the part past the cap scrolls.
        .h(px((f32::from(
            u16::try_from(picker.lines.len()).unwrap_or(u16::MAX),
        ) * ROW)
            .min(LIST)))
        .track_scroll(&picker.scroll)
        .into_any_element()
    };
    let mut children = Vec::new();
    children.extend(count);
    children.push(body);
    Some(option_menu::overlay("chat-picker-overlay", cx, children))
}

// The line over the rows: how many the query leaves, or, with no query, the whole count and how
// many of it the card is showing, so a list cut at the cap never looks complete.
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
        .py_2()
        .px_2()
        .type_small(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// A file list's own line about its folder, under the groups: it keeps the row height the list
// assumes of every line.
fn note(text: &'static str, cx: &App) -> AnyElement {
    div()
        .id("chat-picker-empty")
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .h(px(ROW))
        .w_full()
        .px_2()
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
        .h(px(ROW))
        .w_full()
        .px_2()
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
        .h(px(ROW))
        .w_full()
        .overflow_hidden()
        .px_2()
        .flex()
        .items_center()
        .gap_2()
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
                .max_w(px(HINT))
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
        .px_2()
        .rounded(px(crate::theme::radius_xs(cx)))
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
