use gpui::{
    AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Styled as _, Window, div, point, px, size,
};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, ProgramOp, ProviderCatalog, ThreadOption, ThreadOptionValue};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::InputEvent;

use super::handoff::Handoff;
use super::mode;
use super::{ActivePopover, ChatView};
use crate::design::{self, SpaceStep, geometry::composer as geo, space};
use crate::kagan::search::SearchCard;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod card;
mod chip;

pub(super) use chip::model_chip;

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
            let sent = crate::kagan::dispatch::send(Op::Program(ProgramOp::AcpCatalog), cx);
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
    id: impl Into<gpui::ElementId>,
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
