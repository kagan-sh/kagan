use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::Focusable as _;
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::FocusableExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, RenderOnce, Role, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    div, px,
};
use kg_domain::{Program, ProgramSource};

use super::list::{Version, version_of};
use super::mark::program_mark;
use super::saved;
use super::{COLUMNS, CONTEXT, CUSTOM_CONTEXT, GRID_CONTEXT, Mode, Picker, Programs};
use super::{CloseCustomCommand, RetryPrograms};
use crate::kagan::controls::program_key;
use crate::kagan::controls::{CONTROL_HEIGHT, control, dispatch, hint};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// A card is this tall: the mark on the left, the name and its caption.
const CARD_HEIGHT: f32 = 56.;
// The focus ring is this thick, hugging the card's accent edge.
const RING: f32 = 2.;
// The grid shows this many rows of cards, then scrolls: three rows hold nine cards.
const VISIBLE_ROWS: usize = 3;
#[derive(IntoElement)]
struct ProgramCard {
    program: Program,
    selected: bool,
    focused: bool,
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
            .min_w_0()
            .min_h_0()
            .items_center()
            .gap(px(space(SpaceStep::Md, cx)))
            .px(px(space(SpaceStep::Md, cx)))
            .child(program_mark(&self.program, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .id(format!("program-name-{}", self.key))
                            .ui_container()
                            .max_w_full()
                            .type_body(cx)
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .aria_label(self.name)
                            .child(self.label),
                    )
                    .children(self.caption.map(|(id, text)| {
                        div()
                            .id(id)
                            .ui_container()
                            .type_small(cx)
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
        let actions =
            saved::card_actions(&self.program, &self.picker, &card_group, self.selected, cx);
        let picker = self.picker.clone();
        let index = self.index;
        // The ring lives in a wrapper with no border or padding, so its negative inset measures
        // from the card's own edge and the grid clips nothing on the sides.
        div()
            .relative()
            .w_full()
            .child(
                h_flex()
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
                    .items_center()
                    .relative()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(if self.selected {
                        cx.theme().accent
                    } else {
                        cx.theme().border
                    })
                    .when(self.selected, |card| {
                        // The chosen card's own bar, inside the corner so it reads as chosen, not
                        // hovered.
                        card.bg(cx.theme().secondary).child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(8.))
                                .bottom(px(8.))
                                .w(px(2.))
                                .bg(crate::theme::brand_color(cx)),
                        )
                    })
                    .on_click(move |_, window, cx| {
                        _ = picker.update(cx, |this, cx| this.pick(index, window, cx));
                    })
                    .child(CardBody {
                        program: self.program,
                        key: key.clone(),
                        name,
                        label,
                        caption,
                    })
                    .children(actions),
            )
            // Its own frame just outside the accent edge, so the chosen card keeps that edge
            // while the grid has the keyboard.
            .children(self.focused.then(|| {
                div()
                    .absolute()
                    .top(px(-RING))
                    .left(px(-RING))
                    .right(px(-RING))
                    .bottom(px(-RING))
                    .border_2()
                    .border_color(cx.theme().ring)
                    .rounded(cx.theme().radius_lg + px(RING))
            }))
    }
}

// The Custom command button on the Program label row. It opens the program line fields below the
// grid, and is small enough to read as that row's action rather than a field.
fn custom_toggle(open: bool, cx: &App) -> AnyElement {
    let label = if open {
        "Hide custom command"
    } else {
        "Custom command"
    };
    h_flex()
        .flex_shrink_0()
        .key_context(CUSTOM_CONTEXT)
        .child(control(
            "custom-command-toggle",
            Facts::button(label),
            Button::new("custom-command-toggle-button")
                .ghost()
                .h(px(24.))
                .px(px(space(SpaceStep::Sm, cx)))
                .tab_stop(true)
                .child(
                    h_flex()
                        .gap(px(6.))
                        .items_center()
                        .child(
                            Icon::new(gpui_kit::assets::IconName::SquareTerminal)
                                .with_size(px(14.)),
                        )
                        .child(div().type_small(cx).child(label)),
                )
                .on_click(dispatch(crate::kagan::ToggleCustomCommand)),
        ))
        .into_any_element()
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
    // The Program label row: the name, the count, and Custom command at its right.
    fn label_row(&self, custom: bool, muted: Hsla, cx: &App) -> AnyElement {
        h_flex()
            .w_full()
            .h(px(24.))
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("program-caption")
                    .ui_container()
                    .type_small(cx)
                    .text_color(muted)
                    .aria_label("Program")
                    .child("Program"),
            )
            .child(
                div()
                    .id("program-count")
                    .ui_container()
                    .type_caption(cx)
                    .text_color(muted)
                    .child(count_text(self.cards.search.matches.len())),
            )
            .child(div().flex_1())
            .child(custom_toggle(custom, cx))
            .into_any_element()
    }

