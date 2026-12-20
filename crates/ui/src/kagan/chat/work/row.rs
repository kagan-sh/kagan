use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::WeakEntity;

use super::super::ChatView;
use super::super::part::RowKey;
use crate::design::geometry::chat as geo;
use crate::design::{SpaceScale as _, SpaceStep, fixed, space};
use crate::theme::{Tone, TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

use super::pick;
use crate::kagan::chat::kind::cut;
use crate::kagan::controls::text_width;

// The points a row's body sets its steps in from the row's own edge: the rail's 10-point margin,
// its 1-point bar and its 13-point padding, or a nested body's own 12-point padding.
pub(super) fn body_indent(rail: bool) -> f32 {
    if rail {
        geo::RAIL_MARGIN + 1. + geo::RAIL_PAD
    } else {
        geo::NESTED_PAD
    }
}

pub(super) struct Face {
    pub(super) id: gpui::ElementId,
    pub(super) key: RowKey,
    pub(super) icon: IconName,
    // The kind's words: the row's accessible name and, when the title says them already, its
    // icon's tooltip.
    pub(super) kind: String,
    // The words drawn on the line, absent when the agent's title opens with the same verb.
    pub(super) label: Option<String>,
    pub(super) title: Option<String>,
    // The whole name behind a title the row shortened, as a folder-relative path.
    pub(super) tip: Option<String>,
    // The whole name behind a label that cut it, for the tooltip when the row draws no title.
    pub(super) name: Option<String>,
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
    pub(super) settle: bool,
    // The points the row sits in from the transcript's row width, so its title is cut to the room
    // this row really has.
    pub(super) indent: f32,
    pub(super) body: Option<AnyElement>,
}

// Nothing depends on colour: a busy or failed row carries its status as a word too.
pub(super) fn state_of(tone: Tone) -> Option<&'static str> {
    matches!(tone, Tone::Busy | Tone::Failed).then(|| tone.word())
}

struct CutKey {
    title: String,
    label: Option<String>,
    badge: Option<String>,
    state: Option<&'static str>,
    meta: Option<String>,
    dims: (bool, [u32; 6]),
    family: SharedString,
    ui_family: SharedString,
}

struct CutProbe<'a> {
    title: &'a str,
    label: Option<&'a str>,
    badge: Option<&'a str>,
    state: Option<&'static str>,
    meta: Option<&'a str>,
    dims: (bool, [u32; 6]),
    family: &'a str,
    ui_family: &'a str,
}

impl CutProbe<'_> {
    fn hash(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.title.hash(&mut hasher);
        self.label.hash(&mut hasher);
        self.badge.hash(&mut hasher);
        self.state.hash(&mut hasher);
        self.meta.hash(&mut hasher);
        self.dims.hash(&mut hasher);
        self.family.hash(&mut hasher);
        self.ui_family.hash(&mut hasher);
        hasher.finish()
    }
}

impl CutKey {
    fn matches(&self, probe: &CutProbe<'_>) -> bool {
        self.title == probe.title
            && self.label.as_deref() == probe.label
            && self.badge.as_deref() == probe.badge
            && self.state == probe.state
            && self.meta.as_deref() == probe.meta
            && self.dims == probe.dims
            && self.family.as_ref() == probe.family
            && self.ui_family.as_ref() == probe.ui_family
    }
}

const CUT_CACHE_CAP: usize = 256;

thread_local! {
    static CUT_CACHE: RefCell<HashMap<u64, (CutKey, String)>> = RefCell::new(HashMap::new());
}

// A row's title is the one part that gives way, so it is cut on a word to the room the row has
// left after the points it sits in, its leading slot, its label, its badge and its right-hand
// slot; the tooltip carries the whole title.
fn cut_to(title: &str, face: &Face, width: Option<f32>, window: &mut Window, cx: &App) -> String {
    let Some(width) = width else {
        return title.to_owned();
    };
    let mono = face.title_mono;
    let ui_family = cx.theme().font_family.clone();
    let family = if mono {
        cx.theme().mono_font_family.clone()
    } else {
        ui_family.clone()
    };
    let size = crate::theme::type_caption(cx);
    let dims = (
        mono,
        [
            face.weight.0.to_bits(),
            width.to_bits(),
            face.indent.to_bits(),
            size.to_bits(),
            space(SpaceStep::Sm, cx).to_bits(),
            space(SpaceStep::Xs, cx).to_bits(),
        ],
    );
    let probe = CutProbe {
        title,
        label: face.label.as_deref(),
        badge: face.badge.as_deref(),
        state: face.state,
        meta: face.meta.as_deref(),
        dims,
        family: &family,
        ui_family: &ui_family,
    };
    let hash = probe.hash();
    if let Some(hit) = CUT_CACHE.with(|cache| {
        cache
            .borrow()
            .get(&hash)
            .filter(|(key, _)| key.matches(&probe))
            .map(|(_, shown)| shown.clone())
    }) {
        return hit;
    }
    let room = room(face, width, window, cx);
    let full = text_width(title, &family, size, FontWeight::NORMAL, window);
    let shown = if full <= room {
        title.to_owned()
    } else {
        // The longest cut that fits, searched by count because only a measured cut can say so.
        let mut fits = |keep: usize| {
            text_width(&cut(title, keep), &family, size, FontWeight::NORMAL, window) <= room
        };
        let (mut lo, mut hi) = (0, title.chars().count());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        cut(title, lo)
    };
    let key = CutKey {
        title: title.to_owned(),
        label: face.label.clone(),
        badge: face.badge.clone(),
        state: face.state,
        meta: face.meta.clone(),
        dims,
        family,
        ui_family,
    };
    CUT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= CUT_CACHE_CAP {
            cache.clear();
        }
        cache.insert(hash, (key, shown.clone()));
    });
    shown
}

