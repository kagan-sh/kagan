//! The design gallery: every token, every control state, on one page for `kg ui design`.

use gpui_kit::component::FocusableExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, actions, div, px, relative,
};
use kg_domain::Color;

use super::Kagan;
use super::screen::{Center, FocusReturn};
use crate::design::choice::ChoiceExt as _;
use crate::design::note::ComposerNote;
use crate::design::{
    self, FOCUS_WIDTH, Glyph as SealGlyph, SpaceScale as _, TypeScale as _, fixed, prose, radius,
    space,
};
use crate::kagan::controls::control;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::{self, Facts};

actions!(design, [Close, NextControl, PreviousControl]);

const CONTEXT: &str = "DesignPage";
const CLOSE_ID: &str = "design-close";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

/// The design layer's button kinds, in the order the gallery lists them.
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

    // The registered id of the gallery's ready button for this kind, and its Tab stop's key.
    fn normal_id(self) -> String {
        format!("design-button-{}-normal", self.id())
    }
}

/// The icon button kinds, in the order the gallery lists them.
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

/// Why the disabled samples are off, shown in their tooltips.
const DISABLED_REASON: &str = "Unavailable until a thread is chosen.";

/// The form-height sample's Tab stop, after Close and the four kinds.
const FORM_STOP: usize = 5;
/// The menu sample's Tab stop.
const MENU_STOP: usize = 6;
/// The first icon button's Tab stop.
const ICON_STOP: usize = 7;

pub(in crate::kagan) struct Page {
    // Close first, then each ready button in `Variant::ALL` order: exactly the page's Tab stops.
    stops: Vec<Stop>,
    scroll: ScrollHandle,
    kagan: gpui_kit::WeakEntity<Kagan>,
    field: gpui_kit::Entity<gpui_kit::component::input::InputState>,
    error_field: gpui_kit::Entity<gpui_kit::component::input::InputState>,
    search: gpui_kit::Entity<gpui_kit::component::input::InputState>,
}

struct Stop {
    focus: FocusHandle,
    // The body control whose bounds design-scroll holds; Close is in the header, so None.
    reveal: Option<String>,
}