    fn grid(&self, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let gap = space(SpaceStep::Md, cx);
        // The custom command's fields sit under the grid, so its grid folds to one row of cards.
        let rows = if self.mode == Mode::Custom {
            1
        } else {
            VISIBLE_ROWS
        };
        let rows_drawn = f32::from(u16::try_from(rows).unwrap_or(1));
        let height = rows_drawn * CARD_HEIGHT + (rows_drawn - 1.) * gap;
        let picker: WeakEntity<Picker> = cx.weak_entity();
        let cards = &self.cards;
        let columns = self.cards.columns.clamp(1, usize::from(COLUMNS));
        let mut grid = div()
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
            // narrowing the grid moves the cards to two a row, so names still read.
            .grid_cols(u16::try_from(columns).unwrap_or(COLUMNS))
            .gap(px(gap))
            // The padding and its equal negative margin are the room the focus ring paints in, so
            // the cards sit exactly where they did and the scroll never clips the ring's top or
            // bottom. The ring's sides need no room: this scroll clips only downwards.
            .py(px(RING))
            .my(px(-RING))
            .max_h(px(height + 2. * RING));
        for (index, program) in cards.search.matches.iter().enumerate() {
            grid = grid.child(ProgramCard {
                program: program.clone(),
                selected: cards.search.cursor == index && self.mode == Mode::Catalog,
                focused: focused && cards.search.cursor == index && self.mode == Mode::Catalog,
                index,
                picker: picker.clone(),
            });
        }
        // More cards than the grid shows: the third row fades into the form, so the grid reads
        // as scrollable and the count is not the only cue.
        let more = cards.search.matches.len() > rows * columns;
        div()
            .relative()
            .w_full()
            .child(grid)
            .when(more, |frame| {
                frame.child(
                    div()
                        .id("program-more")
                        .ui_container()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(16.))
                        .bg(gpui_kit::linear_gradient(
                            0.,
                            gpui_kit::linear_color_stop(cx.theme().background.opacity(0.), 0.),
                            gpui_kit::linear_color_stop(cx.theme().background, 1.),
                        )),
                )
            })
            .into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let custom = self.mode == Mode::Custom;
        let empty = self.cards.search.matches.is_empty();
        // The grid's own focus draws the card's ring; a click into the search keeps it off.
        let focused = self.grid.is_focused(window);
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
            // One sentence in place of the grid: an empty grid reads as a failed load.
            Programs::Loaded if empty => div()
                .id("program-empty")
                .ui_container()
                .type_body(cx)
                .text_color(muted)
                .aria_label(empty_programs(self.cards.search.query.trim()))
                .child(empty_programs(self.cards.search.query.trim()))
                .into_any_element(),
            Programs::Loaded => self.grid(focused, cx),
        };
        // Off while the custom command is open: its field shows the same reason beside it.
        // Off with no match too: the grid's own line says what to do.
        let matched = !empty;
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
            .child(self.label_row(custom, muted, cx))
            .child(
                control(
                    "program-search",
                    Facts::input("Search programs", &self.search, cx),
                    Input::new(&self.search)
                        // One ring: the field's own border in the focus token, inside its bounds, so
                        // no parent clips it. The outer ring doubled it.
                        .focus_ring(false)
                        .prefix(
                            Icon::new(gpui_kit::assets::IconName::Search)
                                .with_size(px(14.))
                                .text_color(muted),
                        )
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
            .child(body)
            .when_some(reason, |this, reason| {
                this.child(hint("program-reason", reason, muted, cx))
            })
            .when_some(self.notice.clone(), |this, text| {
                this.child(saved::notice(text, cx))
            })
            .when(custom, |this| this.child(self.render_custom(window, cx)))
    }
}

fn count_text(count: usize) -> String {
    if count == 1 {
        "1 program".to_owned()
    } else {
        format!("{count} programs")
    }
}

fn empty_programs(query: &str) -> String {
    if query.is_empty() {
        "No programs found. Use Custom command to run any command.".to_owned()
    } else {
        format!("No program matches “{query}”. Clear the search to see them all.")
    }
}
