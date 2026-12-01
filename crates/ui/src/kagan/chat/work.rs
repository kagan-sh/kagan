use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};
use kg_domain::{Role, Timestamp, TurnOutcome, WorkKind};
use std::rc::Rc;

use crate::kagan::chat::ChatView;
use crate::kagan::chat::body;
use crate::kagan::chat::kind::{self, pick, plural, span_text};
use crate::kagan::chat::part::{Row, RowKey, RowKind, ThoughtRow, ToolRow, ToolStage, TurnRow};
use crate::theme::{Tone, TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn named(part: &'static str, id: impl std::fmt::Display) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("chat-{part}-{id}").into())
}

// How one row is drawn right now: whether its body shows, whether it is the live one, and
// whether its body hangs off a rail of its own.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    open: bool,
    live: bool,
    rail: bool,
}

// One match for a row, wherever it is drawn: the transcript's top level, or inside a fold.
pub(super) fn row_element(
    row: &Row,
    open: bool,
    live: bool,
    indented: bool,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let frame = Frame {
        open,
        live,
        rail: !indented,
    };
    match &row.kind {
        RowKind::Message { role, text, at, .. } => {
            let who = weak
                .read_with(cx, ChatView::who)
                .unwrap_or_else(|_| "Agent".into());
            super::message_view(
                row.id,
                *role,
                text,
                *at,
                if *role == Role::User { "You" } else { &who },
                cx,
            )
        }
        RowKind::Thought(thought) => thought_row(row, thought, frame, weak, window, cx),
        RowKind::Work(tool) => work_row(row, tool, frame, weak, window, cx),
        RowKind::Bundle(members) => bundle_row(row, members, frame, weak, window, cx),
        RowKind::Notice(text) => super::notice_view(row.id, text, cx),
        RowKind::Turn(turn) => turn_row(row, turn, open, weak, window, cx),
    }
}

pub(super) fn work_row(
    row: &Row,
    tool: &ToolRow,
    frame: Frame,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let kind = kind::of(&tool.call);
    let stage = tool.stage();
    let body = frame
        .open
        .then(|| body::work_body(row.id, tool, &kind, weak, cx))
        .map(IntoElement::into_any_element);
    let face = face(
        Face {
            id: named("work", row.id),
            key: row.key(),
            icon: kind::icon(&kind),
            label: kind::label(&kind, stage),
            title: kind::title(&kind, &tool.call),
            title_mono: kind::mono_title(&kind),
            badge: kind::badge(&kind),
            meta: kind::meta(&kind, tool),
            icons: Vec::new(),
            word: kind.word(),
            fold: Fold::of(kind::has_body(&kind, tool), frame.open),
            tone: match (tool.failed(), stage) {
                (true, _) => Tone::Failed,
                (false, ToolStage::Waiting) => Tone::Waiting,
                (false, ToolStage::Running) => Tone::Busy,
                (false, ToolStage::Settled) => Tone::Done,
            },
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            body,
        },
        weak,
        window,
        cx,
    );
    match live_preview(row.id, tool, cx) {
        Some(preview) => div().child(face).child(preview).into_any_element(),
        None => face,
    }
}

fn live_preview(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
    if !tool.running() || kind::of(&tool.call) != WorkKind::Execute {
        return None;
    }
    let lines: Vec<&str> = tool.call.output.as_deref()?.lines().rev().take(3).collect();
    if lines.is_empty() {
        return None;
    }
    let mut lines = lines;
    lines.reverse();
    let text = lines.join("\n");
    Some(
        div()
            .id(gpui_kit::ElementId::Name(
                format!("chat-preview-{row}").into(),
            ))
            .ui_observe_as(Facts {
                role: gpui_kit::Role::Label,
                value: Some(text.clone().into()),
                ..Facts::button("Preview")
            })
            .pl(px(28.))
            .font_family(cx.theme().mono_font_family.clone())
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .children(lines.into_iter().map(|line| {
                div()
                    .whitespace_nowrap()
                    .child(SharedString::from(line.to_owned()))
            }))
            .into_any_element(),
    )
}

pub(super) fn thought_row(
    row: &Row,
    thought: &ThoughtRow,
    frame: Frame,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let label = if frame.live {
        "Thinking…".to_owned()
    } else {
        format!(
            "Thought for {}",
            span_text(kind::span_of(thought.from, thought.to))
        )
    };
    let body = frame
        .open
        .then(|| body::thought_body(row.id, &thought.text, cx))
        .map(IntoElement::into_any_element);
    face(
        Face {
            id: named("thought", row.id),
            key: row.key(),
            icon: IconName::Brain,
            label,
            title: None,
            title_mono: false,
            badge: None,
            meta: None,
            icons: Vec::new(),
            word: "thought",
            fold: Fold::of(!thought.text.is_empty(), frame.open),
            tone: if frame.live { Tone::Busy } else { Tone::Done },
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            body,
        },
        weak,
        window,
        cx,
    )
}

