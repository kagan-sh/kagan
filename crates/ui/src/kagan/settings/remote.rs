use std::sync::Arc;

use gpui::{
    Context, Focusable as _, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use kg_kit::base::FocusableExt as _;
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use super::Kagan;
use super::row::{Group, Row, group, row, switch};
use crate::design;
use crate::remote::{RemoteControl, RemoteStatus};
use crate::theme::{SpaceStep, space};
use crate::ui_registry::Facts;

pub(super) fn groups(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Vec<Group> {
    let Some(control) = crate::remote::remote_control(cx) else {
        return vec![group(
            "remote-unavailable",
            "",
            vec![row(
                "remote-unavailable",
                "Remote controls are unavailable",
                "Remote controls are available in the Kagan desktop app.",
                div().into_any_element(),
            )],
        )];
    };
    let status = control.status();
    vec![
        this_host(&control, &status, window, cx),
        remote_hosts(kagan, &control, &status, window, cx),
    ]
}

fn this_host(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Group {
    let toggle_control = Arc::clone(control);
    let note = if let Some(error) = &status.error {
        error.clone()
    } else if let Some(endpoint) = &status.endpoint {
        format!(
            "Direct Noise IK listener active on {endpoint}. Worktrees, SQLite, and plugins stay on this computer."
        )
    } else {
        "Allow paired desktop windows and devices to connect directly over Noise IK without a cloud account.".to_owned()
    };
    let mut rows = vec![row(
        "remote-host-toggle",
        "Remote access",
        &note,
        switch(
            "remote-host-enabled",
            "Remote access",
            status.enabled,
            window,
            cx,
            move |on, _, cx| {
                let _ = toggle_control.set_enabled(on);
                cx.refresh_windows();
            },
        ),
    )];
    if status.enabled {
        rows.push(pairing_row(control, status, cx));
    }
    rows.extend(device_rows(control, status, window, cx));
    group("this-host", "This host", rows)
}

fn pairing_row(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    cx: &mut Context<Kagan>,
) -> Row {
    if let Some(uri) = status.pairing_uri.clone() {
        let copy_uri = uri;
        let confirm_control = Arc::clone(control);
        let refresh_control = Arc::clone(control);
        let pending = status.pending_device_id.is_some();
        let code_note = match (
            status.pairing_code.as_deref(),
            status.pending_device_id.as_deref(),
            status.pending_fingerprint.as_deref(),
        ) {
            (Some(code), Some(id), Some(fingerprint)) => format!(
                "Code {code} · Device {fingerprint} ({id}) redeemed this link. Approve only if it matches your device."
            ),
            (Some(code), Some(id), None) => {
                format!("Code {code} · Device {id} redeemed this link.")
            }
            (Some(code), None, _) => {
                format!("Code {code} · Waiting for a device to redeem this link.")
            }
            (None, Some(id), Some(fingerprint)) => {
                format!("Device {fingerprint} ({id}) redeemed this link.")
            }
            (None, Some(id), None) => format!("Device {id} redeemed this link."),
            (None, None, _) => "One-time pairing link for a paired device.".to_owned(),
        };
        let approve =
            design::Button::primary("remote-host-approve", "Approve").on_click(move |_, _, cx| {
                let _ = confirm_control.confirm_pairing();
                cx.refresh_windows();
            });
        let approve = if pending {
            approve
        } else {
            approve.disabled("Waiting for a device to redeem this link.")
        };
        let actions = h_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(
                design::Button::secondary("remote-host-copy", "Copy link").on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_uri.clone()));
                    },
                ),
            )
            .child(approve)
            .child(
                design::Button::secondary("remote-host-new-link", "New link").on_click(
                    move |_, _, cx| {
                        let _ = refresh_control.refresh_pairing();
                        cx.refresh_windows();
                    },
                ),
            )
            .into_any_element();
        row("remote-host-pairing", "Pairing link", &code_note, actions)
    } else {
        let refresh_control = Arc::clone(control);
        let actions = design::Button::primary("remote-host-generate", "Generate link")
            .on_click(move |_, _, cx| {
                let _ = refresh_control.refresh_pairing();
                cx.refresh_windows();
            })
            .into_any_element();
        row(
            "remote-host-pairing",
            "Pair a device",
            "Generate a single-use encrypted pairing link. You still approve the device here.",
            actions,
        )
    }
}

