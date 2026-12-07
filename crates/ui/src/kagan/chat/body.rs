use gpui_kit::base::SelectableText;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{PlanEntry, PlanStatus};

use crate::kagan::chat::ChatView;
use crate::kagan::chat::kind;
use crate::kagan::chat::part::ToolRow;
use crate::theme::{
    Tone, TypeScale as _, added, quiet_ink, terminal_color, terminal_selection, type_mono,
};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::WorkKind;

const OUTPUT_LINES: usize = 40;
const ARG_LINES: usize = 3;
const BODY_MAX: f32 = 240.;

pub(super) fn work_body(
    row: u64,
    tool: &ToolRow,
    kind: &WorkKind,
    weak: &WeakEntity<ChatView>,
    cx: &mut App,
) -> impl IntoElement {
    let more = weak
        .read_with(cx, |this, _| this.more.contains(&row))
        .unwrap_or(false);
    let output = match kind {
        WorkKind::Execute => terminal_out(row, tool.call.output.as_deref(), tool.running(), cx),
        WorkKind::Edit | WorkKind::Delete | WorkKind::Move => {
            diff_out(row, tool, tool.call.output.as_deref(), cx)
        }
        WorkKind::Think => thought_text(row, tool.call.output.as_deref().unwrap_or_default(), cx),
        WorkKind::Mcp { .. } => mcp_out(row, tool, cx),
        _ => plain_out(row, tool.call.output.as_deref(), cx),
    };
    let link = match kind {
        WorkKind::Edit | WorkKind::Delete | WorkKind::Move => review_link(row, tool, weak, cx),
        WorkKind::Skill { .. } => Some(skill_link(row)),
        _ => None,
    };
    let args = matches!(
        kind,
        WorkKind::Read
            | WorkKind::Search
            | WorkKind::Fetch
            | WorkKind::Mcp { .. }
            | WorkKind::Skill { .. }
            | WorkKind::Think
            | WorkKind::Other
    )
    .then(|| args(tool, more, row, weak, cx))
    .flatten();
    let command = matches!(kind, WorkKind::Execute)
        .then(|| command_out(row, tool, cx))
        .flatten();
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-work-body-{row}").into(),
        ))
        .py(px(2.))
        .gap(px(4.))
        .flex()
        .flex_col()
        .min_w_0()
        .children(command)
        .children(args)
        .children(output)
        .children(link)
        .ui_container()
}

fn review_link(
    row: u64,
    tool: &ToolRow,
    weak: &WeakEntity<ChatView>,
    cx: &mut App,
) -> Option<AnyElement> {
    if !tool.call.diff.is_empty() && tool.running() {
        return None;
    }
    let path = tool.call.diff.first()?.path.clone();
    let kagan = weak.read_with(cx, |this, _| this.kagan.clone()).ok()?;
    Some(link(row, "review", "Open in review", move |window, cx| {
        _ = kagan.update(cx, |kagan, cx| {
            kagan.open_review(path.clone(), window, cx);
        });
    }))
}

fn skill_link(row: u64) -> AnyElement {
    link(row, "skill", "Open skill", |_, cx| {
        _ = crate::kagan::show_skills(cx);
    })
}

fn link(
    row: u64,
    name: &'static str,
    label: &'static str,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = format!("chat-link-{name}-{row}");
    div()
        .id(gpui_kit::ElementId::Name(id.clone().into()))
        .ui_observe_as(Facts::button(label))
        .child(
            Button::new(SharedString::from(format!("{id}-button")))
                .small()
                .ghost()
                .label(label)
                .on_click(move |_, window, cx| action(window, cx)),
        )
        .into_any_element()
}

