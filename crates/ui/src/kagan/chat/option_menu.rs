use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{FocusableExt as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Context, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, point, px, size,
};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, ProgramOp, ProviderCatalog, ThreadOption, ThreadOptionValue};

use super::composer::interactive_chip;
use super::handoff::Handoff;
use super::mode;
use super::{ActivePopover, ChatView};
use crate::design::{
    self, SpaceStep, choice::ChoiceExt as _, control_height, fixed, geometry::composer as geo,
    popover::PopoverTrigger, radius, space,
};
use crate::kagan::controls::reported;
use crate::kagan::search::{CardAction, SearchCard};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const SEARCH: &str = "Search models";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProviderTab {
    pub(super) command: String,
    pub(super) label: String,
    pub(super) current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ModelEntry {
    pub(super) provider: String,
    pub(super) provider_label: String,
    pub(super) current_provider: bool,
    pub(super) value: Option<ThreadOptionValue>,
}

fn keeps(entry: &ModelEntry, needle: &str) -> bool {
    entry.provider_label.to_lowercase().contains(needle)
        || entry.provider.to_lowercase().contains(needle)
        || entry.value.is_none() && "default model".contains(needle)
        || entry.value.as_ref().is_some_and(|value| {
            value.name.to_lowercase().contains(needle)
                || value
                    .description
                    .as_deref()
                    .is_some_and(|description| description.to_lowercase().contains(needle))
        })
}

fn keeps_for(active: &str) -> impl Fn(&ModelEntry, &str) -> bool + '_ {
    move |entry, needle| {
        if needle.is_empty() {
            entry.provider == active
        } else {
            keeps(entry, needle)
        }
    }
}

fn build_providers(
    stem: &str,
    label: &str,
    model: Option<&ThreadOption>,
    catalog: Option<&[ProviderCatalog]>,
) -> Vec<ProviderTab> {
    let mut tabs = Vec::new();
    if model.is_some() || !stem.is_empty() {
        tabs.push(ProviderTab {
            command: stem.into(),
            label: label.into(),
            current: true,
        });
    }
    if let Some(catalog) = catalog {
        for provider in catalog {
            if provider.command == stem {
                continue;
            }
            tabs.push(ProviderTab {
                command: provider.command.clone(),
                label: provider.label.clone(),
                current: false,
            });
        }
    }
    tabs
}

fn build_entries(
    stem: &str,
    label: &str,
    model: Option<&ThreadOption>,
    catalog: Option<&[ProviderCatalog]>,
) -> Vec<ModelEntry> {
    let mut entries = Vec::new();
    if let Some(model) = model {
        entries.extend(model.values.iter().map(|value| ModelEntry {
            provider: stem.into(),
            provider_label: label.into(),
            current_provider: true,
            value: Some(value.clone()),
        }));
    }
    if let Some(catalog) = catalog {
        for provider in catalog {
            if provider.command == stem {
                continue;
            }
            if provider.models.is_empty() {
                entries.push(ModelEntry {
                    provider: provider.command.clone(),
                    provider_label: provider.label.clone(),
                    current_provider: false,
                    value: None,
                });
            } else {
                entries.extend(provider.models.iter().map(|value| ModelEntry {
                    provider: provider.command.clone(),
                    provider_label: provider.label.clone(),
                    current_provider: false,
                    value: Some(value.clone()),
                }));
            }
        }
    }
    entries
}

// Clamped to the composer's column so a narrow pane never puts the card over the right sidebar.
pub(super) fn place(window: &Window) -> Bounds<Pixels> {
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
    card: SearchCard<ModelEntry>,
    stem: String,
    label: String,
    providers: Vec<ProviderTab>,
    active_provider: String,
}

