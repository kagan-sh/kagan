use super::{Kagan, Part};
use crate::design::geometry::pages;
use crate::design::{self, SpaceStep, space};
use crate::kagan::actions::ToggleActivityLog;
use crate::kagan::controls::{keys_text, tip};
use crate::kagan::update;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use crate::updater::Updater;
use gpui::{
    Anchor, AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Styled as _, div, px,
};
use kg_domain::UpdateState;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::popover::Popover;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

impl Kagan {
    pub(super) fn strip_foot(
        &mut self,
        summary: Option<&SharedString>,
        open: bool,
        pending: &[gpui::Keystroke],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let update_focus = self.activity.focus_of(Part::Update);
        let install_focus = self.activity.focus_of(Part::Install);
        let pending = (!pending.is_empty()).then(|| {
            let shown = format!("{}…", keys_text(pending));
            div()
                .id("activity-pending")
                .ui_observe_as(Facts {
                    role: Role::Status,
                    name: "Waiting for the second key".into(),
                    value: Some(shown.clone().into()),
                    ..Facts::button(shown.clone())
                })
                .flex_none()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(shown)
        });
        let head = (summary.is_some() || open).then(|| self.log_door(summary, open, cx));
        let update = update_part(&update_focus, cx);
        let install = self.install_part(&install_focus, cx);
        #[cfg(feature = "desktop")]
        let extra = self.plugin_extra(cx);
        #[cfg(not(feature = "desktop"))]
        let extra: Option<AnyElement> = None;
        if head.is_none()
            && pending.is_none()
            && update.is_none()
            && install.is_none()
            && extra.is_none()
        {
            return None;
        }
        Some(
            v_flex()
                .id("activity-foot")
                .w_full()
                .flex_none()
                .gap(px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .children(pending)
                .children(head)
                .children(update)
                .children(install)
                .children(extra)
                .into_any_element(),
        )
    }

    fn log_door(
        &mut self,
        summary: Option<&SharedString>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity();
        let content = cx.entity();
        let toggle_focus = self.activity.focus_of(Part::Log);
        let words = summary.map_or_else(|| "Activity".into(), Clone::clone);
        let trigger = design::Button::quiet("activity-toggle-button", words.clone())
            .accessible_name("Activity log")
            .content(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(words.clone()),
            )
            .tooltip(tip("Activity log", &ToggleActivityLog, cx))
            .focus(&toggle_focus);
        let toggle = h_flex()
            .id("activity-toggle")
            .occlude()
            .ui_observe_as(Facts {
                role: Role::Button,
                name: "Activity log".into(),
                value: Some(if open { "shown" } else { "hidden" }.into()),
                disabled: false,
                selected: None,
                focus: Some(toggle_focus),
                hint: None,
            })
            .flex_none()
            .child(
                Popover::new("activity-popover")
                    .anchor(Anchor::BottomLeft)
                    .appearance(false)
                    .open(open)
                    .on_open_change(move |open, window, cx| {
                        owner.update(cx, |kagan, cx| {
                            if *open {
                                kagan.open_log(window, cx);
                            } else {
                                kagan.close_log(window, cx);
                            }
                        });
                    })
                    .trigger(trigger)
                    .content(move |_, window, cx| {
                        let (entries, scroll) = content.read_with(cx, |kagan, _| {
                            (kagan.activity.entries(), kagan.activity.scroll.clone())
                        });
                        super::log::card(
                            &entries,
                            super::now(),
                            &scroll,
                            &content.downgrade(),
                            window,
                            cx,
                        )
                    }),
            );
        h_flex()
            .id("activity-summary")
            .ui_observe_as(Facts {
                role: Role::Status,
                name: "Activity".into(),
                value: Some(words),
                disabled: false,
                selected: None,
                focus: None,
                hint: None,
            })
            .items_center()
            .min_w_0()
            .child(toggle)
            .into_any_element()
    }

    fn install_part(&self, focus: &FocusHandle, cx: &mut Context<Self>) -> Option<AnyElement> {
        let install = self.activity.install.clone()?;
        Some(
            div()
                .max_w(px(pages::ACTIVITY_INSTALL_MAX))
                .child(
                    design::Button::secondary("activity-install", install.line.clone())
                        .tooltip(install.source)
                        .focus(focus)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.manage_plugins(window, cx)),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn update_part(focus: &FocusHandle, cx: &Context<Kagan>) -> Option<AnyElement> {
    let (label, progress) = {
        let updater = Updater::global(cx).read(cx);
        match updater.state() {
            UpdateState::Available { version, .. } | UpdateState::Ready { version, .. } => {
                let shown = update::hidden(cx).as_deref() != Some(version.as_str());
                let label = match updater.state() {
                    UpdateState::Ready { .. } => format!("Restart for v{version}"),
                    _ => format!("Update to v{version}"),
                };
                (shown.then_some(label), None)
            }
            state => (None, update::progress_sentence(&state)),
        }
    };
    let pad = px(space(SpaceStep::Sm, cx));
    if let Some(text) = progress {
        return Some(
            h_flex()
                .id("activity-update")
                .ui_container()
                .w_full()
                .h(px(design::ROW_ONE_LINE))
                .px(pad)
                .gap(pad)
                .items_center()
                .child(
                    Icon::new(IconName::RotateCw)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_caption(cx)
                        .text_ellipsis()
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
                .into_any_element(),
        );
    }
    label.map(|label| {
        let on_primary = cx.theme().primary_foreground;
        let content = h_flex()
            .w_full()
            .items_center()
            .gap(pad)
            .child(Icon::new(IconName::RotateCw).small().text_color(on_primary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_body(cx)
                    .text_ellipsis()
                    .text_color(on_primary)
                    .child(label.clone()),
            )
            .into_any_element();
        design::Button::primary("activity-update", label)
            .fill()
            .height(design::Height::Row)
            .pad_x(SpaceStep::Sm)
            .content(content)
            .tooltip("Update options")
            .focus(focus)
            .on_click(|_, window, cx| update::open_update(window, cx))
            .into_any_element()
    })
}
