use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, actions, div, px,
};
use kg_domain::{Color, Palette};
use kg_kit::component::input::InputState;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};

use super::Kagan;
use super::controls::control;
use super::focus_ring;
use super::screen::{Center, FocusReturn};
use crate::design::{
    self, Diamond, FOCUS_WIDTH, Glyph as SealGlyph, SpaceScale as _, SpaceStep, TypeScale as _,
    fixed,
};
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod controls;
mod gallery;
mod meridian;

actions!(design, [Close, NextControl, PreviousControl]);

const CONTEXT: &str = "DesignPage";
const CLOSE_ID: &str = "design-close";
const DISABLED_REASON: &str = "Unavailable until a thread is chosen.";
const FORM_STOP: usize = 5;
const MENU_STOP: usize = 6;
const ICON_STOP: usize = 7;

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
    Link,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Primary, Self::Secondary, Self::Quiet, Self::Link];

    fn id(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Quiet => "quiet",
            Self::Link => "link",
        }
    }

    fn build(self, id: &str, label: &str) -> design::Button {
        match self {
            Self::Primary => design::Button::primary(id, label),
            Self::Secondary => design::Button::secondary(id, label),
            Self::Quiet => design::Button::quiet(id, label),
            Self::Link => design::Button::link(id, label),
        }
    }

    fn normal_id(self) -> String {
        format!("design-button-{}-normal", self.id())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Quiet,
    Primary,
    Secondary,
}

impl IconKind {
    const ALL: [Self; 3] = [Self::Quiet, Self::Primary, Self::Secondary];

    fn id(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Primary => "primary",
            Self::Secondary => "secondary",
        }
    }

    fn build(self, id: &str) -> design::IconButton {
        match self {
            Self::Quiet => design::IconButton::new(id, IconName::Ellipsis, "Thread actions"),
            Self::Primary => design::IconButton::primary(id, IconName::ArrowUp, "Send"),
            Self::Secondary => {
                design::IconButton::secondary(id, IconName::Ellipsis, "Thread actions")
            }
        }
    }

    fn normal_id(self) -> String {
        format!("design-icon-button-{}", self.id())
    }
}

const TYPES: [(&str, &str, &str, FontWeight); 5] = [
    ("caption", "Caption", "11 px", FontWeight::NORMAL),
    ("body", "Body", "13 px", FontWeight::NORMAL),
    ("title", "Title", "15 px", FontWeight::SEMIBOLD),
    ("display", "Display", "28 px", FontWeight::NORMAL),
    (
        "semibold",
        "Semibold",
        "13 px semibold",
        FontWeight::SEMIBOLD,
    ),
];

const SPACES: [(&str, SpaceStep); 6] = [
    ("xs", SpaceStep::Xs),
    ("sm", SpaceStep::Sm),
    ("md", SpaceStep::Md),
    ("lg", SpaceStep::Lg),
    ("xl", SpaceStep::Xl),
    ("xxl", SpaceStep::Xxl),
];

const RADII: [(&str, &str); 3] = [
    ("row", "design-radius-row"),
    ("button", "design-radius-button"),
    ("card", "design-radius-card"),
];

