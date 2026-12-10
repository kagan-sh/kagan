use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{AnyElement, App, ClickEvent, IntoElement, Window, div};
use kg_core::Workspace;
use kg_domain::{Op, PluginOp};
use kg_plugins::PluginHost;

use super::super::row::{Row, row};
use crate::kagan::controls::control;
use crate::kagan::dispatch;
use crate::ui_registry::Facts;

// What the install that holds the slot is doing. The person is the one thing it can wait for
// that the row has to name, because the request sits in the Questions above this page.
pub(super) enum InstallState {
    Downloading,
    // What the question above asks, so the row names the plugin it installs.
    Asking { ask: String },
    Finishing,
}

pub(super) fn install_state(cx: &App) -> Option<InstallState> {
    let host = PluginHost::try_global(cx)?;
    let host = host.read(cx);
    host.installing()?;
    if host.stoppable() {
        return Some(InstallState::Downloading);
    }
    Some(match install_approval(cx) {
        Some(ask) => InstallState::Asking { ask },
        None => InstallState::Finishing,
    })
}

// Only one install holds the slot, so the question that asks to install a plugin is its own.
fn install_approval(cx: &App) -> Option<String> {
    Workspace::global(cx)
        .read(cx)
        .approvals()
        .find(|approval| approval.title.starts_with("Install "))
        .map(|approval| {
            approval
                .title
                .trim_start_matches("Install ")
                .trim_end_matches('?')
                .to_owned()
        })
}

pub(super) fn install_waiting_row(state: InstallState) -> Row {
    match state {
        InstallState::Asking { ask } => row(
            "install-waiting",
            "Waiting for approval",
            &format!("The question above installs {ask}. Its Cancel gives up the install."),
            div().into_any_element(),
        ),
        InstallState::Finishing => row(
            "install-waiting",
            "Installing plugin…",
            "",
            div().into_any_element(),
        ),
        InstallState::Downloading => row(
            "install-waiting",
            "Installing plugin…",
            "Cancel stops the download. A git address gives up after 2 minutes.",
            cancel(|_, _, cx| {
                dispatch::logged(Op::Plugin(PluginOp::CancelInstall), cx);
            }),
        ),
    }
}

fn cancel(click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    control(
        "plugin-install-cancel",
        Facts::button("Cancel"),
        Button::new("button-plugin-install-cancel")
            .small()
            .outline()
            .label("Cancel")
            .on_click(click),
    )
    .into_any_element()
}
