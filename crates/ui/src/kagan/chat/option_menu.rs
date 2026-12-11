use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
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
use super::composer::Trigger;
use super::mode;
use crate::design::{
    self, SpaceStep, choice::ChoiceExt as _, control_height, fixed, geometry::composer as geo,
    radius, space,
};
use crate::kagan::controls::reported;
use crate::kagan::search::Search;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const SEARCH: &str = "Search models";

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

// Clamped to the composer's column so a narrow pane never puts the card over the right sidebar.
fn place(window: &Window) -> Bounds<Pixels> {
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
    // Locked on first filter so changing matches never move the search field above.
    list_h: Pixels,
    _watch: Subscription,
}

impl Menu {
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
                    if menu.list_h <= px(0.) {
                        menu.list_h = menu.scroll.bounds().size.height;
                    }
                    menu.search.search(&query, keeps);
                    menu.scroll.scroll_to_item(menu.search.cursor);
                    cx.notify();
                }
            }
        });
        let mut search = Search::default();
        if let Some(model) = &model {
            search.set_all(model.values.clone(), keeps);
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

    // Scroll one row past the cursor so the edge fade never covers the cursor itself.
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
        .gap(px(space(SpaceStep::Xs, cx)))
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
                // Model truncates before effort so a narrow bar never leaves `M…`.
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(muted)
                .child(picked.name.clone())
        }))
        .into_any_element()
}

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
    let muted = cx.theme().muted_foreground;
    let button = h_flex()
        .id("chat-model-chip-button")
        .cursor_pointer()
        .h(px(control_height(cx)))
        .min_w_0()
        .flex_shrink(1.)
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .items_center()
        .rounded(px(radius(cx)))
        .type_caption(cx)
        .text_color(cx.theme().foreground)
        .hover(|chip| chip.bg(cx.theme().list_hover))
        .focus_visible(|chip| chip.border_1().border_color(cx.theme().ring))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .track_focus(&focus)
        .child(chip_label(primary, &value, effort.as_ref(), cx))
        .child(
            Icon::new(gpui_kit::assets::IconName::ChevronDown)
                .xsmall()
                .text_color(muted),
        );
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let content = weak.clone();
    let escape = weak.clone();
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
                .trigger(Trigger(button))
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
    let toggle = div()
        .id(ElementId::Name(
            format!("chat-toggle-{}-switch", option.id).into(),
        ))
        .cursor_pointer()
        .rounded_full()
        .focus_visible(|switch| switch.border_1().border_color(cx.theme().ring))
        .track_focus(&focus)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_, _, cx| mode::send(&weak, &option_id, &target_value, cx))
        .child(design::popover::switch(
            if live {
                design::popover::Switch::On
            } else {
                design::popover::Switch::Off
            },
            cx,
        ));
    h_flex()
        .id(format!("chat-toggle-row-{}", option.id))
        .min_h(px(design::ROW_ONE_LINE))
        .px(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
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
                ..Facts::button(label)
            },
            toggle,
        ))
        .into_any_element()
}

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
        .gap(px(space(SpaceStep::Xs, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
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
            let pill_button = h_flex()
                .id(toggle_id)
                .cursor_pointer()
                .items_center()
                .h(px(fixed::SEGMENT_ITEM))
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(px(radius(cx) / 2.))
                .type_caption(cx)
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
                .when(!chosen, |button| {
                    button.hover(|button| button.bg(cx.theme().list_hover))
                })
                .focus_visible(|button| button.border_1().border_color(cx.theme().ring))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .track_focus(&focus)
                .on_click(move |_, _, cx| mode::send(&picked, &option_id, &picked_value, cx))
                .child(name);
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
        .pb(px(space(SpaceStep::Xs, cx)))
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
    let mut content = v_flex().id("chat-option-body").overflow_y_scrollbar();
    if let Some(model) = &menu.model {
        content = content
            .child(search(menu, weak, cx))
            .when(!menu.search.query.is_empty(), |body| {
                body.child(count(menu, cx))
            })
            .child(title(model.name.clone(), "chat-model-title", cx))
            .child(model_list(menu, model, weak, cx));
    }
    for option in options
        .iter()
        .filter(|option| !option.is_mode() && !option.is(mode::MODEL) && option.current().is_some())
    {
        content = match mode::switch(option) {
            Some(ends) => content.child(toggle_row(option, &ends, weak, window, cx)),
            None => content.child(section(option, weak, window, cx)),
        };
    }
    let column = place(window);
    design::popover::card(
        "chat-option-overlay",
        design::popover::Width::At(f32::from(column.size.width).min(design::popover::MODEL)),
        cx,
    )
    .max_h(px(geo::OPTION_CARD_MAX))
    .overflow_hidden()
    .child(content)
    .ui_container()
    .into_any_element()
}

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
    let above = menu.scroll.offset().y < px(0.);
    let below = menu.scroll.offset().y > -menu.scroll.max_offset().y + px(fixed::HAIRLINE);
    div()
        .relative()
        .child(
            v_flex()
                .id("chat-option-list")
                .track_scroll(&menu.scroll)
                .overflow_y_scroll()
                .max_h(px(geo::OPTION_LIST_MAX))
                .when(menu.list_h > px(0.), |list| list.min_h(menu.list_h))
                .pr(px(geo::OPTION_GUTTER))
                .children(rows)
                .vertical_scrollbar(&menu.scroll)
                .ui_container(),
        )
        .when(above, |list| list.child(fade(cx, true)))
        .when(below, |list| list.child(fade(cx, false)))
        .into_any_element()
}

fn count(menu: &Menu, cx: &App) -> AnyElement {
    let text = format!("{} of {}", menu.search.matches.len(), menu.search.all.len());
    div()
        .id("chat-option-count")
        .ui_observe_as(Facts::label("Matches", text.clone()))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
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
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn fade(cx: &App, top: bool) -> AnyElement {
    let id = if top {
        "chat-option-fade-top"
    } else {
        "chat-option-fade"
    };
    div()
        .id(id)
        .ui_container()
        .absolute()
        .left_0()
        .right_0()
        .when(top, gpui_kit::Styled::top_0)
        .when(!top, gpui_kit::Styled::bottom_0)
        .child(design::popover::fade(
            if top {
                design::popover::Edge::Top
            } else {
                design::popover::Edge::Bottom
            },
            cx,
        ))
        .into_any_element()
}

fn title(text: String, id: &str, cx: &App) -> AnyElement {
    div()
        .id(id.to_owned())
        .px(px(space(SpaceStep::Sm, cx)))
        .pt(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .child(text)
        .into_any_element()
}

fn search(menu: &Menu, weak: &WeakEntity<ChatView>, cx: &Context<ChatView>) -> AnyElement {
    let keys = weak.clone();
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
        .h(px(if value.description.is_some() {
            design::ROW_TWO_LINE
        } else {
            design::ROW_ONE_LINE
        }))
        .flex_shrink_0()
        .w_full()
        .px(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .when(selected || chosen, |row| {
            row.chosen(cx).rounded(cx.theme().radius)
        })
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
        .child(design::choice::slot(
            chosen.then(|| design::choice::check(check, cx)),
        ))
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
        self.picker = None;
        self.composer_menu = None;
        let menu = Menu::new(&self.transcript.options, window, cx);
        if menu.model.is_some() {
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

pub(super) fn overlay(id: &'static str, cx: &App, children: Vec<AnyElement>) -> AnyElement {
    design::popover::card(id, design::popover::Width::Column, cx)
        .flex()
        .flex_col()
        .max_h(px(geo::OPTION_HEIGHT))
        .children(children)
        .ui_container()
        .into_any_element()
}

pub(super) fn count_line(
    id: &'static str,
    name: &'static str,
    text: String,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts::label(name, text.clone()))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
