use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, WeakEntity, Window, div, px, svg,
};
use kg_core::Workspace;
use kg_domain::{
    EnvironmentSpec, Link, Op, OptionChoice, ProjectKind, Run, ThreadId, ThreadOp,
    ThreadOptionValue,
};

use super::ChatView;
use crate::design::note::ComposerNote;
use crate::design::{self, IconButton, SpaceStep, control_height, space};
use crate::kagan::controls::reported;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const SEED: &str = "Continue from ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Handoff {
    pub(super) provider: String,
    pub(super) provider_label: String,
    pub(super) model: Option<ThreadOptionValue>,
    pub(super) source_thread: ThreadId,
    pub(super) auto_seeded_prefix: bool,
}

impl ChatView {
    pub(super) fn enter_handoff(
        &mut self,
        provider: String,
        provider_label: String,
        model: Option<ThreadOptionValue>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.thread_refs.contains(&self.thread) {
            self.thread_refs.insert(0, self.thread.clone());
        }
        let seeded = if let Some(current) = self.handoff.as_mut() {
            current.provider = provider;
            current.provider_label = provider_label;
            current.model = model;
            if self.prompt.read(cx).value().trim().is_empty() {
                current.auto_seeded_prefix = true;
                true
            } else {
                false
            }
        } else {
            let empty = self.prompt.read(cx).value().trim().is_empty();
            self.handoff = Some(Handoff {
                provider,
                provider_label,
                model,
                source_thread: self.thread.clone(),
                auto_seeded_prefix: empty,
            });
            empty
        };
        if seeded {
            self.set_draft(SEED.into(), window, cx);
        }
        self.keep_handoff(cx);
        self.close_option_menu(window, cx);
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn exit_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handoff) = self.handoff.take() else {
            return;
        };
        self.thread_refs.retain(|id| *id != handoff.source_thread);
        if handoff.auto_seeded_prefix && self.prompt.read(cx).value().trim() == SEED.trim() {
            self.prompt
                .update(cx, |prompt, cx| prompt.set_value("", window, cx));
        }
        self.keep_handoff(cx);
        cx.notify();
    }

    pub(super) fn dismiss_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.exit_handoff(window, cx);
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn after_ref_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self
            .handoff
            .as_ref()
            .is_some_and(|handoff| !self.thread_refs.contains(&handoff.source_thread));
        if gone {
            self.exit_handoff(window, cx);
        }
    }

    fn keep_handoff(&mut self, cx: &mut Context<Self>) {
        let text = self.prompt.read(cx).value().to_string();
        super::draft::keep_all(
            &self.thread,
            text,
            self.attachments(),
            self.thread_refs.clone(),
            self.handoff.clone(),
            cx,
        );
    }

    pub(super) fn submit_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let Some(handoff) = self.handoff.clone() else {
            return;
        };
        let text = self.prompt.read(cx).value().trim().to_owned();
        let mut attachments = self.attachments();
        attachments.extend(self.mention_attachments(cx));
        if text.is_empty() && attachments.is_empty() {
            self.notice = Some(ComposerNote::hint("Type a prompt or add a file."));
            cx.notify();
            return;
        }
        let Some((project_id, environment)) = self.handoff_target(cx) else {
            return;
        };
        let options = handoff
            .model
            .as_ref()
            .map(|model| OptionChoice {
                id: "model".into(),
                value: model.value.clone(),
            })
            .into_iter()
            .collect::<Vec<_>>();
        let run = Op::Thread(ThreadOp::Run(Box::new(Run {
            project_id,
            program: handoff.provider.clone(),
            link: Link::Acp,
            title: None,
            environment,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options,
            metadata: None,
            prompt: None,
            prompt_file: None,
        })));
        let sent = Workspace::dispatch(run, cx);
        let kagan = self.kagan.clone();
        let source = self.thread.clone();
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let launched = sent.await;
            let started = match launched {
                Ok(kg_domain::OpResult::Thread(started)) => started,
                failed => {
                    let note = match failed {
                        Err(error) => format!("{error}"),
                        Ok(_) => "The new thread did not start.".into(),
                    };
                    _ = this.update_in(cx, |this, _, cx| {
                        this.sending = None;
                        this.notice = Some(ComposerNote::failed(note));
                        cx.notify();
                    });
                    return;
                }
            };
            let id = started.id.clone();
            let input = Op::Thread(ThreadOp::Input {
                id: id.clone(),
                terminal: None,
                text,
                attachments,
            });
            let Ok(sent) = cx.update(|_, cx| Workspace::dispatch(input, cx)) else {
                return;
            };
            let result = sent.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.settle_handoff(id, result, &kagan, &source, window, cx);
            });
        }));
    }

    fn handoff_target(&self, cx: &App) -> Option<(kg_domain::ProjectId, EnvironmentSpec)> {
        let workspace = Workspace::global(cx);
        workspace.read(cx).thread(&self.thread).map(|thread| {
            let record = thread.read(cx).record().clone();
            let reuse = record.environment_id.as_ref().and_then(|environment_id| {
                workspace
                    .read(cx)
                    .environment(environment_id)
                    .filter(|env| {
                        let env = env.read(cx).record();
                        env.project_id == record.project_id
                            && env.status == kg_domain::EnvironmentStatus::Ready
                    })
                    .map(|_| EnvironmentSpec::Reuse {
                        environment_id: environment_id.clone(),
                    })
            });
            let environment = reuse.unwrap_or_else(|| {
                let personal = workspace
                    .read(cx)
                    .project(&record.project_id)
                    .is_some_and(|project| project.read(cx).record().kind == ProjectKind::Personal);
                if personal {
                    EnvironmentSpec::Personal
                } else {
                    EnvironmentSpec::ProjectDefault
                }
            });
            (record.project_id, environment)
        })
    }

    fn settle_handoff(
        &mut self,
        id: kg_domain::ThreadId,
        result: Result<kg_domain::OpResult, kg_domain::OpError>,
        kagan: &WeakEntity<crate::kagan::Kagan>,
        source: &kg_domain::ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sending = None;
        match result {
            Ok(_) => {
                self.notice = None;
                self.handoff = None;
                self.thread_refs.clear();
                self.clear_attachments(cx);
                self.prompt
                    .update(cx, |prompt, cx| prompt.set_value("", window, cx));
                super::draft::keep_all(source, String::new(), Vec::new(), Vec::new(), None, cx);
                _ = kagan.update(cx, |kagan, cx| kagan.select(id, window, cx));
            }
            Err(error) => {
                self.notice = Some(ComposerNote::failed(format!("{error}")));
            }
        }
        cx.notify();
    }
}

