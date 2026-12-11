use crate::design::{ROW_ONE_LINE, search_field};
use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, BoxShadow, Context, Edges, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, anchored, deferred, div, px,
};
use kg_domain::{Program, ProgramSource};

use super::list::version_of;
use super::mark::program_mark;
use super::row::ProgramRow;
use super::saved;
use super::{CONTEXT, CUSTOM_CONTEXT, GRID_CONTEXT, Mode, Picker, Programs};
use super::{CloseCustomCommand, RetryPrograms};
use crate::kagan::controls::program_key;
use crate::kagan::controls::{control, dispatch, hint, reported};
use crate::theme::fixed::{
    PROGRAM_CELL, PROGRAM_CELL_HEIGHT, PROGRAM_MARK, PROGRAM_MENU, PROGRAM_SEAL,
};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const RING: f32 = 2.;
// The rows the card shows before it scrolls.
const VISIBLE_ROWS: u16 = 4;

// What a program says under its name: an installed agent's version, or the line a shell or saved
// program runs. It stays off the seal's face, in its tip and its value.
pub(super) struct Detail {
    pub(super) value: String,
    pub(super) tip: String,
}

pub(super) fn seal_detail(program: &Program) -> Option<Detail> {
    match program.source {
        ProgramSource::Known => {
            let version = version_of(program);
            let value = version.shown?;
            let tip = version.full.unwrap_or_else(|| value.clone());
            Some(Detail { value, tip })
        }
        ProgramSource::Shell | ProgramSource::Saved => Some(Detail {
            value: program.command.clone(),
            tip: program.command.clone(),
        }),
    }
}

// A program as a round seal: the agent's mark in a circle and its name under it. The chosen seal
// wears the ember ring; the rest are quiet.
#[derive(IntoElement)]
struct ProgramSeal {
    program: Program,
    selected: bool,
    focused: bool,
    index: usize,
    picker: WeakEntity<Picker>,
}

impl RenderOnce for ProgramSeal {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = program_key(&self.program);
        let label = self.program.label.clone();
        let detail = seal_detail(&self.program);
        // The chosen seal says so in words too, not only by its ring.
        let name = if self.selected {
            format!("{label}, selected")
        } else {
            label.clone()
        };
        let tip = detail.as_ref().map_or_else(
            || label.clone(),
            |detail| format!("{label} · {}", detail.tip),
        );
        let value = detail.map(|detail| SharedString::from(detail.value));
        let mark_color = if self.selected {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        };
        let group = format!("program-seal-{key}");
        let hover_group = group.clone();
        let hover = cx.theme().list_hover;
        let ink = cx.theme().foreground;
        let selected = self.selected;
        let actions = saved::card_actions(&self.program, &self.picker, &group, self.selected);
        let picker = self.picker.clone();
        let index = self.index;
        v_flex()
            .relative()
            .w(px(PROGRAM_CELL))
            .h(px(PROGRAM_CELL_HEIGHT))
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .group(group)
            .child(
                div()
                    .relative()
                    .size(px(PROGRAM_SEAL))
                    .child(
                        div()
                            .id(format!("program-{key}"))
                            .ui_observe_as(Facts {
                                role: Role::ListBoxOption,
                                selected: Some(self.selected),
                                value,
                                ..Facts::button(name)
                            })
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .when(self.selected, |seal| {
                                seal.border_2()
                                    .border_color(crate::design::brand(cx))
                                    .shadow(vec![
                                        BoxShadow::new(
                                            px(0.),
                                            px(0.),
                                            crate::design::brand(cx).opacity(0.14),
                                        )
                                        .spread_radius(px(4.)),
                                    ])
                            })
                            .when(!self.selected, |seal| {
                                seal.border_1().border_color(cx.theme().border)
                            })
                            // The mock's quiet hover: the circle fills and its rim steps to ink,
                            // and nothing moves.
                            .group_hover(hover_group, move |seal| {
                                let seal = seal.bg(hover);
                                if selected {
                                    seal
                                } else {
                                    seal.border_color(ink)
                                }
                            })
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .on_click(move |_, window, cx| {
                                _ = picker.update(cx, |this, cx| this.select(index, window, cx));
                            })
                            .child(program_mark(
                                &self.program,
                                mark_color,
                                PROGRAM_MARK,
                                "",
                                cx,
                            )),
                    )
                    // Its own frame just outside the circle, so the choice and the keyboard focus
                    // never read alike.
                    .children(self.focused.then(|| {
                        div()
                            .absolute()
                            .top(px(-RING))
                            .left(px(-RING))
                            .right(px(-RING))
                            .bottom(px(-RING))
                            .border_2()
                            .border_color(cx.theme().ring)
                            .rounded_full()
                    })),
            )
            .children(actions)
            .child(seal_name(&key, &label, self.selected, cx))
    }
}

