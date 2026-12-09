use crate::design::IconButton;
use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};
use kg_domain::{Program, ProgramSource};

use super::list::version_of;
use super::mark::program_mark;
use super::saved;
use super::{CONTEXT, CUSTOM_CONTEXT, GRID_CONTEXT, Mode, Picker, Programs};
use super::{CloseCustomCommand, RetryPrograms};
use crate::kagan::controls::program_key;
use crate::kagan::controls::{CONTROL_HEIGHT, control, dispatch, hint, reported};
use crate::theme::fixed::{PROGRAM_CELL, PROGRAM_CELL_HEIGHT, PROGRAM_SEAL};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const RING: f32 = 2.;
// The rows the list draws before it scrolls; the custom command's fields fold it to one.
const VISIBLE_ROWS: usize = 3;

// What a seal says under its name: an installed agent's version, or the line a shell or saved
// program runs. It stays off the seal's face, in its tip and its value.
struct Detail {
    value: String,
    tip: String,
}

fn seal_detail(program: &Program) -> Option<Detail> {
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
        let actions = saved::card_actions(&self.program, &self.picker, &group, self.selected);
        let picker = self.picker.clone();
        let index = self.index;
        v_flex()
            .relative()
            .w(px(PROGRAM_CELL))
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
                                        gpui_kit::BoxShadow::new(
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
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .on_click(move |_, window, cx| {
                                _ = picker.update(cx, |this, cx| this.select(index, window, cx));
                            })
                            .child(program_mark(&self.program, mark_color, cx)),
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
            .child(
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
                    .text_color(if self.selected {
                        cx.theme().foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .aria_label(label.clone())
                    .child(label),
            )
    }
}

// The end of the row: `+N` when programs sit past it, `⋯` when they all fit. Both open the
// searchable list in their place.
fn more_seal(hidden: usize, window: &mut Window, cx: &mut Context<Picker>) -> AnyElement {
    let name = if hidden == 0 {
        "All programs".to_owned()
    } else {
        format!("{hidden} more programs")
    };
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
    v_flex()
        .w(px(PROGRAM_CELL))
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
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .aria_label("More")
                .child("More"),
        )
        .into_any_element()
}

// The search, and the door that closes the list back to its row.
fn search_row(picker: &Picker, window: &mut Window, cx: &mut Context<Picker>) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(crate::design::search_field(
            "program-search",
            "Search programs",
            &picker.search,
            window,
            cx,
        )))
        .child({
            let focus = crate::kagan::tab_stop(window, cx, "program-close-focus");
            reported(
                "program-close",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button("Close programs")
                },
                IconButton::new("program-close", IconName::ChevronUp, "Close programs")
                    .focus(&focus)
                    .on_click(cx.listener(|this, _, window, cx| this.close_list(window, cx))),
            )
        })
        .into_any_element()
}