pub(super) fn mark(provider: &str, cx: &App) -> AnyElement {
    let path = crate::kagan::picker::mark::command_mark(provider);
    match path {
        Some(path) => div()
            .flex_shrink_0()
            .child(
                svg()
                    .path(path)
                    .size(px(design::fixed::MARK_SLOT))
                    .text_color(cx.theme().foreground),
            )
            .into_any_element(),
        None => Icon::new(IconName::ArrowRight)
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
    }
}

pub(super) fn bar(
    view: &ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let handoff = view.handoff.clone()?;
    let focus = crate::kagan::tab_stop(window, cx, "chat-handoff-dismiss-focus");
    let weak = cx.weak_entity();
    let mut caption = format!("· {}", handoff.provider_label);
    if let Some(model) = &handoff.model {
        caption = format!("{caption} · {}", model.name);
    }
    let right = h_flex().items_center().child(reported(
        "chat-handoff-dismiss",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Cancel handoff")
        },
        IconButton::new("chat-handoff-dismiss-button", IconName::X, "Cancel handoff")
            .tooltip("Cancel handoff")
            .focus(&focus)
            .on_click(move |_, window, cx| {
                _ = weak.update(cx, |this, cx| this.dismiss_handoff(window, cx));
            }),
    ));
    Some(
        h_flex()
            .id("chat-handoff-bar")
            .ui_container()
            .w_full()
            .h(px(control_height(cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(mark(&handoff.provider, cx))
            .child(
                div()
                    .flex_shrink_0()
                    .type_caption(cx)
                    .text_color(cx.theme().foreground)
                    .child("Handoff to new thread"),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(caption),
            )
            .child(div().flex_1())
            .child(right)
            .into_any_element(),
    )
}

pub(super) fn submit_button(
    view: &ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let weak: WeakEntity<ChatView> = cx.weak_entity();
    let ready = !view.prompt.read(cx).value().trim().is_empty()
        || !view.attachments.is_empty()
        || !view.thread_refs.is_empty();
    let focus = crate::kagan::tab_stop(window, cx, "chat-handoff-submit-focus");
    let tip = handoff_tip(view);
    let button = if view.sending.is_some() {
        design::Button::primary("chat-handoff-submit", "New thread")
            .icon(IconName::Plus)
            .tooltip(tip.clone())
            .focus(&focus)
            .loading()
            .into_any_element()
    } else {
        let action = design::Button::primary("chat-handoff-submit", "New thread")
            .icon(IconName::Plus)
            .tooltip(tip.clone())
            .focus(&focus)
            .on_click(move |_, window, cx| {
                _ = weak.update(cx, |this, cx| this.submit_handoff(window, cx));
            });
        if ready {
            action.into_any_element()
        } else {
            action.disabled(tip.clone()).into_any_element()
        }
    };
    reported(
        "chat-handoff-submit-wrap",
        Facts {
            disabled: !ready || view.sending.is_some(),
            focus: Some(focus),
            hint: Some(tip.into()),
            ..Facts::button("New thread")
        },
        button,
    )
    .into_any_element()
}

fn handoff_tip(view: &ChatView) -> String {
    match view.handoff.as_ref() {
        Some(handoff) => format!(
            "Start a new {} thread and send (Enter)",
            handoff.provider_label
        ),
        None => "Start a new thread and send (Enter)".into(),
    }
}