impl Page {
    pub(in crate::kagan) fn new(
        kagan: gpui_kit::WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut stops = vec![Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: None,
        }];
        // Close, then each ready button in `Kind::ALL` order, the form-height sample, and each
        // icon button: exactly the page's Tab stops.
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
        let field = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx)
                .placeholder("Name this thread (optional)")
        });
        let error_field = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx).placeholder("claude")
        });
        let search = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx).placeholder("Search settings")
        });
        Self {
            scroll: ScrollHandle::new(),
            kagan,
            field,
            error_field,
            search,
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

    // Tab walks the page's own stops and wraps there, so the window behind it is never reached.
    // Only a stop the scroll column holds is revealed; Close is in the header and moves nothing.
    fn step(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.stops.len();
        let at = window
            .focused(cx)
            .and_then(|focused| self.stops.iter().position(|stop| stop.focus == focused));
        let target = match (at, next) {
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        let stop = &self.stops[target];
        window.focus(&stop.focus, cx);
        if let Some(name) = &stop.reveal {
            self.reveal(window, name, cx);
        }
    }

    // The control's bounds came from the frame that drew it, so they are known before it is focused.
    fn reveal(&self, window: &Window, name: &str, cx: &gpui_kit::App) {
        let Some(field) = ui_registry::bounds(window, name) else {
            return;
        };
        let viewport = self.scroll.bounds();
        if viewport.size.height <= px(0.) {
            return;
        }
        let margin = px(space(design::SpaceStep::Xl, cx));
        let current = self.scroll.offset();
        let y = if field.bottom() + margin > viewport.bottom() {
            current.y - (field.bottom() + margin - viewport.bottom())
        } else if field.top() - margin < viewport.top() {
            current.y + (viewport.top() - (field.top() - margin))
        } else {
            return;
        };
        self.scroll.set_offset(gpui_kit::point(current.x, y));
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

    // The log the list foot opens, with one row per kind of thing it says happened.
    fn activity_section(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use super::activity::{Entry, Subject, What};
        let now = super::activity::now();
        let rows: [(Subject, What, i64); 4] = [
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

    // The three form pieces: one field with its help line, one with an error, a search with its
    // clear slot, and the inline form that lines fields under one label column.
    fn field_section(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let input = |state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
                     id: &'static str,
                     cx: &App| {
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
            .render(input(&self.field, "design-field-input", cx), cx);
        let error = design::Field::new("design-field-error")
            .label("Program")
            .note(design::FieldNote::Error("Enter a program to start.".into()))
            .facts(Facts::input("Program", &self.error_field, cx))
            .render(input(&self.error_field, "design-field-error-input", cx), cx);
        let search =
            design::search_field("design-search", "Search settings", &self.search, window, cx);
        let row = |id: &'static str, label: &'static str, value: &'static str, cx: &App| {
            let body = div()
                .h(px(fixed::FORM_CONTROL_HEIGHT))
                .px(px(space(design::SpaceStep::Sm, cx)))
                .flex()
                .items_center()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .child(value);
            (label, design::Field::new(id).render(body, cx))
        };
        let actions = vec![
            Button::new("design-inline-cancel")
                .small()
                .ghost()
                .label("Cancel")
                .into_any_element(),
            Button::new("design-inline-save")
                .small()
                .primary()
                .label("Save")
                .into_any_element(),
        ];
        let form = design::inline_form(
            "design-inline-form",
            vec![
                row("design-inline-program", "Program", "claude", cx),
                row("design-inline-arguments", "Arguments", "--model opus", cx),
                row("design-inline-name", "Name", "Fast review", cx),
            ],
            actions,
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
            .actions(
                Button::new("design-sample-action")
                    .small()
                    .outline()
                    .label("Action"),
            )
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
        .action(Button::new("design-empty-action").small().label("Action"));
        section(
            "design-components",
            "Components",
            v_flex()
                .gap_sm(cx)
                .child(
                    div()
                        .rounded(cx.theme().radius)
                        .p(px(space(design::SpaceStep::Md, cx)))
                        .child(header),
                )
                .child(
                    div()
                        .rounded(cx.theme().radius)
                        .p(px(space(design::SpaceStep::Md, cx)))
                        .child(empty),
                ),
            cx,
        )
    }

    fn type_section(cx: &mut Context<Self>) -> AnyElement {
        let rows = [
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
        let mut children = Vec::new();
        for (name, label, size, weight) in rows {
            let sample: gpui_kit::Div = if name == "display" {
                design::display_serif(cx).child(label)
            } else {
                let mut sample = div().font_weight(weight).child(label);
                sample = match name {
                    "caption" => sample.type_caption(cx),
                    "title" => sample.type_title(cx),
                    _ => sample.type_body(cx),
                };
                sample
            };
            children.push(control(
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
                    ),
            ));
        }
        section(
            "design-type",
            "Type",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn space_section(cx: &mut Context<Self>) -> AnyElement {
        let steps = [
            ("xs", design::SpaceStep::Xs),
            ("sm", design::SpaceStep::Sm),
            ("md", design::SpaceStep::Md),
            ("lg", design::SpaceStep::Lg),
            ("xl", design::SpaceStep::Xl),
            ("xxl", design::SpaceStep::Xxl),
        ];
        let mut children = Vec::new();
        for (name, step) in steps {
            let value = space(step, cx);
            children.push(control(
                format!("design-space-{name}"),
                Facts::label(format!("Space {name}"), format!("{value} px")),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::FORM_LABEL))
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(div().w(px(value)).h_control(cx).bg(cx.theme().secondary))
                    .child(div().type_caption(cx).child(format!("{value} px"))),
            ));
        }
        section(
            "design-space",
            "Space",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn radius_section(cx: &mut Context<Self>) -> AnyElement {
        let value = radius(cx);
        let samples = [
            ("row", "design-radius-row"),
            ("button", "design-radius-button"),
            ("card", "design-radius-card"),
        ];
        let children: Vec<AnyElement> = samples
            .into_iter()
            .map(|(name, id)| {
                control(
                    id,
                    Facts::label(format!("Radius {name}"), format!("{value} px")),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::FORM_LABEL))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(
                            div()
                                .w(px(design::gallery::SWATCH))
                                .h_control(cx)
                                .rounded(px(value))
                                .border_1()
                                .border_color(cx.theme().border),
                        )
                        .child(div().type_caption(cx).child(format!("{value} px"))),
                )
                .into_any_element()
            })
            .collect();
        section(
            "design-radius",
            "Radius",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    // The chat's own prose, at the reading measure, so a heading's weight and the room around it
    // are checked on the page rather than in one thread.
    fn prose_section(cx: &mut Context<Self>) -> AnyElement {
        let sample = "\n\n### A heading at 13 points\n\n#### A fourth-level heading\n\n\
                      The hero pins itself to the viewport, so at 600 points tall the copy and the \
                      land compete for the same space. A shorter minimum height lets the copy stay \
                      above the fold, and the land keeps its clearance on a tall window.\n\n\
                      ```sh\nkg plugin install ./examples/plugins/chat\n```\n";
        section(
            "design-prose",
            "Prose",
            v_flex().gap_sm(cx).child(control(
                "design-prose-measure",
                Facts::label(
                    "Prose measure",
                    format!("{} px, about 95 characters", prose::MEASURE),
                ),
                v_flex()
                    .w_full()
                    .max_w(px(prose::MEASURE))
                    .gap_sm(cx)
                    .type_body(cx)
                    .line_height(gpui_kit::relative(prose::LINE_HEIGHT))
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
                    )),
            )),
            cx,
        )
    }

    fn palette_section(cx: &mut Context<Self>) -> AnyElement {
        let palette = design::palette_tokens(cx);
        let tokens: [(&str, Color); 16] = [
            ("bg", palette.bg),
            ("sky", palette.sky()),
            ("surface", palette.surface),
            ("raised", palette.raised),
            ("hover", palette.hover.unwrap_or(palette.raised)),
            ("ink", palette.ink),
            ("muted", palette.muted),
            ("line", palette.line),
            ("accent", palette.accent),
            ("action", palette.action.unwrap_or(palette.ink)),
            ("primaryForeground", palette.primary_foreground),
            ("working", palette.working),
            ("needs", palette.needs),
            ("failed", palette.failed),
            ("idle", palette.idle),
            ("added", palette.added()),
        ];
        let swatches = tokens.into_iter().map(|(name, color)| {
            let hex = color.hex();
            control(
                format!("design-palette-{name}"),
                Facts::label(format!("Palette {name}"), color.hex()),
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
        });
        section(
            "design-palette",
            "Palette",
            h_flex().flex_wrap().gap_sm(cx).children(swatches),
            cx,
        )
    }

    fn alpha_section(cx: &mut Context<Self>) -> AnyElement {
        let names = [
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
        let rows: Vec<AnyElement> = names
            .into_iter()
            .map(|(name, value)| {
                control(
                    format!("design-alpha-{name}"),
                    Facts::label(format!("Alpha {name}"), format!("{value}")),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::gallery::SWATCH))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(
                            div()
                                .w(px(design::gallery::SWATCH))
                                .h(px(fixed::BAR_HEIGHT))
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().foreground.opacity(value)),
                        )
                        .child(div().type_caption(cx).child(format!("{value}"))),
                )
                .into_any_element()
            })
            .collect();
        section(
            "design-alpha",
            "Alpha",
            v_flex().gap_sm(cx).children(rows),
            cx,
        )
    }

    fn buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<gpui_kit::Div> = Vec::new();
        for (index, kind) in Kind::ALL.into_iter().enumerate() {
            let id = kind.normal_id();
            let off = format!("design-button-{}-disabled", kind.id());
            let focus = self.stops[index + 1].focus.clone();
            rows.push(
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(sample_label(cx, kind.id()))
                    .child(kind.build(&id, "Button").focus(&focus))
                    .child(
                        kind.build(&off, "Button")
                            .disabled(DISABLED_REASON)
                            .tab_stop(false),
                    ),
            );
        }
        // The one other height: the 32-point button the forms put at their foot.
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "form"))
                .child(
                    design::Button::primary("design-button-form", "Start")
                        .height(design::Height::Form)
                        .focus(&self.stops[FORM_STOP].focus),
                )
                .child(
                    design::Button::secondary("design-button-form-disabled", "Cancel")
                        .height(design::Height::Form)
                        .disabled(DISABLED_REASON)
                        .tab_stop(false),
                ),
        );
        rows.extend(self.button_states(cx));
        section(
            "design-buttons",
            "Buttons",
            v_flex().gap_sm(cx).children(rows),
            cx,
        )
    }

    // The builder's other states: an icon, its tooltip, a chosen control, a turn running, the menu
    // a button opens, and its click.
    fn button_states(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::Div> {
        let mut rows = Vec::new();
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "icon + tooltip"))
                .child(
                    design::Button::primary("design-button-icon", "Run")
                        .icon(IconName::Play)
                        .tooltip("Run the command"),
                ),
        );
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "selected"))
                .child(
                    design::Button::secondary("design-button-selected", "Files")
                        .selected(true)
                        .tooltip("The chosen filter"),
                ),
        );
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "loading"))
                .child(design::Button::primary("design-button-loading", "Stopping").loading(true)),
        );
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "menu"))
                .child(
                    design::Button::secondary("design-button-menu", "Sort")
                        .tooltip("Sort the list")
                        .focus(&self.stops[MENU_STOP].focus)
                        .menu(|menu, _, _| menu.item(PopupMenuItem::label("Newest first"))),
                ),
        );
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "action"))
                .child(
                    design::Button::quiet("design-button-top", "Back to top")
                        .tooltip("Scroll the gallery to the top")
                        .tab_stop(false)
                        .on_click({
                            let scroll = self.scroll.clone();
                            move |_, _, _| scroll.set_offset(gpui_kit::point(px(0.), px(0.)))
                        }),
                ),
        );
        rows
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
                    .pt(px(space(design::SpaceStep::Sm, cx)))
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
                    .py(px(space(design::SpaceStep::Sm, cx)))
                    .type_body(cx)
                    .child("Thread search, commands, keys and saved prompts."),
            )
            .child(design::overlay::footer(
                None,
                design::overlay::Fade::None,
                cx,
            ))
            .ui_container();
        let one_line = h_flex()
            .min_h(px(design::ROW_ONE_LINE))
            .items_center()
            .px_sm(cx)
            .child("One line");
        let two_line = h_flex()
            .min_h(px(design::ROW_TWO_LINE))
            .items_center()
            .justify_between()
            .px_sm(cx)
            .rounded(cx.theme().radius)
            .child(
                v_flex()
                    .gap(px(design::fixed::GAP_TIGHT))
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
        let switches = h_flex()
            .items_center()
            .gap_sm(cx)
            .px_sm(cx)
            .child(div().type_caption(cx).text_color(muted).child("Off"))
            .child(design::popover::switch(design::popover::Switch::Off, cx))
            .child(div().type_caption(cx).text_color(muted).child("On"))
            .child(design::popover::switch(design::popover::Switch::On, cx));
        let menu = design::popover::card(
            "design-popover",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .flex()
        .flex_col()
        .child(one_line)
        .child(two_line)
        .child(switches)
        .ui_container();
        section(
            "design-overlays",
            "Overlay and Popover",
            v_flex()
                .gap_sm(cx)
                .child(control(
                    "design-overlay-card",
                    Facts::label("Overlay", "560 point layer"),
                    overlay,
                ))
                .child(control(
                    "design-popover-card",
                    Facts::label("Popover", "320 point menu"),
                    menu,
                )),
            cx,
        )
    }

    fn choice_section(window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sample = |id: &'static str, label: &'static str, chosen: bool| {
            let mut row = h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .px_sm(cx)
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().transparent)
                .child(div().type_body(cx).child(label))
                .child(div().flex_1())
                .child(design::choice::slot(
                    chosen.then(|| design::choice::check(format!("{id}-check"), cx)),
                ));
            if chosen {
                row = row.chosen(cx);
            }
            control(
                id,
                Facts::label(label, if chosen { "chosen" } else { "at rest" }),
                row,
            )
            .into_any_element()
        };
        let chosen_row = sample("design-choice-row", "Chosen row", true);
        let rest_row = sample("design-choice-rest", "Row at rest", false);
        let tile = {
            let mut tile = v_flex()
                .w(px(design::gallery::SWATCH))
                .gap_sm(cx)
                .p_xl(cx)
                .rounded(cx.theme().radius)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().type_body(cx).child("Tile"))
                        .child(design::choice::slot(Some(design::choice::check(
                            "design-choice-tile-check".to_owned(),
                            cx,
                        )))),
                );
            tile = tile.chosen(cx);
            control(
                "design-choice-tile",
                Facts::label("Chosen tile", "chosen"),
                tile,
            )
            .into_any_element()
        };
        let segment = control(
            "design-choice-segment",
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
                .render(window, cx),
        )
        .into_any_element();
        section(
            "design-choice",
            "Selection",
            v_flex()
                .gap_sm(cx)
                .child(chosen_row)
                .child(rest_row)
                .child(tile)
                .child(segment),
            cx,
        )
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
        let lines = notes.into_iter().map(|(id, note)| {
            control(
                id,
                Facts::label(note.tone().word(), note.text()),
                design::note::line(&format!("{id}-line"), &note, cx),
            )
            .into_any_element()
        });
        section("design-notes", "Notes", v_flex().children(lines), cx)
    }

    fn tokens_section(cx: &mut Context<Self>) -> AnyElement {
        let sizes = [
            ("gap-tight", fixed::GAP_TIGHT),
            ("gap-icon", fixed::GAP_ICON),
            ("segment-item", fixed::SEGMENT_ITEM),
            ("child-indent", fixed::CHILD_INDENT),
            ("bar-height", fixed::BAR_HEIGHT),
            ("traffic-light-inset", fixed::TRAFFIC_LIGHT_INSET),
            ("form-control-height", fixed::FORM_CONTROL_HEIGHT),
            ("empty-mark", fixed::EMPTY_MARK),
            ("empty-line", fixed::EMPTY_LINE),
            ("pill", fixed::PILL),
            ("tool", fixed::TOOL),
            ("rule-height", fixed::RULE_HEIGHT),
            ("kind-column", fixed::KIND_COLUMN),
        ];
        let mut children: Vec<AnyElement> = sizes
            .into_iter()
            .map(|(name, value)| {
                control(
                    format!("design-fixed-{name}"),
                    Facts::label(format!("Fixed {name}"), format!("{value} px")),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::gallery::SWATCH))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(div().type_caption(cx).child(format!("{value} px"))),
                )
                .into_any_element()
            })
            .collect();
        children.push(
            control(
                "design-focus-width",
                Facts::label("Focus width", format!("{FOCUS_WIDTH} px")),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::SWATCH))
                            .text_color(cx.theme().muted_foreground)
                            .child("focus-width"),
                    )
                    .child(div().type_caption(cx).child(format!("{FOCUS_WIDTH} px"))),
            )
            .into_any_element(),
        );
        children.push(
            control(
                "design-disabled-ink",
                Facts::label("Disabled ink", "Text of a disabled control"),
                div()
                    .type_body(cx)
                    .text_color(design::disabled_ink(cx))
                    .child("Disabled ink"),
            )
            .into_any_element(),
        );
        children.push(
            control(
                "design-scrim",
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
                    ),
            )
            .into_any_element(),
        );
        section(
            "design-tokens",
            "Fixed sizes and the new tokens",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn rows_section(cx: &mut Context<Self>) -> AnyElement {
        let long = "A title long enough that the row has to end it with an ellipsis, not a jump";
        let rows = [
            ("rest", "A thread at rest", false, false, false),
            ("hover", "A hovered thread", false, false, true),
            ("selected", "The chosen thread", true, false, false),
            ("focused", "A focused thread", false, true, false),
            ("long", long, false, false, false),
        ];
        let children: Vec<AnyElement> = rows
            .into_iter()
            .map(|(name, title, selected, focused, hovered)| {
                let row = sample_row(name, title, selected, focused, hovered, cx);
                let row = if focused {
                    div()
                        .relative()
                        .child(row)
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(crate::theme::radius(cx)))
                                .border_1()
                                .border_color(cx.theme().ring),
                        )
                        .into_any_element()
                } else {
                    row
                };
                control(
                    format!("design-row-{name}"),
                    Facts::label(format!("Row {name}"), title),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::FORM_LABEL))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .bg(crate::design::sky(cx))
                                .child(row),
                        ),
                )
                .into_any_element()
            })
            .collect();
        section(
            "design-rows",
            "Rows",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn icon_buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        for (index, kind) in IconKind::ALL.into_iter().enumerate() {
            let id = kind.normal_id();
            let off = format!("{id}-disabled");
            let name = match kind {
                IconKind::Primary => "Send",
                IconKind::Quiet | IconKind::Secondary => "Thread actions",
            };
            let focus = self.stops[ICON_STOP + index].focus.clone();
            let facts = |disabled: bool| Facts {
                disabled,
                hint: disabled.then(|| DISABLED_REASON.into()),
                ..Facts::button(name)
            };
            let ready = match kind {
                IconKind::Secondary => kind.build(&id).selected(true),
                IconKind::Quiet | IconKind::Primary => kind.build(&id),
            };
            rows.push(
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(sample_label(cx, kind.id()))
                    .child(
                        div()
                            .id(id.clone())
                            .ui_report_as(Facts {
                                focus: Some(focus.clone()),
                                ..facts(false)
                            })
                            .child(ready.focus(&focus)),
                    )
                    .child(
                        div()
                            .id(off.clone())
                            .ui_report_as(facts(true))
                            .child(kind.build(&off).tab_stop(false).disabled(DISABLED_REASON)),
                    ),
            );
        }
        rows.push(
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(sample_label(cx, "loading"))
                .child(
                    div()
                        .id("design-icon-button-loading")
                        .ui_report_as(Facts::button("Send"))
                        .child(
                            design::IconButton::primary(
                                "design-icon-button-loading-button",
                                IconName::ArrowUp,
                                "Send",
                            )
                            .loading(true)
                            .tab_stop(false),
                        ),
                ),
        );
        section(
            "design-icon-buttons",
            "IconButton",
            v_flex().gap_sm(cx).children(rows),
            cx,
        )
    }

    fn keycaps_section(cx: &mut Context<Self>) -> AnyElement {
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
            control(
                format!("design-keycap-{name}"),
                Facts::label(label, format!("{} px high", design::keycap::HEIGHT)),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::FORM_LABEL))
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    )
                    .child(design::keycaps(keys, ring, cx)),
            )
            .into_any_element()
        });
        section(
            "design-keycaps",
            "Keycaps",
            v_flex().gap_sm(cx).children(rows),
            cx,
        )
    }

    fn marks_section(cx: &mut Context<Self>) -> AnyElement {
        let marks = [
            (
                "idle",
                crate::theme::Tone::Idle,
                SealGlyph::Agent("agents/claude.svg"),
                "Claude Code",
            ),
            (
                "working",
                crate::theme::Tone::Busy,
                SealGlyph::Agent("agents/claude.svg"),
                "Claude Code",
            ),
            (
                "needs",
                crate::theme::Tone::Needs,
                SealGlyph::Agent("agents/codex.svg"),
                "Codex",
            ),
            (
                "failed",
                crate::theme::Tone::Failed,
                SealGlyph::Agent("agents/gemini.svg"),
                "Gemini CLI",
            ),
            (
                "ended",
                crate::theme::Tone::Ended,
                SealGlyph::Terminal,
                "Terminal",
            ),
        ];
        let samples: Vec<AnyElement> = marks
            .into_iter()
            .map(|(name, tone, glyph, who)| {
                control(
                    format!("design-mark-{name}"),
                    Facts::label(who, tone.word()),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .text_color(cx.theme().foreground)
                        .child(design::Seal::new(name, tone, glyph, who).build(cx))
                        .child(
                            div()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        ),
                )
                .into_any_element()
            })
            .collect();
        section(
            "design-marks",
            "Seal",
            h_flex().flex_wrap().gap_xl(cx).children(samples),
            cx,
        )
    }

    // C37's one shape, at the two sizes the almanac draws it: a run that ran, one that failed,
    // and the one still to come.
    fn diamonds_section(cx: &mut Context<Self>) -> AnyElement {
        let samples = [
            ("ran", design::Diamond::Ran),
            ("failed", design::Diamond::Failed),
            ("next", design::Diamond::Next),
        ];
        let small = samples.into_iter().map(|(name, diamond)| {
            control(
                format!("design-diamond-{name}"),
                Facts::label(format!("Diamond {name}"), name),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(diamond.mark(design::almanac::DIAMOND, cx))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    ),
            )
        });
        let large = samples.into_iter().map(|(name, diamond)| {
            h_flex()
                .min_h_row(cx)
                .items_center()
                .gap_sm(cx)
                .child(diamond.mark(design::almanac::TIMELINE_DIAMOND, cx))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(name),
                )
        });
        section(
            "design-diamonds",
            "Diamonds",
            h_flex()
                .flex_wrap()
                .gap_xl(cx)
                .children(small)
                .child(h_flex().gap_xl(cx).children(large)),
            cx,
        )
    }
    #[expect(
        clippy::too_many_lines,
        reason = "one gallery sample: the strip, its ticks and the ledger beside it"
    )]
    fn meridian_section(cx: &mut Context<Self>) -> AnyElement {
        let line = cx.theme().border;
        let ink = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let ticks: Vec<AnyElement> = [0.18, 0.46, 0.74]
            .into_iter()
            .enumerate()
            .map(|(index, at)| {
                div()
                    .id(format!("design-meridian-tick-{}", index + 1))
                    .ui_observe_as(Facts::button(format!("Message {}", index + 1)))
                    .absolute()
                    .top(relative(at))
                    .right(px(space(design::SpaceStep::Sm, cx)))
                    .child(design::Diamond::Ran.mark(fixed::MERIDIAN_TICK, cx))
                    .into_any_element()
            })
            .collect();
        let strip = div()
            .id("design-meridian")
            .ui_observe_as(Facts::label("Meridian", "3 messages"))
            .relative()
            .w(px(design::gallery::MERIDIAN))
            .h(px(design::gallery::MERIDIAN))
            .child(
                div()
                    .absolute()
                    .top(px(space(design::SpaceStep::Sm, cx)))
                    .bottom(px(space(design::SpaceStep::Sm, cx)))
                    .right(px(space(design::SpaceStep::Sm, cx)))
                    .w(px(fixed::HAIRLINE))
                    .bg(line),
            )
            .children(ticks)
            .child(
                div()
                    .id("design-meridian-bar")
                    .ui_observe_as(Facts::label("Message in view", "in view"))
                    .absolute()
                    .top(relative(0.56))
                    .right(px(space(design::SpaceStep::Sm, cx)
                        - (fixed::MERIDIAN_BAR - fixed::HAIRLINE) / 2.))
                    .w(px(fixed::MERIDIAN_BAR))
                    .h(px(fixed::GAP_TIGHT))
                    .rounded(px(fixed::GAP_TIGHT / 2.))
                    .bg(ink),
            );
        let rows = [
            ("09:41", true, "question 1", false),
            ("09:42", false, "answer 1", true),
            ("09:44", true, "question 2", false),
        ]
        .into_iter()
        .map(|(time, yours, text, view)| {
            let mark = if yours {
                div()
                    .id("design-diamond-yours")
                    .ui_observe_as(Facts::label("Filled diamond", "yours"))
                    .child(design::Diamond::Ran.mark(fixed::MERIDIAN_TICK, cx))
                    .into_any_element()
            } else {
                div()
                    .id("design-diamond-agent")
                    .ui_observe_as(Facts::label("Hollow diamond", "the agent's"))
                    .child(design::Diamond::Next.mark(fixed::MERIDIAN_TICK, cx))
                    .into_any_element()
            };
            h_flex()
                .h(px(design::ROW_ONE_LINE))
                .gap(px(space(design::SpaceStep::Sm, cx)))
                .px(px(space(design::SpaceStep::Sm, cx)))
                .rounded(px(radius(cx)))
                .when(view, |row| row.bg(cx.theme().sidebar_accent))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(crate::theme::mono_width(5, cx)))
                        .font_family(mono.clone())
                        .type_caption(cx)
                        .text_color(muted)
                        .child((*time).to_owned()),
                )
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .text_color(if yours { ink } else { muted })
                        .child((*text).to_owned()),
                )
                .into_any_element()
        });
        let ledger = design::popover::card(
            "design-meridian-ledger",
            design::popover::Width::At(design::gallery::LEDGER),
            cx,
        )
        .ui_observe_as(Facts::label("Message ledger", "open"))
        .child(v_flex().children(rows));
        section(
            "design-meridian-section",
            "Meridian and ledger",
            h_flex()
                .items_start()
                .gap(px(space(design::SpaceStep::Xl, cx)))
                .child(ledger)
                .child(strip),
            cx,
        )
    }
}

fn sample_row(
    name: &str,
    title: &str,
    selected: bool,
    focused: bool,
    hovered: bool,
    cx: &mut Context<Page>,
) -> AnyElement {
    let id = format!("design-row-{name}");
    design::Row::new(
        id.clone(),
        div().min_w_0().text_ellipsis().child(title.to_owned()),
    )
    .leading(
        design::Seal::new(
            name,
            crate::theme::Tone::Idle,
            SealGlyph::Agent("agents/claude.svg"),
            "Claude Code",
        )
        .build(cx),
    )
    .trailing(
        design::IconButton::new(format!("{id}-action"), IconName::Ellipsis, "Thread actions")
            .tab_stop(false),
    )
    .selected(selected)
    .focused(focused)
    .hovered(hovered)
    .build(cx)
    .into_any_element()
}

fn sample_label(cx: &App, name: &str) -> AnyElement {
    div()
        .type_caption(cx)
        .w(px(design::FORM_LABEL))
        .text_color(cx.theme().muted_foreground)
        .child(name.to_owned())
        .into_any_element()
}

fn section(
    id: &'static str,
    title: &'static str,
    body: impl IntoElement,
    cx: &mut Context<Page>,
) -> AnyElement {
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
