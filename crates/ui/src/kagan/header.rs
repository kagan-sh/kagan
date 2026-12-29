#[cfg(feature = "desktop")]
use super::controls::dispatch;
#[cfg(feature = "desktop")]
use crate::design::popover::{Switch, switch};
#[cfg(feature = "desktop")]
use crate::design::{SpaceStep, control_label, space};
#[cfg(feature = "desktop")]
use crate::run_command::RunCommand;
#[cfg(feature = "desktop")]
use crate::ui_observe::UiObserveExt as _;
#[cfg(feature = "desktop")]
use crate::ui_registry::Facts;
#[cfg(feature = "desktop")]
use gpui::ElementId;
#[cfg(feature = "desktop")]
use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, App, Window};
#[cfg(feature = "desktop")]
use gpui::{
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
#[cfg(feature = "desktop")]
use kg_domain::PluginId;
use kg_domain::ThreadId;
#[cfg(feature = "desktop")]
use kg_kit::component::h_flex;
use kg_kit::component::menu::PopupMenuItem;
#[cfg(feature = "desktop")]
use kg_kit::component::tooltip::Tooltip;
#[cfg(feature = "desktop")]
use kg_kit::component::{Icon, Sizable as _};
#[cfg(feature = "desktop")]
use kg_plugins::{CommandContribution, CommandKind, CommandWhen, HostUi, PluginHost};

#[cfg(feature = "desktop")]
const MOST_PROMPT: usize = 4;
#[cfg(feature = "desktop")]
const MOST_HEADER: usize = 3;

#[cfg(not(feature = "desktop"))]
pub(super) fn prompt(_: &mut Window, _: &mut App) -> Vec<AnyElement> {
    Vec::new()
}

#[cfg(feature = "desktop")]
pub(super) fn prompt(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let window_id = crate::plugins::host_window(window.window_handle().window_id());
    let thread = HostUi::global(cx)
        .and_then(|ui| ui.read(cx).thread_for_window(window_id))
        .or_else(|| shown_thread(cx));
    placed(cx, |command| command.prompt)
        .into_iter()
        .take(MOST_PROMPT)
        .map(|command| {
            let id = prompt_id_for(&command.plugin, &command.id);
            command_button(&command, id, thread.as_ref(), window, cx)
        })
        .collect()
}

#[cfg(not(feature = "desktop"))]
pub(super) fn pinned(_: &ThreadId, _: &mut Window, _: &mut App) -> Vec<AnyElement> {
    Vec::new()
}

#[cfg(feature = "desktop")]
pub(super) fn pinned(thread: &ThreadId, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    placed(cx, |command| command.header)
        .into_iter()
        .take(MOST_HEADER)
        .map(|command| {
            let id = header_id_for(&command.plugin, &command.id);
            command_button(&command, id, Some(thread), window, cx)
        })
        .collect()
}

#[cfg(feature = "desktop")]
pub(super) fn top(cx: &App) -> Vec<CommandContribution> {
    placed(cx, |command| command.header)
}

#[cfg(feature = "desktop")]
pub(super) fn menu(cx: &App) -> Vec<CommandContribution> {
    placed(cx, |command| command.menu && !command.header)
}

#[cfg(feature = "desktop")]
pub(super) fn menu_rows(thread: &ThreadId, cx: &App) -> Vec<PopupMenuItem> {
    menu(cx)
        .iter()
        .map(|command| menu_item(command, thread, cx))
        .collect()
}

#[cfg(not(feature = "desktop"))]
pub(super) fn menu_rows(_: &ThreadId, _: &App) -> Vec<PopupMenuItem> {
    Vec::new()
}

pub(super) fn top_rows(thread: &ThreadId, cx: &App) -> Vec<PopupMenuItem> {
    #[cfg(feature = "desktop")]
    {
        top(cx)
            .iter()
            .map(|command| menu_item(command, thread, cx))
            .collect()
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (thread, cx);
        Vec::new()
    }
}

#[cfg(feature = "desktop")]
pub(super) fn menu_item(
    command: &CommandContribution,
    thread: &ThreadId,
    cx: &App,
) -> PopupMenuItem {
    let (title, on) = resolved(command, Some(thread), cx);
    let toggle = command.kind == CommandKind::Toggle;
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = super::controls::tip(command.description.as_deref().unwrap_or(&title), &run, cx);
    let hint: SharedString = tip.clone().into();
    let id = menu_id_for(&command.plugin, &command.id);
    let icon = command_icon(command, cx);
    let gap = px(crate::theme::space(crate::theme::SpaceStep::Xs, cx));
    let title: SharedString = title.into();
    let accessibility = title.clone();
    let value: Option<SharedString> =
        toggle.then(|| SharedString::from(if on { "on" } else { "off" }));
    let selected = toggle.then_some(on);
    PopupMenuItem::element(move |_, _| {
        let tip = tip.clone();
        let icon = icon.clone();
        div()
            .id(id.clone())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                hint: Some(hint.clone()),
                value: value.clone(),
                selected,
                ..Facts::button(title.clone())
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(gap)
                    .when_some(icon, gpui::ParentElement::child)
                    .child(title.clone()),
            )
    })
    .accessibility_label(accessibility)
    .checked(toggle && on)
    .action(Box::new(run))
}

