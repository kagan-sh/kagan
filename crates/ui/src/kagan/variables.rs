use crate::design::{self, SpaceScale as _, geometry::forms};
use crate::theme::TypeScale as _;

use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use kg_core::WorkspaceEvent;
use kg_domain::{EnvOp, Op, OpResult, ProjectId};
use kg_kit::component::input::{Input, InputState};
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) struct Variables {
    scope: Option<ProjectId>,
    names: Vec<String>,
    name: gpui::Entity<InputState>,
    value: gpui::Entity<InputState>,
    note: Option<SharedString>,
    load: Option<Task<()>>,
    change: Option<Task<()>>,
    _stored: Subscription,
}

impl Variables {
    pub(crate) fn new(
        scope: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME"));
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Value (hidden)")
        });
        let stored = crate::HostClient::global(cx).subscribe_workspace(cx, |this, event, cx| {
            if matches!(event, WorkspaceEvent::Changed) {
                this.reload(cx);
            }
        });
        let mut variables = Self {
            scope,
            names: Vec::new(),
            name,
            value,
            note: None,
            load: None,
            change: None,
            _stored: stored,
        };
        variables.reload(cx);
        variables
    }

    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let task = crate::kagan::dispatch::send(
            Op::Env(EnvOp::List {
                project_id: self.scope.clone(),
            }),
            cx,
        );
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                if let Ok(OpResult::Variables(mut names)) = result {
                    names.sort();
                    this.names = names;
                }
                cx.notify();
            });
        }));
    }

    fn save(
        &mut self,
        action: crate::kagan::PersonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.name.read(cx).value().trim().to_owned();
        let value = self.value.read(cx).value().to_string();
        let op = Op::Env(EnvOp::Set {
            name,
            project_id: self.scope.clone(),
            value: Some(value),
            thread_id: None,
        });
        self.send(op, action, window, cx);
    }

    fn remove(
        &mut self,
        name: String,
        action: crate::kagan::PersonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let op = Op::Env(EnvOp::Remove {
            name,
            project_id: self.scope.clone(),
            thread_id: None,
        });
        self.send(op, action, window, cx);
    }

    fn send(
        &mut self,
        op: Op,
        action: crate::kagan::PersonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = crate::kagan::dispatch::send_person_only(op, action, cx);
        self.change = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(_) => {
                        this.note = None;
                        this.name
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.value
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.reload(cx);
                    }
                    Err(error) => this.note = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
    }
}

impl Render for Variables {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let rows = self.names.iter().map(|name| {
            let remove_name = name.clone();
            h_flex()
                .w_full()
                .gap_sm(cx)
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_caption(cx)
                        .child(name.clone()),
                )
                .child(div().type_caption(cx).text_color(muted).child("Set"))
                .child(
                    design::Button::secondary(format!("env-remove-{name}"), "Remove").on_click(
                        cx.listener(move |this, event, window, cx| {
                            if let Some(action) =
                                crate::kagan::person::PersonAction::from_click(event)
                            {
                                this.remove(remove_name.clone(), action, window, cx);
                            }
                        }),
                    ),
                )
        });
        v_flex()
            .w_full()
            .gap_sm(cx)
            .children(rows)
            .child(
                h_flex()
                    .w_full()
                    .gap_sm(cx)
                    .items_center()
                    .child(
                        div()
                            .id("env-name")
                            .ui_observe_as(Facts::input("Variable name", &self.name, cx))
                            .w(px(forms::ENV_NAME_WIDTH))
                            .child(Input::new(&self.name).small()),
                    )
                    .child(
                        div()
                            .id("env-value")
                            .ui_observe_as(Facts::input("Variable value", &self.value, cx))
                            .w(px(forms::ENV_VALUE_WIDTH))
                            .child(Input::new(&self.value).small()),
                    )
                    .child(
                        design::Button::secondary("env-save", "Set").on_click(cx.listener(
                            |this, event, window, cx| {
                                if let Some(action) =
                                    crate::kagan::person::PersonAction::from_click(event)
                                {
                                    this.save(action, window, cx);
                                }
                            },
                        )),
                    ),
            )
            .children(self.note.clone().map(|note| {
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().danger)
                    .child(note)
            }))
    }
}
