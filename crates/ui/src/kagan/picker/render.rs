use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::Focusable as _;
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::FocusableExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, RenderOnce, Role, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{Program, ProgramSource};

use super::list::{Version, version_of};
use super::mark::program_mark;
use super::saved;
use super::{COLUMNS, CONTEXT, CUSTOM_CONTEXT, GRID_CONTEXT, Mode, Picker, Programs};
use super::{CloseCustomCommand, RetryPrograms};
use crate::kagan::controls::program_key;
use crate::kagan::controls::{CONTROL_HEIGHT, control, dispatch, note};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// A card fills its column and is this tall: the mark on the left, the name and its caption, then a
// saved program's buttons along the bottom.
const CARD_HEIGHT: f32 = 68.;
// The grid shows this many rows of cards, then scrolls: three rows hold nine cards, and a tenth
// scrolls into view.
const VISIBLE_ROWS: f32 = 3.;

#[derive(IntoElement)]
struct ProgramCard {
    program: Program,
    selected: bool,
    index: usize,
    picker: WeakEntity<Picker>,
}

#[derive(IntoElement)]
struct CardBody {
    program: Program,
    key: String,
    name: String,
    label: String,
    caption: Option<(String, String)>,
}

impl RenderOnce for CardBody {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Md, cx)))
            .child(program_mark(&self.program, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(
                        div()
                            .id(format!("program-name-{}", self.key))
                            .ui_container()
                            .max_w_full()
                            .type_body(cx)
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .aria_label(self.name)
                            .child(self.label),
                    )
                    .children(self.caption.map(|(id, text)| {
                        div()
                            .id(id)
                            .ui_container()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .max_w_full()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .aria_label(text.clone())
                            .child(text)
                    })),
            )
    }
}

impl RenderOnce for ProgramCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Version {
            shown: version,
            full: full_version,
        } = version_of(&self.program);
        let tooltip = match self.program.source {
            ProgramSource::Saved => Some(self.program.command.clone()),
            _ => full_version,
        };
        let key = program_key(&self.program);
        let label = self.program.label.clone();
        // One caption under the name: an agent's version, or a program's command.
        let caption = match self.program.source {
            ProgramSource::Known => Some((format!("program-version-{key}"), version)),
            ProgramSource::Shell | ProgramSource::Saved => Some((
                format!("program-command-{key}"),
                self.program.command.clone(),
            )),
        };
        // The selected card says so in words too, not only by its fill.
        let name = if self.selected {
            format!("{label}, selected")
        } else {
            label.clone()
        };
        let card_group = format!("program-card-{key}");
        let actions = saved::card_actions(&self.program, &self.picker, &card_group, self.selected);
        let picker = self.picker.clone();
        let index = self.index;
        v_flex()
            .id(format!("program-{key}"))
            .when_some(tooltip, |card, tip| {
                card.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .ui_observe_as(Facts {
                role: Role::ListBoxOption,
                selected: Some(self.selected),
                ..Facts::button(name.clone())
            })
            .group(card_group)
            .w_full()
            .h(px(CARD_HEIGHT))
            .relative()
            .overflow_hidden()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(if self.selected {
                cx.theme().foreground
            } else {
                cx.theme().border
            })
            .when(self.selected, |card| {
                // The chosen card's own edge, inside the corner, so it reads as chosen and not hovered.
                card.bg(cx.theme().secondary).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(crate::theme::brand_color(cx)),
                )
            })
            .on_click(move |_, window, cx| {
                _ = picker.update(cx, |this, cx| this.pick(index, window, cx));
            })
            .child(CardBody {
                program: self.program,
                key,
                name,
                label,
                caption,
            })
            .children(actions.map(|actions| {
                h_flex()
                    .w_full()
                    .justify_end()
                    .px(px(space(SpaceStep::Md, cx)))
                    .pb(px(space(SpaceStep::Xs, cx)))
                    .child(actions)
            }))
    }
}

// The Custom command button under the grid. It opens the program line fields below it, and spans
// the column so it reads as this section's own button rather than a stray one.
fn custom_toggle(open: bool, cx: &App) -> AnyElement {
    let label = if open {
        "Hide custom command"
    } else {
        "Custom command"
    };
    h_flex()
        .w_full()
        .key_context(CUSTOM_CONTEXT)
        .child(
            control(
                "custom-command-toggle",
                Facts::button(label),
                Button::new("custom-command-toggle-button")
                    .outline()
                    .w_full()
                    .h(px(CONTROL_HEIGHT))
                    .px(px(space(SpaceStep::Md, cx)))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(gpui_kit::assets::IconName::SquareTerminal)
                                    .with_size(px(14.)),
                            )
                            .child(div().type_body(cx).child(label)),
                    )
                    .on_click(dispatch(crate::kagan::ToggleCustomCommand)),
            )
            .w_full(),
        )
        .into_any_element()
}

// The first row's cards share a top edge, so the cards in that row are the columns.
fn columns_of(bounds: &[Bounds<Pixels>]) -> usize {
    let Some(first) = bounds.first() else {
        return usize::from(COLUMNS);
    };
    bounds
        .iter()
        .take_while(|bounds| bounds.origin.y == first.origin.y)
        .count()
        .max(1)
}

