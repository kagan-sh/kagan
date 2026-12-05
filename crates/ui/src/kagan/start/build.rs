use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, Subscription, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{EnvironmentSpec, Op, OpResult, ProgramOp, ProjectId, Run, ThreadOp};

use super::{NO_AGENT, follow_prompt};
use crate::kagan::Kagan;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) const PLUGIN_TITLE: &str = "New plugin";
const ASK: &str = "What should the plugin do?";
const EMPTY: &str = "Say what the plugin should do first.";

// The words the person typed for a new plugin, in the field that holds them.
pub(in crate::kagan) struct Ask {
    pub(super) text: Entity<TextareaState>,
    pub(super) focus: FocusHandle,
    _watch: Subscription,
}

impl Kagan {
    pub(in crate::kagan) fn cancel_build_start(&mut self) {
        self.start.build_start = None;
        self.start.build_thread = None;
    }

    // `+`, `kg plugin start`: one ask on the new-thread screen, then the thread it starts.
    pub(in crate::kagan) fn add_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.shown_thread(cx);
        self.show_start(ProjectId::personal(), window, cx);
        self.start.back = back;
        self.start.title = Some(PLUGIN_TITLE.to_owned());
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .placeholder(ASK)
        });
        let focus = text.read(cx).focus_handle(cx);
        let watch = cx.subscribe_in(&text, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } => this.build_plugin(window, cx),
            InputEvent::Change => {
                this.start.ask_note = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
        });
        self.start.ask = Some(Ask {
            text,
            focus: focus.clone(),
            _watch: watch,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn build_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.start.ask.as_ref() else {
            return;
        };
        let words = ask.text.read(cx).value().trim().to_owned();
        if words.is_empty() {
            self.start.ask_note = Some(EMPTY);
            cx.notify();
            return;
        }
        if self.start.starting {
            return;
        }
        self.start.prompt = Some(plugin_prompt(&words));
        self.start(window, cx);
    }

    // The ask's field, its frame and the line under it that says where the words go.
    pub(super) fn plugin_ask(
        &self,
        ask: &Ask,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let focused = ask.focus.is_focused(window);
        let border = if focused {
            cx.theme().accent
        } else {
            cx.theme().input
        };
        let value = ask.text.read(cx).value().to_string();
        let hint = match self.picker.read(cx).command(cx) {
            Ok(program) if self.start.link(&program) == kg_domain::Link::Acp => {
                "The first message waits in the chat's box. Check the model, then press Enter to send it."
            }
            _ => "The first message is typed into the terminal. Press Enter there to send it.",
        };
        v_flex()
            .w_full()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("plugin-ask")
                    .ui_observe_as(Facts {
                        role: gpui_kit::Role::TextInput,
                        value: Some(value.into()),
                        focus: Some(ask.focus.clone()),
                        hint: Some(ASK.into()),
                        ..Facts::button(ASK)
                    })
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_1()
                    .border_color(border)
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .child(
                        Textarea::new(&ask.text)
                            .bordered(false)
                            .appearance(false)
                            .text_size(px(crate::theme::type_body(cx)))
                            .small(),
                    ),
            )
            .children(self.start.ask_note.map(|note| {
                div()
                    .id("plugin-ask-note")
                    .type_caption(cx)
                    .text_color(cx.theme().danger)
                    .ui_observe_as(Facts::label("Note", note))
                    .child(note)
            }))
            .child(
                div()
                    .id("plugin-ask-hint")
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(hint),
            )
    }

    // Starts a Personal thread with the first installed agent, then pastes the prompt into it.
    pub(in crate::kagan) fn start_build(
        &mut self,
        title: &str,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.start.build_opening || self.start.build_start.is_some() {
            return;
        }
        self.start.build_opening = true;
        cx.notify();
        let list = Workspace::dispatch(Op::Program(ProgramOp::Discover { project_id: None }), cx);
        let window = window.window_handle();
        let title = title.to_owned();
        let prompt = prompt.to_owned();
        // Detached, so a thread switch cannot drop a start that is still creating its thread.
        cx.spawn(async move |this, cx| {
            let found = match list.await {
                Ok(OpResult::Programs(list)) => Ok(list.agent().map(|agent| agent.command.clone())),
                Ok(_) => Err("kagan could not list the programs".to_owned()),
                Err(error) => Err(error.to_string()),
            };
            let program = match found {
                Ok(Some(program)) => program,
                other => {
                    let message = match other {
                        Err(message) => message,
                        Ok(_) => NO_AGENT.to_owned(),
                    };
                    _ = this.update(cx, |this, cx| {
                        this.start.build_opening = false;
                        this.note = Some(message.into());
                        cx.notify();
                    });
                    return;
                }
            };
            let task = cx.update(|cx| {
                Workspace::dispatch(
                    Op::Thread(ThreadOp::Run(Run {
                        link: kg_domain::Link::Terminal,
                        project_id: ProjectId::personal(),
                        program,
                        title: Some(title),
                        environment: EnvironmentSpec::Personal,
                        visibility: None,
                        parent_thread_id: None,
                        quiet: false,
                        lifecycle_owner_thread_id: None,
                        metadata: None,
                    })),
                    cx,
                )
            });
            let id = match task.await {
                Ok(OpResult::Thread(thread)) => thread.id,
                other => {
                    _ = cx.update_window(window, |_, window, cx| {
                        _ = this.update(cx, |this, cx| {
                            this.start.build_opening = false;
                            this.finish(other, "start the thread", window, cx);
                        });
                    });
                    return;
                }
            };
            _ = cx.update_window(window, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.start.build_opening = false;
                    this.start.build_thread = Some(id.clone());
                    this.select(id.clone(), window, cx);
                    let prompt = prompt.clone();
                    this.start.build_start = Some(cx.spawn(async move |this, cx| {
                        let pasted = follow_prompt(id.clone(), prompt.clone(), cx).await;
                        _ = this.update(cx, |this, cx| {
                            if !pasted {
                                this.prompt_notice = Some((id, prompt));
                            }
                            this.cancel_build_start();
                            cx.notify();
                        });
                    }));
                });
            });
        })
        .detach();
    }

    pub(in crate::kagan) fn shows_prompt_notice(&self, cx: &App) -> bool {
        self.prompt_notice
            .as_ref()
            .is_some_and(|(id, _)| self.shown_thread(cx).as_ref() == Some(id))
    }

    pub(in crate::kagan) fn prompt_notice_element(
        text: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let copied = text.to_owned();
        h_flex()
            .id("prompt-notice")
            .ui_container()
            .px_4()
            .py_2()
            .child(format!("Copy this prompt: {text}"))
            .child(
                Button::new("copy-prompt")
                    .label("Copy")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copied.clone()));
                        this.prompt_notice = None;
                        cx.notify();
                    })),
            )
    }

    pub(in crate::kagan) fn new_personal_thread(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_start(ProjectId::personal(), window, cx);
    }
}

// The first message of the thread that builds the plugin the person described. One line: a
// multi-line paste reaches a shell that reads its input, and the chat box holds one message.
fn plugin_prompt(words: &str) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = words.strip_suffix('.').unwrap_or(&words);
    format!(
        "Build a kagan plugin that does this: {words}. Load the `kg-plugin-authoring` skill first, or read it with `kg skill show kg-plugin-authoring`, and follow it end to end."
    )
}
