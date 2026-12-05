//! The one popover a model chip opens: a search over the models, the model group's rows, and every
//! other group the agent offers as its own section.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{FocusableExt as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    WeakEntity, Window, div, point, px, size,
};
use kg_domain::{ThreadOption, ThreadOptionValue};

use super::ChatView;
use super::mode;
use crate::kagan::controls::reported;
use crate::kagan::search::Search;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const WIDTH: f32 = 480.;
const LIST_MAX: f32 = 240.;
const CARD_MAX: f32 = 560.;
const ROW: f32 = 32.;
// The scroll bar is an overlay on the list's right edge, so its right inset keeps a row's check
// clear of the bar.
const GUTTER: f32 = 16.;
const SEARCH: &str = "Search models";
// The pickers' card height, which their own rows' 10-row cap is measured against.
pub(super) const HEIGHT: f32 = 360.;

// The two directions the model list moves, so the row a step reveals is the row past it in the
// direction the list left.
#[derive(Clone, Copy)]
pub(super) enum Step {
    Up,
    Down,
}

impl Step {
    fn delta(self) -> isize {
        match self {
            Self::Up => -1,
            Self::Down => 1,
        }
    }
}

fn keeps(value: &ThreadOptionValue, needle: &str) -> bool {
    value.name.to_lowercase().contains(needle)
        || value
            .description
            .as_deref()
            .is_some_and(|description| description.to_lowercase().contains(needle))
}

// The composer's column, in window coordinates. The card follows the column rather than the chip,
// so a narrow pane never puts the card over the sidebar beside it: the card is the column's width
// and the popover is clamped to it. Both are read every frame the popover is open, because the
// column changes when the right sidebar opens.
fn place(window: &Window) -> Bounds<Pixels> {
    // The window's own frame is in screen coordinates, while element bounds are in the window's,
    // so the slab spans the viewport from its own origin.
    let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
    let Some(column) = crate::ui_registry::bounds(window, "chat-column") else {
        return whole;
    };
    Bounds::new(
        point(column.origin.x, whole.origin.y),
        size(column.size.width, whole.size.height),
    )
}

pub(super) struct Menu {
    // The model group the field filters, when the agent offers one.
    model: Option<ThreadOption>,
    search: Search<ThreadOptionValue>,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    // The height the list opened with, so a query never moves the field above it.
    list_h: Pixels,
    _watch: Subscription,
}

impl Menu {
    // One popover per open: the query starts empty, so the whole list is there.
    pub(super) fn new(
        options: &[ThreadOption],
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Self {
        let model = options
            .iter()
            .find(|option| option.is(mode::MODEL))
            .cloned();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(SEARCH));
        let watch = cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                if let Some(menu) = this.option_menu.as_mut() {
                    // The list keeps the height it opened with, so the field above it stays put
                    // while the matches change.
                    if menu.list_h <= px(0.) {
                        menu.list_h = menu.scroll.bounds().size.height;
                    }
                    menu.search.search(&query, keeps);
                    // A filter puts the cursor on the first match, and the match is the top row of
                    // a list the filter just rebuilt, so no row past it is named here: an index
                    // read against the old rows would scroll to the wrong one.
                    menu.scroll.scroll_to_item(menu.search.cursor);
                    cx.notify();
                }
            }
        });
        let mut search = Search::default();
        if let Some(model) = &model {
            search.set_all(model.values.clone(), keeps);
            // Open on the value in force, so the check the chip names is the row the cursor is on.
            search.cursor = model
                .values
                .iter()
                .position(|value| value.value == model.value)
                .unwrap_or(0);
        }
        Self {
            model,
            search,
            input,
            scroll: ScrollHandle::new(),
            list_h: px(0.),
            _watch: watch,
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<ChatView>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    // Scroll so the row the cursor landed on is whole, with the edge past it faded: a down step
    // rests one row after the cursor, an up step one row before it. Scrolling to the row the step
    // left would put the cursor itself under the edge the direction cuts.
    fn reveal(&self, step: Step) {
        let target = match step {
            Step::Down => self.search.cursor + 1,
            Step::Up => self.search.cursor.saturating_sub(1),
        };
        self.scroll
            .scroll_to_item(target.min(self.search.matches.len().saturating_sub(1)));
    }

    fn move_to(&mut self, step: Step, cx: &mut Context<ChatView>) {
        self.search.move_by(step.delta());
        self.reveal(step);
        cx.notify();
    }

    fn selected(&self) -> Option<ThreadOptionValue> {
        self.search.selected().cloned()
    }
}

