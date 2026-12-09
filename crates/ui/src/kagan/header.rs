use gpui_kit::component::Placement;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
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
            let id = id_for(&command.plugin, &command.id);
            row(&command, id, None, window, cx)
        })
        .collect()
}

pub(super) fn prompt(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    placed(cx, |command| command.prompt)
        .into_iter()
        .take(MOST_PROMPT)
        .map(|command| {
            let id = prompt_id_for(&command.plugin, &command.id);
            // Beside the button, never over the draft above it, and never past the chat into the
            // sidebar: a centred popup under a button this near the pane's left edge cannot stay in.
            row(&command, id, Some(Placement::Right), window, cx)
        })
        .collect()
}

/// The ink a header control takes: `muted` at rest and the window's own ink while the keyboard is
/// on it, so the header reads without the pointer and nothing appears when the pointer enters it.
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

pub(crate) fn id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(format!("header/{}", encoded(plugin, id)).into())
}

pub(crate) fn menu_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(format!("thread-menu/{}", encoded(plugin, id)).into())
}

pub(crate) fn prompt_id_for(plugin: &PluginId, id: &str) -> ElementId {
    ElementId::Name(format!("prompt/{}", encoded(plugin, id)).into())
}

fn row(
    command: &CommandContribution,
    id: ElementId,
    placement: Option<Placement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let run = RunCommand::new(command.plugin.clone(), command.id.clone());
    let tip = command.description.as_deref().unwrap_or(&command.title);
    let tooltip = super::controls::tip(tip, &run, cx);
    let focus = super::tab_stop(window, cx, id.clone());
    let button = Button::new(id.clone())
        .small()
        .ghost()
        .label(command.title.clone())
        .tooltip(tooltip.clone())
        .track_focus(&focus)
        .max_w(px(120.));
    let button = match placement {
        Some(side) => button.tooltip_placement(side),
        None => button,
    };
    // A squeezed bar takes the label's width and ellipsizes it, rather than pushing the one action
    // past the box's edge, so the cap of buttons and the action always fit.
    div()
        .min_w_0()
        .child(super::controls::reported(
            id,
            Facts {
                hint: Some(SharedString::from(tooltip)),
                focus: Some(focus),
                ..Facts::button(command.title.clone())
            },
            button.on_click(dispatch(run)),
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
            // Writing to a String cannot fail.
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