fn mcp_out(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
    let output = tool.call.output.as_deref()?;
    let items = serde_json::from_str::<serde_json::Value>(output)
        .ok()
        .and_then(|value| {
            let list = match &value {
                serde_json::Value::Array(items) => Some(items),
                serde_json::Value::Object(map) => {
                    map.get("items").and_then(serde_json::Value::as_array)
                }
                _ => None,
            };
            list.map(Vec::len)
        });
    let count = items.map(|items| {
        let id = format!("chat-items-{row}");
        div()
            .id(gpui_kit::ElementId::Name(id.into()))
            .ui_observe_as(Facts::button(format!(
                "{items} {}",
                if items == 1 { "item" } else { "items" }
            )))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(format!(
                "{items} {}",
                if items == 1 { "item" } else { "items" }
            ))
            .into_any_element()
    });
    let text = plain_out(row, Some(output), cx);
    match (count, text) {
        (None, None) => None,
        (count, text) => Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(count)
                .children(text)
                .into_any_element(),
        ),
    }
}

pub(super) fn thought_body(row: u64, text: &str, cx: &mut App) -> impl IntoElement {
    // The scroll area needs its own id: the kit keys one scroll handle per element id, so a
    // shared call site would share one offset between every thought.
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-thought-body-{row}").into(),
        ))
        .ui_container()
        .child(
            div()
                .max_h(px(BODY_MAX))
                .overflow_y_scrollbar()
                .id(gpui_kit::ElementId::Name(
                    format!("chat-thought-{row}-scroll").into(),
                ))
                .type_body(cx)
                .line_height(gpui_kit::relative(1.5))
                .text_color(quiet_ink(cx))
                .child(
                    gpui_kit::component::text::TextView::markdown(
                        SharedString::from(format!("chat-thought-md-{row}")),
                        text.to_owned(),
                    )
                    .selection_order(super::order(row, 0, 0)),
                ),
        )
}

pub(super) fn plan_body(row: u64, entries: &[PlanEntry], cx: &mut App) -> impl IntoElement {
    let mut steps: Vec<AnyElement> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let (icon, color, word) = match entry.status {
            PlanStatus::Completed => (
                gpui_kit::assets::IconName::CircleCheck,
                Tone::Done.color(cx),
                "done",
            ),
            PlanStatus::InProgress => (
                gpui_kit::assets::IconName::CircleDot,
                Tone::Busy.color(cx),
                "in progress",
            ),
            PlanStatus::Pending => (
                gpui_kit::assets::IconName::Circle,
                cx.theme().muted_foreground,
                "pending",
            ),
        };
        let mut text = div()
            .type_caption(cx)
            .text_color(cx.theme().foreground)
            .child(entry.text.clone());
        if entry.status == PlanStatus::Completed {
            text = text.line_through().text_color(cx.theme().muted_foreground);
        }
        steps.push(
            div()
                .id(gpui_kit::ElementId::Name(
                    format!("chat-plan-{row}-{index}").into(),
                ))
                .h(px(24.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Icon::new(icon).xsmall().text_color(color))
                .child(text)
                .child(
                    div()
                        .ml_auto()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(word),
                )
                .into_any_element(),
        );
    }
    div()
        .id(gpui_kit::ElementId::Name(
            format!("chat-plan-body-{row}").into(),
        ))
        .py(px(2.))
        .children(steps)
        .ui_container()
}

