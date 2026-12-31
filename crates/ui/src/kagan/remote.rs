use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, Styled as _, Subscription, WeakEntity, Window,
    div, px,
};
use kg_client::ConnectionState;
use kg_kit::base::FocusableExt as _;
use kg_kit::component::input::{Input, InputEvent, InputState};
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex};

use super::Kagan;
use crate::design;
use crate::theme::{SpaceStep, TypeScale as _, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn host_badge(cx: &App) -> Option<AnyElement> {
    let alias = crate::HostClient::global(cx).remote_alias()?;
    let text = format!("Remote · {alias}");
    Some(
        h_flex()
            .id("remote-host-badge")
            .ui_observe_as(Facts::label(format!("Remote host {alias}"), alias.clone()))
            .flex_shrink_0()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .px(px(space(SpaceStep::Xs, cx)))
            .py(px(design::fixed::GAP_TIGHT))
            .child(
                Icon::new(IconName::Globe)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .type_caption(cx)
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(text),
            )
            .into_any_element(),
    )
}

pub(super) fn connection_banner(cx: &mut Context<Kagan>) -> Option<AnyElement> {
    let client = crate::HostClient::global(cx);
    let state = client.connection_state()?;
    if state == ConnectionState::Connected {
        return None;
    }
    let alias = client.remote_alias().unwrap_or_else(|| "host".to_owned());
    let (text, icon) = match state {
        ConnectionState::Reconnecting => (format!("Reconnecting to {alias}…"), IconName::RotateCw),
        ConnectionState::Disconnected => (
            format!("Disconnected from {alias}"),
            IconName::TriangleAlert,
        ),
        ConnectionState::Connected => return None,
    };
    let (fill, edge) = design::note::warning_surface(cx);
    Some(
        h_flex()
            .id("remote-connection-banner")
            .ui_observe_as(Facts {
                role: Role::Status,
                ..Facts::label("Connection status", text.clone())
            })
            .w_full()
            .flex_none()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Lg, cx)))
            .py(px(space(SpaceStep::Sm, cx)))
            .bg(fill)
            .border_b_1()
            .border_color(edge)
            .child(Icon::new(icon).small().text_color(cx.theme().warning))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_body(cx)
                    .text_color(cx.theme().foreground)
                    .child(text),
            )
            .child(
                design::Button::secondary("remote-reconnect", "Reconnect").on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Err(error) = crate::HostClient::global(cx).reconnect() {
                            this.note = Some(format!("Could not reconnect: {error}").into());
                        }
                        cx.notify();
                    },
                )),
            )
            .into_any_element(),
    )
}

struct ProjectPathDialog {
    input: Entity<InputState>,
    _watch: Subscription,
}

impl ProjectPathDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("/srv/projects/app"));
        let watch = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            input,
            _watch: watch,
        }
    }

    fn focus(&self, cx: &App) -> gpui::FocusHandle {
        self.input.focus_handle(cx)
    }

    fn path(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }
}

impl Render for ProjectPathDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.input.focus_handle(cx).is_focused(window);
        design::Field::new("remote-project-path")
            .label("Host folder path")
            .facts(Facts::input("Host folder path", &self.input, cx))
            .focused(focused)
            .render(
                Input::new(&self.input)
                    .bordered(false)
                    .focus_ring(false)
                    .small()
                    .text_size(px(crate::theme::type_body(cx)))
                    .min_h(px(design::fixed::FORM_CONTROL_HEIGHT)),
                cx,
            )
    }
}

pub(super) fn open_project_dialog(
    weak: WeakEntity<Kagan>,
    alias: &str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    let dialog = cx.new(|cx| ProjectPathDialog::new(window, cx));
    let body = dialog.clone();
    let accept = dialog.clone();
    let focus = cx.focus_handle().tab_stop(true);
    let description = format!(
        "Enter the folder path on {alias}. This window is connected to a remote host, so it asks for the host path instead of opening a local folder picker."
    );
    crate::design::modal::Modal::new()
        .title("Add project")
        .description_text(description)
        .body(move |_, _| body.clone().into_any_element())
        .footer(move |_, cx| {
            super::controls::confirm_footer(
                "remote-project",
                "Add project",
                &focus,
                cx.theme().primary,
                cx.theme().primary_foreground,
                cx,
            )
            .into_any_element()
        })
        .on_ok(move |_, window, cx| {
            let path = accept.read(cx).path(cx);
            if path.is_empty() {
                return false;
            }
            weak.update(cx, |_, cx| {
                Kagan::add_picked_project(PathBuf::from(path), window, cx);
            })
            .is_ok()
        })
        .open(window, cx);
    window.focus(&dialog.read(cx).focus(cx), cx);
}
