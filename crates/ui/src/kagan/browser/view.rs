use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    Styled as _, div, px,
};
use kg_domain::ThreadId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::h_flex;
use kg_kit::component::v_flex;

use super::{Kagan, secure, strip};
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const HINT: &str = "Type an address and press Enter.";

impl Kagan {
    pub(in crate::kagan) fn render_browser(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(owner) = self.held_elsewhere(cx) {
            return self.render_held(&owner, cx);
        }
        if self.browser.agent.is_some() {
            return self.render_driven(cx);
        }
        let note = self.browser.tabs.active().note.clone().map(|note| {
            div()
                .id("browser-note")
                .ui_observe_as(Facts {
                    role: Role::Label,
                    ..Facts::button(note.clone())
                })
                .type_caption(cx)
                .text_color(cx.theme().danger)
                .child(note)
        });
        let page = self.browser.tabs.active_page_cloned();
        let banner = strip::passkey_banner(self, cx);
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .gap_sm(cx)
            .p(px(space(SpaceStep::Sm, cx)))
            .child(strip::tab_strip(self, cx))
            .child(self.address_row(cx))
            .children(banner)
            .children(note)
            .child(match page {
                Some(page) => div().flex_1().min_h_0().child(page).into_any_element(),
                None => crate::design::Empty::new(
                    "browser-hint",
                    "No page open.",
                    HINT,
                    kg_kit::icons::IconName::Globe,
                )
                .into_any_element(),
            })
            .into_any_element()
    }

    fn render_held(&self, owner: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let thread = self
            .record(owner, cx)
            .map_or_else(|| owner.to_string(), |thread| thread.title.clone());
        let text =
            format!("Thread {thread} is driving the browser. Stop its agent there to use it here.");
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .p(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("browser-held")
                    .ui_observe_as(Facts {
                        role: Role::Label,
                        ..Facts::button(text.clone())
                    })
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
            .into_any_element()
    }

    fn render_driven(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(agent) = &self.browser.agent else {
            return div().into_any_element();
        };
        let thread = self
            .record(&agent.thread, cx)
            .map_or_else(|| agent.thread.to_string(), |thread| thread.title.clone());
        let url = self.live_url(cx);
        let row = v_flex()
            .id("browser-driven")
            .flex_none()
            .gap(px(space(SpaceStep::Xs, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .pt(px(space(SpaceStep::Sm, cx)))
            .track_focus(&self.browser.driven_focus)
            .tab_stop(true)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(self.browser_nav(cx))
                    .child(
                        div()
                            .id("browser-driven-thread")
                            .ui_container()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Driven by {thread}")),
                    )
                    .child(self.clear_button(cx))
                    .child(self.external_button(cx)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(
                        div()
                            .id("browser-driven-url")
                            .ui_container()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(url.clone()),
                    )
                    .when(secure(&url), |line| line.child(Self::secure_mark(cx)))
                    .child(
                        div().flex_none().child(
                            crate::design::Button::secondary("browser-take-back", "Take back page")
                                .tooltip("Take the page back from this thread")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.stop_agent(window, cx)),
                                ),
                        ),
                    ),
            );
        let page = self.browser.displayed_page_cloned();
        let banner = strip::passkey_banner(self, cx)
            .map(|banner| div().px(px(space(SpaceStep::Sm, cx))).child(banner));
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .min_h_0()
            .child(row)
            .children(banner)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .pb(px(space(SpaceStep::Sm, cx)))
                    .child(
                        div()
                            .id("browser-page")
                            .size_full()
                            .children(page)
                            .ui_observe_as(Facts {
                                role: Role::Unknown,
                                ..Facts::button("Browser page")
                            }),
                    )
                    .into_any_element(),
            )
            .into_any_element()
    }
}