fn args(
    tool: &ToolRow,
    more: bool,
    row: u64,
    weak: &WeakEntity<ChatView>,
    cx: &mut App,
) -> Option<AnyElement> {
    let entries: Vec<(String, String)> = match tool.call.input.as_ref()? {
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), value_text(value)))
            .collect(),
        other => vec![("input".into(), value_text(other))],
    };
    if entries.is_empty() {
        return None;
    }
    let hidden = entries.len().saturating_sub(ARG_LINES);
    let shown = if more {
        entries.len()
    } else {
        ARG_LINES.min(entries.len())
    };
    let mono = cx.theme().mono_font_family.clone();
    let lines: Vec<AnyElement> = entries
        .iter()
        .take(shown)
        .map(|(key, value)| {
            h_flex()
                .gap(px(6.))
                .type_caption(cx)
                .font_family(mono.clone())
                .child(
                    div()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{key}:")),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(cx.theme().foreground)
                        .child(value.clone()),
                )
                .into_any_element()
        })
        .collect();
    let button = (hidden > 0).then(|| {
        let label = if more {
            "Show less".to_owned()
        } else {
            format!("Show {hidden} more")
        };
        let id = format!("chat-more-{row}");
        let weak = weak.clone();
        let click = move |cx: &mut App| {
            _ = weak.update(cx, |this, cx| this.toggle_more(row, cx));
        };
        div()
            .id(gpui_kit::ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts::button(label.clone()))
            .child(
                Button::new(SharedString::from(format!("{id}-button")))
                    .small()
                    .ghost()
                    .label(label)
                    .on_click(move |_, _, cx| click(cx)),
            )
            .into_any_element()
    });
    Some(
        div()
            .id(gpui_kit::ElementId::Name(format!("chat-args-{row}").into()))
            .py(px(2.))
            .flex()
            .flex_col()
            .children(lines)
            .children(button)
            .into_any_element(),
    )
}

fn value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn output_fact(text: &str, word: &'static str) -> Facts {
    Facts {
        role: gpui_kit::Role::Label,
        value: Some(text.to_owned().into()),
        ..Facts::button(word)
    }
}

// One line of a block: what it says, and the colour a diff gives it.
type Line = (String, Option<Hsla>);

// What a block is, apart from the lines it holds.
#[derive(Clone, Copy)]
struct Block<'a> {
    name: &'a str,
    word: &'static str,
    row: u64,
    // The block's own slot in the row, so a command's lines all come before its output's.
    place: u32,
    // A body the row kept short, so its end says there was more.
    more: bool,
    // A command's output fills with the terminal's colours rather than the window's.
    terminal: bool,
}

// A block states its text as its value and copies the same text, so neither can drift from what
// the person sees. Each line is its own selectable run, in the row's document order, so a drag
// across a block and the rows around it copies what it crossed.
fn output_block(block: Block<'_>, lines: Vec<Line>, text: String, cx: &mut App) -> AnyElement {
    let Block {
        name,
        word,
        row,
        place,
        more,
        terminal,
    } = block;
    let id = gpui_kit::ElementId::Name(name.to_owned().into());
    // A body taller than the block scrolls on its own, and its thumb shows where it is. The
    // scroll area carries its own id so two blocks never share one scroll handle.
    let block = div()
        .max_h(px(BODY_MAX))
        .overflow_y_scrollbar()
        .id(gpui_kit::ElementId::Name(format!("{name}-scroll").into()))
        .px_2()
        .py_1()
        .whitespace_nowrap()
        .rounded(cx.theme().radius)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(type_mono(cx)));
    let block = if terminal {
        block
            .bg(terminal_color(kg_core::Color::Background, cx))
            .text_color(terminal_color(kg_core::Color::Foreground, cx))
    } else {
        block
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
    }
    .children(lines.into_iter().enumerate().map(|(index, (line, color))| {
        let id = gpui_kit::ElementId::Name(format!("{name}-line-{index}").into());
        let run = SelectableText::new(id, line).document_order(super::order(
            row,
            place,
            u32::try_from(index).unwrap_or(u32::MAX),
        ));
        let run = if terminal {
            run.selection_color(terminal_selection(cx))
        } else {
            run
        };
        match color {
            Some(color) => run
                .text_style(gpui_kit::TextStyleRefinement {
                    color: Some(color),
                    ..Default::default()
                })
                .into_any_element(),
            None => run.into_any_element(),
        }
    }))
    .children(more.then(|| {
        div()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child("… (truncated)")
            .into_any_element()
    }))
    .into_any_element();
    div()
        .id(id)
        .group("chat-block")
        .relative()
        .ui_observe_as(output_fact(&text, word))
        .child(block)
        .child(copy_block(name, text, word, cx))
        .into_any_element()
}