fn device_rows(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Row> {
    if status.devices.is_empty() {
        return vec![row(
            "remote-host-devices-empty",
            "Paired devices",
            "No devices are paired yet.",
            div().into_any_element(),
        )];
    }
    status
        .devices
        .iter()
        .map(|device| {
            let revoke_control = Arc::clone(control);
            let device_id = device.id.clone();
            let focus = crate::design::tab_stop(
                window,
                cx,
                format!("remote-device-revoke-{}-focus", device.id),
            );
            let revoke =
                design::Button::secondary(format!("remote-device-revoke-{}", device.id), "Revoke")
                    .focus(&focus)
                    .on_click(move |_, _, cx| {
                        let _ = revoke_control.revoke_device(&device_id);
                        cx.refresh_windows();
                    });
            let note = format!(
                "{} · fingerprint {} · {}",
                scope_label(&device.scope),
                device.fingerprint,
                device.id
            );
            row(
                &format!("remote-device-{}", device.id),
                &device.label,
                &note,
                revoke.into_any_element(),
            )
        })
        .collect()
}

fn remote_hosts(
    kagan: &Kagan,
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Group {
    let mut rows = vec![pair_host_row(kagan, control, status, window, cx)];
    if status.remote_hosts.is_empty() {
        rows.push(row(
            "remote-hosts-empty",
            "Saved hosts",
            "No remote hosts are paired yet. Paste a pairing link above to add one.",
            div().into_any_element(),
        ));
    } else {
        for host in &status.remote_hosts {
            let connect_control = Arc::clone(control);
            let connect_alias = host.alias.clone();
            let connect =
                design::Button::secondary(format!("remote-host-connect-{}", host.alias), "Connect")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match connect_control.connect_remote(&connect_alias) {
                            Ok(()) => this.settings.remote_notice = None,
                            Err(error) => this.settings.remote_notice = Some(error.into()),
                        }
                        cx.notify();
                    }));
            let remove_control = Arc::clone(control);
            let remove_alias = host.alias.clone();
            let remove =
                design::Button::quiet(format!("remote-host-remove-{}", host.alias), "Remove")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let status = remove_control.remove_remote(&remove_alias);
                        this.settings.remote_notice = status.remote_error.map(SharedString::from);
                        cx.notify();
                    }));
            let actions = h_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(connect)
                .child(remove)
                .into_any_element();
            rows.push(row(
                &format!("remote-host-{}", host.alias),
                &host.alias,
                &format!("{} · {}", host.host_id, host.endpoint),
                actions,
            ));
        }
    }
    group("remote-hosts", "Remote hosts", rows)
}

fn pair_host_row(
    kagan: &Kagan,
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Row {
    let uri = &kagan.settings.remote_uri;
    let alias = &kagan.settings.remote_alias;
    let uri_focused = uri.focus_handle(cx).is_focused(window);
    let alias_focused = alias.focus_handle(cx).is_focused(window);
    let uri_field = design::Field::new("remote-host-uri")
        .label("Pairing link")
        .facts(Facts::input("Pairing link", uri, cx))
        .focused(uri_focused)
        .render(
            Input::new(uri)
                .bordered(false)
                .focus_ring(false)
                .small()
                .text_size(px(crate::theme::type_body(cx)))
                .min_h(px(design::fixed::FORM_CONTROL_HEIGHT)),
            cx,
        );
    let alias_field = design::Field::new("remote-host-alias")
        .label("Host alias")
        .facts(Facts::input("Host alias", alias, cx))
        .focused(alias_focused)
        .render(
            Input::new(alias)
                .bordered(false)
                .focus_ring(false)
                .small()
                .text_size(px(crate::theme::type_body(cx)))
                .min_h(px(design::fixed::FORM_CONTROL_HEIGHT)),
            cx,
        );
    let uri_text = uri.read(cx).value().trim().to_owned();
    let alias_text = alias.read(cx).value().trim().to_owned();
    let pairing = status.remote_pairing.clone();
    let ready = !uri_text.is_empty() && !alias_text.is_empty() && pairing.is_none();
    let pair_control = Arc::clone(control);
    let mut button = design::Button::primary("remote-host-pair-submit", "Pair host").on_click(
        cx.listener(move |this, _, _, cx| {
            let status = pair_control.pair_remote(&uri_text, &alias_text);
            this.settings.remote_notice = status.remote_error.map(SharedString::from);
            cx.notify();
        }),
    );
    if !ready {
        let reason = if pairing.is_some() {
            "Pairing another host…"
        } else {
            "Enter a pairing link and host alias."
        };
        button = button.disabled(reason);
    }
    let error = status.remote_error.clone().or_else(|| {
        kagan
            .settings
            .remote_notice
            .as_ref()
            .map(ToString::to_string)
    });
    let note = if let Some(error) = &error {
        error.clone()
    } else if let Some(alias) = &pairing {
        format!("Pairing with {alias}…")
    } else {
        "Paste a kagan://pair?... link from the other host and give it a name.".to_owned()
    };
    let body = v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(uri_field)
        .child(alias_field)
        .child(div().self_start().child(button))
        .into_any_element();
    let mut entry = row("remote-host-pair", "Pair a remote host", &note, body);
    entry.wide = true;
    if let Some(error) = error {
        entry.note_content = Some(
            div()
                .text_color(cx.theme().danger)
                .child(error)
                .into_any_element(),
        );
    }
    entry
}

fn scope_label(scope: &str) -> String {
    match scope {
        "operator" => "Operator".to_owned(),
        "viewer" => "Viewer".to_owned(),
        "owner" => "Owner".to_owned(),
        other => other.to_owned(),
    }
}
