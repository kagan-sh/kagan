//! The chrome of one transcript row: its 28 px line, its chevron, and the body under it.

use std::rc::Rc;

use gpui_kit::WeakEntity;

use super::super::ChatView;
use super::super::part::RowKey;
use crate::theme::{Tone, TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::pick;
use crate::kagan::chat::kind::cut;

// The most of a title a row shows, in the narrowest column a chat can have: the row's own edge
// would otherwise cut the last word in half. The tooltip carries the whole title.
const SHOWN: usize = 38;

pub(super) struct Face {
    pub(super) id: gpui_kit::ElementId,
    pub(super) key: RowKey,
    pub(super) icon: IconName,
    pub(super) label: String,
    pub(super) title: Option<String>,
    pub(super) title_mono: bool,
    pub(super) badge: Option<String>,
    pub(super) meta: Option<String>,
    pub(super) icons: Vec<AnyElement>,
    pub(super) word: &'static str,
    pub(super) fold: Fold,
    pub(super) tone: Tone,
    // The word a row says at its right end for its state, when its label does not already say it.
    pub(super) state: Option<&'static str>,
    pub(super) weight: FontWeight,
    // A body hangs off one 1 px rail under its own header. A row already inside a fold draws no
    // second rail, so the transcript never stacks rails level after level.
    pub(super) rail: bool,
    pub(super) body: Option<AnyElement>,
}

// Nothing depends on colour: a busy or failed row carries its status as a word too.
pub(super) fn state_of(tone: Tone) -> Option<&'static str> {
    matches!(tone, Tone::Busy | Tone::Failed).then(|| tone.word())
}

// What a row's body is doing: nothing to show, folded away, or open.
#[derive(Clone, Copy)]
pub(super) enum Fold {
    None,
    Closed,
    Open,
}

impl Fold {
    pub(super) fn of(expandable: bool, open: bool) -> Self {
        match (expandable, open) {
            (false, _) => Self::None,
            (true, true) => Self::Open,
            (true, false) => Self::Closed,
        }
    }

    pub(super) fn open(self) -> bool {
        matches!(self, Self::Open)
    }

    pub(super) fn expandable(self) -> bool {
        !matches!(self, Self::None)
    }
}

pub(super) fn face(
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
                            .pl(px(13.))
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
    mut face: Face,
    focus: &gpui_kit::FocusHandle,
    toggle: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) -> impl IntoElement {
    // One cut serves the row's name and the title it draws, so neither is shorter than the other.
    let shown = face.title.as_deref().map(|title| cut(title, SHOWN));
    let name = shown.as_ref().map_or_else(
        || face.label.clone(),
        |title| format!("{} {title}", face.label),
    );
    let name = match face.state {
        Some(word) => format!("{name} {word}"),
        None => name,
    };
    let value = format!(
        "{} · {}",
        pick(face.fold.open(), "expanded", "collapsed"),
        face.tone.word()
    );
    let tooltip = face.title.take();
    face.title = shown;
    let id = face.id.clone();
    let expandable = face.fold.expandable();
    let toggle: Rc<dyn Fn(&mut App)> = if expandable { toggle } else { Rc::new(|_| {}) };
    let hint = SharedString::from(face.word);
    let row = disclosure(id, focus, toggle, cx);
    content(row, face, cx)
        .group("chat-row")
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
        .overflow_hidden()
        .when_some(tooltip, |line, tip| {
            line.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
}

// The one slot a row leads with: its kind, the state it is in, or the chevron that opens it. The
// chevron takes the slot while the pointer is on the row, so no row ever shows two icons.
fn lead(face: &Face, cx: &App) -> gpui_kit::Div {
    let muted = cx.theme().muted_foreground;
    let glyph = match (face.tone, face.fold.open()) {
        (_, true) => chevron(true, cx),
        (Tone::Waiting | Tone::Busy | Tone::Failed, false) => face.tone.mark(cx),
        _ => Icon::new(face.icon)
            .xsmall()
            .text_color(muted)
            .into_any_element(),
    };
    let slot = div()
        .w(px(16.))
        .h_full()
        .flex_none()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(glyph);
    if !face.fold.expandable() || face.fold.open() {
        return slot;
    }
    slot.child(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .invisible()
            .group_hover("chat-row", gpui_kit::Styled::visible)
            .bg(cx.theme().list_hover)
            .child(chevron(false, cx)),
    )
}

// A group's id is its first step's, so a node names its row's kind as well as its id.
fn node(key: RowKey, part: &str) -> ElementId {
    match key {
        RowKey::Row(id) => ElementId::Name(format!("chat-row-{part}-{id}").into()),
        RowKey::Bundle(id) => ElementId::Name(format!("chat-row-bundle-{part}-{id}").into()),
        RowKey::Turn(id) => ElementId::Name(format!("chat-row-turn-{part}-{id}").into()),
    }
}

pub(crate) fn chevron(open: bool, cx: &App) -> AnyElement {
    Icon::new(if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    })
    .xsmall()
    .text_color(cx.theme().muted_foreground)
    .into_any_element()
}

pub(crate) fn disclosure(
    id: ElementId,
    focus: &FocusHandle,
    toggle: Rc<dyn Fn(&mut App)>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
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
}

fn content(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    face: Face,
    cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let muted = cx.theme().muted_foreground;
    let label_color = match (face.tone, face.fold.open()) {
        (Tone::Failed, _) => Tone::Failed.color(cx),
        (Tone::Busy, _) => Tone::Busy.color(cx),
        (_, true) => cx.theme().foreground,
        _ => muted,
    };
    let mut line = row.child(lead(&face, cx)).child(
        // The label is what the row is, so it keeps its whole width: `kind::label` bounds the name
        // it may carry, and the title is the one part that gives way.
        div()
            .flex_none()
            .type_small(cx)
            .font_weight(face.weight)
            .whitespace_nowrap()
            .text_color(label_color)
            .child(face.label),
    );
    if let Some(text) = face.title {
        let title = div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_color(muted)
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
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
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
    // The state word sits in the row's right-hand slot, so it never reads as part of the command.
    if face.state.is_some() || face.meta.is_some() {
        let word_id = node(face.key, "word");
        let meta_id = node(face.key, "meta");
        line = line.child(
            h_flex()
                .ml_auto()
                .pl(px(12.))
                .flex_none()
                .items_center()
                .gap(px(6.))
                .when_some(face.state, |slot, word| {
                    slot.child(
                        div()
                            .id(word_id)
                            .ui_container()
                            .flex_none()
                            .whitespace_nowrap()
                            .type_caption(cx)
                            .text_color(face.tone.color(cx))
                            .child(word),
                    )
                })
                .children(face.meta.map(|meta| {
                    div()
                        .id(meta_id)
                        .ui_observe_as(Facts::label(meta.clone(), meta.clone()))
                        .flex_none()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(meta)
                })),
        );
    }
    line
}