// The points a row's title has after its indent, leading slot, label, badge, right-hand slot and gaps.
fn room(face: &Face, width: f32, window: &mut Window, cx: &App) -> f32 {
    let ui = cx.theme().font_family.clone();
    let small = crate::theme::type_caption(cx);
    let caption = crate::theme::type_caption(cx);
    let row_gap = space(SpaceStep::Sm, cx);
    let row_inset = space(SpaceStep::Sm, cx);
    let badge_pad = space(SpaceStep::Xs, cx) * 2. + 2.;
    let mut spare = width - face.indent - row_inset - geo::ROW_LEAD - row_gap;
    if let Some(label) = face.label.as_deref() {
        spare -= text_width(label, &ui, small, face.weight, window) + row_gap;
    }
    if let Some(badge) = face.badge.as_deref() {
        spare -= row_gap + badge_pad + text_width(badge, &ui, caption, FontWeight::NORMAL, window);
    }
    if face.state.is_some() || face.meta.is_some() {
        spare -= row_gap + geo::SLOT_PAD;
        if let Some(word) = face.state {
            spare -= text_width(word, &ui, caption, FontWeight::NORMAL, window);
        }
        if face.state.is_some() && face.meta.is_some() {
            spare -= geo::SLOT_GAP;
        }
        if let Some(meta) = face.meta.as_deref() {
            spare -= text_width(meta, &ui, caption, FontWeight::NORMAL, window);
        }
    }
    spare
}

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
    let tone = face.tone;
    let key = face.key;
    let settle = face.settle;
    let on_rail = (face.indent - body_indent(true)).abs() < f32::EPSILON;
    let line = line(face, &focus, toggle, weak, window, cx);
    let mut row = div().relative().child(line);
    if on_rail {
        row = row.child(crate::design::motion::meridian_node(
            node(key, "node"),
            tone,
            cx,
        ));
    }
    let row = row.when_some(body, |row, body| {
        let mut frame = div()
            .relative()
            .pt(px(space(SpaceStep::Xs, cx)))
            .when(rail, |frame| {
                frame.ml(px(geo::RAIL_MARGIN)).pl(px(geo::RAIL_PAD + 1.))
            })
            .when(!rail, |frame| frame.pl(px(geo::NESTED_PAD)));
        if rail {
            frame = frame.child(if tone == Tone::Busy {
                crate::design::motion::rail_bar(node(key, "rail"), Tone::Busy.color(cx), cx)
            } else {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(fixed::HAIRLINE))
                    .bg(cx.theme().border)
                    .into_any_element()
            });
        }
        row.child(frame.child(body))
    });
    if settle {
        crate::design::motion::settle_row(node(key, "settle"), row, cx)
    } else {
        row.into_any_element()
    }
}