// The words the chip says and the values behind them: the model, and the effort after it.
struct Headline {
    value: ThreadOptionValue,
    effort: Option<ThreadOptionValue>,
    name: String,
    shown: String,
    tip: String,
}

fn headline(primary: &ThreadOption, rest: &[&ThreadOption]) -> Headline {
    let value = mode::current(primary);
    let mut name = format!("{}: {}", primary.name, value.name);
    let mut shown = value.name.clone();
    let mut tip = mode::describe(primary, &value);
    let effort = rest
        .iter()
        .copied()
        .find(|option| option.is(mode::EFFORT) && option.id != primary.id)
        .and_then(|option| {
            let picked = option.current()?.clone();
            name = format!("{name}, {}: {}", option.name, picked.name);
            shown = format!("{shown} {}", picked.name);
            tip = format!("{tip}. {}: {}", option.name, picked.name);
            Some(picked)
        });
    tip = format!("{tip}. Opens every option the agent offers.");
    Headline {
        value,
        effort,
        name,
        shown,
        tip,
    }
}

// The chip's own words: the group's icon, the model in the ink and the effort after it, muted.
fn chip_label(
    primary: &ThreadOption,
    value: &ThreadOptionValue,
    effort: Option<&ThreadOptionValue>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(Icon::new(mode::icon(primary)).xsmall().text_color(muted))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(value.name.clone()),
        )
        .children(effort.map(|picked| {
            div()
                .min_w_0()
                // The model's name is the part that gives way; the effort keeps its word, so a
                // narrow bar never leaves a lone `M…` behind the name.
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(muted)
                .child(picked.name.clone())
        }))
        .into_any_element()
}

// The model in normal ink and the effort after it, in muted ink, behind one caret. One click
// opens every group the agent offers, so the bar is one control rather than one per group.
pub(super) fn model_chip(
    rest: &[&ThreadOption],
    menu: Option<&Menu>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let Some(primary) = rest
        .iter()
        .copied()
        .find(|option| option.is(mode::MODEL))
        .or_else(|| rest.first().copied())
    else {
        return div().into_any_element();
    };
    let Headline {
        value,
        effort,
        name,
        shown,
        tip,
    } = headline(primary, rest);
    let focus = crate::kagan::tab_stop(window, cx, "chat-model-chip-focus");
    let button = Button::new("chat-model-chip-button")
        .small()
        .min_w_0()
        .flex_shrink(1.)
        .ghost()
        .accessibility_label(SharedString::from(name.clone()))
        .tooltip(tip)
        .track_focus(&focus)
        .dropdown_caret(true)
        .child(chip_label(primary, &value, effort.as_ref(), cx));
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let content = weak.clone();
    let escape = weak.clone();
    // The card is placed against the composer's column, which the right sidebar can narrow while
    // the card is open, so it is read every frame the chip is open; a closed chip has no card.
    let boundary = if menu.is_some() {
        place(window)
    } else {
        Bounds::new(point(px(0.), px(0.)), window.viewport_size())
    };
    div()
        .id("chat-model-chip")
        .ui_observe_as(Facts {
            value: Some(shown.into()),
            focus: Some(focus),
            ..Facts::button(name)
        })
        .min_w_0()
        .flex_shrink(1.)
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                _ = escape.update(cx, |this, cx| this.close_option_menu(window, cx));
            }
        })
        .child(
            Popover::new("chat-options-popover")
                .anchor(Anchor::BottomLeft)
                .boundary(boundary)
                .appearance(false)
                .open(menu.is_some())
                .on_open_change(move |open, window, cx| {
                    _ = opened.update(cx, |this, cx| {
                        if *open {
                            this.open_option_menu(window, cx);
                        } else {
                            this.close_option_menu(window, cx);
                        }
                    });
                })
                .trigger(button)
                .content(move |_, window, cx| {
                    content
                        .update(cx, |this, cx| {
                            this.option_menu.as_ref().map(|menu| {
                                card(menu, &this.transcript.options, &content, window, cx)
                            })
                        })
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| div().into_any_element())
                }),
        )
        .into_any_element()
}

