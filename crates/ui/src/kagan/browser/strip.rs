use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};

use super::Kagan;
use crate::design::{Button, IconButton, SpaceStep, radius, space};
use crate::kagan::controls::control;
use crate::kagan::tabs::{self, CloseTab};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const PASSKEY_TEXT: &str = "Passkeys may not work here. Continue in your system browser.";

pub(super) fn tab_strip(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
    let session = kagan.shown_browser(cx);
    let active = session.tabs.active_id();
    let entries: Vec<(u32, String)> = session
        .tabs
        .tabs()
        .iter()
        .map(|tab| (tab.id, tab.label()))
        .collect();
    let mut strip = h_flex()
        .id("browser-tabs")
        .ui_container()
        .role(Role::TabList)
        .flex_none()
        .h(px(crate::theme::row_height(cx)))
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .overflow_hidden();
    for (id, title) in entries {
        let close: CloseTab = (
            format!("browser-tab-close-{id}").into(),
            Box::new(move |this, window, cx| {
                this.close_browser_tab(id, window, cx);
            }),
        );
        strip = strip.child(tabs::tab(
            format!("browser-tab-{id}"),
            title,
            id == active,
            move |this, window, cx| {
                this.select_browser_tab(id, window, cx);
            },
            Some(close),
            None,
            cx,
        ));
    }
    strip
        .child(
            div()
                .id("browser-tab-add")
                .flex_shrink_0()
                .ui_observe_as(Facts::button("New tab"))
                .child(
                    IconButton::new("browser-tab-add-button", IconName::Plus, "New tab")
                        .tooltip("New tab")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_browser_tab(window, cx);
                            this.focus_browser_address(window, cx);
                        })),
                ),
        )
        .into_any_element()
}

pub(super) fn passkey_banner(kagan: &Kagan, cx: &mut Context<Kagan>) -> Option<AnyElement> {
    if !kagan.shown_browser(cx).displayed_tab().passkey_blocked {
        return None;
    }
    let off = kagan.external_url(cx).is_none();
    let mut continue_button =
        Button::secondary("browser-passkey-continue", "Continue in System Browser")
            .fill()
            .on_click(cx.listener(|this, _, _, cx| this.open_in_browser(cx)));
    if off {
        continue_button = continue_button.disabled("No page to open");
    }
    Some(
        v_flex()
            .id("browser-passkey")
            .ui_container()
            .flex_none()
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(
                        div()
                            .id("browser-passkey-text")
                            .ui_observe_as(Facts::label("Passkey", PASSKEY_TEXT))
                            .flex_1()
                            .min_w_0()
                            .type_caption(cx)
                            .text_color(cx.theme().foreground)
                            .child(PASSKEY_TEXT),
                    )
                    .child(control(
                        "browser-passkey-dismiss",
                        Facts::button("Dismiss"),
                        IconButton::new(
                            "browser-passkey-dismiss-button",
                            IconName::Close,
                            "Dismiss",
                        )
                        .tooltip("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_browser_passkey(cx))),
                    )),
            )
            .child(continue_button)
            .into_any_element(),
    )
}