pub(super) fn bundle_row(
    row: &Row,
    members: &[Row],
    frame: Frame,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (files, searches, pages) = members.iter().fold((0, 0, 0), |counts, member| {
        let RowKind::Work(tool) = &member.kind else {
            return counts;
        };
        match kind::of(&tool.call) {
            WorkKind::Read => (counts.0 + 1, counts.1, counts.2),
            WorkKind::Search => (counts.0, counts.1 + 1, counts.2),
            WorkKind::Fetch => (counts.0, counts.1, counts.2 + 1),
            _ => counts,
        }
    });
    let mut words = Vec::new();
    if files > 0 {
        words.push(format!(
            "Explored {files} {}",
            plural(files, "file", "files")
        ));
    }
    if searches > 0 {
        words.push(format!(
            "searched {searches} {}",
            plural(searches, "time", "times")
        ));
    }
    if pages > 0 {
        words.push(format!(
            "fetched {pages} {}",
            plural(pages, "page", "pages")
        ));
    }
    let span = members
        .iter()
        .filter_map(|member| match &member.kind {
            RowKind::Work(tool) => Some((tool.from, tool.to)),
            _ => None,
        })
        .fold(None::<(Timestamp, Timestamp)>, |seen, (from, to)| {
            Some(match seen {
                Some((start, end)) => (start.min(from), end.max(to)),
                None => (from, to),
            })
        })
        .map(|(from, to)| span_text(kind::span_of(from, to)));
    let icons: Vec<AnyElement> = members
        .iter()
        .filter_map(|member| match &member.kind {
            RowKind::Work(tool) => Some(
                Icon::new(kind::icon(&kind::of(&tool.call)))
                    .xsmall()
                    .text_color(cx.theme().muted_foreground)
                    .into_any_element(),
            ),
            _ => None,
        })
        .collect();
    let inner = frame
        .open
        .then(|| members_under(members, false, weak, window, cx));
    face(
        Face {
            id: named("bundle", row.id),
            key: row.key(),
            icon: IconName::Layers,
            label: words.join(", "),
            title: None,
            title_mono: false,
            badge: None,
            meta: span,
            icons,
            word: "bundle",
            fold: Fold::of(!members.is_empty(), frame.open),
            tone: Tone::Done,
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            body: inner,
        },
        weak,
        window,
        cx,
    )
}

pub(super) fn turn_row(
    row: &Row,
    turn: &TurnRow,
    open: bool,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let TurnRow {
        from,
        to,
        outcome,
        members,
    } = turn;
    let span = span_text(kind::span_of(*from, *to));
    // The failed word comes from the row's own tone, so the label stops at its separator.
    let label = if *outcome == TurnOutcome::Failed {
        format!("Worked for {span} ·")
    } else {
        let steps = members.len();
        format!(
            "Worked for {span} · {steps} {}",
            plural(steps, "step", "steps")
        )
    };
    // The failure that ended the turn keeps its body open inside the open fold.
    let body =
        open.then(|| members_under(members, *outcome == TurnOutcome::Failed, weak, window, cx));
    face(
        Face {
            id: named("turn", row.id),
            key: row.key(),
            icon: IconName::Footprints,
            label,
            title: None,
            title_mono: false,
            badge: None,
            meta: None,
            icons: Vec::new(),
            word: "turn",
            fold: Fold::of(!members.is_empty(), open),
            tone: if *outcome == TurnOutcome::Failed {
                Tone::Failed
            } else {
                Tone::Done
            },
            weight: FontWeight::MEDIUM,
            rail: true,
            body,
        },
        weak,
        window,
        cx,
    )
}