// A group whose two values are one off and one on, in the popover: the group's icon and name,
// and the switch at the row's right. A click sends the other value through `ThreadOp::Option`.
fn toggle_row(
    option: &ThreadOption,
    ends: &mode::Ends<'_>,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let value = mode::current(option);
    let live = value.value == ends.on.value;
    let target = if live { ends.off } else { ends.on };
    let (target_value, option_id) = (target.value.clone(), option.id.clone());
    let focus = crate::kagan::tab_stop(
        window,
        cx,
        ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
    );
    let weak = weak.clone();
    let label = SharedString::from(format!("{}: {}", option.name, value.name));
    let tip = format!(
        "{}. {}",
        mode::describe(option, &value),
        if live { "Turn it off." } else { "Turn it on." }
    );
    let muted = cx.theme().muted_foreground;
    h_flex()
        .id(format!("chat-toggle-row-{}", option.id))
        .min_h(px(ROW))
        .px_2()
        .items_center()
        .gap_2()
        .child(Icon::new(mode::icon(option)).xsmall().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(option.name.clone()),
        )
        .child(reported(
            format!("chat-toggle-{}", option.id),
            Facts {
                role: Role::Switch,
                selected: Some(live),
                value: Some(value.name.clone().into()),
                focus: Some(focus),
                ..Facts::button(label.clone())
            },
            Switch::new(ElementId::Name(
                format!("chat-toggle-{}-switch", option.id).into(),
            ))
            .checked(live)
            .accessibility_label(label)
            .tooltip(tip)
            .on_click(move |_, _, cx| mode::send(&weak, &option_id, &target_value, cx)),
        ))
        .into_any_element()
}

// Any other group the agent offers: its own titled section and one pill per value, the value in
// force filled. A section never becomes a chip of its own.
fn section(
    option: &ThreadOption,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let id = format!("chat-group-{}", option.id);
    let title = title(option.name.clone(), &format!("{id}-title"), cx);
    let pills = h_flex()
        .flex_wrap()
        .gap_1()
        .px_2()
        .children(option.values.iter().map(|value| {
            let chosen = value.value == option.value;
            let pill = format!("{id}-{}", value.value);
            let toggle_id = ElementId::Name(format!("{pill}-button").into());
            let focus = crate::kagan::tab_stop(window, cx, toggle_id.clone());
            let picked = weak.clone();
            let option_id = option.id.clone();
            let picked_value = value.value.clone();
            let name = value.name.clone();
            let tip = value
                .description
                .clone()
                .unwrap_or_else(|| value.name.clone());
            let pill_button = Button::new(toggle_id)
                .small()
                .label(name.clone())
                .tooltip(tip)
                .track_focus(&focus)
                .toggled(chosen)
                .h_5()
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(cx.theme().radius / 2.)
                .text_color(if chosen {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                })
                .border_1()
                .border_color(if chosen {
                    cx.theme().border
                } else {
                    cx.theme().transparent
                })
                .when(chosen, |button| {
                    button
                        .bg(cx.theme().secondary)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                })
                .ghost()
                .on_click(move |_, _, cx| mode::send(&picked, &option_id, &picked_value, cx));
            reported(
                pill.clone(),
                Facts {
                    role: Role::RadioButton,
                    selected: Some(chosen),
                    value: Some(value.name.clone().into()),
                    focus: Some(focus),
                    ..Facts::button(format!("{}: {}", option.name, value.name))
                },
                pill_button,
            )
        }));
    v_flex()
        .id(id)
        .pb_1()
        .child(title)
        .child(pills)
        .into_any_element()
}

