use gpui_kit::component::FocusableExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme as _, IconName, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, actions, div, px, relative,
};
use kg_domain::{Color, Palette};

use super::Kagan;
use super::activity::{Entry, Subject, What};
use super::controls::control;
use super::focus_ring;
use super::screen::{Center, FocusReturn};
use crate::design::choice::ChoiceExt as _;
use crate::design::note::ComposerNote;
use crate::design::{
    self, Diamond, FOCUS_WIDTH, Glyph as SealGlyph, SpaceScale as _, SpaceStep, TypeScale as _,
    fixed, prose, radius, space,
};
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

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

    fn activity_section(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = super::activity::now();
        let rows = [
            (
                Subject::Named("Rename the Kanban columns".into()),
                What::NeedsYou,
                0,
            ),
            (
                Subject::Named("Check the deploy script".into()),
                What::Failed("exit 1".into()),
                120_000,
            ),
            (
                Subject::Named("Hero clipping on short windows".into()),
                What::Finished,
                180_000,
            ),
            (
                Subject::Named("Compact chat".into()),
                What::Installed,
                840_000,
            ),
        ];
        let entries: Vec<Entry> = rows
            .into_iter()
            .enumerate()
            .map(|(seq, (subject, what, ago))| Entry {
                seq: seq as u64,
                at: kg_domain::Timestamp(now.0 - ago),
                subject,
                what,
            })
            .collect();
        let card = super::activity::log::card(
            &entries,
            now,
            &ScrollHandle::new(),
            &self.kagan,
            window,
            cx,
        );
        section(
            "design-activity",
            "Activity log",
            v_flex().gap_sm(cx).child(card),
            cx,
        )
    }

    fn field_section(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let input = |state: &Entity<InputState>, id: &'static str| {
            Input::new(state)
                .id(id)
                .bordered(false)
                .focus_ring(false)
                .text_size(px(crate::theme::type_body(cx)))
                .min_h(px(fixed::FORM_CONTROL_HEIGHT))
        };
        let field = design::Field::new("design-field")
            .label("Thread title")
            .note(design::FieldNote::Help(
                "A name typed here is the thread's title.".into(),
            ))
            .facts(Facts::input("Thread title", &self.field, cx))
            .render(input(&self.field, "design-field-input"), cx);
        let error = design::Field::new("design-field-error")
            .label("Program")
            .note(design::FieldNote::Error("Enter a program to start.".into()))
            .facts(Facts::input("Program", &self.error_field, cx))
            .render(input(&self.error_field, "design-field-error-input"), cx);
        let search =
            design::search_field("design-search", "Search settings", &self.search, window, cx);
        let inline_row = |id: &'static str, label: &'static str, value: &'static str| {
            let body = div()
                .h(px(fixed::FORM_CONTROL_HEIGHT))
                .px_sm(cx)
                .flex()
                .items_center()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child(value);
            (label, design::Field::new(id).render(body, cx))
        };
        let form = design::inline_form(
            "design-inline-form",
            vec![
                inline_row("design-inline-program", "Program", "claude"),
                inline_row("design-inline-arguments", "Arguments", "--model opus"),
                inline_row("design-inline-name", "Name", "Fast review"),
            ],
            vec![
                design::Button::quiet("design-inline-cancel", "Cancel").into_any_element(),
                design::Button::primary("design-inline-save", "Save").into_any_element(),
            ],
            cx,
        );
        section(
            "design-fields",
            "Fields",
            v_flex()
                .gap_sm(cx)
                .child(field)
                .child(error)
                .child(search)
                .child(form),
            cx,
        )
    }

    fn components_section(cx: &mut Context<Self>) -> AnyElement {
        let header = design::PageHeader::new("design-sample-title", "Page title")
            .subtitle("A count or a subtitle in 12 muted")
            .actions(design::Button::secondary("design-sample-action", "Action"))
            .close(design::PageClose::run(
                "design-sample-close",
                cx.focus_handle(),
                |_, _| {},
            ));
        let empty = design::Empty::new(
            "design-empty",
            "Nothing here yet.",
            "One line says why, and what to do about it.",
            gpui_kit::assets::IconName::FileDiff,
        )
        .action(design::Button::secondary("design-empty-action", "Action"));
        let pad = |child: AnyElement| {
            div()
                .rounded(cx.theme().radius)
                .p(px(space(SpaceStep::Md, cx)))
                .child(child)
        };
        section(
            "design-components",
            "Components",
            v_flex()
                .gap_sm(cx)
                .child(pad(header.into_any_element()))
                .child(pad(empty.into_any_element())),
            cx,
        )
    }

    fn type_section(cx: &App) -> AnyElement {
        let rows = TYPES.into_iter().map(|(name, label, size, weight)| {
            let sample = if name == "display" {
                design::display_serif(cx).child(label)
            } else {
                let sample = div().font_weight(weight).child(label);
                match name {
                    "caption" => sample.type_caption(cx),
                    "title" => sample.type_title(cx),
                    _ => sample.type_body(cx),
                }
            };
            (
                format!("design-type-{name}"),
                Facts::label(format!("Type {label}"), size),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(sample)
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(size),
                    )
                    .into_any_element(),
            )
        });
        specimen_rows("design-type", "Type", rows, cx)
    }

    fn space_section(cx: &App) -> AnyElement {
        let rows = SPACES.into_iter().map(|(name, step)| {
            let value = space(step, cx);
            (
                format!("design-space-{name}"),
                Facts::label(format!("Space {name}"), format!("{value} px")),
                labeled_row(
                    name,
                    design::FORM_LABEL,
                    div().w(px(value)).h_control(cx).bg(cx.theme().secondary),
                    Some(format!("{value} px")),
                    cx,
                ),
            )
        });
        specimen_rows("design-space", "Space", rows, cx)
    }

    fn radius_section(cx: &App) -> AnyElement {
        let value = radius(cx);
        let rows = RADII.into_iter().map(|(name, id)| {
            (
                id.to_owned(),
                Facts::label(format!("Radius {name}"), format!("{value} px")),
                labeled_row(
                    name,
                    design::FORM_LABEL,
                    div()
                        .w(px(design::gallery::SWATCH))
                        .h_control(cx)
                        .rounded(px(value))
                        .border_1()
                        .border_color(cx.theme().border),
                    Some(format!("{value} px")),
                    cx,
                ),
            )
        });
        specimen_rows("design-radius", "Radius", rows, cx)
    }

    fn prose_section(cx: &mut Context<Self>) -> AnyElement {
        let sample = "\n\n### A heading at 13 points\n\n#### A fourth-level heading\n\n\
                      The hero pins itself to the viewport, so at 600 points tall the copy and the \
                      land compete for the same space. A shorter minimum height lets the copy stay \
                      above the fold, and the land keeps its clearance on a tall window.\n\n\
                      ```sh\nkg plugin install ./examples/plugins/chat\n```\n";
        let rows = std::iter::once((
            "design-prose-measure".to_owned(),
            Facts::label(
                "Prose measure",
                format!("{} px, about 95 characters", prose::MEASURE),
            ),
            v_flex()
                .w_full()
                .max_w(px(prose::MEASURE))
                .gap_sm(cx)
                .type_body(cx)
                .line_height(relative(prose::LINE_HEIGHT))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "The measure: {} px, about 95 characters",
                            prose::MEASURE
                        )),
                )
                .child(prose::view(
                    "design-prose-sample",
                    format!("# A heading at 15 points{sample}"),
                    0,
                    prose::Blocks::Box,
                    cx,
                ))
                .into_any_element(),
        ));
        specimen_rows("design-prose", "Prose", rows, cx)
    }

    fn palette_section(cx: &App) -> AnyElement {
        let palette = design::palette_tokens(cx);
        let swatches = PALETTE.into_iter().map(|(name, get)| {
            let color = get(&palette);
            let hex = color.hex();
            control(
                format!("design-palette-{name}"),
                Facts::label(format!("Palette {name}"), hex.clone()),
                v_flex()
                    .w(px(design::gallery::SWATCH))
                    .gap(px(fixed::GAP_TIGHT))
                    .child(
                        div()
                            .w_full()
                            .h(px(fixed::BAR_HEIGHT))
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(design::token_color(color)),
                    )
                    .child(div().type_caption(cx).child(name))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(hex),
                    ),
            )
            .into_any_element()
        });
        swatch_grid("design-palette", "Palette", false, swatches, cx)
    }

    fn alpha_section(cx: &App) -> AnyElement {
        let rows = ALPHAS.into_iter().map(|(name, value)| {
            (
                format!("design-alpha-{name}"),
                Facts::label(format!("Alpha {name}"), format!("{value}")),
                labeled_row(
                    name,
                    design::gallery::SWATCH,
                    div()
                        .w(px(design::gallery::SWATCH))
                        .h(px(fixed::BAR_HEIGHT))
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().foreground.opacity(value)),
                    Some(format!("{value}")),
                    cx,
                ),
            )
        });
        specimen_rows("design-alpha", "Alpha", rows, cx)
    }

    fn buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<(String, Vec<AnyElement>)> = Kind::ALL
            .into_iter()
            .enumerate()
            .map(|(index, kind)| {
                let id = kind.normal_id();
                let off = format!("design-button-{}-disabled", kind.id());
                let focus = &self.stops[index + 1].focus;
                (
                    kind.id().to_owned(),
                    vec![
                        kind.build(&id, "Button").focus(focus).into_any_element(),
                        kind.build(&off, "Button")
                            .disabled(DISABLED_REASON)
                            .skip_tab()
                            .into_any_element(),
                    ],
                )
            })
            .collect();
        let scroll = self.scroll.clone();
        rows.extend([
            (
                "form".to_owned(),
                vec![
                    design::Button::primary("design-button-form", "Start")
                        .height(design::Height::Form)
                        .focus(&self.stops[FORM_STOP].focus)
                        .into_any_element(),
                    design::Button::secondary("design-button-form-disabled", "Cancel")
                        .height(design::Height::Form)
                        .disabled(DISABLED_REASON)
                        .skip_tab()
                        .into_any_element(),
                ],
            ),
            (
                "no handle".to_owned(),
                vec![design::Button::quiet("design-button-fallback", "Button").into_any_element()],
            ),
            (
                "icon + tooltip".to_owned(),
                vec![
                    design::Button::primary("design-button-icon", "Run")
                        .icon(IconName::Play)
                        .tooltip("Run the command")
                        .into_any_element(),
                ],
            ),
            (
                "selected".to_owned(),
                vec![
                    design::Button::secondary("design-button-selected", "Files")
                        .selected()
                        .tooltip("The chosen filter")
                        .into_any_element(),
                ],
            ),
            (
                "loading".to_owned(),
                vec![
                    design::Button::primary("design-button-loading", "Stopping")
                        .loading()
                        .into_any_element(),
                ],
            ),
            (
                "menu".to_owned(),
                vec![
                    design::Button::secondary("design-button-menu", "Sort")
                        .tooltip("Sort the list")
                        .focus(&self.stops[MENU_STOP].focus)
                        .menu(|menu, _, _| menu.item(PopupMenuItem::label("Newest first")))
                        .into_any_element(),
                ],
            ),
            (
                "action".to_owned(),
                vec![
                    design::Button::quiet("design-button-top", "Back to top")
                        .tooltip("Scroll the gallery to the top")
                        .skip_tab()
                        .on_click(move |_, _, _| scroll.set_offset(gpui_kit::point(px(0.), px(0.))))
                        .into_any_element(),
                ],
            ),
        ]);
        state_matrix("design-buttons", "Buttons", rows, cx)
    }

    fn overlays_section(cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let overlay = design::overlay::card("design-overlay", cx)
            .flex()
            .flex_col()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_sm(cx)
                    .pt(px(space(SpaceStep::Sm, cx)))
                    .child(div().type_title(cx).font_semibold().child("Overlay"))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(muted)
                            .child("560 · one layer"),
                    ),
            )
            .child(
                div()
                    .px_sm(cx)
                    .py(px(space(SpaceStep::Sm, cx)))
                    .type_body(cx)
                    .child("Thread search, commands, keys and saved prompts."),
            )
            .child(design::overlay::footer(
                None,
                design::overlay::Fade::None,
                cx,
            ))
            .ui_container();
        let two_line = h_flex()
            .min_h(px(design::ROW_TWO_LINE))
            .items_center()
            .justify_between()
            .px_sm(cx)
            .rounded(cx.theme().radius)
            .child(
                v_flex()
                    .gap(px(fixed::GAP_TIGHT))
                    .child(div().type_body(cx).child("Chosen"))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(muted)
                            .child("name · description"),
                    ),
            )
            .child(design::choice::slot(Some(design::choice::check(
                "design-popover-chosen-check".to_owned(),
                cx,
            ))))
            .chosen(cx);
        let menu = design::popover::card(
            "design-popover",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .flex()
        .flex_col()
        .child(
            h_flex()
                .min_h(px(design::ROW_ONE_LINE))
                .items_center()
                .px_sm(cx)
                .child("One line"),
        )
        .child(two_line)
        .child(
            h_flex()
                .items_center()
                .gap_sm(cx)
                .px_sm(cx)
                .child(div().type_caption(cx).text_color(muted).child("Off"))
                .child(design::popover::switch(design::popover::Switch::Off, cx))
                .child(div().type_caption(cx).text_color(muted).child("On"))
                .child(design::popover::switch(design::popover::Switch::On, cx)),
        )
        .ui_container();
        let rows = [
            (
                "design-overlay-card".to_owned(),
                Facts::label("Overlay", "560 point layer"),
                overlay.into_any_element(),
            ),
            (
                "design-popover-card".to_owned(),
                Facts::label("Popover", "320 point menu"),
                menu.into_any_element(),
            ),
        ];
        specimen_rows("design-overlays", "Overlay and Popover", rows, cx)
    }

    fn choice_section(window: &mut Window, cx: &mut App) -> AnyElement {
        let app: &App = cx;
        let choice_row = |id: &'static str, label: &'static str, chosen: bool| {
            let row = h_flex()
                .min_h_row(app)
                .items_center()
                .gap_sm(app)
                .px_sm(app)
                .rounded(app.theme().radius)
                .border_1()
                .border_color(app.theme().transparent)
                .child(div().type_body(app).child(label))
                .child(div().flex_1())
                .child(design::choice::slot(
                    chosen.then(|| design::choice::check(format!("{id}-check"), app)),
                ))
                .when(chosen, |row| row.chosen(app));
            (
                id.to_owned(),
                Facts::label(label, if chosen { "chosen" } else { "at rest" }),
                row.into_any_element(),
            )
        };
        let rows = [
            choice_row("design-choice-row", "Chosen row", true),
            choice_row("design-choice-rest", "Row at rest", false),
            (
                "design-choice-tile".to_owned(),
                Facts::label("Chosen tile", "chosen"),
                v_flex()
                    .w(px(design::gallery::SWATCH))
                    .gap_sm(app)
                    .p_xl(app)
                    .rounded(app.theme().radius)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().type_body(app).child("Tile"))
                            .child(design::choice::slot(Some(design::choice::check(
                                "design-choice-tile-check".to_owned(),
                                app,
                            )))),
                    )
                    .chosen(app)
                    .into_any_element(),
            ),
            (
                "design-choice-segment".to_owned(),
                Facts::label("Segmented choice", "Chosen"),
                design::Segmented::new("design-segment", "Segmented choice")
                    .segment(design::Segment::new(
                        "design-segment-chosen",
                        "Chosen",
                        true,
                        |_, _, _| {},
                    ))
                    .segment(design::Segment::new(
                        "design-segment-rest",
                        "Rest",
                        false,
                        |_, _, _| {},
                    ))
                    .render(window, cx)
                    .into_any_element(),
            ),
        ];
        specimen_rows("design-choice", "Selection", rows, cx)
    }

    fn note_section(cx: &mut Context<Self>) -> AnyElement {
        let notes = [
            (
                "design-note-hint",
                ComposerNote::hint("Type a prompt or add a file."),
            ),
            (
                "design-note-needs",
                ComposerNote::needs("OpenCode stopped (exit 1). Start it again to send."),
            ),
            (
                "design-note-failed",
                ComposerNote::failed("Could not attach notes.txt: it is a folder."),
            ),
        ];
        let rows = notes.into_iter().map(|(id, note)| {
            (
                id.to_owned(),
                Facts::label(note.tone().word(), note.text()),
                design::note::line(&format!("{id}-line"), &note, cx),
            )
        });
        section(
            "design-notes",
            "Notes",
            v_flex()
                .children(rows.map(|(id, facts, el)| control(id, facts, el).into_any_element())),
            cx,
        )
    }

    fn tokens_section(cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<(String, Facts, AnyElement)> = FIXED_TOKENS
            .into_iter()
            .map(|(id, fact_label, name, value)| {
                (
                    id.to_owned(),
                    Facts::label(fact_label, format!("{value} px")),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(sample_label_at(cx, name, design::gallery::SWATCH))
                        .child(div().type_caption(cx).child(format!("{value} px")))
                        .into_any_element(),
                )
            })
            .collect();
        rows.push((
            "design-disabled-ink".to_owned(),
            Facts::label("Disabled ink", "Text of a disabled control"),
            div()
                .type_body(cx)
                .text_color(design::disabled_ink(cx))
                .child("Disabled ink")
                .into_any_element(),
        ));
        rows.push((
            "design-scrim".to_owned(),
            Facts::label("Scrim", "Wash under a sheet"),
            div()
                .w(px(design::FORM_LABEL + fixed::GAP_TIGHT * 2.))
                .p(px(fixed::GAP_TIGHT))
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .child(
                    div()
                        .w(px(design::FORM_LABEL))
                        .h(px(fixed::BAR_HEIGHT))
                        .rounded(cx.theme().radius)
                        .bg(design::scrim(cx)),
                )
                .into_any_element(),
        ));
        specimen_rows("design-tokens", "Fixed sizes and the new tokens", rows, cx)
    }

    fn rows_section(cx: &mut App) -> AnyElement {
        let mut rows = Vec::with_capacity(ROW_STATES.len());
        for (name, title, selected, focused, hovered) in ROW_STATES {
            let row = sample_row(name, title, selected, focused, hovered, cx);
            let row = if focused {
                div()
                    .relative()
                    .child(row)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(radius(cx)))
                            .border_1()
                            .border_color(cx.theme().ring),
                    )
                    .into_any_element()
            } else {
                row
            };
            rows.push((
                format!("design-row-{name}"),
                Facts::label(format!("Row {name}"), title),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(sample_label(cx, name))
                    .child(div().flex_1().min_w_0().bg(design::sky(cx)).child(row))
                    .into_any_element(),
            ));
        }
        specimen_rows("design-rows", "Rows", rows, cx)
    }

    fn icon_buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<(String, Vec<AnyElement>)> = IconKind::ALL
            .into_iter()
            .enumerate()
            .map(|(index, kind)| {
                let id = kind.normal_id();
                let off = format!("{id}-disabled");
                let name = match kind {
                    IconKind::Primary => "Send",
                    IconKind::Quiet | IconKind::Secondary => "Thread actions",
                };
                let focus = &self.stops[ICON_STOP + index].focus;
                let facts = |disabled: bool| Facts {
                    disabled,
                    hint: disabled.then(|| DISABLED_REASON.into()),
                    ..Facts::button(name)
                };
                let ready = match kind {
                    IconKind::Secondary => kind.build(&format!("{id}-kit")).selected(),
                    IconKind::Quiet | IconKind::Primary => kind.build(&format!("{id}-kit")),
                };
                (
                    kind.id().to_owned(),
                    vec![
                        div()
                            .id(id.clone())
                            .ui_report_as(Facts {
                                focus: Some(focus.clone()),
                                ..facts(false)
                            })
                            .child(ready.focus(focus))
                            .into_any_element(),
                        div()
                            .id(off.clone())
                            .ui_report_as(facts(true))
                            .child(
                                kind.build(&format!("{off}-kit"))
                                    .skip_tab()
                                    .disabled(DISABLED_REASON),
                            )
                            .into_any_element(),
                    ],
                )
            })
            .collect();
        rows.push((
            "loading".to_owned(),
            vec![
                div()
                    .id("design-icon-button-loading")
                    .ui_report_as(Facts::button("Send"))
                    .child(
                        design::IconButton::primary(
                            "design-icon-button-loading-button",
                            IconName::ArrowUp,
                            "Send",
                        )
                        .loading()
                        .skip_tab(),
                    )
                    .into_any_element(),
            ],
        ));
        state_matrix("design-icon-buttons", "IconButton", rows, cx)
    }

    fn keycaps_section(cx: &App) -> AnyElement {
        let samples = [
            (
                "single",
                "One key",
                vec![design::Keycap::new("design-keycap-single-key", "⌘N")],
                design::Ring::Off,
            ),
            (
                "chord",
                "A chord",
                vec![
                    design::Keycap::new("design-keycap-chord-0", "⌘K"),
                    design::Keycap::new("design-keycap-chord-1", "⌘N"),
                ],
                design::Ring::Off,
            ),
            (
                "unset",
                "No key",
                vec![design::Keycap::unset("design-keycap-unset-key", "Not set")],
                design::Ring::Off,
            ),
            (
                "waiting",
                "Waiting",
                vec![
                    design::Keycap::new("design-keycap-waiting-0", "⌘K"),
                    design::Keycap::waiting("design-keycap-waiting-1"),
                ],
                design::Ring::On,
            ),
            (
                "focused",
                "Focused",
                vec![design::Keycap::new("design-keycap-focused-key", "⌘N")],
                design::Ring::On,
            ),
        ];
        let rows = samples.into_iter().map(|(name, label, keys, ring)| {
            (
                format!("design-keycap-{name}"),
                Facts::label(label, format!("{} px high", design::keycap::HEIGHT)),
                labeled_row(
                    label,
                    design::FORM_LABEL,
                    design::keycaps(keys, ring, cx),
                    None,
                    cx,
                ),
            )
        });
        specimen_rows("design-keycaps", "Keycaps", rows, cx)
    }

    fn marks_section(cx: &mut App) -> AnyElement {
        let mut samples = Vec::with_capacity(MARKS.len());
        for (name, tone, glyph, who) in MARKS {
            let seal = design::Seal::new(name, tone, glyph, who).build(cx);
            samples.push(
                control(
                    format!("design-mark-{name}"),
                    Facts::label(who, tone.word()),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .text_color(cx.theme().foreground)
                        .child(seal)
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        ),
                )
                .into_any_element(),
            );
        }
        swatch_grid("design-marks", "Seal", true, samples, cx)
    }

    fn diamonds_section(cx: &App) -> AnyElement {
        let item = |name: &'static str, size: f32, diamond: Diamond| {
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(diamond.mark(size, cx))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(name),
                )
        };
        let mut items: Vec<AnyElement> = DIAMONDS
            .into_iter()
            .map(|(name, diamond)| {
                control(
                    format!("design-diamond-{name}"),
                    Facts::label(format!("Diamond {name}"), name),
                    item(name, design::almanac::DIAMOND, diamond),
                )
                .into_any_element()
            })
            .collect();
        let large = DIAMONDS
            .into_iter()
            .map(|(name, diamond)| item(name, design::almanac::TIMELINE_DIAMOND, diamond));
        items.push(h_flex().gap_xl(cx).children(large).into_any_element());
        swatch_grid("design-diamonds", "Diamonds", true, items, cx)
    }

    fn meridian_section(cx: &mut Context<Self>) -> AnyElement {
        let strip = meridian_strip(cx);
        let ledger = meridian_ledger(cx);
        section(
            "design-meridian-section",
            "Meridian and ledger",
            h_flex()
                .items_start()
                .gap(px(space(SpaceStep::Xl, cx)))
                .child(ledger)
                .child(strip),
            cx,
        )
    }
}

