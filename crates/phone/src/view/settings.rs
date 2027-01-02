use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled, Window,
    div, px,
};
use kg_kit::component::{ActiveTheme as _, IconName, ThemeMode, h_flex, v_flex};
use kg_ui_shared::design::{Segment, Segmented};
use kg_ui_shared::theme::{TypeScale as _, token_color};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::pairing::short_host_id;
use crate::theme::{PhoneThemeId, ThemeChoice};

use super::host::PhoneHost;
use super::widgets::{
    CTA, PhoneExt as _, connection_status_badge, grouped, icon, section_label, settings_row,
    stacked,
};

pub(super) fn render_settings_tab<H: PhoneHost>(
    host: &H,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let mut sections = vec![
        settings_connection(host, cx),
        settings_threads(host, cx),
        settings_appearance(host, window, cx),
    ];
    if host.session().is_some() || host.credentials().is_some() {
        let forget = settings_row(
            "phone-forget-host",
            "Forget Host",
            Some((IconName::Trash, cx.theme().danger)),
            true,
            false,
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| this.request_forget_host(cx)))
        .into_any_element();
        sections.push(grouped("phone-host-forget", vec![forget], cx));
    }
    sections.push(
        div()
            .cap_dim(cx)
            .line()
            .text_center()
            .child("Encrypted directly to your host. No account or relay.")
            .into_any_element(),
    );
    v_flex()
        .id("phone-settings-tab")
        .flex_1()
        .min_h_0()
        .child(
            v_flex()
                .id("phone-settings-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(host.settings_scroll())
                .child(
                    v_flex()
                        .p(px(16.0))
                        .pb(px(24.0))
                        .gap(px(24.0))
                        .children(sections),
                ),
        )
        .into_any_element()
}

fn settings_connection<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let creds = host.credentials().or_else(|| {
        host.session()
            .map(crate::client::RemoteSession::credentials)
    });
    let status = host_status_row(creds, &host.model().connection, cx);
    let mut rows = vec![status];
    if creds.is_some() {
        rows.push(
            settings_row(
                "phone-host-reconnect",
                "Reconnect",
                Some((IconName::RotateCw, cx.theme().action)),
                false,
                false,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| this.retry_connection(cx)))
            .into_any_element(),
        );
    }
    rows.push(
        settings_row(
            "phone-host-pair",
            "Pair another host",
            Some((IconName::Plus, cx.theme().muted_foreground)),
            false,
            true,
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| this.open_pair(cx)))
        .into_any_element(),
    );
    v_flex()
        .gap(px(8.0))
        .child(section_label("Connection", cx))
        .child(grouped("phone-host-connection", stacked(rows, cx), cx))
        .into_any_element()
}

fn host_status_row(
    creds: Option<&crate::pairing::DeviceCredentials>,
    connection: &crate::client::ConnectionState,
    cx: &App,
) -> AnyElement {
    let (status_icon, status_color, status_text) = connection_status_badge(connection, cx);
    let mut info = v_flex().grow().gap(px(4.0));
    if let Some(creds) = creds {
        let primary_name = if creds.has_custom_alias() {
            creds.host_display_name()
        } else {
            "Kagan Host".to_owned()
        };
        let host_line = format!("{} · {}", short_host_id(&creds.host_id), creds.endpoint);
        info = info
            .child(
                h_flex()
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        div()
                            .grow()
                            .body_ink(cx)
                            .strong()
                            .ellipsis()
                            .child(primary_name),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(px(4.0))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(status_color.opacity(0.14))
                            .items_center()
                            .child(icon(status_icon, 13.0, status_color))
                            .child(
                                div()
                                    .type_caption(cx)
                                    .strong()
                                    .text_color(status_color)
                                    .child(status_text),
                            ),
                    ),
            )
            .child(
                div()
                    .type_caption(cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .dim(cx)
                    .ellipsis()
                    .child(host_line),
            )
            .child(
                div()
                    .cap_dim(cx)
                    .ellipsis()
                    .child(format!("Device: {}", creds.device_label)),
            );
    } else {
        info = info.child(
            h_flex()
                .gap(px(8.0))
                .items_center()
                .child(icon(status_icon, 16.0, status_color))
                .child(div().body_ink(cx).strong().child(status_text)),
        );
    }
    h_flex()
        .id("phone-host-status")
        .min_h(px(64.0))
        .px(px(16.0))
        .py(px(12.0))
        .gap(px(12.0))
        .items_center()
        .child(info)
        .into_any_element()
}

fn settings_threads<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let hide_empty = host.model().list_options.hide_empty_projects;
    let state_word = if hide_empty { "On" } else { "Off" };
    let row = h_flex()
        .id("phone-settings-hide-empty")
        .w_full()
        .min_h(px(CTA))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(hide_empty),
            ..Facts::button(format!("Hide empty projects, {state_word}"))
        })
        .on_click(cx.listener(|this, _, _, cx| this.toggle_hide_empty_projects(cx)))
        .child(
            div()
                .grow()
                .body_ink(cx)
                .ellipsis()
                .child("Hide empty projects"),
        )
        .child(
            div()
                .type_caption(cx)
                .strong()
                .text_color(if hide_empty {
                    cx.theme().action
                } else {
                    cx.theme().muted_foreground
                })
                .child(state_word),
        )
        .into_any_element();
    v_flex()
        .gap(px(8.0))
        .child(section_label("Threads", cx))
        .child(grouped("phone-settings-threads", vec![row], cx))
        .into_any_element()
}

fn settings_appearance<H: PhoneHost>(
    host: &H,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let mut mode = Segmented::new("phone-mode", "Mode")
        .full_width()
        .height(CTA);
    for (choice, label) in [
        (ThemeChoice::Dark, "Dark"),
        (ThemeChoice::Light, "Light"),
        (ThemeChoice::System, "System"),
    ] {
        mode = mode.segment(Segment::new(
            format!("phone-mode-{label}"),
            label,
            host.model().theme_choice == choice,
            cx.listener(move |this, _, window, cx| {
                this.select_theme(this.model().theme_id, choice, window, cx);
            }),
        ));
    }
    let resolved = host
        .model()
        .theme_choice
        .resolve(ThemeMode::from(window.appearance()));
    let rows = PhoneThemeId::ALL
        .into_iter()
        .map(|id| {
            theme_row(
                format!("phone-theme-{}", id.short()),
                id,
                id == host.model().theme_id,
                resolved,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_theme(id, this.model().theme_choice, window, cx);
            }))
            .into_any_element()
        })
        .collect();
    v_flex()
        .gap(px(8.0))
        .child(section_label("Appearance", cx))
        .child(mode.render(window, cx))
        .child(grouped("phone-theme", stacked(rows, cx), cx))
        .into_any_element()
}

fn theme_row(
    id: impl Into<SharedString>,
    theme: PhoneThemeId,
    selected: bool,
    mode: ThemeMode,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let palette = theme.palette(mode);
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .min_h(px(52.0))
        .px(px(16.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(theme.label())
        })
        .child(
            div()
                .size(px(28.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(token_color(palette.line))
                .bg(token_color(palette.bg))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(10.0))
                        .rounded_full()
                        .bg(token_color(palette.action.unwrap_or(palette.accent))),
                ),
        )
        .child(div().grow().body_ink(cx).ellipsis().child(theme.label()))
        .when(selected, |row| {
            row.child(icon(IconName::Check, 18.0, cx.theme().action))
        })
}
