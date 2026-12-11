use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use kg_domain::PluginId;
use kg_plugins::{CommandContribution, CommandWhen, PluginHost, RunCommand};

use super::controls::dispatch;
use crate::ui_registry::Facts;

const MOST_PROMPT: usize = 4;

pub(super) fn buttons(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    placed(cx, |command| command.header)
        .into_iter()
        .map(|command| {
            let id =
                SharedString::from(format!("header/{}", encoded(&command.plugin, &command.id)));
            row(&command, id, window, cx)
        })
        .collect()
}

pub(super) fn prompt(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    placed(cx, |command| command.prompt)
        .into_iter()
        .take(MOST_PROMPT)
        .map(|command| {
            let id =
                SharedString::from(format!("prompt/{}", encoded(&command.plugin, &command.id)));
            row(&command, id, window, cx)
        })
        .collect()
}

pub(super) fn ink(
    focus: &gpui_kit::FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Hsla {
    use gpui_kit::component::ActiveTheme as _;
    if focus.is_focused(window) {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    }
}

pub(super) fn menu(cx: &App) -> Vec<CommandContribution> {
    placed(cx, |command| command.menu)
}

#[cfg(test)]
pub(crate) fn id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(format!("header/{}", encoded(plugin, id)).into())
}

pub(crate) fn menu_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(format!("thread-menu/{}", encoded(plugin, id)).into())
}

fn row(
    command: &CommandContribution,
    id: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = command.description.as_deref().unwrap_or(&command.title);
    let tooltip = super::controls::tip(tip, &run, cx);
    let button_id = SharedString::from(format!("{id}-button"));
    let focus = super::tab_stop(window, cx, ElementId::Name(id.clone()));
    let button = crate::design::Button::quiet(button_id, command.title.clone())
        .tooltip(tooltip.clone())
        .focus(&focus)
        .on_click(dispatch(run));
    // A squeezed bar caps the button's width and ellipsizes it, so the cap of buttons and the
    // action always fit.
    div()
        .min_w_0()
        .max_w(px(crate::design::geometry::shell::HEADER_COMMAND_MAX_W))
        .child(super::controls::reported(
            ElementId::Name(id),
            Facts {
                hint: Some(SharedString::from(tooltip)),
                focus: Some(focus),
                ..Facts::button(command.title.clone())
            },
            button,
        ))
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
