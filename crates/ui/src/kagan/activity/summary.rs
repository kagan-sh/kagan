use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Anchor, AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Styled as _, div, px,
};
use kg_core::Updater;
use kg_domain::UpdateState;
use kg_plugins::StatusItem;

use super::plugins::{more_part, plugin_item};
use super::{Kagan, Part};

const INSTALL_MAX: f32 = 240.;
use crate::kagan::ToggleActivityLog;
use crate::kagan::controls::{control, keys_text, tip};
use crate::kagan::update;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(super) fn strip_foot(
        &mut self,
        summary: Option<&SharedString>,
        plugins: Vec<StatusItem>,
        hidden: &[String],
        open: bool,
        pending: &[gpui_kit::Keystroke],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let update_focus = self.activity.focus_of(Part::Update);
        let install_focus = self.activity.focus_of(Part::Install);
        let plugins: Vec<(StatusItem, Option<FocusHandle>)> = plugins
            .into_iter()
            .map(|item| {
                let focus = self.activity.plugin_focus(&item.id);
                (item, focus)
            })
            .collect();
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
        let head = self.log_door(summary, open, cx);
        let lines = h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(update_part(&update_focus, cx))
            .children(self.install_part(&install_focus, cx));
        let extra = h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(
                plugins
                    .into_iter()
                    .map(|(item, focus)| plugin_item(item, focus.as_ref(), cx)),
            )
            .children(more_part(hidden, cx));
        v_flex()
            .id("activity-foot")
            .w_full()
            .flex_none()
            .gap(px(4.))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .children(pending)
            .child(head)
            .child(lines)
            .child(extra)
    }

    fn log_door(
        &mut self,
        summary: Option<&SharedString>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = summary.cloned();
        let owner = cx.entity();
        let content = cx.entity();
        let toggle_focus = self.activity.focus_of(Part::Log);
        // The door is the working count, and with none it is a quiet word in the same place, so
        // the foot always has one line to open and the log pops over.
        let words = summary.map_or_else(|| "Quiet".into(), Clone::clone);
        let trigger = Button::new("activity-toggle-button")
            .small()
            .ghost()
            .text_color(cx.theme().muted_foreground)
            .child(div().type_caption(cx).child(words))
            .accessibility_label("Activity log")
            .tooltip(tip("Activity log", &ToggleActivityLog, cx))
            .track_focus(&toggle_focus);
        let toggle = h_flex()
            .id("activity-toggle")
            .occlude()
            .ui_observe_as(Facts {
                role: Role::Button,
                name: "Activity log".into(),
                value: Some(if open { "shown" } else { "hidden" }.into()),
                disabled: false,
                selected: None,
                focus: Some(toggle_focus.clone()),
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
        let Some(value) = value else {
            return toggle.into_any_element();
        };
        h_flex()
            .id("activity-summary")
            .ui_observe_as(Facts {
                role: Role::Status,
                name: "Activity".into(),
                value: Some(value),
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
            control(
                "activity-install",
                Facts {
                    role: Role::Button,
                    name: install.line.clone(),
                    value: None,
                    disabled: false,
                    selected: None,
                    focus: Some(focus.clone()),
                    hint: Some("Show the installed plugins in Settings".into()),
                },
                Button::new("activity-install-button")
                    .small()
                    .ghost()
                    .max_w(px(INSTALL_MAX))
                    .tooltip(install.source.clone())
                    .child(crate::design::control_label(install.line.clone(), cx))
                    .text_color(cx.theme().muted_foreground)
                    .track_focus(focus)
                    .on_click(cx.listener(|this, _, window, cx| this.manage_plugins(window, cx))),
            )
            .into_any_element(),
        )
    }
}

fn update_part(focus: &FocusHandle, cx: &Context<Kagan>) -> Option<AnyElement> {
    let (label, progress) = {
        let updater = Updater::global(cx);
        let updater = updater.read(cx);
        match updater.state() {
            UpdateState::Available { version, .. } => {
                let shown = update::hidden(cx).as_deref() != Some(version.as_str());
                (shown.then_some("Update available"), None)
            }
            UpdateState::Ready { .. } => (Some("Update ready"), None),
            state => (None, update::progress_sentence(state)),
        }
    };
    if let Some(text) = progress {
        return Some(
            div()
                .id("activity-update")
                .ui_container()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        );
    }
    label.map(|label| {
        control(
            "activity-update",
            Facts {
                role: Role::Button,
                name: label.into(),
                value: None,
                disabled: false,
                selected: None,
                focus: Some(focus.clone()),
                hint: Some("Update options".into()),
            },
            Button::new("activity-update-button")
                .small()
                .ghost()
                .tooltip("Update options")
                .text_color(cx.theme().muted_foreground)
                .child(crate::design::control_label(label, cx))
                .track_focus(focus)
                .dropdown_menu(|menu, _, cx| update::menu_items(menu, cx)),
        )
        .into_any_element()
    })
}
