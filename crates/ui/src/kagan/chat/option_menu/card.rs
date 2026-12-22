use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{ThreadOption, ThreadOptionValue};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::Input;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{FocusableExt as _, Icon, Sizable as _, h_flex, v_flex};

use super::super::ChatView;
use super::super::composer::interactive_chip;
use super::super::handoff::Handoff;
use super::super::mode;
use super::{Menu, ModelEntry, SEARCH, count_line, place};
use crate::design::{
    self, SpaceStep, choice::ChoiceExt as _, fixed, geometry::composer as geo, radius, space,
};
use crate::kagan::controls::reported;
use crate::kagan::search::CardAction;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

fn toggle_row(
    option: &ThreadOption,
    ends: &mode::Ends<'_>,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let value = mode::current(option);
    let (target, live) = if value.value == ends.on.value {
        (ends.off, true)
    } else {
        (ends.on, false)
    };
    let (target_value, option_id) = (target.value.clone(), option.id.clone());
    let focus = crate::design::tab_stop(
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
    let toggle = interactive_chip(
        ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
        &focus,
        cx,
    )
    .rounded_full()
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
    let title = title(&option.name, &format!("{id}-title"), cx);
    let pills = h_flex()
        .flex_wrap()
        .gap(px(space(SpaceStep::Xs, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .children(option.values.iter().map(|value| {
            let (chosen, pill) = (value.value == option.value, format!("{id}-{}", value.value));
            let toggle_id = ElementId::Name(format!("{pill}-button").into());
            let focus = crate::design::tab_stop(window, cx, toggle_id.clone());
            let picked = weak.clone();
            let option_id = option.id.clone();
            let picked_value = value.value.clone();
            let name = value.name.clone();
            let tip = value.description.clone().unwrap_or_else(|| name.clone());
            let pill_button = interactive_chip(toggle_id, &focus, cx)
                .h(px(fixed::PILL))
                .px(px(space(SpaceStep::Sm, cx)))
                .rounded(px(radius(cx) / 2.))
                .type_caption(cx)
                .text_color(if chosen {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                })
                .when(chosen, |b| {
                    b.border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .when(!chosen, |b| b.hover(|b| b.bg(cx.theme().list_hover)))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(move |_, _, cx| mode::send(&picked, &option_id, &picked_value, cx))
                .child(name);
            reported(
                pill,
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

fn provider_mark(provider: &str, label: &str, color: gpui::Hsla, cx: &App) -> AnyElement {
    let slot = px(fixed::MARK_SLOT);
    if let Some(path) = crate::kagan::picker::mark::command_mark(provider) {
        return gpui::svg()
            .path(path)
            .size(slot)
            .text_color(color)
            .into_any_element();
    }
    if let Some(bytes) =
        Workspace::try_global(cx).and_then(|w| w.read(cx).saved_icon_for_line(provider))
    {
        return Icon::default()
            .data(bytes.as_ref())
            .with_size(slot)
            .text_color(color)
            .into_any_element();
    }
    let letter = label
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().to_string());
    div()
        .size(slot)
        .rounded(px(radius(cx)))
        .bg(cx.theme().border)
        .flex()
        .items_center()
        .justify_center()
        .type_caption(cx)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(letter)
        .into_any_element()
}

fn provider_tabs(
    menu: &Menu,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let border = cx.theme().border;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().list_hover;
    let active_tab = menu.active_provider.as_str();
    let r = radius(cx) / 2.;
    h_flex()
        .id("chat-option-providers")
        .w_full()
        .flex_shrink_0()
        .px(px(space(SpaceStep::Xs, cx)))
        .pt(px(space(SpaceStep::Xs, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .border_b_1()
        .border_color(border)
        .overflow_x_scroll()
        .children(menu.providers.iter().map(|tab| {
            let active = tab.command == active_tab;
            let id = format!("chat-option-provider-{}", tab.command);
            let focus =
                crate::design::tab_stop(window, cx, ElementId::Name(format!("{id}-focus").into()));
            let command = tab.command.clone();
            let tip = if tab.current {
                tab.label.clone()
            } else {
                format!("{} · Handoff", tab.label)
            };
            let picked = weak.clone();
            let color = if active { fg } else { muted };
            let button =
                interactive_chip(ElementId::Name(format!("{id}-button").into()), &focus, cx)
                    .relative()
                    .h(px(design::ROW_ONE_LINE))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .when(!active, |b| b.hover(move |b| b.bg(hover_bg).rounded(px(r))))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(move |_, window, cx| {
                        _ = picked.update(cx, |this, cx| {
                            this.select_provider_tab(command.clone(), window, cx);
                        });
                    })
                    .child(provider_mark(&tab.command, &tab.label, color, cx))
                    .when(active, |b| {
                        b.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(design::FOCUS_WIDTH))
                                .bg(fg),
                        )
                    });
            reported(
                id,
                Facts {
                    role: Role::Tab,
                    selected: Some(active),
                    focus: Some(focus),
                    ..Facts::button(tab.label.clone())
                },
                button,
            )
        }))
        .into_any_element()
}

pub(super) fn card(
    menu: &Menu,
    options: &[ThreadOption],
    handoff: Option<&Handoff>,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let has_models = menu.model.is_some() || !menu.card.search.all.is_empty();
    let searching = !menu.card.search.query.is_empty();
    let viewing_current = menu.active_provider == menu.stem;
    let border = cx.theme().border;
    let mut outer = v_flex().w_full().max_h(px(geo::OPTION_CARD_MAX));
    if has_models {
        if menu.providers.len() > 1 {
            outer = outer.child(provider_tabs(menu, weak, window, cx));
        }
        outer = outer.child(
            div()
                .flex_shrink_0()
                .border_b_1()
                .border_color(border)
                .child(search(menu, weak, cx)),
        );
    }
    let mut content = v_flex().id("chat-option-body").overflow_y_scrollbar();
    if has_models {
        let name = menu
            .model
            .as_ref()
            .map_or("Model", |model| model.name.as_str());
        content = content
            .when(searching, |body| {
                let text = format!(
                    "{} of {}",
                    menu.card.search.matches.len(),
                    menu.card.search.all.len()
                );
                body.child(count_line("chat-option-count", "Matches", text, cx))
            })
            .child(if !searching && !viewing_current {
                let label = menu
                    .providers
                    .iter()
                    .find(|tab| tab.command == menu.active_provider)
                    .map_or_else(|| menu.active_provider.clone(), |tab| tab.label.clone());
                provider_header(&menu.active_provider, &label, cx)
            } else {
                title(name, "chat-model-title", cx)
            })
            .child(model_list(menu, menu.model.as_ref(), handoff, weak, cx));
    }
    if handoff.is_none() && viewing_current && !searching {
        let secondary: Vec<_> = options
            .iter()
            .filter(|option| {
                !option.is_mode() && !option.is(mode::MODEL) && option.current().is_some()
            })
            .collect();
        for (idx, option) in secondary.into_iter().enumerate() {
            let row_el = match mode::switch(option) {
                Some(ends) => div()
                    .border_t_1()
                    .border_color(border)
                    .child(toggle_row(option, &ends, weak, window, cx))
                    .into_any_element(),
                None => div()
                    .when(idx == 0 && has_models, |d| {
                        d.border_t_1().border_color(border)
                    })
                    .child(section(option, weak, window, cx))
                    .into_any_element(),
            };
            content = content.child(row_el);
        }
    }
    let column = place(window);
    design::popover::card(
        "chat-option-overlay",
        design::popover::Width::At(f32::from(column.size.width).min(design::popover::MODEL)),
        cx,
    )
    .max_h(px(geo::OPTION_CARD_MAX))
    .overflow_hidden()
    .child(outer.child(content))
    .ui_container()
    .into_any_element()
}

fn model_list(
    menu: &Menu,
    model: Option<&ThreadOption>,
    handoff: Option<&Handoff>,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let searching = !menu.card.search.query.is_empty();
    let rows: Vec<AnyElement> = if menu.card.search.matches.is_empty() {
        vec![design::popover::empty_row(
            "chat-option-empty",
            "No models match.",
            "No models match.".to_owned(),
            cx,
        )]
    } else {
        let mut rows = Vec::new();
        let mut grouped: Option<&str> = None;
        for (index, entry) in menu.card.search.matches.iter().enumerate() {
            if searching && !entry.current_provider && grouped != Some(entry.provider.as_str()) {
                grouped = Some(entry.provider.as_str());
                rows.push(group_title(entry, cx));
            }
            rows.push(row(menu, model, entry, handoff, index, weak, cx));
        }
        rows
    };
    // The scroll bar is an overlay on the list's right edge, so OPTION_GUTTER keeps a
    // row's check clear of the bar.
    design::popover::scrolled_list_with(
        "chat-option-list",
        &menu.card.scroll,
        px(geo::OPTION_LIST_MAX),
        rows,
        cx.theme().popover,
        design::popover::ListOptions {
            min_h: Some(menu.card.list_h),
            pad_right: Some(px(geo::OPTION_GUTTER)),
            fade_ids: Some(("chat-option-fade-top", "chat-option-fade")),
            facts: None,
        },
        cx,
    )
    .into_any_element()
}

fn title(text: &str, id: &str, cx: &App) -> AnyElement {
    div()
        .pt(px(space(SpaceStep::Sm, cx)))
        .child(count_line(id.to_owned(), text, text.to_owned(), cx))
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
                .ui_observe_as(Facts::input(SEARCH, &menu.card.input, cx))
                .child(
                    Input::new(&menu.card.input)
                        .focus_ring(false)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let Some(action) = CardAction::from_key(event.keystroke.key.as_str()) else {
                return;
            };
            cx.stop_propagation();
            _ = keys.update(cx, |this, cx| match action {
                CardAction::Step(delta) => this.option_menu_step(delta, cx),
                CardAction::Pick => this.option_menu_pick(window, cx),
                CardAction::Close => this.close_option_menu(window, cx),
            });
        })
        .into_any_element()
}

fn provider_header(provider: &str, label: &str, cx: &App) -> AnyElement {
    h_flex()
        .id(SharedString::from(format!("chat-option-group-{provider}")))
        .ui_observe_as(Facts::label(format!("{label} models"), label.to_owned()))
        .px(px(space(SpaceStep::Sm, cx)))
        .pt(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(provider_mark(provider, label, cx.theme().foreground, cx))
        .child(
            div()
                .type_caption(cx)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(cx.theme().foreground)
                .child(label.to_owned()),
        )
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Handoff"),
        )
        .into_any_element()
}

fn group_title(entry: &ModelEntry, cx: &App) -> AnyElement {
    provider_header(&entry.provider, &entry.provider_label, cx)
}

fn entry_parts(
    entry: &ModelEntry,
    model: Option<&ThreadOption>,
    handoff: Option<&Handoff>,
) -> (String, bool, String, String) {
    if entry.current_provider {
        let (Some(model), Some(value)) = (model, entry.value.as_ref()) else {
            return (String::new(), false, String::new(), String::new());
        };
        let tip = value
            .description
            .as_ref()
            .map_or_else(|| value.name.clone(), |d| format!("{}. {d}", value.name));
        return (
            format!("chat-option-row-{}-{}", model.id, value.value),
            handoff.is_none() && value.value == model.value,
            value.name.clone(),
            tip,
        );
    }
    let name = entry
        .value
        .as_ref()
        .map_or_else(|| "default".into(), |value| value.value.clone());
    let chosen = handoff.is_some_and(|handoff| {
        handoff.provider == entry.provider
            && handoff.model.as_ref().map(|model| model.value.clone())
                == entry.value.as_ref().map(|value| value.value.clone())
    });
    let observed = entry
        .value
        .as_ref()
        .map_or_else(|| "Default model".into(), |value| value.name.clone());
    let tip = entry.value.as_ref().map_or_else(
        || format!("Start with {}'s default model.", entry.provider_label),
        |value| {
            value
                .description
                .as_ref()
                .map_or_else(|| value.name.clone(), |d| format!("{}. {d}", value.name))
        },
    );
    (
        format!("chat-option-row-{}-{name}", entry.provider),
        chosen,
        observed,
        tip,
    )
}

fn row(
    menu: &Menu,
    model: Option<&ThreadOption>,
    entry: &ModelEntry,
    handoff: Option<&Handoff>,
    index: usize,
    weak: &WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let (id, chosen, observed, tip) = entry_parts(entry, model, handoff);
    if id.is_empty() {
        return div().into_any_element();
    }
    let selected = menu.card.search.cursor == index;
    // The name and the description are cut to the row's width, so the whole of both rides in the
    // row's tooltip and hint; the accessible name stays the value's own.
    let hint = SharedString::from(tip.clone());
    let picked = weak.clone();
    let entry = entry.clone();
    let shown = entry.value.clone().unwrap_or(ThreadOptionValue {
        value: "default".into(),
        name: "Default model".into(),
        description: None,
    });
    div()
        .id(SharedString::from(id.clone()))
        .h(px(
            if entry
                .value
                .as_ref()
                .and_then(|value| value.description.clone())
                .is_some()
            {
                design::ROW_TWO_LINE
            } else {
                design::ROW_ONE_LINE
            },
        ))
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
                this.pick_entry(entry.clone(), window, cx);
            });
        })
        .child(
            div()
                .id(gpui::ElementId::Name(format!("{id}-text").into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(mode::value_line(&shown, false, &format!("{id}-risk"), cx)),
        )
        .child(design::choice::slot(
            chosen.then(|| design::choice::check(format!("{id}-check"), cx)),
        ))
        .ui_observe_as(Facts {
            role: gpui::Role::MenuItem,
            selected: Some(chosen),
            hint: Some(hint),
            ..Facts::button(observed)
        })
        .into_any_element()
}