pub(super) fn card(
    menu: &Menu,
    options: &[ThreadOption],
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    // The card is the observed element, so its id is what `kg ui` finds; the body inside it is
    // the one scroll area, which keeps a long set of groups from running past the window.
    let mut card = v_flex()
        .id("chat-option-body")
        .overflow_y_scrollbar()
        .max_h(px(CARD_MAX))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)));
    if let Some(model) = &menu.model {
        card = card
            .child(search(menu, weak, cx))
            .child(count(menu, cx))
            .child(title(model.name.clone(), "chat-model-title", cx))
            .child(model_list(menu, model, weak, cx));
    }
    for option in options
        .iter()
        .filter(|option| !option.is_mode() && !option.is(mode::MODEL) && option.current().is_some())
    {
        card = match mode::switch(option) {
            Some(ends) => card.child(toggle_row(option, &ends, weak, window, cx)),
            None => card.child(section(option, weak, window, cx)),
        };
    }
    let column = place(window);
    v_flex()
        .id("chat-option-overlay")
        .ui_container()
        .w(px(f32::from(column.size.width).min(WIDTH)))
        .max_h(px(CARD_MAX))
        .overflow_hidden()
        .rounded(px(crate::theme::radius_lg(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow_md()
        .child(card)
        .into_any_element()
}

// The model rows inside the height cap, with the count above them always drawn so the card's height
// never changes under the field, and each edge that cuts a row faded.
fn model_list(
    menu: &Menu,
    model: &ThreadOption,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let rows: Vec<AnyElement> = if menu.search.matches.is_empty() {
        vec![no_match(cx)]
    } else {
        menu.search
            .matches
            .iter()
            .enumerate()
            .map(|(index, value)| row(menu, model, value, index, weak, cx))
            .collect()
    };
    // An edge fades only while it cuts a row: nothing is cut above the list at its start, or
    // below it at its end.
    let above = menu.scroll.offset().y < px(0.);
    let below = menu.scroll.offset().y > -menu.scroll.max_offset().y + px(1.);
    div()
        .relative()
        .child(
            v_flex()
                .id("chat-option-list")
                .track_scroll(&menu.scroll)
                .overflow_y_scroll()
                .max_h(px(LIST_MAX))
                .when(menu.list_h > px(0.), |list| list.min_h(menu.list_h))
                .pr(px(GUTTER))
                .children(rows)
                .vertical_scrollbar(&menu.scroll)
                .ui_container(),
        )
        // Only the edge that cuts a row fades: above the list at its start nothing is cut, and at
        // its end nothing is cut below.
        .when(above, |list| list.child(fade(cx, true)))
        .when(below, |list| list.child(fade(cx, false)))
        .into_any_element()
}

fn count(menu: &Menu, cx: &App) -> AnyElement {
    let text = format!("{} of {}", menu.search.matches.len(), menu.search.all.len());
    div()
        .id("chat-option-count")
        .ui_observe_as(Facts::label("Matches", text.clone()))
        .px_2()
        .pb_1()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn no_match(cx: &App) -> AnyElement {
    let text = "No models match.".to_owned();
    div()
        .id("chat-option-empty")
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .px_2()
        .py(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// The rows pass under the cap's edge, so a cut row fades into the card instead of ending as a
// complete line. A top fade runs the other way, from the card into the rows.
fn fade(cx: &App, top: bool) -> AnyElement {
    let bg = cx.theme().popover;
    let (id, start, end) = if top {
        ("chat-option-fade-top", bg, bg.opacity(0.))
    } else {
        ("chat-option-fade", bg.opacity(0.), bg)
    };
    div()
        .id(id)
        .ui_container()
        .absolute()
        .left_0()
        .right_0()
        .when(top, gpui_kit::Styled::top_0)
        .when(!top, gpui_kit::Styled::bottom_0)
        .h(px(space(SpaceStep::Lg, cx)))
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(start, 0.),
            gpui_kit::linear_color_stop(end, 1.),
        ))
        .into_any_element()
}

// A group's name over its control, in caption type. A section reads as one part of the popover
// without a chip of its own.
fn title(text: String, id: &str, cx: &App) -> AnyElement {
    div()
        .id(id.to_owned())
        .px_2()
        .pt_2()
        .pb_1()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .child(text)
        .into_any_element()
}

fn search(menu: &Menu, weak: &WeakEntity<ChatView>, cx: &Context<ChatView>) -> AnyElement {
    let keys = weak.clone();
    // The card pads, so the field's border and every row's text share one left edge; the field's
    // own inset then comes only from the kit.
    div()
        .pt(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("chat-option-search")
                .ui_observe_as(Facts::input(SEARCH, &menu.input, cx))
                .child(
                    Input::new(&menu.input)
                        .focus_ring(false)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "up" | "down" | "enter" | "escape") {
                return;
            }
            cx.stop_propagation();
            _ = keys.update(cx, |this, cx| match key {
                "up" => this.option_menu_step(Step::Up, cx),
                "down" => this.option_menu_step(Step::Down, cx),
                "enter" => this.option_menu_pick(window, cx),
                _ => this.close_option_menu(window, cx),
            });
        })
        .into_any_element()
}

fn row(
    menu: &Menu,
    model: &ThreadOption,
    value: &ThreadOptionValue,
    index: usize,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let chosen = value.value == model.value;
    let selected = menu.search.cursor == index;
    let id = format!("chat-option-row-{}-{}", model.id, value.value);
    let text = format!("{id}-text");
    let check = format!("{id}-check");
    let mark = format!("{id}-risk");
    let observed = value.name.clone();
    // The name and the description are cut to the row's width, so the whole of both rides in the
    // row's tooltip and hint; the accessible name stays the value's own.
    let tip = value.description.as_ref().map_or_else(
        || observed.clone(),
        |description| format!("{observed}. {description}"),
    );
    let hint = SharedString::from(tip.clone());
    let picked = weak.clone();
    let option = model.id.clone();
    let picked_value = value.value.clone();
    let row = div()
        .id(SharedString::from(id))
        .min_h(px(ROW))
        // The list scrolls, so a row keeps its own height and its text: a shrinking row is a cut
        // name.
        .flex_shrink_0()
        .py(px(space(SpaceStep::Xs, cx)))
        .w_full()
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .when(selected, |row| row.bg(cx.theme().list_hover))
        .hover(|row| row.bg(cx.theme().list_hover))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_, window, cx| {
            _ = picked.update(cx, |this, cx| {
                this.pick_option(&option, &picked_value, window, cx);
            });
        })
        .child(
            div()
                .id(gpui_kit::ElementId::Name(text.into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(mode::value_line(value, false, &mark, cx)),
        )
        .when(chosen, |row| {
            row.child(
                div()
                    .id(gpui_kit::ElementId::Name(check.into()))
                    .ui_observe_as(Facts::label("Chosen", "chosen"))
                    .child(
                        gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Check)
                            .xsmall()
                            .text_color(muted),
                    ),
            )
        })
        .ui_observe_as(Facts {
            role: gpui_kit::Role::MenuItem,
            selected: Some(chosen),
            hint: Some(hint),
            ..Facts::button(observed)
        });
    row.into_any_element()
}

impl ChatView {
    pub(super) fn open_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One panel at a time: the chip's menu takes the place of any list left open over the box.
        self.picker = None;
        self.composer_menu = None;
        let menu = Menu::new(&self.transcript.options, window, cx);
        if menu.model.is_some() {
            // The list opens on the value in force, so it comes to rest one row past it, as a
            // down step does.
            menu.reveal(Step::Down);
            menu.focus(window, cx);
        }
        self.option_menu = Some(menu);
        cx.notify();
    }

    pub(super) fn close_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.option_menu = None;
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn option_menu_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(menu) = self.option_menu.as_mut() {
            menu.move_to(step, cx);
        }
    }

    pub(super) fn option_menu_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.option_menu.as_ref() else {
            return;
        };
        let Some(model) = menu.model.as_ref() else {
            return;
        };
        let Some(value) = menu.selected() else {
            return;
        };
        let option = model.id.clone();
        self.pick_option(&option, &value.value, window, cx);
    }

    pub(super) fn pick_option(
        &mut self,
        option: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_option_menu(window, cx);
        self.choose(option.to_owned(), value.to_owned(), cx);
    }
}

/// The frame every searchable list under the box wears: the box's width, one height ceiling, the
/// theme's border and fill, and one horizontal inset so the rows and the count line share an edge.
pub(super) fn overlay(id: &'static str, cx: &App, children: Vec<AnyElement>) -> AnyElement {
    v_flex()
        .w_full()
        .id(id)
        .ui_container()
        .max_h(px(HEIGHT))
        .rounded(px(crate::theme::radius_lg(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow_md()
        .px(px(space(SpaceStep::Sm, cx)))
        .pt(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)))
        .children(children)
        .into_any_element()
}

/// A count line over a list: one muted caption on the rows' own left edge.
pub(super) fn count_line(
    id: &'static str,
    name: &'static str,
    text: String,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts::label(name, text.clone()))
        .px_2()
        .pb_1()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