// The name under a seal, cut with an ellipsis when the cell is narrower than it.
fn seal_name(key: &str, label: &str, selected: bool, cx: &App) -> AnyElement {
    div()
        .id(format!("program-name-{key}"))
        .ui_container()
        .w_full()
        .min_w_0()
        .px_0p5()
        .type_caption(cx)
        .text_center()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(if selected {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        })
        .aria_label(label.to_owned())
        .child(label.to_owned())
        .into_any_element()
}

// The card's rest height: its 8-point inset, the search, four whole rows, the divider and the
// custom row, plus one line for the reason a chosen program cannot start.
fn card_rest_height(cx: &App) -> f32 {
    let inset = space(SpaceStep::Sm, cx);
    let row = crate::theme::row_height(cx);
    2. * inset
        + crate::theme::fixed::FORM_CONTROL_HEIGHT
        + f32::from(VISIBLE_ROWS) * row
        + 1.
        + row
        + 3. * inset
        + row
}

// The card opens under its opener, or over it when the form's foot — Cancel and Start — is
// closer than the card is tall: a popover that covers the commit button hides the way out.
fn opens_above(window: &Window, cx: &App) -> bool {
    let (Some(seat), Some(foot)) = (
        crate::ui_registry::bounds(window, "program-row"),
        crate::ui_registry::bounds(window, "start-actions"),
    ) else {
        return false;
    };
    foot.top() - seat.bottom() < px(card_rest_height(cx))
}

// The end of the row: `+N` when programs sit past it, `⋯` when they all fit. Both open the
// searchable card.
fn more_seal(
    hidden: usize,
    card: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Picker>,
) -> AnyElement {
    let name = if hidden == 0 {
        "All programs".to_owned()
    } else {
        format!("{hidden} more programs")
    };
    // The face and the caption say the same word, so a one-program form never draws `⋯` over
    // `More` with no count.
    let caption = if hidden == 0 { "All programs" } else { "More" };
    let focus = crate::kagan::tab_stop(window, cx, "program-more-focus");
    let face: AnyElement = if hidden == 0 {
        Icon::new(IconName::Ellipsis)
            .with_size(px(16.))
            .text_color(cx.theme().muted_foreground)
            .into_any_element()
    } else {
        div()
            .type_body(cx)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(cx.theme().foreground)
            .child(format!("+{hidden}"))
            .into_any_element()
    };
    let cell = v_flex()
        .w(px(PROGRAM_CELL))
        .h(px(PROGRAM_CELL_HEIGHT))
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(reported(
            "program-more",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button(name.clone())
            },
            Button::new("program-more-button")
                .ghost()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .h(px(PROGRAM_SEAL))
                .w(px(PROGRAM_SEAL))
                .p_0()
                .track_focus(&focus)
                .tooltip(name)
                .child(face)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_list(window, cx))),
        ))
        .child(
            div()
                .id("program-more-name")
                .ui_container()
                .w_full()
                .min_w_0()
                .px_0p5()
                .type_caption(cx)
                .text_center()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(cx.theme().muted_foreground)
                .aria_label(caption)
                .child(caption),
        );
    let Some(card) = card else {
        return cell.into_any_element();
    };
    let above = opens_above(window, cx);
    let spot = div().absolute().right_0().w_0().h_0();
    let spot = if above { spot.top_0() } else { spot.bottom_0() };
    div()
        .relative()
        .child(cell)
        .child(
            spot.child(deferred(
                anchored()
                    .anchor(if above {
                        Anchor::BottomRight
                    } else {
                        Anchor::TopRight
                    })
                    .snap_to_window_with_margin(Edges::all(px(8.)))
                    .child(card),
            )),
        )
        .into_any_element()
}