fn meridian_strip(cx: &App) -> AnyElement {
    let ticks = MERIDIAN_TICKS.into_iter().enumerate().map(|(index, at)| {
        div()
            .id(format!("design-meridian-tick-{}", index + 1))
            .ui_observe_as(Facts::button(format!("Message {}", index + 1)))
            .absolute()
            .top(relative(at))
            .right(px(space(SpaceStep::Sm, cx)))
            .child(Diamond::Ran.mark(fixed::MERIDIAN_TICK, cx))
    });
    div()
        .id("design-meridian")
        .ui_observe_as(Facts::label("Meridian", "3 messages"))
        .relative()
        .w(px(design::gallery::MERIDIAN))
        .h(px(design::gallery::MERIDIAN))
        .child(
            div()
                .absolute()
                .top(px(space(SpaceStep::Sm, cx)))
                .bottom(px(space(SpaceStep::Sm, cx)))
                .right(px(space(SpaceStep::Sm, cx)))
                .w(px(fixed::HAIRLINE))
                .bg(cx.theme().border),
        )
        .children(ticks)
        .child(
            div()
                .id("design-meridian-bar")
                .ui_observe_as(Facts::label("Message in view", "in view"))
                .absolute()
                .top(relative(0.56))
                .right(px(
                    space(SpaceStep::Sm, cx) - (fixed::MERIDIAN_BAR - fixed::HAIRLINE) / 2.
                ))
                .w(px(fixed::MERIDIAN_BAR))
                .h(px(fixed::GAP_TIGHT))
                .rounded(px(fixed::GAP_TIGHT / 2.))
                .bg(cx.theme().foreground),
        )
        .into_any_element()
}