fn line(
    mut face: Face,
    focus: &gpui::FocusHandle,
    toggle: Rc<dyn Fn(&mut App)>,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    // One cut serves the row's name and the title it draws, so neither is shorter than the other.
    let width = weak.read_with(cx, |this, _| this.row_width).ok().flatten();
    let shown = face
        .title
        .as_deref()
        .map(|title| cut_to(title, &face, width, window, cx));
    let name = shown.as_ref().map_or_else(
        || face.kind.clone(),
        |title| format!("{} {title}", face.kind),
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
    let tooltip = face
        .tip
        .take()
        .or_else(|| face.title.take())
        .or(face.name.take());
    face.title = shown;
    let id = face.id.clone();
    let expandable = face.fold.expandable();
    let toggle: Rc<dyn Fn(&mut App)> = if expandable { toggle } else { Rc::new(|_| {}) };
    let hint = SharedString::from(face.word);
    let row = disclosure(id, focus, toggle, cx);
    content(row, face, cx)
        .group("chat-row")
        .ui_observe_as(Facts {
            role: gpui::Role::Button,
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
        .gap_sm(cx)
        .pr(px(space(SpaceStep::Sm, cx)))
        .rounded(cx.theme().radius)
        .overflow_hidden()
        .when_some(tooltip, |line, tip| {
            line.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
}

// The one slot a row leads with: its kind, the state it is in, or the chevron that opens it. The
// chevron takes the slot while the pointer is on the row, so no row ever shows two icons.
fn lead(face: &Face, cx: &App) -> gpui::Stateful<gpui::Div> {
    let muted = cx.theme().muted_foreground;
    let glyph = match (face.tone, face.fold.open()) {
        (_, true) => chevron(true, cx),
        (Tone::Busy, false) => {
            crate::design::seal::lunar_seal(geo::SEAL_MARK, Tone::Busy.color(cx), cx)
        }
        (Tone::Waiting | Tone::Failed, false) => face.tone.mark(cx),
        _ => Icon::new(face.icon)
            .xsmall()
            .text_color(muted)
            .into_any_element(),
    };
    let slot = div()
        .id(node(face.key, "lead"))
        .w(px(fixed::MARK_SLOT))
        .h_full()
        .flex_none()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(glyph);
    // A row that draws no label says its kind here, on the icon that stands for it.
    let slot = if face.label.is_some() {
        slot
    } else {
        let kind = face.kind.clone();
        slot.tooltip(move |window, cx| Tooltip::new(kind.clone()).build(window, cx))
    };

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
            .group_hover("chat-row", gpui::Styled::visible)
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
) -> gpui::Stateful<gpui::Div> {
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

fn content(row: gpui::Stateful<gpui::Div>, face: Face, cx: &mut App) -> gpui::Stateful<gpui::Div> {
    let muted = cx.theme().muted_foreground;
    let label_color = match (face.tone, face.fold.open()) {
        (Tone::Failed, _) => Tone::Failed.color(cx),
        (Tone::Busy, _) => Tone::Busy.color(cx),
        (_, true) => cx.theme().foreground,
        _ => muted,
    };
    let mut line = row.child(lead(&face, cx));
    if let Some(label) = face.label.clone() {
        // The label is what the row is, so it keeps its whole width: `kind::label` bounds the name
        // it may carry, and the title is the one part that gives way.
        let text = if face.tone == Tone::Busy {
            crate::design::motion::busy_label(
                node(face.key, "label-sheen"),
                label,
                label_color,
                cx.theme().foreground,
                cx,
            )
        } else {
            label.into_any_element()
        };
        line = line.child(
            div()
                .flex_none()
                .type_caption(cx)
                .font_weight(face.weight)
                .whitespace_nowrap()
                .text_color(label_color)
                .child(text),
        );
    }
    if let Some(text) = face.title {
        let text = if face.tone == Tone::Busy {
            crate::design::motion::busy_label(
                node(face.key, "title-sheen"),
                text,
                muted,
                cx.theme().foreground,
                cx,
            )
        } else {
            text.into_any_element()
        };
        let title = div()
            .id(node(face.key, "title"))
            .ui_container()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_color(muted)
            .child(text);
        let title = if face.title_mono {
            title
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
        } else {
            title.type_caption(cx)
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
                .h(px(fixed::MARK_SLOT))
                .px(px(space(SpaceStep::Xs, cx)))
                .flex()
                .items_center()
                .rounded(px(geo::BADGE_RADIUS))
                .border_1()
                .border_color(cx.theme().border)
                .type_caption(cx)
                .text_color(muted)
                .child(badge),
        );
    }
    if !face.icons.is_empty() {
        line = line.child(
            div()
                .flex()
                .flex_none()
                .gap(px(fixed::GAP_TIGHT))
                .children(face.icons),
        );
    }
    if face.state.is_some() || face.meta.is_some() {
        line = line.child(status_slot(
            face.key, face.state, face.tone, face.meta, muted, cx,
        ));
    }
    line
}

fn status_slot(
    key: RowKey,
    state: Option<&'static str>,
    tone: Tone,
    meta: Option<String>,
    muted: gpui::Hsla,
    cx: &mut App,
) -> impl IntoElement {
    let word_id = node(key, "word");
    let meta_id = node(key, "meta");
    h_flex()
        .ml_auto()
        .pl(px(geo::SLOT_PAD))
        .flex_none()
        .items_center()
        .gap(px(geo::SLOT_GAP))
        .when_some(state, |slot, word| {
            slot.child(
                div()
                    .id(word_id)
                    .ui_container()
                    .flex_none()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .text_color(tone.color(cx))
                    .child(word),
            )
        })
        .children(meta.map(|meta| {
            div()
                .id(meta_id)
                .ui_observe_as(Facts::label(meta.clone(), meta.clone()))
                .flex_none()
                .whitespace_nowrap()
                .type_caption(cx)
                .text_color(muted)
                .child(meta)
        }))
}