fn programs_failed(message: &str, muted: Hsla, cx: &App) -> AnyElement {
    // The message sits above the button: a long path in it must not push the Retry out of view.
    v_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .id("programs-failed")
                .w_full()
                .type_body(cx)
                .text_color(muted)
                .ui_observe_as(Facts::label("Programs", message))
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

fn loading_line(muted: Hsla, cx: &App) -> AnyElement {
    div()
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
        .into_any_element()
}

fn empty_line(query: &str, muted: Hsla, cx: &App) -> AnyElement {
    let text = empty_programs(query);
    div()
        .id("program-empty")
        .ui_container()
        .type_body(cx)
        .text_color(muted)
        .aria_label(text.clone())
        .child(text)
        .into_any_element()
}

// The list's last row: it opens the program line fields in the form, and is the way to run a
// command kagan does not know.
fn custom_row(focus: &FocusHandle, cx: &mut Context<Picker>) -> AnyElement {
    h_flex()
        .w_full()
        .flex_shrink_0()
        .key_context(CUSTOM_CONTEXT)
        .child(reported(
            "custom-command-toggle",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Custom command…")
            },
            Button::new("custom-command-toggle-button")
                .ghost()
                .h(px(ROW_ONE_LINE))
                .w_full()
                .justify_start()
                .px(px(space(SpaceStep::Sm, cx)))
                .track_focus(focus)
                .child(
                    h_flex()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .child(
                            Icon::new(IconName::SquareTerminal)
                                .with_size(px(14.))
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().type_body(cx).child("Custom command…")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_custom(window, cx);
                })),
        ))
        .into_any_element()
}

impl Picker {
    // The seals that fit the row, the opener, and nothing else: the searchable card is one press
    // away, where it is wanted, instead of always on screen.
    fn row(
        &self,
        focused: bool,
        card: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let gap = space(SpaceStep::Lg, cx);
        let picker: WeakEntity<Picker> = cx.weak_entity();
        let body: AnyElement = match &self.state {
            Programs::Failed(message) => programs_failed(message, muted, cx),
            Programs::Loading => loading_line(muted, cx),
            Programs::Loaded => {
                let total = self.cards.search.matches.len();
                let fit = self.cards.per_row();
                let shown = if total < fit { total } else { fit - 1 };
                let hidden = total.saturating_sub(shown);
                let cursor = self.cards.search.cursor;
                // The chosen program is always one of the seals: a remembered program past the
                // row's last slot takes that slot, so the choice is never hidden.
                let indexes: Vec<usize> = (0..shown)
                    .map(|index| {
                        if index + 1 == shown && cursor >= shown {
                            cursor
                        } else {
                            index
                        }
                    })
                    .collect();
                let mut row = h_flex()
                    .id("program-row")
                    .key_context(GRID_CONTEXT)
                    .ui_observe_as(Facts {
                        role: Role::ListBox,
                        focus: Some(self.grid.clone()),
                        ..Facts::button("Programs")
                    })
                    .w_full()
                    .items_start()
                    .justify_center()
                    .gap(px(gap));
                for index in indexes {
                    let Some(program) = self.cards.search.matches.get(index) else {
                        continue;
                    };
                    row = row.child(ProgramSeal {
                        program: program.clone(),
                        selected: cursor == index && self.mode == Mode::Catalog,
                        focused: focused && cursor == index && self.mode == Mode::Catalog,
                        index,
                        picker: picker.clone(),
                    });
                }
                row.child(more_seal(hidden, card, window, cx))
                    .into_any_element()
            }
        };
        let mut column = v_flex().w_full().gap_2();
        // The card says it while it is open; the row says it once the card is closed.
        if !self.open
            && self.cards.search.matches.is_empty()
            && matches!(self.state, Programs::Loaded)
        {
            column = column.child(empty_line(self.cards.search.query.trim(), muted, cx));
        }
        column.child(body).into_any_element()
    }

