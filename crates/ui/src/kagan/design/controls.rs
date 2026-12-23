use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::PopupMenuItem;
use kg_kit::component::{IconName, StyledExt as _, h_flex, v_flex};

use super::specimens::{DIAMONDS, IconKind, Kind, MARKS};
use super::{
    DISABLED_REASON, FORM_STOP, ICON_STOP, MENU_STOP, labeled_row, section, specimen_rows,
    state_matrix, swatch_grid,
};
use crate::design::Diamond;
use crate::design::choice::ChoiceExt as _;
use crate::design::note::ComposerNote;
use crate::design::{self, SpaceScale as _, SpaceStep, TypeScale as _, fixed, space};
use crate::kagan::controls::control;
use crate::kagan::design::state::Page;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Page {
    pub(super) fn buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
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
                        .on_click(move |_, _, _| scroll.set_offset(gpui::point(px(0.), px(0.))))
                        .into_any_element(),
                ],
            ),
        ]);
        state_matrix("design-buttons", "Buttons", rows, cx)
    }

    pub(super) fn overlays_section(cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn choice_section(window: &mut Window, cx: &mut App) -> AnyElement {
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

    pub(super) fn note_section(cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn icon_buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn keycaps_section(cx: &App) -> AnyElement {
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

    pub(super) fn marks_section(cx: &mut App) -> AnyElement {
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

    pub(super) fn diamonds_section(cx: &App) -> AnyElement {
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
}
