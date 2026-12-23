use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _, ScrollHandle, Styled as _,
    WeakEntity, Window, div, px, relative,
};
use kg_kit::component::FocusableExt as _;
use kg_kit::component::input::{Input, InputState};
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};

use super::specimens::{ALPHAS, FIXED_TOKENS, PALETTE, RADII, ROW_STATES, SPACES, TYPES};
use super::{
    control, labeled_row, sample_label, sample_label_at, sample_row, section, specimen_rows,
    swatch_grid,
};
use crate::design::{
    self, SpaceScale as _, SpaceStep, TypeScale as _, fixed, prose, radius, space,
};
use crate::kagan::activity::state::{Entry, Subject, What};
use crate::kagan::design::state::Page;
use crate::kagan::main_window;
use crate::ui_registry::Facts;

impl Page {
    pub(super) fn activity_section(window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = crate::kagan::activity::now();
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
        let kagan = main_window::front(cx)
            .map_or_else(WeakEntity::new_invalid, |(_, kagan)| kagan.downgrade());
        let card = crate::kagan::activity::log::card(
            &entries,
            now,
            &ScrollHandle::new(),
            &kagan,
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

    pub(super) fn field_section(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn components_section(cx: &mut Context<Self>) -> AnyElement {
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
            kg_kit::icons::IconName::FileDiff,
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

    pub(super) fn type_section(cx: &App) -> AnyElement {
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

    pub(super) fn space_section(cx: &App) -> AnyElement {
        let rows = SPACES.into_iter().map(|(name, step)| {
            let value = space(step, cx);
            (
                format!("design-space-{name}"),
                Facts::label(format!("Space {name}"), format!("{value} px")),
                labeled_row(
                    name,
                    design::FORM_LABEL,
                    div()
                        .w(px(value))
                        .h_control(cx)
                        .bg(cx.theme().muted_foreground),
                    Some(format!("{value} px")),
                    cx,
                ),
            )
        });
        specimen_rows("design-space", "Space", rows, cx)
    }

    pub(super) fn radius_section(cx: &App) -> AnyElement {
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

    pub(super) fn prose_section(cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn palette_section(cx: &App) -> AnyElement {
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

    pub(super) fn alpha_section(cx: &App) -> AnyElement {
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

    pub(super) fn tokens_section(cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn rows_section(cx: &mut App) -> AnyElement {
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
                            .border(px(crate::theme::FOCUS_WIDTH))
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
}
