use crate::HostClient;
use gpui::{AppContext as _, Context, Entity, Focusable as _, Window};
use kg_core::Workspace;
use kg_domain::{Op, ProjectId, SkillOp};
use kg_kit::component::input::{InputEvent, InputState};

use super::{BuildSkill, Page, Save};

// The one new-skill row on screen: the agent's, or the blank file's.
#[derive(Clone)]
pub(super) enum New {
    Ask(Entity<InputState>),
    Blank(Entity<InputState>),
}

impl Page {
    fn open_new(&mut self, blank: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let placeholder = if blank {
            "skill-name"
        } else {
            "Describe the skill"
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        self.new_watch = Some(
            cx.subscribe(&input, move |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.notice = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if blank => this.create(cx),
                InputEvent::PressEnter { .. } => this.build(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
        );
        self.new = Some(if blank {
            New::Blank(input)
        } else {
            New::Ask(input)
        });
        self.focus_new(window, cx);
    }

    // The box on screen takes the keyboard, keeping what was typed when the row stays open.
    pub(super) fn focus_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(new) = self.new.as_ref() {
            let input = match new {
                New::Ask(input) | New::Blank(input) => input.clone(),
            };
            let focus = input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn start_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        self.editor = None;
        self.confirming = false;
        if matches!(self.new, Some(New::Ask(_))) {
            self.focus_new(window, cx);
        } else {
            self.open_new(false, window, cx);
        }
    }

    pub(super) fn start_blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_new(true, window, cx);
    }

    pub(super) fn build(&mut self, cx: &mut Context<Self>) {
        let Some(New::Ask(input)) = self.new.clone() else {
            return;
        };
        let description = input.read(cx).value().trim().to_owned();
        if description.is_empty() {
            self.notice = Some("Say what the skill should do first.".into());
            cx.notify();
            return;
        }
        let project = self.project.as_ref().filter(|_| self.save == Save::Project);
        self.notice = None;
        cx.emit(BuildSkill {
            prompt: build_prompt(&description, project),
        });
    }

    pub(super) fn create(&mut self, cx: &mut Context<Self>) {
        // A detail task still running may be a Create on its way; a second submit would write twice.
        if self
            .detail_task
            .as_ref()
            .is_some_and(|task| !task.is_ready())
        {
            return;
        }
        let Some(New::Blank(input)) = self.new.clone() else {
            return;
        };
        let name = input.read(cx).value().trim().to_owned();
        let op = Op::Skill(SkillOp::New {
            name: name.clone(),
            project: self.save == Save::Project && self.project.is_some(),
            template: self.template,
            project_id: self.project.clone(),
        });
        let made = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(op, cx),
            None => Workspace::dispatch(op, cx),
        };
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            let result = made.await;
            _ = this.update(cx, |page, cx| {
                match result {
                    Ok(_) => {
                        page.new = None;
                        page.notice = None;
                        page.reload(cx);
                        page.open(name, cx);
                    }
                    Err(error) => page.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
    }
}

// The first message of the thread that builds the skill the person described. One line: a
// multi-line paste would reach a shell that reads its input.
fn build_prompt(description: &str, project: Option<&ProjectId>) -> String {
    let description = description.strip_suffix('.').unwrap_or(description);
    let write = match project {
        Some(id) => format!(
            "Write it in the project's skills folder with `kg skill new <name> --project --project-id {}`, then check it with `kg skill list --project-id {}`, `kg skill show <name> --project-id {}` and `kg skill files <name> --project-id {}`.",
            id.0, id.0, id.0, id.0
        ),
        None => "Write it in the user skills folder with `kg skill new <name>`, then check it with `kg skill list`, `kg skill show <name>` and `kg skill files <name>`.".to_owned(),
    };
    format!(
        "Build a kagan skill that does this: {description}. Load the `kg-skill-creator` skill first, or read it with `kg skill show kg-skill-creator`, and follow it end to end. {write}"
    )
}
