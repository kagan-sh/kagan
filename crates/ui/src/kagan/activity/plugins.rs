use crate::run_command::RunCommand;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::PluginId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_plugins::{PluginHost, PluginStrip, StatusItem, StatusTone};

use crate::design::geometry::pages;
use crate::kagan::controls::{self, control};
use crate::theme::{SpaceStep, Tone, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const PLUGIN_ITEMS: usize = 4;

impl super::Kagan {
    pub(super) fn plugin_extra(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let prefs = self.prefs.read(cx);
        let mut plugins: Vec<StatusItem> = if prefs.loaded && prefs.plugin_status {
            let footers = crate::kagan::surface::footer_panels(cx);
            PluginStrip::global(cx).map_or_default(|strip| {
                strip
                    .read(cx)
                    .items()
                    .filter(|item| !footers.iter().any(|panel| panel.plugin == item.id))
                    .cloned()
                    .collect()
            })
        } else {
            Vec::new()
        };
        let hidden: Vec<String> = plugins
            .split_off(PLUGIN_ITEMS.min(plugins.len()))
            .iter()
            .map(|item| format!("{}: {}", item.title, item.text))
            .collect();
        if plugins.is_empty() && hidden.is_empty() {
            return None;
        }
        let plugins: Vec<(StatusItem, Option<FocusHandle>)> = plugins
            .into_iter()
            .map(|item| {
                let focus = self.activity.plugin_focus(&item.id);
                (item, focus)
            })
            .collect();
        Some(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(pages::ACTIVITY_GAP))
                .children(
                    plugins
                        .into_iter()
                        .map(|(item, focus)| plugin_item(item, focus.as_ref(), cx)),
                )
                .children(more_part(&hidden, cx))
                .into_any_element(),
        )
    }
}

pub(super) fn plugin_item(item: StatusItem, focus: Option<&FocusHandle>, cx: &App) -> AnyElement {
    let color = match item.tone {
        StatusTone::Quiet => cx.theme().muted_foreground,
        StatusTone::Busy => Tone::Busy.color(cx),
        StatusTone::Needs => Tone::Needs.color(cx),
        StatusTone::Failed => Tone::Failed.color(cx),
    };
    let icon = item.icon.as_deref().and_then(|rel| {
        PluginHost::try_global(cx).and_then(|host| {
            let host = host.read(cx);
            let bytes = host.asset_icon(&item.id, rel)?;
            Some(
                Icon::default()
                    .data(bytes)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
        })
    });
    let body = h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .when_some(icon, gpui::ParentElement::child)
        .child(
            div()
                .min_w_0()
                .max_w(px(pages::PLUGIN_ITEM_MAX / 2.))
                .text_ellipsis()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(item.title.clone()),
        )
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .type_caption(cx)
                .text_color(color)
                .child(item.text.clone()),
        );
    let id = format!("activity-plugin-{}", item.id.0);
    let Some(command) = item.command.clone() else {
        let line = h_flex()
            .id(ElementId::Name(id.into()))
            .ui_observe_as(Facts {
                role: Role::Status,
                name: item.title.clone().into(),
                value: Some(item.text.clone().into()),
                focus: None,
                hint: None,
                disabled: false,
                selected: None,
            })
            .flex_shrink_1()
            .max_w(px(pages::PLUGIN_ITEM_MAX))
            .min_w_0()
            .items_center()
            .child(body);
        return match item.tooltip {
            Some(tip) => line
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .into_any_element(),
            None => line.into_any_element(),
        };
    };
    let title = command_title(&item.id, &command, cx);
    let run = RunCommand::new(item.id.clone(), command);
    let command_tip = controls::tip(&title, &run, cx);
    let tooltip = match item.tooltip {
        Some(text) => format!("{text} — {command_tip}"),
        None => command_tip,
    };
    let mut button = crate::design::Button::secondary(format!("{id}-button"), item.title.clone())
        .content(body)
        .tooltip(tooltip.clone())
        .on_click(controls::dispatch(run));
    if let Some(focus) = focus {
        button = button.focus(focus);
    }
    let facts = Facts {
        role: Role::Button,
        name: item.title.clone().into(),
        value: Some(item.text.clone().into()),
        focus: None,
        hint: Some(tooltip.into()),
        disabled: false,
        selected: None,
    };
    div()
        .max_w(px(pages::PLUGIN_ITEM_MAX))
        .child(control(ElementId::Name(id.into()), facts, button))
        .into_any_element()
}

fn command_title(plugin: &PluginId, command: &str, cx: &App) -> String {
    PluginHost::try_global(cx)
        .and_then(|host| {
            host.read(cx)
                .commands()
                .into_iter()
                .find(|item| item.plugin == *plugin && item.id == command)
                .map(|item| item.title)
        })
        .unwrap_or_else(|| command.to_owned())
}

// Plugin items the strip does not draw, as a count that names them, so a hidden action still shows.
pub(super) fn more_part(hidden: &[String], cx: &App) -> Option<AnyElement> {
    if hidden.is_empty() {
        return None;
    }
    let names = hidden.join(", ");
    let count = hidden.len();
    let tip = names.clone();
    Some(
        div()
            .id("activity-plugins-more")
            .ui_observe_as(Facts {
                role: Role::Status,
                name: "More plugin status".into(),
                value: Some(count.to_string().into()),
                focus: None,
                hint: Some(names.into()),
                disabled: false,
                selected: None,
            })
            .flex_none()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(format!("+{count}"))
            .into_any_element(),
    )
}
