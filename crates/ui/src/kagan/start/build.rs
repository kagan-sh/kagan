use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window,
};
use kg_core::Workspace;
use kg_domain::{EnvironmentSpec, Op, OpResult, ProgramOp, ProjectId, Run, ThreadOp};

use super::{BUILD_PLUGIN_PROMPT, NO_AGENT, follow_prompt};
use crate::kagan::Kagan;
use crate::ui_observe::UiObserveExt as _;

impl Kagan {
    pub(in crate::kagan) fn cancel_build_start(&mut self) {
        self.start.build_start = None;
        self.start.build_thread = None;
    }

    pub(in crate::kagan) fn add_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_build("New plugin", BUILD_PLUGIN_PROMPT, window, cx);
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
                        options: Vec::new(),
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