fn members_under(
    members: &[Row],
    failed_turn: bool,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let children: Vec<AnyElement> = members
        .iter()
        .map(|member| {
            let chosen = weak
                .read_with(cx, |this, _| this.transcript.member_choice(member.key()))
                .ok()
                .flatten();
            let failed = matches!(&member.kind, RowKind::Work(tool) if tool.failed());
            let open = chosen.unwrap_or(failed_turn && failed);
            row_element(member, open, false, true, weak, window, cx)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(children)
        .into_any_element()
}

struct Face {
    id: gpui_kit::ElementId,
    key: RowKey,
    icon: IconName,
    label: String,
    title: Option<String>,
    title_mono: bool,
    badge: Option<String>,
    meta: Option<String>,
    icons: Vec<AnyElement>,
    word: &'static str,
    fold: Fold,
    tone: Tone,
    weight: FontWeight,
    // A body hangs off one 1 px rail under its own header. A row already inside a fold draws no
    // second rail, so the transcript never stacks rails level after level.
    rail: bool,
    body: Option<AnyElement>,
}

// What a row's body is doing: nothing to show, folded away, or open.
#[derive(Clone, Copy)]
enum Fold {
    None,
    Closed,
    Open,
}

impl Fold {
    fn of(expandable: bool, open: bool) -> Self {
        match (expandable, open) {
            (false, _) => Self::None,
            (true, true) => Self::Open,
            (true, false) => Self::Closed,
        }
    }

    fn open(self) -> bool {
        matches!(self, Self::Open)
    }

    fn expandable(self) -> bool {
        !matches!(self, Self::None)
    }
}

fn face(
    mut face: Face,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(window, cx, face.id.clone());
    let toggle: Rc<dyn Fn(&mut App)> = {
        let weak = weak.clone();
        let key = face.key;
        Rc::new(move |cx| {
            _ = weak.update(cx, |this, cx| this.toggle(key, cx));
        })
    };
    let body = face.body.take();
    let rail = face.rail;
    let line = line(face, &focus, toggle, cx);
    div()
        .child(line)
        .when_some(body, |row, body| {
            row.child(
                div()
                    .pt(px(6.))
                    .when(rail, |body| {
                        body.ml(px(10.))
                            .pl(px(12.))
                            .border_l_1()
                            .border_color(cx.theme().border)
                    })
                    .when(!rail, |body| body.pl(px(12.)))
                    .child(body),
            )
        })
        .into_any_element()
}

fn line(
    face: Face,
    focus: &gpui_kit::FocusHandle,
    toggle: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) -> impl IntoElement {
    // Nothing depends on colour: a running or failed row carries its status as a word too.
    let word = matches!(face.tone, Tone::Busy | Tone::Failed).then(|| face.tone.word());
    let name = face.title.as_ref().map_or_else(
        || face.label.clone(),
        |title| format!("{} {}", face.label, title),
    );
    let name = match word {
        Some(word) => format!("{name} {word}"),
        None => name,
    };
    let value = format!(
        "{} · {}",
        pick(face.fold.open(), "expanded", "collapsed"),
        face.tone.word()
    );
    let tooltip = face.title.clone();
    let id = face.id.clone();
    let expandable = face.fold.expandable();
    let toggle: Rc<dyn Fn(&mut App)> = if expandable { toggle } else { Rc::new(|_| {}) };
    let hint = SharedString::from(face.word);
    let row = disclosure(id, focus, face.fold.open(), expandable, toggle, cx);
    content(row, face, cx)
        .ui_observe_as(Facts {
            role: gpui_kit::Role::Button,
            name: name.into(),
            value: Some(value.into()),
            disabled: false,
            selected: None,
            focus: Some(focus.clone()),
            hint: Some(hint),
        })
        .tab_stop(expandable)
        .h(px(row_height(cx)))
        .flex()
        .items_center()
        .gap_2()
        .pr_2()
        .rounded(cx.theme().radius)
        .when_some(tooltip, |line, tip| {
            line.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
}

pub(super) fn disclosure(
    id: ElementId,
    focus: &FocusHandle,
    open: bool,
    has_body: bool,
    toggle: Rc<dyn Fn(&mut App)>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let muted = cx.theme().muted_foreground;
    let chevron = if has_body {
        Icon::new(if open {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        })
        .xsmall()
        .text_color(muted)
        .into_any_element()
    } else {
        div().w(px(12.)).flex_none().into_any_element()
    };
    let on_key = toggle.clone();
    div()
        .id(id)
        .track_focus(focus)
        .hover(|row| row.bg(cx.theme().list_hover))
        .focus_visible(|row| row.border_1().border_color(cx.theme().ring))
        .on_click(move |_, _, cx| toggle(cx))
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                on_key(cx);
            }
        })
        .child(chevron)
}

fn content(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    face: Face,
    cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let label_color = match (face.tone, face.fold.open()) {
        (Tone::Failed, _) => Tone::Failed.color(cx),
        (Tone::Busy, _) => Tone::Busy.color(cx),
        (_, true) => foreground,
        _ => muted,
    };
    let mut line = row.child(
        div()
            .w(px(16.))
            .flex()
            .justify_center()
            .child(Icon::new(face.icon).xsmall().text_color(muted)),
    );
    if matches!(face.tone, Tone::Busy | Tone::Waiting | Tone::Failed) {
        line = line.child(div().flex_none().child(face.tone.mark(cx)));
    }
    line = line.child(
        div()
            .type_body(cx)
            .font_weight(face.weight)
            .whitespace_nowrap()
            .text_color(label_color)
            .child(face.label),
    );
    if matches!(face.tone, Tone::Busy | Tone::Failed) {
        line = line.child(
            div()
                .flex_none()
                .type_caption(cx)
                .text_color(face.tone.color(cx))
                .child(face.tone.word()),
        );
    }
    if let Some(text) = face.title {
        let title = div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_color(foreground)
            .child(text);
        let title = if face.title_mono {
            title
                .font_family(cx.theme().mono_font_family.clone())
                .type_small(cx)
        } else {
            title.type_small(cx)
        };
        line = line.child(title);
    }
    if let Some(badge) = face.badge {
        line = line.child(
            div()
                .flex_none()
                .h(px(16.))
                .px(px(4.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .border_color(cx.theme().border)
                .type_caption(cx)
                .text_color(muted)
                .child(badge),
        );
    }
    if !face.icons.is_empty() {
        line = line.child(div().flex().flex_none().gap(px(2.)).children(face.icons));
    }
    if let Some(meta) = face.meta {
        line = line.child(
            div()
                .ml_auto()
                .pl(px(12.))
                .flex_none()
                .whitespace_nowrap()
                .type_caption(cx)
                .text_color(muted)
                .child(meta),
        );
    }
    line
}
