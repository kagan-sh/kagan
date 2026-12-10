use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{AnyElement, App, ClickEvent, Context, IntoElement, Window, div};
use kg_core::Workspace;
use kg_domain::{InteractionOption, Op, PendingInteractionId, PluginOp};
use kg_plugins::PluginHost;

use super::super::row::{Row, row};
use crate::kagan::Kagan;
use crate::kagan::controls::control;
use crate::kagan::dispatch;
use crate::ui_registry::Facts;

// What the install that holds the slot is doing. The person is the one thing it can wait for
// that the row has to name, because the request sits in the Questions above this page.
pub(super) enum InstallState {
    Downloading,
    Asking {
        approval: PendingInteractionId,
        source: String,
    },
    Finishing,
}

pub(super) fn install_state(cx: &App) -> Option<InstallState> {
    let host = PluginHost::try_global(cx)?;
    let host = host.read(cx);
    let source = host.installing()?;
    if host.stoppable() {
        return Some(InstallState::Downloading);
    }
    Some(match install_approval(cx) {
        Some(approval) => InstallState::Asking { approval, source },
        None => InstallState::Finishing,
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

pub(super) fn install_waiting_row(state: InstallState, cx: &mut Context<Kagan>) -> Row {
    match state {
        InstallState::Asking { approval, source } => row(
            "install-waiting",
            "Waiting for approval",
            &format!(
                "Install of {source} waits in the Questions above. Cancel gives up the install."
            ),
            cancel(cx.listener(move |_, _, _, cx| {
                decline(approval.clone(), cx);
            })),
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

// The answer that card's own Cancel gives, so the request leaves both places at once. A refusal
// says so where the card's does, rather than leaving the person with a row that did nothing.
fn decline(approval: PendingInteractionId, cx: &mut Context<Kagan>) {
    if crate::synthetic::refuse_for_person() {
        return;
    }
    let answered = Workspace::answer_standalone(approval, InteractionOption::DECLINE.into(), cx);
    cx.spawn(async move |this, cx| {
        if let Err(error) = answered.await {
            _ = this.update(cx, |this, cx| {
                this.note = Some(format!("Could not answer: {error}").into());
                cx.notify();
            });
        }
    })
    .detach();
}
