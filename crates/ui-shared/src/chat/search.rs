use crate::chat::part::model::{Row, RowKey, RowKind, ToolRow};
use crate::design::geometry::chat as geo;
use crate::design::{IconButton, SpaceStep, space};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use kg_kit::component::input::{Input, InputState};
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use kg_kit::icons::IconName;
use serde_json::Value;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMatch {
    pub row_index: usize,
    pub row_id: u64,
    pub expand: Vec<RowKey>,
}

#[must_use]
pub fn fold_query(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.is_ascii() {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.chars().flat_map(char::to_lowercase).collect()
    }
}

#[must_use]
pub fn find_matches(rows: &[Rc<Row>], query: &str) -> Vec<ChatMatch> {
    let needle = fold_query(query);
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        if let Some(expand) = match_row(row, &needle) {
            matches.push(ChatMatch {
                row_index,
                row_id: row.id,
                expand,
            });
        }
    }
    matches
}

#[must_use]
pub fn narrow_matches(
    rows: &[Rc<Row>],
    previous: &[ChatMatch],
    folded_needle: &str,
) -> Vec<ChatMatch> {
    if folded_needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::with_capacity(previous.len());
    for candidate in previous {
        let Some(row) = rows.get(candidate.row_index) else {
            continue;
        };
        if row.id != candidate.row_id {
            continue;
        }
        if let Some(expand) = match_row(row, folded_needle) {
            matches.push(ChatMatch {
                row_index: candidate.row_index,
                row_id: row.id,
                expand,
            });
        }
    }
    matches
}

#[must_use]
pub fn contains_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let hay = haystack.as_bytes();
        let wanted = needle.as_bytes();
        if wanted.len() > hay.len() {
            return false;
        }
        let first = wanted[0];
        let limit = hay.len() - wanted.len();
        let mut i = 0;
        while i <= limit {
            if hay[i].eq_ignore_ascii_case(&first)
                && hay[i..i + wanted.len()].eq_ignore_ascii_case(wanted)
            {
                return true;
            }
            i += 1;
        }
        false
    } else {
        let folded: String = haystack.chars().flat_map(char::to_lowercase).collect();
        folded.contains(needle)
    }
}

fn json_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::Null => contains_ci("null", needle),
        Value::Bool(flag) => contains_ci(if *flag { "true" } else { "false" }, needle),
        Value::Number(num) => contains_ci(&num.to_string(), needle),
        Value::String(text) => contains_ci(text, needle),
        Value::Array(items) => items.iter().any(|item| json_matches(item, needle)),
        Value::Object(map) => map
            .iter()
            .any(|(key, val)| contains_ci(key, needle) || json_matches(val, needle)),
    }
}

fn tool_matches(tool: &ToolRow, needle: &str) -> bool {
    if tool
        .call
        .title
        .as_deref()
        .is_some_and(|title| contains_ci(title, needle))
    {
        return true;
    }
    if tool
        .call
        .output
        .as_deref()
        .is_some_and(|out| contains_ci(out, needle))
    {
        return true;
    }
    if tool
        .call
        .input
        .as_ref()
        .is_some_and(|input| json_matches(input, needle))
    {
        return true;
    }
    if let Some(body) = tool.diff_body.as_ref()
        && body.files.iter().any(|file| {
            contains_ci(&file.path, needle)
                || file.lines.iter().any(|line| contains_ci(line, needle))
        })
    {
        return true;
    }
    false
}

fn match_row(row: &Row, needle: &str) -> Option<Vec<RowKey>> {
    match &row.kind {
        RowKind::Message { text, .. } => contains_ci(text, needle).then(Vec::new),
        RowKind::Notice(text) => contains_ci(text, needle).then(Vec::new),
        RowKind::Thought(thought) => contains_ci(&thought.text, needle).then(|| vec![row.key()]),
        RowKind::Work(tool) => tool_matches(tool, needle).then(|| vec![row.key()]),
        RowKind::Bundle(members) => match_nested(row.key(), members, needle),
        RowKind::Turn(turn) => match_nested(row.key(), &turn.members, needle),
    }
}

fn match_nested(parent: RowKey, members: &[Rc<Row>], needle: &str) -> Option<Vec<RowKey>> {
    for member in members {
        if let Some(mut inner) = match_row(member, needle) {
            let mut expand = Vec::with_capacity(inner.len() + 1);
            expand.push(parent);
            expand.append(&mut inner);
            return Some(expand);
        }
    }
    None
}

#[derive(Clone, Copy)]
pub struct BarState<'a> {
    pub input: &'a Entity<InputState>,
    pub query_empty: bool,
    pub total: usize,
    pub current: Option<usize>,
    pub loading: bool,
}

#[must_use]
pub fn status_text(
    query_empty: bool,
    total: usize,
    current: Option<usize>,
    loading: bool,
) -> SharedString {
    if query_empty {
        if loading {
            "Loading history…".into()
        } else {
            SharedString::default()
        }
    } else if total == 0 {
        if loading {
            "Loading history…".into()
        } else {
            "No matches".into()
        }
    } else {
        let shown = current.map_or(1, |index| index + 1);
        if loading {
            format!("{shown} of {total} · loading…").into()
        } else {
            format!("{shown} of {total}").into()
        }
    }
}

#[must_use]
pub fn render_bar(
    state: BarState<'_>,
    on_prev: impl Fn(&mut Window, &mut App) + 'static,
    on_next: impl Fn(&mut Window, &mut App) + 'static,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let status = status_text(state.query_empty, state.total, state.current, state.loading);
    let has_matches = state.total > 0;
    h_flex()
        .id("chat-search-bar")
        .ui_container()
        .flex_none()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .px(px(space(SpaceStep::Md, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(
            div()
                .id("chat-search-input")
                .ui_observe_as(Facts::input("Find in thread", state.input, cx))
                .flex_1()
                .max_w(px(geo::SEARCH_BAR_INPUT_MAX))
                .child(
                    Input::new(state.input)
                        .prefix(IconName::Search)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
        .child(
            div()
                .id("chat-search-count")
                .ui_observe_as(Facts::label("Search matches", status.clone()))
                .flex_none()
                .px(px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(status),
        )
        .child(div().flex_1())
        .child(
            div()
                .id("chat-search-prev")
                .ui_observe_as(Facts {
                    disabled: !has_matches,
                    ..Facts::button("Previous match")
                })
                .child(
                    IconButton::new(
                        "chat-search-prev-btn",
                        IconName::ChevronUp,
                        "Previous match",
                    )
                    .when(!has_matches, |button| button.disabled("No matches"))
                    .on_click(move |_, window, cx| on_prev(window, cx)),
                ),
        )
        .child(
            div()
                .id("chat-search-next")
                .ui_observe_as(Facts {
                    disabled: !has_matches,
                    ..Facts::button("Next match")
                })
                .child(
                    IconButton::new("chat-search-next-btn", IconName::ChevronDown, "Next match")
                        .when(!has_matches, |button| button.disabled("No matches"))
                        .on_click(move |_, window, cx| on_next(window, cx)),
                ),
        )
        .child(
            div()
                .id("chat-search-close")
                .ui_observe_as(Facts::button("Close find"))
                .child(
                    IconButton::new("chat-search-close-btn", IconName::Close, "Close find")
                        .on_click(move |_, window, cx| on_close(window, cx)),
                ),
        )
        .into_any_element()
}