type PaletteSlot = (&'static str, fn(&Palette) -> Color);

const PALETTE: [PaletteSlot; 16] = [
    ("bg", |p| p.bg),
    ("sky", Palette::sky),
    ("surface", |p| p.surface),
    ("raised", |p| p.raised),
    ("hover", |p| p.hover.unwrap_or(p.raised)),
    ("ink", |p| p.ink),
    ("muted", |p| p.muted),
    ("line", |p| p.line),
    ("accent", |p| p.accent),
    ("action", |p| p.action.unwrap_or(p.ink)),
    ("primaryForeground", |p| p.primary_foreground),
    ("working", |p| p.working),
    ("needs", |p| p.needs),
    ("failed", |p| p.failed),
    ("idle", |p| p.idle),
    ("added", Palette::added),
];

const ALPHAS: [(&str, f32); 12] = [
    ("faint", design::alpha::FAINT),
    ("shown", design::alpha::SHOWN),
    ("dragged", design::alpha::DRAGGED),
    ("fold", design::alpha::FOLD),
    ("tint", design::alpha::TINT),
    ("gutter-tint", design::alpha::GUTTER_TINT),
    ("word-tint", design::alpha::WORD_TINT),
    ("halo", design::alpha::HALO),
    ("banner-fill", design::alpha::BANNER_FILL),
    ("banner-edge", design::alpha::BANNER_EDGE),
    ("cursor-rest", design::alpha::CURSOR_REST),
    ("dim-text", design::alpha::DIM_TEXT),
];

const FIXED_TOKENS: [(&str, &str, &str, f32); 14] = [
    (
        "design-fixed-gap-tight",
        "Fixed gap-tight",
        "gap-tight",
        fixed::GAP_TIGHT,
    ),
    (
        "design-fixed-gap-icon",
        "Fixed gap-icon",
        "gap-icon",
        fixed::GAP_ICON,
    ),
    (
        "design-fixed-segment-item",
        "Fixed segment-item",
        "segment-item",
        fixed::SEGMENT_ITEM,
    ),
    (
        "design-fixed-child-indent",
        "Fixed child-indent",
        "child-indent",
        fixed::CHILD_INDENT,
    ),
    (
        "design-fixed-bar-height",
        "Fixed bar-height",
        "bar-height",
        fixed::BAR_HEIGHT,
    ),
    (
        "design-fixed-traffic-light-inset",
        "Fixed traffic-light-inset",
        "traffic-light-inset",
        fixed::TRAFFIC_LIGHT_INSET,
    ),
    (
        "design-fixed-form-control-height",
        "Fixed form-control-height",
        "form-control-height",
        fixed::FORM_CONTROL_HEIGHT,
    ),
    (
        "design-fixed-empty-mark",
        "Fixed empty-mark",
        "empty-mark",
        fixed::EMPTY_MARK,
    ),
    (
        "design-fixed-empty-line",
        "Fixed empty-line",
        "empty-line",
        fixed::EMPTY_LINE,
    ),
    ("design-fixed-pill", "Fixed pill", "pill", fixed::PILL),
    ("design-fixed-tool", "Fixed tool", "tool", fixed::TOOL),
    (
        "design-fixed-rule-height",
        "Fixed rule-height",
        "rule-height",
        fixed::RULE_HEIGHT,
    ),
    (
        "design-fixed-kind-column",
        "Fixed kind-column",
        "kind-column",
        fixed::KIND_COLUMN,
    ),
    (
        "design-focus-width",
        "Focus width",
        "focus-width",
        FOCUS_WIDTH,
    ),
];

const ROW_STATES: [(&str, &str, bool, bool, bool); 5] = [
    ("rest", "A thread at rest", false, false, false),
    ("hover", "A hovered thread", false, false, true),
    ("selected", "The chosen thread", true, false, false),
    ("focused", "A focused thread", false, true, false),
    (
        "long",
        "A title long enough that the row has to end it with an ellipsis, not a jump",
        false,
        false,
        false,
    ),
];

const MARKS: [(&str, Tone, SealGlyph, &str); 5] = [
    (
        "idle",
        Tone::Idle,
        SealGlyph::Agent("agents/claude.svg"),
        "Claude Code",
    ),
    (
        "working",
        Tone::Busy,
        SealGlyph::Agent("agents/claude.svg"),
        "Claude Code",
    ),
    (
        "needs",
        Tone::Needs,
        SealGlyph::Agent("agents/codex.svg"),
        "Codex",
    ),
    (
        "failed",
        Tone::Failed,
        SealGlyph::Agent("agents/copilot.svg"),
        "GitHub Copilot CLI",
    ),
    ("ended", Tone::Ended, SealGlyph::Terminal, "Terminal"),
];

const DIAMONDS: [(&str, Diamond); 3] = [
    ("ran", Diamond::Ran),
    ("failed", Diamond::Failed),
    ("next", Diamond::Next),
];

const MERIDIAN_TICKS: [f32; 3] = [0.18, 0.46, 0.74];

const MERIDIAN_LEDGER: [(&str, bool, &str, bool); 3] = [
    ("09:41", true, "question 1", false),
    ("09:42", false, "answer 1", true),
    ("09:44", true, "question 2", false),
];

pub(in crate::kagan) struct Page {
    stops: Vec<Stop>,
    scroll: ScrollHandle,
    kagan: WeakEntity<Kagan>,
    field: Entity<InputState>,
    error_field: Entity<InputState>,
    search: Entity<InputState>,
}

struct Stop {
    focus: FocusHandle,
    // The body control whose bounds design-scroll holds; Close is in the header, so None.
    reveal: Option<String>,
}

impl Page {
    pub(in crate::kagan) fn new(
        kagan: WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut stops = vec![Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: None,
        }];
        stops.extend(Kind::ALL.into_iter().map(|kind| Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: Some(kind.normal_id()),
        }));
        for id in ["design-button-form", "design-button-menu"] {
            stops.push(Stop {
                focus: cx.focus_handle().tab_stop(true),
                reveal: Some(id.to_owned()),
            });
        }
        stops.extend(IconKind::ALL.into_iter().map(|kind| Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: Some(kind.normal_id()),
        }));
        Self {
            scroll: ScrollHandle::new(),
            kagan,
            field: cx
                .new(|cx| InputState::new(window, cx).placeholder("Name this thread (optional)")),
            error_field: cx.new(|cx| InputState::new(window, cx).placeholder("claude")),
            search: cx.new(|cx| InputState::new(window, cx).placeholder("Search settings")),
            stops,
        }
    }

    pub(in crate::kagan) fn focus(&self) -> FocusHandle {
        self.stops[0].focus.clone()
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(kagan) = self.kagan.upgrade() {
            kagan.update(cx, |kagan, cx| kagan.leave_design(window, cx));
        }
    }

    fn step(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles: Vec<FocusHandle> = self.stops.iter().map(|stop| stop.focus.clone()).collect();
        if let Some(target) = focus_ring::step(&handles, !next, window, cx)
            && let Some(name) = &self.stops[target].reveal
        {
            focus_ring::reveal_id(&self.scroll, name, window, SpaceStep::Xl, cx);
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let (theme, mode, density) = design::theme_summary(cx);
        design::PageHeader::new("design-title", "Design")
            .subtitle(format!("{theme} · {mode} · {density} density"))
            .close(design::PageClose::action(
                CLOSE_ID,
                self.stops[0].focus.clone(),
                Close,
            ))
            .into_any_element()
    }
}