fn meridian_ledger(cx: &App) -> AnyElement {
    let ink = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let rows = MERIDIAN_LEDGER
        .into_iter()
        .map(|(time, yours, text, view)| {
            let (id, label, detail, diamond) = if yours {
                (
                    "design-diamond-yours",
                    "Filled diamond",
                    "yours",
                    Diamond::Ran,
                )
            } else {
                (
                    "design-diamond-agent",
                    "Hollow diamond",
                    "the agent's",
                    Diamond::Next,
                )
            };
            let mark = div()
                .id(id)
                .ui_observe_as(Facts::label(label, detail))
                .child(diamond.mark(fixed::MERIDIAN_TICK, cx));
            h_flex()
                .h(px(design::ROW_ONE_LINE))
                .gap(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(px(radius(cx)))
                .when(view, |row| row.bg(cx.theme().sidebar_accent))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(crate::theme::mono_width(5, cx)))
                        .font_family(mono.clone())
                        .type_caption(cx)
                        .text_color(muted)
                        .child(time),
                )
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .text_color(if yours { ink } else { muted })
                        .child(text),
                )
        });
    design::popover::card(
        "design-meridian-ledger",
        design::popover::Width::At(design::gallery::LEDGER),
        cx,
    )
    .ui_observe_as(Facts::label("Message ledger", "open"))
    .child(v_flex().children(rows))
    .into_any_element()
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
            .child(
                div()
                    .id("design-scroll")
                    .ui_container()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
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
        self.screen.close();
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
