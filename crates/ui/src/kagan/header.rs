use gpui_kit::component::Placement;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::PluginId;
use kg_plugins::{CommandContribution, CommandWhen, PluginHost, RunCommand};

use super::controls::dispatch;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const MOST_PROMPT: usize = 4;

pub(super) fn prompt(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    placed(cx, |command| command.prompt)
        .into_iter()
        .take(MOST_PROMPT)
        .map(|command| prompt_button(&command, window, cx))
        .collect()
}

pub(super) fn top(cx: &App) -> Vec<CommandContribution> {
    placed(cx, |command| command.header)
}

pub(super) fn menu(cx: &App) -> Vec<CommandContribution> {
    placed(cx, |command| command.menu && !command.header)
}

pub(super) fn menu_rows(cx: &App) -> Vec<PopupMenuItem> {
    menu(cx)
        .into_iter()
        .map(|command| menu_item(command, cx))
        .collect()
}

pub(super) fn menu_item(command: CommandContribution, cx: &App) -> PopupMenuItem {
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = super::controls::tip(
        command.description.as_deref().unwrap_or(&command.title),
        &run,
        cx,
    );
    let hint: SharedString = tip.clone().into();
    let id = menu_id_for(&command.plugin, &command.id);
    let title: SharedString = command.title.into();
    let accessibility = title.clone();
    PopupMenuItem::element(move |_, _| {
        let tip = tip.clone();
        div()
            .id(id.clone())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                hint: Some(hint.clone()),
                ..Facts::button(title.clone())
            })
            .child(title.clone())
    })
    .accessibility_label(accessibility)
    .action(Box::new(run))
}

fn command_name(prefix: &str, plugin: &PluginId, id: &str) -> SharedString {
    format!("{prefix}/{}", encoded(plugin, id)).into()
}

pub(crate) fn menu_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(command_name("thread-menu", plugin, id))
}

pub(crate) fn prompt_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(command_name("prompt", plugin, id))
}

fn prompt_button(command: &CommandContribution, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = prompt_id_for(&command.plugin, &command.id);
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = command.description.as_deref().unwrap_or(&command.title);
    let tooltip = super::controls::tip(tip, &run, cx);
    let focus = super::tab_stop(window, cx, id.clone());
    let name = match id {
        ElementId::Name(name) => name,
        other => SharedString::from(format!("{other:?}")),
    };
    let button = crate::design::Button::quiet(name, command.title.clone())
        .tooltip(tooltip)
        .tooltip_placement(Placement::Right)
        .focus(&focus)
        .on_click(dispatch(run));
    div()
        .min_w_0()
        .max_w(px(crate::design::geometry::shell::HEADER_COMMAND_MAX_W))
        .child(button)
        .into_any_element()
}

// Command ids can hold any byte; %-escaping keeps the "/" separator unambiguous.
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