fn programs_failed(message: &str, muted: Hsla, cx: &App) -> AnyElement {
    // The message sits above the button: a long path in it must not push the Retry out of view.
    v_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .w_full()
                .type_body(cx)
                .text_color(muted)
                .child(format!("Couldn’t look for programs: {message}")),
        )
        .child(control(
            "programs-retry",
            Facts::button("Retry"),
            Button::new("programs-retry-button")
                .small()
                .outline()
                .label("Retry")
                .on_click(dispatch(RetryPrograms)),
        ))
        .into_any_element()
}

impl Picker {
    fn grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let gap = space(SpaceStep::Md, cx);
        // The custom command's fields sit under the grid, so its grid folds to one row of cards.
        let rows = if self.mode == Mode::Custom {
            1.
        } else {
            VISIBLE_ROWS
        };
        let height = px(rows * CARD_HEIGHT + (rows - 1.) * gap);
        let picker: WeakEntity<Picker> = cx.weak_entity();
        let cards = &self.cards;
        let measured = picker.clone();
        let mut grid = div()
            .on_children_prepainted(move |bounds: Vec<Bounds<Pixels>>, _, cx| {
                let columns = columns_of(&bounds);
                _ = measured.update(cx, |this, _| this.cards.columns = columns);
            })
            .id("program-list")
            .key_context(GRID_CONTEXT)
            .ui_observe_as(Facts {
                role: Role::ListBox,
                focus: Some(self.grid.clone()),
                ..Facts::button("Programs")
            })
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .w_full()
            .grid()
            .grid_cols(COLUMNS)
            .gap(px(gap))
            .max_h(height);
        for (index, program) in cards.search.matches.iter().enumerate() {
            grid = grid.child(ProgramCard {
                program: program.clone(),
                selected: cards.search.cursor == index && self.mode == Mode::Catalog,
                index,
                picker: picker.clone(),
            });
        }
        grid.into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let body: AnyElement = match &self.state {
            Programs::Failed(message) => programs_failed(message, muted, cx),
            Programs::Loading => div()
                .id("program-loading")
                .ui_container()
                .flex()
                .items_center()
                .h(px(crate::theme::row_height(cx)))
                .px_2()
                .type_body(cx)
                .text_color(muted)
                .aria_label("Looking for programs…")
                .child("Looking for programs…")
                .into_any_element(),
            Programs::Loaded => self.grid(cx),
        };
        // Off while the custom command is open: its field shows the same reason beside it.
        // Off with no match too: the grid's own card says what to do.
        let custom = self.mode == Mode::Custom;
        let matched = !self.cards.search.matches.is_empty();
        let reason = self.command(cx).err().filter(|_| !custom && matched);
        v_flex()
            .key_context(CONTEXT)
            .gap_2()
            .on_action(cx.listener(|this, _: &CloseCustomCommand, window, cx| {
                if this.mode == Mode::Custom {
                    this.close_custom(window, cx);
                } else {
                    cx.emit(super::Close);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| {
                this.move_by(-(this.cards.columns.cast_signed()), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| {
                this.move_by(this.cards.columns.cast_signed(), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                // Only the grid has this context, so Enter here starts the selected card.
                if this.mode == Mode::Custom {
                    return;
                }
                this.confirm(cx);
            }))
            .child(
                control(
                    "program-search",
                    Facts::input("Search programs", &self.search, cx),
                    Input::new(&self.search)
                        // One ring: the field's own border in the focus token, inside its bounds, so
                        // no parent clips it. The outer ring doubled it.
                        .focus_ring(false)
                        .border_color(super::list::focus_border(
                            self.search.focus_handle(cx).is_focused(window),
                            cx,
                        ))
                        .text_size(gpui_kit::px(crate::theme::type_body(cx)))
                        .min_h(px(CONTROL_HEIGHT))
                        .small(),
                )
                .flex()
                .h(px(CONTROL_HEIGHT)),
            )
            .when(!matched && matches!(self.state, Programs::Loaded), |this| {
                this.child(
                    div()
                        .id("program-empty")
                        .ui_container()
                        .type_body(cx)
                        .text_color(muted)
                        .aria_label(format!(
                            "No program matches “{}”. Clear the search to see them all.",
                            self.cards.search.query
                        ))
                        .child(format!(
                            "No program matches “{}”. Clear the search to see them all.",
                            self.cards.search.query
                        )),
                )
            })
            .child(body)
            // 8 above the grid's own 8: sixteen between the grid and the button.
            .child(
                div()
                    .pt(px(space(SpaceStep::Sm, cx)))
                    .child(custom_toggle(custom, cx)),
            )
            .when_some(reason, |this, reason| {
                this.child(note("program-reason", reason, muted, cx))
            })
            .when_some(self.notice.clone(), |this, text| {
                this.child(saved::notice(text, cx))
            })
            .when(custom, |this| this.child(self.render_custom(window, cx)))
    }
}