fn specimen_rows(
    id: &'static str,
    title: &'static str,
    rows: impl IntoIterator<Item = (String, Facts, AnyElement)>,
    cx: &App,
) -> AnyElement {
    let children = rows
        .into_iter()
        .map(|(row_id, facts, body)| control(row_id, facts, body).into_any_element());
    section(id, title, v_flex().gap_sm(cx).children(children), cx)
}

fn swatch_grid(
    id: &'static str,
    title: &'static str,
    wide_gap: bool,
    items: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    let grid = h_flex().flex_wrap();
    let grid = if wide_gap {
        grid.gap_xl(cx)
    } else {
        grid.gap_sm(cx)
    };
    section(id, title, grid.children(items), cx)
}

fn state_matrix(
    id: &'static str,
    title: &'static str,
    rows: impl IntoIterator<Item = (String, Vec<AnyElement>)>,
    cx: &App,
) -> AnyElement {
    let children = rows.into_iter().map(|(label, controls)| {
        h_flex()
            .min_h_row(cx)
            .items_center()
            .gap_sm(cx)
            .child(sample_label(cx, &label))
            .children(controls)
    });
    section(id, title, v_flex().gap_sm(cx).children(children), cx)
}

fn labeled_row(
    label: &str,
    width: f32,
    sample: impl IntoElement,
    value: Option<String>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .min_h_row(cx)
        .items_center()
        .gap_sm(cx)
        .child(sample_label_at(cx, label, width))
        .child(sample)
        .when_some(value, |row, value| {
            row.child(div().type_caption(cx).child(value))
        })
        .into_any_element()
}