// The block's Copy waits for the pointer, like a message's, and sits over the block's top right
// on its own chip so it reads on the terminal's dark fill as well as the quieter one.
fn copy_block(name: &str, text: String, word: &'static str, cx: &mut App) -> AnyElement {
    let id = format!("{name}-copy");
    let label = format!("Copy the {}", word.to_lowercase());
    div()
        .id(gpui_kit::ElementId::Name(id.clone().into()))
        .ui_observe_as(Facts::button(label.clone()))
        .absolute()
        .top(px(2.))
        .right(px(2.))
        .invisible()
        .group_hover("chat-block", gpui_kit::Styled::visible)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .child(
            Button::new(SharedString::from(format!("{id}-button")))
                .small()
                .ghost()
                .icon(gpui_kit::assets::IconName::Copy)
                .tooltip(label)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                }),
        )
        .into_any_element()
}

// A command reads here in full, newlines and all: the row's title is one line, so a heredoc has
// nowhere else to be read.
fn command_out(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
    let command = kind::command(&tool.call)?;
    let lines: Vec<Line> = command
        .lines()
        .map(|line| (line.to_owned(), None))
        .collect();
    Some(output_block(
        Block {
            name: &format!("chat-command-{row}"),
            word: "Command",
            row,
            place: 0,
            more: false,
            terminal: false,
        },
        lines,
        command.to_owned(),
        cx,
    ))
}

fn plain_out(row: u64, output: Option<&str>, cx: &mut App) -> Option<AnyElement> {
    let output = output?;
    let lines: Vec<Line> = kind::unfenced(output)
        .lines()
        .take(OUTPUT_LINES)
        .map(|line| (line.to_owned(), None))
        .collect();
    let text = lines
        .iter()
        .map(|(line, _)| line.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some(output_block(
        Block {
            name: &format!("chat-output-{row}"),
            word: "Output",
            row,
            place: 0,
            more: false,
            terminal: false,
        },
        lines,
        text,
        cx,
    ))
}

fn terminal_out(row: u64, output: Option<&str>, live: bool, cx: &mut App) -> Option<AnyElement> {
    let output = kind::unfenced(output?);
    // A running command shows its newest lines, so the body stays at the bottom as it streams.
    let mut lines: Vec<&str> = if live {
        output.lines().rev().take(OUTPUT_LINES).collect()
    } else {
        output.lines().take(OUTPUT_LINES).collect()
    };
    if live {
        lines.reverse();
    }
    let text = lines.join("\n");
    Some(output_block(
        Block {
            name: &format!("chat-terminal-{row}"),
            word: "Output",
            row,
            place: 1,
            more: false,
            terminal: true,
        },
        lines
            .into_iter()
            .map(|line| (line.to_owned(), None))
            .collect(),
        text,
        cx,
    ))
}

fn thought_text(row: u64, text: &str, cx: &mut App) -> Option<AnyElement> {
    (!text.trim().is_empty()).then(|| thought_body(row, text, cx).into_any_element())
}

fn diff_out(row: u64, tool: &ToolRow, output: Option<&str>, cx: &mut App) -> Option<AnyElement> {
    let Some(body) = tool.diff_body.as_ref() else {
        return plain_out(row, output, cx);
    };
    let foreground = terminal_color(kg_core::Color::Foreground, cx);
    let mut lines: Vec<Line> = Vec::with_capacity(body.lines.len());
    let mut copied = String::new();
    for line in &body.lines {
        let color = if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@")
        {
            cx.theme().muted_foreground
        } else if line.starts_with('+') {
            added(cx)
        } else if line.starts_with('-') {
            Tone::Failed.color(cx)
        } else {
            foreground
        };
        lines.push((line.clone(), Some(color)));
        copied.push_str(line);
        copied.push('\n');
    }
    Some(output_block(
        Block {
            name: &format!("chat-diff-{row}"),
            word: "Diff",
            row,
            place: 0,
            more: body.more,
            terminal: true,
        },
        lines,
        copied,
        cx,
    ))
}