    // The searchable card the opener shows: the search, every program as a row, then the program
    // line entry.
    fn card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let empty = self.cards.search.matches.is_empty();
        let body: AnyElement = match &self.state {
            Programs::Failed(message) => programs_failed(message, muted, cx),
            Programs::Loading => loading_line(muted, cx),
            Programs::Loaded if empty => empty_line(self.cards.search.query.trim(), muted, cx),
            Programs::Loaded => self.rows(cx),
        };
        // Off while the custom command is open: its field shows the same reason beside it.
        // Off with no match too: the card's own line says what to do.
        let matched = !empty;
        let reason = self.command(cx).err().filter(|_| matched);
        v_flex()
            .id("program-list-card")
            .ui_container()
            .w(px(PROGRAM_MENU))
            .p(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(search_field(
                "program-search",
                "Search programs",
                &self.search,
                window,
                cx,
            ))
            .child(body)
            .child(div().w_full().h(px(1.)).bg(cx.theme().border))
            .child(custom_row(&self.custom, cx))
            .when_some(reason, |this, reason| {
                this.child(hint("program-reason", reason, muted, cx))
            })
            .when_some(self.notice.clone(), |this, text| {
                this.child(saved::notice(text, cx))
            })
            .into_any_element()
    }

    fn rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = f32::from(VISIBLE_ROWS);
        let height = ROW_ONE_LINE * rows;
        let picker: WeakEntity<Picker> = cx.weak_entity();
        let mut list = v_flex()
            .id("program-list")
            .ui_report_as(Facts {
                role: Role::ListBox,
                focus: Some(self.grid.clone()),
                ..Facts::button("Programs")
            })
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .w_full()
            .max_h(px(height));
        for (index, program) in self.cards.search.matches.iter().enumerate() {
            list = list.child(ProgramRow {
                program: program.clone(),
                selected: self.cards.search.cursor == index,
                index,
                picker: picker.clone(),
            });
        }
        list.into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The seals' own focus draws their ring; a click into the search keeps it off.
        let focused = self.grid.is_focused(window);
        let custom = self.mode == Mode::Custom;
        let card = (!custom && self.open).then(|| self.card(window, cx));
        v_flex()
            .key_context(CONTEXT)
            .gap(px(space(SpaceStep::Md, cx)))
            .child(
                div()
                    .id("program-caption")
                    .w_full()
                    .ui_container()
                    .type_caption(cx)
                    .font(gpui_kit::font(cx.theme().mono_font_family.clone()))
                    .text_color(cx.theme().muted_foreground)
                    .aria_label("Agent")
                    .child("AGENT"),
            )
            .child(self.row(focused, card, window, cx))
            .children(self.mode.eq(&Mode::Custom).then(|| {
                v_flex()
                    .gap_2()
                    .w_full()
                    .child(self.render_custom(window, cx))
                    .when_some(self.notice.clone(), |this, text| {
                        this.child(saved::notice(text, cx))
                    })
            }))
            .on_action(cx.listener(|this, _: &CloseCustomCommand, window, cx| {
                // One layer at a time: the custom fields, then the card, then the screen. A
                // title typed under the card stays, because closing the card does not reload it.
                if this.mode == Mode::Custom {
                    this.close_custom(window, cx);
                } else if this.open {
                    this.close_list(window, cx);
                } else {
                    cx.emit(super::Close);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::kagan::SelectCard, window, cx| {
                    let row = this.cards.search.cursor;
                    this.pick_row(row, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                // Only the seals have this context, so Enter here picks the chosen program.
                if this.mode == Mode::Custom {
                    return;
                }
                this.pick_cursor(window, cx);
            }))
    }
}

fn empty_programs(query: &str) -> String {
    if query.is_empty() {
        "No programs found. Add a custom command to run any command.".to_owned()
    } else {
        format!("No program matches “{query}”. Clear the search to see them all.")
    }
}