impl Menu {
    pub(super) fn new(
        options: &[ThreadOption],
        stem: String,
        label: String,
        catalog: Option<&[ProviderCatalog]>,
        handoff: Option<&Handoff>,
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Self {
        let model = options
            .iter()
            .find(|option| option.is(mode::MODEL))
            .cloned();
        let providers = build_providers(&stem, &label, model.as_ref(), catalog);
        let active_provider = handoff
            .map(|h| h.provider.clone())
            .filter(|p| providers.iter().any(|tab| tab.command == *p))
            .unwrap_or_else(|| {
                if model.is_some() {
                    stem.clone()
                } else {
                    providers
                        .iter()
                        .find(|tab| !tab.current)
                        .map_or_else(|| stem.clone(), |tab| tab.command.clone())
                }
            });
        let mut card = SearchCard::new(SEARCH, window, cx, |this, event, _, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(ActivePopover::Option(menu)) = &mut this.popover
            {
                let active = menu.active_provider.clone();
                menu.card.apply_query(keeps_for(&active), cx);
                cx.notify();
            }
        });
        card.search.set_all(
            build_entries(&stem, &label, model.as_ref(), catalog),
            keeps_for(&active_provider),
        );
        if let Some(handoff) = handoff {
            card.search.cursor = card
                .search
                .matches
                .iter()
                .position(|entry| {
                    !entry.current_provider
                        && entry.provider == handoff.provider
                        && entry.value.as_ref().map(|value| value.value.clone())
                            == handoff.model.as_ref().map(|model| model.value.clone())
                })
                .unwrap_or(0);
        } else if let Some(model) = &model {
            card.search.cursor = card
                .search
                .matches
                .iter()
                .position(|entry| {
                    entry.current_provider
                        && entry
                            .value
                            .as_ref()
                            .is_some_and(|value| value.value == model.value)
                })
                .unwrap_or(0);
        }
        Self {
            model,
            card,
            stem,
            label,
            providers,
            active_provider,
        }
    }
}

fn headline(
    primary: &ThreadOption,
    rest: &[&ThreadOption],
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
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
    (value, effort, name, shown, tip)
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

fn handoff_headline(
    handoff: &Handoff,
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
    let value = handoff.model.clone().unwrap_or(ThreadOptionValue {
        value: "default".into(),
        name: "Default".into(),
        description: None,
    });
    let shown = format!("{} · {}", handoff.provider_label, value.name);
    let name = format!("Model: {shown}");
    let tip = format!(
        "Handoff to a new {} thread with {}. Opens every option the agent offers.",
        handoff.provider_label, value.name
    );
    (value, None, name, shown, tip)
}

fn handoff_label(handoff: &Handoff, cx: &App) -> AnyElement {
    let text = handoff.model.as_ref().map_or_else(
        || format!("{} · Default", handoff.provider_label),
        |model| format!("{} · {}", handoff.provider_label, model.name),
    );
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(super::handoff::mark(&handoff.provider, cx))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(text),
        )
        .into_any_element()
}

fn no_model_headline(
    who: &str,
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
    (
        ThreadOptionValue {
            value: "default".into(),
            name: "Default".into(),
            description: None,
        },
        None,
        format!("Model: {who}"),
        who.to_owned(),
        format!("Opens every option the agent offers. {who}."),
    )
}

fn no_model_label(shown: &str, cx: &App) -> AnyElement {
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            Icon::new(gpui_kit::assets::IconName::Cpu)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(shown.to_owned()),
        )
        .into_any_element()
}

