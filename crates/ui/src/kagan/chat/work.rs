use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{Role, Timestamp, TurnOutcome, WorkKind};

use crate::design::geometry::chat::LIVE_PREVIEW_INDENT;
use crate::design::{SpaceStep, space};
use crate::kagan::chat::ChatView;
use crate::kagan::chat::body;
use crate::kagan::chat::kind::{self, pick, plural, span_text};
use crate::kagan::chat::part::{GroupState, Row, RowKind, ThoughtRow, ToolRow, ToolStage, TurnRow};
use crate::theme::{Tone, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod row;

pub(super) use row::{chevron, disclosure};

use row::{Face, Fold, body_indent, face, state_of};

pub(super) fn named(part: &'static str, id: impl std::fmt::Display) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("chat-{part}-{id}").into())
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    open: bool,
    live: bool,
    rail: bool,
    indent: f32,
    // The clock this frame draws at, while the thread can still answer: a running step has no end
    // event yet, so its time counts to now.
    now: Option<Timestamp>,
}

// One match for a row, wherever it is drawn: the transcript's top level, or inside a fold.
pub(super) fn row_element(
    row: &Row,
    open: bool,
    live: bool,
    indent: f32,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let now = weak
        .read_with(cx, ChatView::running)
        .unwrap_or(false)
        .then(|| kg_core::Workspace::global(cx).read(cx).clock_now(cx));
    let at = cx.background_executor().now();
    let settle = matches!(&row.kind, RowKind::Work(_) | RowKind::Thought(_))
        && weak
            .read_with(cx, |this, _| this.transcript.settling(row.id, at))
            .unwrap_or(false);
    let frame = Frame {
        open,
        live,
        rail: indent == 0.,
        indent,
        now,
    };
    match &row.kind {
        RowKind::Message {
            role,
            text,
            attachments,
            at,
            ending,
            ..
        } => {
            if weak
                .read_with(cx, |this, _| this.editing_sent_seq())
                .ok()
                .flatten()
                == Some(row.id)
            {
                return ChatView::draw_sent_editor(weak, row.id, window, cx);
            }
            let focus = crate::kagan::tab_stop(window, cx, named("message", row.id));
            _ = weak.update(cx, |this, _| {
                this.message_focus.insert(row.id, focus.clone())
            });
            let Ok((who, thread, kagan)) = weak.read_with(cx, |this, cx| {
                (
                    ChatView::who(this, cx),
                    this.thread.clone(),
                    this.kagan.clone(),
                )
            }) else {
                return div().into_any_element();
            };
            let menu = weak
                .read_with(cx, |this, cx| {
                    super::message::Menu::of(this, weak, row.id, *role, text.clone(), cx)
                })
                .unwrap_or_else(|_| {
                    super::message::Menu::none(weak.clone(), row.id, *role, text.clone())
                });
            super::message_view(
                super::message::Said {
                    id: row.id,
                    role: *role,
                    text,
                    attachments,
                    at: *at,
                    who: if *role == Role::User { "You" } else { &who },
                    thread: &thread,
                    ending: *ending,
                    kagan: &kagan,
                },
                menu,
                focus,
                weak.read_with(cx, |this, _| this.row_width).ok().flatten(),
                window,
                cx,
            )
        }
        RowKind::Thought(thought) => thought_row(row, thought, frame, settle, weak, window, cx),
        RowKind::Work(tool) => work_row(row, tool, frame, settle, weak, window, cx),
        RowKind::Bundle(members) => bundle_row(row, members, frame, weak, window, cx),
        RowKind::Notice(text) => super::notice_view(row.id, text, cx),
        RowKind::Turn(turn) => turn_row(row, turn, frame, weak, window, cx),
    }
}

pub(super) fn work_row(
    row: &Row,
    tool: &ToolRow,
    frame: Frame,
    settle: bool,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let kind = kind::of(&tool.call);
    let stage = tool.stage();
    let active = frame.live && stage == ToolStage::Running;
    let stage = if stage == ToolStage::Running && !frame.live {
        ToolStage::Settled
    } else {
        stage
    };
    let folder = weak.read_with(cx, ChatView::folder).ok().flatten();
    let body = frame
        .open
        .then(|| body::work_body(row.id, tool, &kind, folder.as_deref(), weak, window, cx))
        .map(IntoElement::into_any_element);
    let title = kind::title(&kind, &tool.call, folder.as_deref());
    let full = kind::title(&kind, &tool.call, None);
    let tip = full.filter(|full| Some(full) != title.as_ref());
    let tone = match (tool.failed(), stage) {
        (true, _) => Tone::Failed,
        (false, ToolStage::Waiting) => Tone::Waiting,
        (false, ToolStage::Running) => Tone::Busy,
        (false, ToolStage::Settled) => Tone::Done,
    };
    let label = kind::label(&kind, &tool.call, stage);
    let drawn = title
        .as_deref()
        .is_none_or(|title| !kind::leads_with_verb(title, &kind))
        .then(|| label.clone());
    let face = face(
        Face {
            id: named("work", row.id),
            key: row.key(),
            icon: kind::icon(&kind),
            kind: label,
            label: drawn,
            title,
            tip,
            name: kind::name(&kind, &tool.call),
            title_mono: kind::mono_title(&kind),
            badge: kind::badge(&kind),
            meta: kind::meta(&kind, tool, frame.now.filter(|_| active)),
            icons: Vec::new(),
            word: kind.word(),
            fold: Fold::of(kind::has_body(&kind, tool), frame.open),
            tone,
            state: state_of(tone),
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            settle,
            indent: frame.indent,
            body,
        },
        weak,
        window,
        cx,
    );
    match active.then(|| live_preview(row.id, tool, cx)).flatten() {
        Some(preview) => div().child(face).child(preview).into_any_element(),
        None => face,
    }
}

fn live_preview(row: u64, tool: &ToolRow, cx: &mut App) -> Option<AnyElement> {
    if !tool.running() || kind::of(&tool.call) != WorkKind::Execute {
        return None;
    }
    let lines: Vec<&str> = kind::unfenced(tool.call.output.as_deref()?)
        .lines()
        .rev()
        .take(3)
        .collect();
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
            .pl(px(LIVE_PREVIEW_INDENT))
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
    settle: bool,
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
    let tone = if frame.live { Tone::Busy } else { Tone::Done };
    face(
        Face {
            id: named("thought", row.id),
            key: row.key(),
            icon: IconName::Brain,
            kind: label.clone(),
            label: Some(label),
            title: None,
            tip: None,
            name: None,
            title_mono: false,
            badge: None,
            meta: None,
            icons: Vec::new(),
            word: "thought",
            fold: Fold::of(!thought.text.is_empty(), frame.open),
            tone,
            state: state_of(tone),
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            settle,
            indent: frame.indent,
            body,
        },
        weak,
        window,
        cx,
    )
}

pub(super) fn bundle_row(
    row: &Row,
    members: &[Rc<Row>],
    frame: Frame,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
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
    let explored = explored(members);
    let inner = frame.open.then(|| {
        members_under(
            members,
            false,
            frame.live,
            frame.indent + body_indent(frame.rail),
            weak,
            window,
            cx,
        )
    });
    face(
        Face {
            id: named("bundle", row.id),
            key: row.key(),
            icon: IconName::Layers,
            kind: explored.clone(),
            label: Some(explored),
            title: None,
            tip: None,
            name: None,
            title_mono: false,
            badge: None,
            meta: span,
            icons,
            word: "bundle",
            fold: Fold::of(!members.is_empty(), frame.open),
            tone: Tone::Done,
            state: None,
            weight: FontWeight::NORMAL,
            rail: frame.rail,
            settle: false,
            indent: frame.indent,
            body: inner,
        },
        weak,
        window,
        cx,
    )
}

// One line for a run of looking work: `Explored 3 files, searched 2 times`.
fn explored(members: &[Rc<Row>]) -> String {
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
    words.join(", ")
}

// The step the open turn is on: the verb it is doing and what it names, short for one line.
fn current(members: &[Rc<Row>], folder: Option<&Path>) -> Option<String> {
    match &members.last()?.kind {
        RowKind::Work(tool) => Some(match kind::step(&tool.call, folder) {
            (label, Some(title)) => format!("{label} {title}"),
            (label, None) => label,
        }),
        RowKind::Thought(_) => Some("Thinking…".to_owned()),
        RowKind::Bundle(inner) => Some(explored(inner)),
        _ => None,
    }
}

pub(super) fn turn_row(
    row: &Row,
    turn: &TurnRow,
    frame: Frame,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let TurnRow {
        from,
        to,
        state,
        members,
    } = turn;
    let folder = weak.read_with(cx, ChatView::folder).ok().flatten();
    // The group works only while its thread can still answer: a turn whose thread stopped before
    // its own end event, because kagan quit, is over and reads `stopped`. A group the turn's
    // message rows follow is still its turn's, so the thread's own state settles it.
    let running = matches!(state, GroupState::Open)
        && weak.read_with(cx, ChatView::running).unwrap_or_default();
    let state = match state {
        GroupState::Open if !running => GroupState::Ended(TurnOutcome::Interrupted),
        state => *state,
    };
    let live = state == GroupState::Open;
    // A live group counts to now; a finished one keeps the time its turn took.
    let to = frame.now.filter(|_| live).map_or(*to, |now| (*to).max(now));
    let span = span_text(kind::span_of(*from, to));
    let steps = members.len();
    // Running and done read as the same group: the live row says what it is doing, and the fold
    // says what it did.
    let label = match state {
        GroupState::Open => format!("Working · {steps} {}", plural(steps, "step", "steps")),
        GroupState::RunEnded | GroupState::Ended(TurnOutcome::Completed) => format!(
            "Worked for {span} · {steps} {}",
            plural(steps, "step", "steps")
        ),
        GroupState::Ended(TurnOutcome::Failed) => format!("Worked for {span} ·"),
        GroupState::Ended(TurnOutcome::Interrupted) => format!("Worked for {span} · stopped"),
    };
    let tone = match state {
        GroupState::Open => Tone::Busy,
        GroupState::Ended(TurnOutcome::Failed) => Tone::Failed,
        GroupState::RunEnded | GroupState::Ended(_) => Tone::Done,
    };
    // The failure that ended the turn keeps its body open inside the open fold.
    let failed = state == GroupState::Ended(TurnOutcome::Failed);
    let body = frame.open.then(|| {
        members_under(
            members,
            failed,
            live,
            frame.indent + body_indent(frame.rail),
            weak,
            window,
            cx,
        )
    });
    face(
        Face {
            id: named("turn", row.id),
            key: row.key(),
            icon: IconName::Footprints,
            kind: label.clone(),
            label: Some(label),
            title: live.then(|| current(members, folder.as_deref())).flatten(),
            tip: None,
            name: None,
            title_mono: false,
            badge: None,
            // The live row carries the time the turn has taken; the fold's span is in its label.
            meta: live.then_some(span),
            icons: Vec::new(),
            word: "turn",
            fold: Fold::of(!members.is_empty(), frame.open),
            tone,
            state: if live { None } else { state_of(tone) },
            weight: FontWeight::MEDIUM,
            rail: true,
            settle: false,
            indent: frame.indent,
            body,
        },
        weak,
        window,
        cx,
    )
}

fn members_under(
    members: &[Rc<Row>],
    failed_turn: bool,
    live: bool,
    indent: f32,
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
            let active = live
                && matches!(&member.kind, RowKind::Work(tool) if tool.stage() == ToolStage::Running);
            row_element(member, open, active, indent, weak, window, cx)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(space(SpaceStep::Xs, cx)))
        .children(children)
        .into_any_element()
}
