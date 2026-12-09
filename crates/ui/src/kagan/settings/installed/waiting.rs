use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{App, IntoElement, div};
use kg_core::Workspace;
use kg_domain::{InteractionOption, Op, PendingInteractionId, PluginOp};
use kg_plugins::PluginHost;

use super::super::row::{Row, row};
use crate::kagan::controls::control;
use crate::kagan::dispatch;
use crate::ui_registry::Facts;

// What the install that holds the slot is doing. The person is the one thing it can wait for
// that the row has to name, because the request sits in the Questions above this page.
pub(super) enum Installing {
    Downloading,
    Asking {
        approval: PendingInteractionId,
        source: String,
    },
    Finishing,
}

pub(super) fn installing(cx: &App) -> Option<Installing> {
    let host = PluginHost::try_global(cx)?;
    let host = host.read(cx);
    let source = host.installing()?;
    if host.stoppable() {
        return Some(Installing::Downloading);
    }
    Some(match install_approval(cx) {
        Some(approval) => Installing::Asking { approval, source },
        None => Installing::Finishing,
    })
}

// Only one install holds the slot, so the question that asks to install a plugin is its own.
fn install_approval(cx: &App) -> Option<PendingInteractionId> {
    Workspace::global(cx)
        .read(cx)
        .approvals()
        .find(|approval| approval.title.starts_with("Install "))
        .map(|approval| approval.id.clone())
}

pub(super) fn install_waiting_row(state: Installing) -> Row {
    match state {
        Installing::Asking { approval, source } => row(
            "install-waiting",
            "Waiting for approval",
            &format!(
                "Install of {source} waits in the Questions above. Cancel gives up the install."
            ),
            control(
                "plugin-install-cancel",
                Facts::button("Cancel"),
                Button::new("button-plugin-install-cancel")
                    .small()
                    .outline()
                    .label("Cancel")
                    .on_click(move |_, _, cx| decline(approval.clone(), cx)),
            )
            .into_any_element(),
        ),
        Installing::Finishing => row(
            "install-waiting",
            "Installing plugin…",
            "",
            div().into_any_element(),
        ),
        Installing::Downloading => row(
            "install-waiting",
            "Installing plugin…",
            "Cancel stops the download. A git address gives up after 2 minutes.",
            control(
                "plugin-install-cancel",
                Facts::button("Cancel"),
                Button::new("button-plugin-install-cancel")
                    .small()
                    .outline()
                    .label("Cancel")
                    .on_click(|_, _, cx| {
                        dispatch::logged(Op::Plugin(PluginOp::CancelInstall), cx);
                    }),
            )
            .into_any_element(),
        ),
    }
}

// The answer that card's own Cancel gives, so the request leaves both places at once.
fn decline(approval: PendingInteractionId, cx: &mut App) {
    if crate::synthetic::refuse_for_person() {
        return;
    }
    let answered = Workspace::answer_standalone(approval, InteractionOption::DECLINE.into(), cx);
    cx.spawn(async move |_| {
        _ = answered.await;
    })
    .detach();
}
