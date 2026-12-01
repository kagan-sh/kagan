//! The in-chat overlay for an option group too long to read by eye: a search field, the count of
//! what the query leaves, and one row per value.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{FocusableExt as _, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue};

use super::ChatView;
use super::mode;
use crate::kagan::search::Search;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 360.;
const ROW: f32 = 32.;

// A value matches on its name or on the agent's description of it.
fn keeps(value: &ThreadOptionValue, needle: &str) -> bool {
    value.name.to_lowercase().contains(needle)
        || value
            .description
            .as_deref()
            .is_some_and(|description| description.to_lowercase().contains(needle))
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
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(format!("Search {}", option.name.to_lowercase()))
        });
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
    let muted = cx.theme().muted_foreground;
    let query = !menu.search.query.trim().is_empty();
    let rows: Vec<AnyElement> = menu
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, value)| row(menu, value, index, weak, cx))
        .collect();
    let list = v_flex()
        .id("chat-option-list")
        .track_scroll(&menu.scroll)
        .overflow_y_scrollbar()
        .max_h(px(HEIGHT - 56.))
        .children(rows);
    let count = query.then(|| {
        div()
            .id("chat-option-count")
            .ui_observe_as(Facts::label(
                "Matches",
                format!("{} of {}", menu.search.matches.len(), menu.search.all.len()),
            ))
            .px_2()
            .pb_1()
            .type_caption(cx)
            .text_color(muted)
            .child(format!(
                "{} of {}",
                menu.search.matches.len(),
                menu.search.all.len()
            ))
            .into_any_element()
    });
    let weak_keys = weak.clone();
    let weak_click = weak.clone();
    let _ = weak_click;
    let input = div()
        .px_2()
        .pt_2()
        .child(
            Input::new(&menu.input)
                .focus_ring(false)
                .text_size(px(crate::theme::type_body(cx)))
                .small(),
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
    v_flex()
        .id("chat-option-overlay")
        .ui_container()
        .w(px(WIDTH))
        .max_h(px(HEIGHT))
        .rounded(px(crate::theme::radius_lg(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow_md()
        .pb_2()
        .child(input)
        .children(count)
        .child(list)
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
    let color = if risky {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    let id = format!("chat-option-row-{}-{}", menu.option.id, value.value);
    let check = format!("{id}-check");
    let name = value.name.clone();
    let observed = name.clone();
    let description = value.description.clone();
    let picked = weak.clone();
    let option = menu.option.id.clone();
    let picked_value = value.value.clone();
    let picked_name = value.name.clone();
    let row = div()
        .id(SharedString::from(id))
        .min_h(px(ROW))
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
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(color)
                        .child(name),
                )
                .children(description.map(|description| {
                    div()
                        .type_caption(cx)
                        .text_color(muted)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(description)
                })),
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
