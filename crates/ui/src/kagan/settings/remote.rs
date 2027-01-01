use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use kg_kit::base::FocusableExt as _;
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};

use super::Kagan;
use super::row::{Group, Row, group, row, switch};
use crate::design;
use crate::remote::{RemoteControl, RemoteStatus};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const COPIED_DURATION: Duration = Duration::from_millis(1500);
const LINUX_INSTALL_CMD: &str = "kg host install --listen 127.0.0.1:8766";
const LINUX_PAIR_CMD: &str = "kg host pair --label \"my-mac\"";
const LINUX_SETUP_COMMANDS: &str =
    "kg host install --listen 127.0.0.1:8766\nkg host pair --label \"my-mac\"";
const REMOTE_DOCS_URL: &str = "https://docs.kagan.sh/remote.html";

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
        this_computer(&control, &status, window, cx),
        remote_hosts(kagan, &control, &status, window, cx),
    ]
}

fn this_computer(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Group {
    let toggle_control = Arc::clone(control);
    let note = if let Some(error) = &status.error {
        error.clone()
    } else if let Some(endpoint) = &status.endpoint {
        format!("Listening on {endpoint} · Encrypted end-to-end, no account required.")
    } else {
        "Let paired devices connect to this computer. Projects and data stay here. Leave off if you only connect to remote servers.".to_owned()
    };
    let mut rows = vec![row(
        "remote-host-toggle",
        "Allow remote connections",
        &note,
        switch(
            "remote-host-enabled",
            "Allow remote connections",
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
        rows.push(pairing_row(control, status, window, cx));
    }
    rows.extend(device_rows(control, status, window, cx));
    group("this-host", "This computer", rows)
}

fn pairing_row(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Row {
    let Some(uri) = status.pairing_uri.clone() else {
        let refresh_control = Arc::clone(control);
        let actions = design::Button::primary("remote-host-generate", "Generate link")
            .on_click(move |_, _, cx| {
                let _ = refresh_control.refresh_pairing();
                cx.refresh_windows();
            })
            .into_any_element();
        return row(
            "remote-host-pairing",
            "Pair a device",
            "Generate a one-time QR code and link to pair a phone or another computer. You still approve the device here.",
            actions,
        );
    };
    let note = match (
        status.pending_device_id.as_deref(),
        status.pending_fingerprint.as_deref(),
    ) {
        (Some(id), Some(fingerprint)) => format!(
            "Device {} ({}) requested access. Confirm it matches your device before approving.",
            short_fingerprint(fingerprint),
            short_device_id(id),
        ),
        (Some(id), None) => format!(
            "Device {} requested access. Confirm it matches your device before approving.",
            short_device_id(id),
        ),
        (None, _) => {
            "Scan the QR code on your phone or paste the link on another computer.".to_owned()
        }
    };
    let qr = design::qr_code(
        "remote-host-qr",
        &uri,
        design::geometry::forms::REMOTE_QR_SIZE,
        cx,
    );
    let body = h_flex()
        .w_full()
        .items_start()
        .gap(px(space(SpaceStep::Lg, cx)))
        .children(qr)
        .child(pairing_details(control, status, uri, window, cx))
        .into_any_element();
    let mut entry = row(
        "remote-host-pairing",
        "Share pairing link or QR code",
        &note,
        body,
    );
    entry.wide = true;
    entry
}

fn pairing_details(
    control: &Arc<dyn RemoteControl>,
    status: &RemoteStatus,
    uri: String,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let confirm_control = Arc::clone(control);
    let refresh_control = Arc::clone(control);
    let pending = status.pending_device_id.is_some();
    let approve =
        design::Button::primary("remote-host-approve", "Approve").on_click(move |_, _, cx| {
            let _ = confirm_control.confirm_pairing();
            cx.refresh_windows();
        });
    let approve = if pending {
        approve
    } else {
        approve.disabled("Waiting for a device to scan or paste this link.")
    };
    let actions = h_flex()
        .flex_wrap()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(approve)
        .child(copy_button(
            "remote-host-copy",
            "Copy link",
            uri,
            window,
            cx,
        ))
        .child(
            design::Button::secondary("remote-host-new-link", "New link").on_click(
                move |_, _, cx| {
                    let _ = refresh_control.refresh_pairing();
                    cx.refresh_windows();
                },
            ),
        );
    let mut details = v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(space(SpaceStep::Sm, cx)));
    if let Some(code) = status.pairing_code.as_deref() {
        details = details.child(
            v_flex()
                .gap(px(design::fixed::GAP_TIGHT))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child("Confirmation code"),
                )
                .child(
                    div()
                        .id("remote-host-code")
                        .ui_container()
                        .aria_label(code.to_owned())
                        .type_title(cx)
                        .font_semibold()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().foreground)
                        .child(format_code(code)),
                ),
        );
    }
    if pending {
        let device_line = match (
            status.pending_device_id.as_deref(),
            status.pending_fingerprint.as_deref(),
        ) {
            (Some(id), Some(fp)) => {
                format!("{} · {}", short_fingerprint(fp), short_device_id(id))
            }
            (Some(id), None) => short_device_id(id),
            (None, Some(fp)) => short_fingerprint(fp),
            (None, None) => "Ready to pair".to_owned(),
        };
        details = details.child(
            v_flex()
                .id("remote-host-pending")
                .ui_container()
                .gap(px(design::fixed::GAP_TIGHT))
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .type_caption(cx)
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Device waiting for approval"),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(device_line),
                ),
        );
    }
    details.child(actions).into_any_element()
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
                "{} · {}",
                scope_label(&device.scope),
                short_fingerprint(&device.fingerprint),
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
    let mut rows = vec![
        pair_host_row(kagan, control, status, window, cx),
        linux_guide_row(window, cx),
    ];
    if status.remote_hosts.is_empty() {
        rows.push(row(
            "remote-hosts-empty",
            "Saved hosts",
            "No remote hosts saved yet.",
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
                &host.endpoint,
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
        .label("Paste pairing link from remote host")
        .facts(Facts::input("Paste pairing link from remote host", uri, cx))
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
        cx.listener(move |this, _, window, cx| {
            let status = pair_control.pair_remote(&uri_text, &alias_text);
            if status.remote_error.is_none() {
                this.settings
                    .remote_uri
                    .update(cx, |input, cx| input.set_value("", window, cx));
                this.settings
                    .remote_alias
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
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
        format!("Connecting to {alias}…")
    } else {
        "Connect this computer to another machine running Kagan. You do not need to enable remote connections above.".to_owned()
    };
    let body = v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(uri_field)
        .child(alias_field)
        .child(div().self_start().child(button))
        .into_any_element();
    let mut entry = row("remote-host-pair", "Connect to a remote host", &note, body);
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

fn linux_guide_row(window: &mut Window, cx: &mut Context<Kagan>) -> Row {
    let snippet = v_flex()
        .w_full()
        .gap(px(design::fixed::GAP_TIGHT))
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .font_family(cx.theme().mono_font_family.clone())
        .type_caption(cx)
        .text_color(cx.theme().foreground)
        .child(LINUX_INSTALL_CMD)
        .child(LINUX_PAIR_CMD);
    let actions = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(copy_button(
            "remote-linux-copy",
            "Copy commands",
            LINUX_SETUP_COMMANDS.to_owned(),
            window,
            cx,
        ))
        .child(
            design::Button::quiet("remote-docs-link", "Remote setup docs")
                .on_click(|_, _, cx| cx.open_url(REMOTE_DOCS_URL)),
        );
    let body = v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(snippet)
        .child(actions)
        .into_any_element();
    let mut entry = row(
        "remote-hosts-linux-guide",
        "Connecting to a headless Linux server?",
        "Run these two commands on the server, then paste the pairing link above.",
        body,
    );
    entry.wide = true;
    entry
}

fn copy_button(
    id: &'static str,
    label: &'static str,
    text: String,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let state = window.use_keyed_state(
        ElementId::Name(format!("{id}-copied").into()),
        cx,
        |_, _| None::<gpui::Task<()>>,
    );
    let copied = state.read(cx).is_some();
    let shown = if copied { "Copied" } else { label };
    design::Button::secondary(id, shown)
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            state.update(cx, |timer, cx| {
                *timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(COPIED_DURATION).await;
                    _ = this.update(cx, |timer, cx| {
                        *timer = None;
                        cx.notify();
                    });
                }));
                cx.notify();
            });
            cx.refresh_windows();
        })
        .into_any_element()
}

fn short_fingerprint(fingerprint: &str) -> String {
    let chars: Vec<char> = fingerprint.trim().chars().collect();
    if chars.len() > 8 {
        let first: String = chars[..4].iter().collect();
        let second: String = chars[4..8].iter().collect();
        format!("{first}·{second}")
    } else {
        chars.into_iter().collect()
    }
}

fn short_device_id(id: &str) -> String {
    let chars: Vec<char> = id.trim().chars().collect();
    if chars.len() > 14 {
        let head: String = chars[..9].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    } else {
        chars.into_iter().collect()
    }
}

fn format_code(code: &str) -> String {
    let trimmed = code.trim();
    if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &trimmed[..3], &trimmed[3..])
    } else {
        trimmed.to_owned()
    }
}

fn scope_label(scope: &str) -> String {
    match scope {
        "operator" => "Operator".to_owned(),
        "viewer" => "Viewer".to_owned(),
        "owner" => "Owner".to_owned(),
        other => other.to_owned(),
    }
}
