//! The in-chat overlay for an option group too long to read by eye: a search field, the count of
//! what the query leaves, and one row per value.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{FocusableExt as _, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue};

use super::ChatView;
use super::mode;
use crate::kagan::search::Search;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const WIDTH: f32 = 320.;
pub(super) const HEIGHT: f32 = 360.;
// The list's cap: the card's, less the field with its gap and the inset at each end.
const LIST: f32 = HEIGHT - 96.;
const ROW: f32 = 32.;

fn keeps(value: &ThreadOptionValue, needle: &str) -> bool {
    value.name.to_lowercase().contains(needle)
        || value
            .description
            .as_deref()
            .is_some_and(|description| description.to_lowercase().contains(needle))
}

fn placeholder(option: &ThreadOption) -> String {
    format!("Search {}", option.name.to_lowercase())
}

pub(super) struct Menu {
    pub(super) option: ThreadOption,
    pub(super) search: Search<ThreadOptionValue>,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl Menu {
    // One menu per open: the query starts empty, so the whole group is there.
    pub(super) fn new(
        option: &ThreadOption,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder(option)));
        let watch = cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                if let Some(menu) = this.option_menu.as_mut() {
                    menu.search.search(&query, keeps);
                    cx.notify();
                }
            }
        });
        let mut search = Search::default();
        search.set_all(option.values.clone(), keeps);
        Self {
            option: option.clone(),
            search,
            input,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<ChatView>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn move_to(&mut self, step: isize, cx: &mut Context<ChatView>) {
        self.search.move_by(step);
        self.scroll.scroll_to_item(self.search.cursor);
        cx.notify();
    }

    fn selected(&self) -> Option<ThreadOptionValue> {
        self.search.selected().cloned()
    }
}

pub(super) fn card(
    menu: &Menu,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let query = !menu.search.query.trim().is_empty();
    let rows: Vec<AnyElement> = menu
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, value)| row(menu, value, index, weak, cx))
        .collect();
    // The list takes whatever the card has left after the field and the count line, so a query
    // can never push the last row past the card's floor; its own cap gives it a definite height,
    // which the wheel and a scroll to a row both need.
    let list = v_flex()
        .id("chat-option-list")
        .track_scroll(&menu.scroll)
        .overflow_y_scrollbar()
        .flex_1()
        .max_h(px(LIST))
        .min_h_0()
        .children(rows);
    let count = query.then(|| {
        count(
            "chat-option-count",
            menu.search.matches.len(),
            menu.search.all.len(),
            cx,
        )
    });
    let weak_keys = weak.clone();
    // The card pads, so the field's border and every row's text share one left edge; the field's
    // own inset then comes only from the kit.
    let input = div()
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("chat-option-search")
                .ui_observe_as(Facts::input(placeholder(&menu.option), &menu.input, cx))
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
            _ = weak_keys.update(cx, |this, cx| match key {
                "up" => this.option_menu_step(-1, cx),
                "down" => this.option_menu_step(1, cx),
                "enter" => this.option_menu_pick(window, cx),
                _ => this.close_option_menu(window, cx),
            });
        });
    let mut children = vec![input.into_any_element()];
    children.extend(count);
    children.push(list.into_any_element());
    overlay("chat-option-overlay", Width::Popover, cx, children)
}

/// The width the frame takes: the chip's own column, or the whole width of the box it sits in.
#[derive(Clone, Copy)]
pub(super) enum Width {
    Popover,
    Full,
}

/// The frame every searchable list in the chat wears: one width, one height ceiling, the theme's
/// border and fill, and one horizontal inset so the rows and the count line share an edge.
pub(super) fn overlay(
    id: &'static str,
    width: Width,
    cx: &App,
    children: Vec<AnyElement>,
) -> AnyElement {
    let frame = match width {
        Width::Full => v_flex().w_full(),
        Width::Popover => v_flex().w(px(WIDTH)),
    };
    frame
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

/// How many rows a query leaves, out of all of them.
pub(super) fn count(id: &'static str, shown: usize, total: usize, cx: &App) -> AnyElement {
    count_line(id, "Matches", format!("{shown} of {total}"), cx)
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

fn row(
    menu: &Menu,
    value: &ThreadOptionValue,
    index: usize,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let chosen = value.value == menu.option.value;
    let risky = menu.option.is_mode() && ModeRisk::of(&value.value, &value.name);
    let selected = menu.search.cursor == index;
    let id = format!("chat-option-row-{}-{}", menu.option.id, value.value);
    let text = format!("{id}-text");
    let check = format!("{id}-check");
    let mark = format!("{id}-risk");
    let observed = value.name.clone();
    let picked = weak.clone();
    let option = menu.option.id.clone();
    let picked_value = value.value.clone();
    let picked_name = value.name.clone();
    let row = div()
        .id(SharedString::from(id))
        .min_h(px(ROW))
        .py(px(space(SpaceStep::Xs, cx)))
        .w_full()
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .when(selected, |row| row.bg(cx.theme().list_hover))
        .on_click(move |_, window, cx| {
            _ = picked.update(cx, |this, cx| {
                this.pick_option(&option, &picked_value, &picked_name, window, cx);
            });
        })
        .child(
            div()
                .id(gpui_kit::ElementId::Name(text.into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(super::mode::value_line(value, risky, &mark, cx)),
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
            role: Role::MenuItem,
            selected: Some(chosen),
            ..Facts::button(observed)
        });
    row.into_any_element()
}

impl ChatView {
    pub(super) fn open_option_menu(
        &mut self,
        option: &ThreadOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One panel at a time: the chip's menu takes the place of any list left open over the box.
        self.picker = None;
        let menu = Menu::new(option, window, cx);
        menu.focus(window, cx);
        self.option_menu = Some(menu);
        cx.notify();
    }

    pub(super) fn close_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.option_menu = None;
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn option_menu_step(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(menu) = self.option_menu.as_mut() {
            menu.move_to(step, cx);
        }
    }

    pub(super) fn option_menu_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.option_menu.as_ref() else {
            return;
        };
        let Some(value) = menu.selected() else {
            return;
        };
        let option = menu.option.id.clone();
        let name = value.name.clone();
        self.pick_option(&option, &value.value, &name, window, cx);
    }

    pub(super) fn pick_option(
        &mut self,
        option: &str,
        value: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let risky = self
            .option_menu
            .as_ref()
            .is_some_and(|menu| menu.option.is_mode())
            && ModeRisk::of(value, name);
        self.close_option_menu(window, cx);
        if risky {
            mode::ask(&cx.weak_entity(), name, option, value, window, cx);
        } else {
            self.choose(option.to_owned(), value.to_owned(), cx);
        }
    }
}