#[cfg(feature = "desktop")]
fn command_name(prefix: &str, plugin: &PluginId, id: &str) -> SharedString {
    format!("{prefix}/{}", encoded(plugin, id)).into()
}

#[cfg(feature = "desktop")]
pub(crate) fn menu_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(command_name("thread-menu", plugin, id))
}

#[cfg(feature = "desktop")]
pub(crate) fn prompt_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(command_name("prompt", plugin, id))
}

#[cfg(feature = "desktop")]
pub(crate) fn header_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(command_name("header", plugin, id))
}

#[cfg(feature = "desktop")]
fn command_button(
    command: &CommandContribution,
    id: ElementId,
    thread: Option<&ThreadId>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (title, on) = resolved(command, thread, cx);
    let toggle = command.kind == CommandKind::Toggle;
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = command.description.as_deref().unwrap_or(&title);
    let tooltip = super::controls::tip(tip, &run, cx);
    let focus = crate::design::tab_stop(window, cx, id.clone());
    let name = match id {
        ElementId::Name(name) => name,
        other => SharedString::from(format!("{other:?}")),
    };
    let mut button = crate::design::Button::quiet(name, title.clone())
        .tooltip(tooltip)
        .focus(&focus)
        .on_click(dispatch(run));
    if toggle {
        button = button.value(if on { "on" } else { "off" });
        if on {
            button = button.selected();
        }
    }
    if let Some(icon) = command_icon(command, cx) {
        let content = if toggle {
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(icon)
                .child(switch(if on { Switch::On } else { Switch::Off }, cx))
                .into_any_element()
        } else {
            icon.into_any_element()
        };
        button = button.accessible_name(title).content(content);
    } else if toggle {
        let content = h_flex()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(control_label(title, cx))
            .child(switch(if on { Switch::On } else { Switch::Off }, cx))
            .into_any_element();
        button = button.content(content);
    }
    div()
        .min_w_0()
        .max_w(px(crate::design::geometry::shell::HEADER_COMMAND_MAX_W))
        .child(button)
        .into_any_element()
}

#[cfg(feature = "desktop")]
fn resolved(command: &CommandContribution, thread: Option<&ThreadId>, cx: &App) -> (String, bool) {
    let Some(host) = PluginHost::try_global(cx) else {
        return (command.title.clone(), false);
    };
    let host = host.read(cx);
    (
        host.command_title(command, thread).to_owned(),
        host.command_on(&command.plugin, &command.id, thread),
    )
}

#[cfg(feature = "desktop")]
fn shown_thread(cx: &App) -> Option<ThreadId> {
    HostUi::global(cx).and_then(|ui| ui.read(cx).front_thread())
}

#[cfg(feature = "desktop")]
fn command_icon(command: &CommandContribution, cx: &App) -> Option<Icon> {
    let rel = command.icon.as_deref()?;
    PluginHost::try_global(cx).and_then(|host| {
        let host = host.read(cx);
        let bytes = host.asset_icon(&command.plugin, rel)?;
        Some(Icon::default().data(bytes).small())
    })
}

// Command ids can hold any byte; %-escaping keeps the "/" separator unambiguous.
#[cfg(feature = "desktop")]
fn encoded(plugin: &PluginId, id: &str) -> String {
    let mut command = String::new();
    for byte in id.bytes() {
        if matches!(byte, b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'-' | b'_' | b'.') {
            command.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(command, "%{byte:02X}");
        }
    }
    // Plugin ids are reverse-DNS, so they contain neither '/' nor '%'.
    format!("{}/{command}", plugin.0)
}

#[cfg(feature = "desktop")]
fn placed(cx: &App, place: fn(&CommandContribution) -> bool) -> Vec<CommandContribution> {
    let Some(host) = PluginHost::try_global(cx) else {
        return Vec::new();
    };
    host.read(cx)
        .commands()
        .into_iter()
        .filter(|command| command.when == CommandWhen::Thread && place(command))
        .collect()
}