pub(super) fn model_chip(
    view: &ChatView,
    rest: &[&ThreadOption],
    menu: Option<&Menu>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let primary = rest
        .iter()
        .copied()
        .find(|option| option.is(mode::MODEL))
        .or_else(|| rest.first().copied());
    let (value, effort, name, shown, tip) = match (view.handoff.as_ref(), primary) {
        (Some(handoff), _) => handoff_headline(handoff),
        (None, Some(primary)) => headline(primary, rest),
        (None, None) => no_model_headline(&view.who(cx)),
    };
    let focus = crate::kagan::tab_stop(window, cx, "chat-model-chip-focus");
    let muted = cx.theme().muted_foreground;
    let label: AnyElement = match (view.handoff.as_ref(), primary) {
        (Some(handoff), _) => handoff_label(handoff, cx),
        (None, Some(primary)) => chip_label(primary, &value, effort.as_ref(), cx),
        (None, None) => no_model_label(&shown, cx),
    };
    let button = interactive_chip("chat-model-chip-button", &focus, cx)
        .h(px(control_height(cx)))
        .min_w_0()
        .flex_shrink(1.)
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(radius(cx)))
        .type_caption(cx)
        .text_color(cx.theme().foreground)
        .hover(|chip| chip.bg(cx.theme().list_hover))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(label)
        .child(
            Icon::new(gpui_kit::assets::IconName::ChevronDown)
                .xsmall()
                .text_color(muted),
        );
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let content = weak.clone();
    let escape = weak;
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
                .trigger(PopoverTrigger(button))
                .content(move |_, window, cx| {
                    content
                        .update(cx, |this, cx| match &this.popover {
                            Some(ActivePopover::Option(m)) => Some(card(
                                m,
                                &this.transcript.options,
                                this.handoff.as_ref(),
                                &content,
                                window,
                                cx,
                            )),
                            _ => None,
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
    let (target, live) = if value.value == ends.on.value {
        (ends.off, true)
    } else {
        (ends.on, false)
    };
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
            let focus = crate::kagan::tab_stop(window, cx, toggle_id.clone());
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
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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

fn provider_mark(provider: &str, label: &str, color: gpui_kit::Hsla, cx: &App) -> AnyElement {
    let slot = px(fixed::MARK_SLOT);
    if let Some(path) = crate::kagan::picker::mark::command_mark(provider) {
        return gpui_kit::svg()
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
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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
                crate::kagan::tab_stop(window, cx, ElementId::Name(format!("{id}-focus").into()));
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
        menu.card.list_h,
        px(geo::OPTION_GUTTER),
        rows,
        cx.theme().popover,
        Some(("chat-option-fade-top", "chat-option-fade")),
        None,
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
                .font_weight(gpui_kit::FontWeight::MEDIUM)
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
                .id(gpui_kit::ElementId::Name(format!("{id}-text").into()))
                .ui_container()
                .flex_1()
                .min_w_0()
                .child(mode::value_line(&shown, false, &format!("{id}-risk"), cx)),
        )
        .child(design::choice::slot(
            chosen.then(|| design::choice::check(format!("{id}-check"), cx)),
        ))
        .ui_observe_as(Facts {
            role: gpui_kit::Role::MenuItem,
            selected: Some(chosen),
            hint: Some(hint),
            ..Facts::button(observed)
        })
        .into_any_element()
}

impl ChatView {
    pub(super) fn open_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (stem, label) = Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .map_or_default(|thread| {
                let record = thread.read(cx).record();
                let stem = kg_domain::split_program(&record.provider)
                    .map_or_else(|_| record.provider.clone(), |(command, _)| command);
                (stem, kg_domain::program_label(&record.provider))
            });
        let menu = Menu::new(
            &self.transcript.options,
            stem,
            label,
            self.acp_catalog.as_deref(),
            self.handoff.as_ref(),
            window,
            cx,
        );
        if menu.model.is_some() || !menu.card.search.all.is_empty() {
            menu.card.reveal(1);
            menu.card.focus(window, cx);
        }
        self.popover = Some(ActivePopover::Option(menu));
        if self.catalog_task.is_none() {
            let sent = Workspace::dispatch(Op::Program(ProgramOp::AcpCatalog), cx);
            self.catalog_task = Some(cx.spawn_in(window, async move |this, cx| {
                let result = sent.await;
                _ = this.update_in(cx, |this, _, cx| {
                    this.catalog_task = None;
                    if let Ok(OpResult::AcpCatalog(catalog)) = result {
                        this.acp_catalog = Some(catalog);
                        this.merge_catalog(cx);
                    }
                });
            }));
        }
        cx.notify();
    }

    fn select_provider_tab(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ActivePopover::Option(menu)) = &mut self.popover else {
            return;
        };
        if menu.active_provider == provider && menu.card.search.query.is_empty() {
            return;
        }
        menu.active_provider = provider;
        if !menu.card.search.query.is_empty() {
            menu.card.search.query.clear();
            menu.card.input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        }
        let active = menu.active_provider.clone();
        menu.card.search.filter(keeps_for(&active));
        if let Some(handoff) = &self.handoff
            && handoff.provider == active
        {
            menu.card.search.cursor = menu
                .card
                .search
                .matches
                .iter()
                .position(|entry| {
                    !entry.current_provider
                        && entry.provider == handoff.provider
                        && entry.value.as_ref().map(|v| v.value.clone())
                            == handoff.model.as_ref().map(|m| m.value.clone())
                })
                .unwrap_or(0);
        } else if let Some(model) = &menu.model
            && active == menu.stem
        {
            menu.card.search.cursor = menu
                .card
                .search
                .matches
                .iter()
                .position(|entry| {
                    entry.current_provider
                        && entry.value.as_ref().is_some_and(|v| v.value == model.value)
                })
                .unwrap_or(0);
        }
        menu.card.scroll.scroll_to_item(menu.card.search.cursor);
        menu.card.focus(window, cx);
        cx.notify();
    }

    fn merge_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(ActivePopover::Option(menu)) = &mut self.popover else {
            return;
        };
        let selected = menu.card.search.selected().cloned();
        menu.providers = build_providers(
            &menu.stem,
            &menu.label,
            menu.model.as_ref(),
            self.acp_catalog.as_deref(),
        );
        if !menu
            .providers
            .iter()
            .any(|tab| tab.command == menu.active_provider)
            || (menu.active_provider == menu.stem && menu.model.is_none())
        {
            if let Some(handoff) = &self.handoff
                && menu
                    .providers
                    .iter()
                    .any(|tab| tab.command == handoff.provider)
            {
                menu.active_provider = handoff.provider.clone();
            } else if menu.model.is_none()
                && let Some(first) = menu.providers.iter().find(|tab| !tab.current)
            {
                menu.active_provider = first.command.clone();
            }
        }
        let active = menu.active_provider.clone();
        menu.card.search.set_all(
            build_entries(
                &menu.stem,
                &menu.label,
                menu.model.as_ref(),
                self.acp_catalog.as_deref(),
            ),
            keeps_for(&active),
        );
        if let Some(selected) = selected
            && let Some(at) = menu
                .card
                .search
                .matches
                .iter()
                .position(|entry| *entry == selected)
        {
            menu.card.search.cursor = at;
        }
        cx.notify();
    }

    pub(super) fn close_option_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.popover, Some(ActivePopover::Option(_))) {
            self.popover = None;
        }
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn option_menu_step(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(ActivePopover::Option(menu)) = &mut self.popover {
            menu.card.step(step);
            cx.notify();
        }
    }

    pub(super) fn option_menu_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ActivePopover::Option(_)) = &self.popover else {
            return;
        };
        let Some(entry) = self.popover.as_ref().and_then(|popover| match popover {
            ActivePopover::Option(menu) => menu.card.search.selected().cloned(),
            _ => None,
        }) else {
            return;
        };
        self.pick_entry(entry, window, cx);
    }

    pub(super) fn pick_entry(
        &mut self,
        entry: ModelEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.current_provider {
            let Some(value) = entry.value else {
                return;
            };
            let option = match &self.popover {
                Some(ActivePopover::Option(menu)) => {
                    menu.model.as_ref().map(|model| model.id.clone())
                }
                _ => None,
            };
            let changed = self
                .transcript
                .options
                .iter()
                .find(|known| Some(&known.id) == option.as_ref())
                .is_none_or(|known| known.value != value.value);
            let (option, value) = (option.unwrap_or_else(|| mode::MODEL.into()), value.value);
            let live = self.running(cx);
            self.close_option_menu(window, cx);
            if self.handoff.is_some() {
                self.exit_handoff(window, cx);
            }
            if changed && live {
                self.choose(option, value, cx);
            }
            return;
        }
        self.enter_handoff(
            entry.provider,
            entry.provider_label,
            entry.value,
            window,
            cx,
        );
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
    id: impl Into<gpui_kit::ElementId>,
    name: &str,
    text: String,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts::label(name.to_owned(), text.clone()))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