// The Custom command entry at the end of the list: it opens the program lines, and is the way to
// run a command kagan does not know.
fn custom_toggle(open: bool, window: &mut Window, cx: &mut Context<Picker>) -> AnyElement {
    let label = if open {
        "Hide custom command"
    } else {
        "Custom command…"
    };
    let focus = crate::kagan::tab_stop(window, cx, "custom-command-focus");
    h_flex()
        .w_full()
        .flex_shrink_0()
        .key_context(CUSTOM_CONTEXT)
        .child(reported(
            "custom-command-toggle",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button(label)
            },
            Button::new("custom-command-toggle-button")
                .ghost()
                .h(px(CONTROL_HEIGHT))
                .w_full()
                .justify_start()
                .px(px(space(SpaceStep::Sm, cx)))
                .track_focus(&focus)
                .child(
                    h_flex()
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .child(
                            Icon::new(IconName::SquareTerminal)
                                .with_size(px(14.))
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().type_body(cx).child(label)),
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

impl Picker {
    // The seals that fit the row, the opener, and nothing else: the searchable list is one click
    // away, where it is wanted, instead of always on screen.
    fn row(&self, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
                row.child(more_seal(hidden, window, cx)).into_any_element()
            }
        };
        let mut column = v_flex().gap_2();
        if self.cards.search.matches.is_empty() && matches!(self.state, Programs::Loaded) {
            column = column.child(empty_line(self.cards.search.query.trim(), muted, cx));
        }
        column.child(body).into_any_element()
    }

    // The list the opener shows: the search, every match as a seal, then Custom command.
    fn list(&self, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let custom = self.mode == Mode::Custom;
        let empty = self.cards.search.matches.is_empty();
        let body: AnyElement = match &self.state {
            Programs::Failed(message) => programs_failed(message, muted, cx),
            Programs::Loading => loading_line(muted, cx),
            Programs::Loaded if empty => empty_line(self.cards.search.query.trim(), muted, cx),
            Programs::Loaded => self.grid(focused, cx),
        };
        // Off while the custom command is open: its field shows the same reason beside it.
        // Off with no match too: the list's own line says what to do.
        let matched = !empty;
        let reason = self.command(cx).err().filter(|_| !custom && matched);
        v_flex()
            .gap_2()
            .child(search_row(self, window, cx))
            .child(body)
            .child(custom_toggle(custom, window, cx))
            .when_some(reason, |this, reason| {
                this.child(hint("program-reason", reason, muted, cx))
            })
            .when_some(self.notice.clone(), |this, text| {
                this.child(saved::notice(text, cx))
            })
            .when(custom, |this| this.child(self.render_custom(window, cx)))
            .into_any_element()
    }

    // The custom command needs its fields in view, so the list draws one row of seals; every other
    // list draws three and scrolls the rest.
    fn rows(&self) -> usize {
        if self.mode == Mode::Custom {
            1
        } else {
            VISIBLE_ROWS
        }
    }

    fn grid(&self, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let gap = space(SpaceStep::Lg, cx);
        let rows = self.rows();
        let rows_drawn = f32::from(u16::try_from(rows).unwrap_or(1));
        let height = rows_drawn * PROGRAM_CELL_HEIGHT + (rows_drawn - 1.) * gap;
        let picker: WeakEntity<Picker> = cx.weak_entity();
        let columns = self.cards.per_row();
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
            // A narrower form moves the seals to fewer a row, so names still read.
            .grid_cols(u16::try_from(columns).unwrap_or(1))
            .gap(px(gap))
            // The padding and its equal negative margin are the room the focus ring paints in, so
            // the seals sit exactly where they did and the scroll never clips the ring's top or
            // bottom. The ring's sides need no room: this scroll clips only downwards.
            .py(px(RING))
            .my(px(-RING))
            .max_h(px(height + 2. * RING));
        for (index, program) in self.cards.search.matches.iter().enumerate() {
            grid = grid.child(ProgramSeal {
                program: program.clone(),
                selected: self.cards.search.cursor == index && self.mode == Mode::Catalog,
                focused: focused && self.cards.search.cursor == index && self.mode == Mode::Catalog,
                index,
                picker: picker.clone(),
            });
        }
        grid.into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The seals' own focus draws their ring; a click into the search keeps it off.
        let focused = self.grid.is_focused(window);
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
            .on_action(cx.listener(|this, _: &CloseCustomCommand, window, cx| {
                if this.mode == Mode::Custom {
                    this.close_custom(window, cx);
                } else {
                    cx.emit(super::Close);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::kagan::SelectCard, window, cx| {
                    let row = this.cards.search.cursor;
                    this.select(row, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| {
                this.move_by(-(this.cards.per_row().cast_signed()), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| {
                this.move_by(this.cards.per_row().cast_signed(), cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                // Only the seals have this context, so Enter here picks the chosen program.
                if this.mode == Mode::Custom {
                    return;
                }
                this.pick_cursor(window, cx);
            }))
            .child(if self.open {
                self.list(focused, window, cx)
            } else {
                self.row(focused, window, cx)
            })
    }
}

fn empty_programs(query: &str) -> String {
    if query.is_empty() {
        "No programs found. Add a custom command to run any command.".to_owned()
    } else {
        format!("No program matches “{query}”. Clear the search to see them all.")
    }
}
