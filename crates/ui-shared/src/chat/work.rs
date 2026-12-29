use super::body;
use super::host::ChatHost;
use super::ids::named;
use super::kind::{self, pick, plural, span_text};
use super::message;
use super::part::model::{GroupState, Row, RowKind, ThoughtRow, ToolRow, ToolStage, TurnRow};
use crate::design::geometry::chat::LIVE_PREVIEW_INDENT;
use crate::design::{SpaceStep, space};
use crate::theme::{Tone, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use kg_domain::{Role, Timestamp, TurnOutcome, WorkKind};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _};
use kg_kit::icons::IconName;
use std::path::Path;
use std::rc::Rc;
mod cut_cache;
mod row;
use row::{Face, Fold, body_indent, face, state_of};
pub use row::{chevron, disclosure};
#[derive(Clone, Copy)]
struct Frame {
    open: bool,
    live: bool,
    rail: bool,
    indent: f32,
    now: Option<Timestamp>,
}
pub fn row_element<H: ChatHost>(
    row: &Row,
    open: bool,
    live: bool,
    indent: f32,
    host: &H,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let now = host.busy(cx).then(|| host.clock_now(cx));
    let settle =
        matches!(&row.kind, RowKind::Work(_) | RowKind::Thought(_)) && host.settling(row.id, cx);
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
            staged,
            ending,
            refs,
            clock,
            ..
        } => {
            if host.editing_sent_seq(cx) == Some(row.id) {
                return host.sent_editor(row.id, window, cx);
            }
            let focus = host.message_focus(row.id, window, cx);
            let who = host.who(cx);
            let host_owned = host.clone();
            message::message_view(
                message::Said {
                    id: row.id,
                    role: *role,
                    text,
                    refs,
                    staged,
                    clock,
                    who: if *role == Role::User { "You" } else { &who },
                    ending: *ending,
                    host: host_owned,
                },
                focus,
                host.row_width(cx),
                window,
                cx,
            )
        }
        RowKind::Thought(thought) => thought_row(row, thought, frame, settle, host, window, cx),
        RowKind::Work(tool) => work_row(row, tool, frame, settle, host, window, cx),
        RowKind::Bundle(members) => bundle_row(row, members, frame, host, window, cx),
        RowKind::Notice(text) => message::notice_view(row.id, text, cx),
        RowKind::Turn(turn) => turn_row(row, turn, frame, host, window, cx),
    }
}
fn work_row<H: ChatHost>(
    row: &Row,
    tool: &ToolRow,
    frame: Frame,
    settle: bool,
    host: &H,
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
    let folder = host.folder(cx);
    let body = frame
        .open
        .then(|| body::work_body(row.id, tool, &kind, folder.as_deref(), host, window, cx))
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
        host,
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
            .id(gpui::ElementId::Name(format!("chat-preview-{row}").into()))
            .ui_observe_as(Facts {
                role: gpui::Role::Label,
                value: Some(text.into()),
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
fn thought_row<H: ChatHost>(
    row: &Row,
    thought: &ThoughtRow,
    frame: Frame,
    settle: bool,
    host: &H,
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
        .then(|| body::thought_body(row.id, &thought.text, host, cx).into_any_element());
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
        host,
        window,
        cx,
    )
}
fn bundle_row<H: ChatHost>(
    row: &Row,
    members: &[Rc<Row>],
    frame: Frame,
    host: &H,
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
            host,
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
        host,
        window,
        cx,
    )
}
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
fn turn_row<H: ChatHost>(
    row: &Row,
    turn: &TurnRow,
    frame: Frame,
    host: &H,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let TurnRow {
        from,
        to,
        state,
        members,
    } = turn;
    let folder = host.folder(cx);
    let busy = matches!(state, GroupState::Open) && host.busy(cx);
    let state = match state {
        GroupState::Open if !busy => GroupState::Ended(TurnOutcome::Interrupted),
        state => *state,
    };
    let live = state == GroupState::Open;
    let to = frame.now.filter(|_| live).map_or(*to, |now| (*to).max(now));
    let span = span_text(kind::span_of(*from, to));
    let steps = members.len();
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
    let failed = state == GroupState::Ended(TurnOutcome::Failed);
    let body = frame.open.then(|| {
        members_under(
            members,
            failed,
            live,
            frame.indent + body_indent(frame.rail),
            host,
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
        host,
        window,
        cx,
    )
}
fn members_under<H: ChatHost>(
    members: &[Rc<Row>],
    failed_turn: bool,
    live: bool,
    indent: f32,
    host: &H,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let children: Vec<AnyElement> = members
        .iter()
        .map(|member| {
            let chosen = host.member_choice(member.key(), cx);
            let failed = matches!(&member.kind, RowKind::Work(tool) if tool.failed());
            let open = chosen.unwrap_or(failed_turn && failed);
            let active = live
                && matches!(&member.kind, RowKind::Work(tool) if tool.stage() == ToolStage::Running);
            row_element(member, open, active, indent, host, window, cx)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(space(SpaceStep::Xs, cx)))
        .children(children)
        .into_any_element()
}