fn sample_row(
    name: &str,
    title: &str,
    selected: bool,
    focused: bool,
    hovered: bool,
    cx: &mut App,
) -> AnyElement {
    let id = format!("design-row-{name}");
    design::Row::new(
        id.clone(),
        div().min_w_0().text_ellipsis().child(title.to_owned()),
    )
    .leading(
        design::Seal::new(
            name,
            Tone::Idle,
            SealGlyph::Agent("agents/claude.svg"),
            "Claude Code",
        )
        .build(cx),
    )
    .trailing(
        design::IconButton::new(format!("{id}-action"), IconName::Ellipsis, "Thread actions")
            .skip_tab(),
    )
    .selected(selected)
    .focused(focused)
    .hovered(hovered)
    .build(cx)
    .into_any_element()
}

fn sample_label(cx: &App, name: &str) -> AnyElement {
    sample_label_at(cx, name, design::FORM_LABEL)
}

fn sample_label_at(cx: &App, name: &str, width: f32) -> AnyElement {
    div()
        .type_caption(cx)
        .w(px(width))
        .text_color(cx.theme().muted_foreground)
        .child(name.to_owned())
        .into_any_element()
}

fn section(id: &'static str, title: &'static str, body: impl IntoElement, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .gap_sm(cx)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .gap_xl(cx)
            .child(Self::type_section(cx))
            .child(Self::prose_section(cx))
            .child(Self::space_section(cx))
            .child(Self::radius_section(cx))
            .child(Self::palette_section(cx))
            .child(Self::alpha_section(cx))
            .child(self.buttons_section(cx))
            .child(Self::rows_section(cx))
            .child(self.field_section(window, cx))
            .child(self.icon_buttons_section(cx))
            .child(Self::marks_section(cx))
            .child(Self::keycaps_section(cx))
            .child(Self::diamonds_section(cx))
            .child(Self::meridian_section(cx))
            .child(Self::choice_section(window, cx))
            .child(Self::components_section(cx))
            .child(Self::overlays_section(cx))
            .child(self.activity_section(window, cx))
            .child(Self::note_section(cx))
            .child(Self::tokens_section(cx));
        v_flex()
            .id("design-page")
            .ui_container()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &NextControl, window, cx| {
                this.step(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousControl, window, cx| {
                this.step(false, window, cx);
            }))
            .size_full()
            .min_h_0()
            .p_xl(cx)
            .gap_xl(cx)
            .child(self.header(cx))
            .child(self.scroll_region(body.into_any_element(), cx))
    }
}

impl Page {
    fn scroll_region(&self, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let offset = self.scroll.offset().y;
        let above = offset < px(0.);
        let below = offset > -self.scroll.max_offset().y + px(crate::design::fixed::SCROLL_EDGE);
        let fade = |edge: design::popover::Edge, id: &'static str| {
            let fill = cx.theme().background;
            let layer = div()
                .id(id)
                .ui_container()
                .absolute()
                .left_0()
                .right_0()
                .child(design::popover::fade_on(edge, fill, cx));
            match edge {
                design::popover::Edge::Top => layer.top_0(),
                design::popover::Edge::Bottom => layer.bottom_0(),
            }
            .into_any_element()
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("design-scroll")
                    .ui_container()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
            .when(above, |region| {
                region.child(fade(design::popover::Edge::Top, "design-scroll-top-fade"))
            })
            .when(below, |region| {
                region.child(fade(
                    design::popover::Edge::Bottom,
                    "design-scroll-bottom-fade",
                ))
            })
            .into_any_element()
    }
}

impl Kagan {
    pub(super) fn open_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen.current(), Center::Design(_)) {
            self.screen.remember_center(window, cx);
        }
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        // A window opened by this command would otherwise paint the first thread row over Close.
        self.focus_row_on_paint = None;
        let kagan = cx.entity().downgrade();
        let page = cx.new(|cx| Page::new(kagan, window, cx));
        let focus = page.read(cx).focus();
        self.open_center(Center::Design(page), window, cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::kagan) fn leave_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_center(cx);
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
