//! The create and edit form: a name, the text, a program, its options, a folder and a time.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString, Styled as _,
    Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{
    Automation, AutomationId, AutomationOp, EnvironmentId, EnvironmentSpec, Link, Op, Project,
    ProjectId, ProjectKind, acp_command,
};

use super::Page;
use crate::kagan::controls::{CONTROL_HEIGHT, control};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use parts::{
    clock, default_link, folder_menu, kind_menu, link_menu, minutes, parse_options,
    program_options, project_menu, time_choice, when_label,
};

/// The fields a form starts from: a thread's setup, or an automation being edited.
pub(super) struct Seed<'a> {
    pub name: &'a str,
    pub text: &'a str,
    pub program: String,
    pub link: Link,
    pub thread: Option<EnvironmentId>,
}

pub(super) struct Form {
    editing: Option<AutomationId>,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    program: Entity<InputState>,
    options: Entity<InputState>,
    when: Entity<InputState>,
    kind: Kind,
    // The kind and the text the form opened with, so an edit that leaves them alone keeps the
    // stored time, including a one-time instant.
    seeded: (Kind, String),
    link: Link,
    link_focus: FocusHandle,
    kind_focus: FocusHandle,
    folder_focus: FocusHandle,
    project_focus: FocusHandle,
    project: ProjectId,
    folder: Folder,
    // The folder of the thread this draft came from, offered as one more choice.
    thread: Option<EnvironmentId>,
}

/// A field the form refuses, so Save can put the keyboard where the sentence points.
#[derive(Clone, Copy)]
pub(super) enum InvalidField {
    Options,
    When,
}

pub(super) struct Invalid {
    pub field: InvalidField,
    pub note: String,
}

impl Invalid {
    fn options(note: String) -> Self {
        Self {
            field: InvalidField::Options,
            note,
        }
    }

    fn when(note: String) -> Self {
        Self {
            field: InvalidField::When,
            note,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Every,
    Daily,
    Weekdays,
    Cron,
    Once,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Folder {
    Project,
    Worktree,
    Personal,
    Thread(EnvironmentId),
    // A stored folder an edit keeps verbatim until the person picks another one.
    Kept(EnvironmentSpec),
}

impl Form {
    pub(super) fn new(
        project: &Project,
        programs: &[String],
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let program = project
            .program
            .clone()
            .or_else(|| programs.first().cloned())
            .unwrap_or_default();
        let link = default_link(&program);
        Self::draft(
            project,
            Seed {
                name: "",
                text: "",
                program,
                link,
                thread: None,
            },
            window,
            cx,
        )
    }

    pub(super) fn draft(
        project: &Project,
        seed: Seed<'_>,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let Seed {
            name,
            text,
            program,
            link,
            thread,
        } = seed;
        let field =
            |placeholder: &str, value: &str, window: &mut Window, cx: &mut Context<Page>| {
                let value = value.to_owned();
                cx.new(|cx| {
                    let mut state = InputState::new(window, cx).placeholder(placeholder);
                    if !value.is_empty() {
                        state.set_value(value, window, cx);
                    }
                    state
                })
            };
        let text_value = text.to_owned();
        let textarea = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(3, 8);
            if !text_value.is_empty() {
                state.set_value(text_value, window, cx);
            }
            state
        });
        let folder = thread.clone().map_or(Folder::Project, Folder::Thread);
        Self {
            editing: None,
            name: field("Name", name, window, cx),
            text: textarea,
            program: field("claude --model opus", &program, window, cx),
            options: field("model=opus, effort=high", "", window, cx),
            when: field("09:00", "09:00", window, cx),
            kind: Kind::Daily,
            seeded: (Kind::Daily, "09:00".to_owned()),
            link,
            link_focus: cx.focus_handle(),
            kind_focus: cx.focus_handle(),
            folder_focus: cx.focus_handle(),
            project_focus: cx.focus_handle(),
            project: project.id.clone(),
            folder,
            thread,
        }
    }

    pub(super) fn editing(
        project: &Project,
        automation: &Automation,
        thread: Option<EnvironmentId>,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let now = Workspace::global(cx).read(cx).clock_now(cx);
        let (kind, when) = time_choice(&automation.time, now);
        let options = automation
            .options
            .iter()
            .map(|option| format!("{}={}", option.id, option.value))
            .collect::<Vec<_>>()
            .join(", ");
        let folder = match &automation.environment {
            EnvironmentSpec::ProjectDefault => Folder::Project,
            EnvironmentSpec::Personal => Folder::Personal,
            EnvironmentSpec::Reuse { environment_id } => Folder::Thread(environment_id.clone()),
            EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None,
            } => Folder::Worktree,
            other => Folder::Kept(other.clone()),
        };
        let mut form = Self::draft(
            project,
            Seed {
                name: &automation.name,
                text: &automation.body,
                program: automation.program.clone(),
                link: automation.link,
                thread,
            },
            window,
            cx,
        );
        form.editing = Some(automation.id.clone());
        form.kind = kind;
        form.folder = folder;
        form.seeded = (kind, when.clone());
        form.when
            .update(cx, |state, cx| state.set_value(when, window, cx));
        form.options
            .update(cx, |state, cx| state.set_value(options, window, cx));
        form
    }

    fn set_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Page>) {
        self.kind = kind;
        let value = match kind {
            Kind::Every | Kind::Once => "60",
            Kind::Daily | Kind::Weekdays => "09:00",
            Kind::Cron => "0 9 * * 1-5",
        };
        self.when
            .update(cx, |state, cx| state.set_value(value, window, cx));
    }

    pub(super) fn focus(&self, cx: &gpui_kit::App) -> gpui_kit::FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    pub(super) fn field_focus(&self, field: InvalidField, cx: &gpui_kit::App) -> FocusHandle {
        match field {
            InvalidField::Options => self.options.read(cx).focus_handle(cx),
            InvalidField::When => self.when.read(cx).focus_handle(cx),
        }
    }

    // The page scrolls the field the keyboard just reached into view.
    pub(super) fn focused_id(&self, window: &Window, cx: &gpui_kit::App) -> Option<&'static str> {
        let focused = window.focused(cx)?;
        let fields = [
            ("automation-name", self.name.read(cx).focus_handle(cx)),
            ("automation-text", self.text.read(cx).focus_handle(cx)),
            ("automation-program", self.program.read(cx).focus_handle(cx)),
            ("automation-options", self.options.read(cx).focus_handle(cx)),
            ("automation-when", self.when.read(cx).focus_handle(cx)),
            ("automation-link", self.link_focus.clone()),
            ("automation-when-kind", self.kind_focus.clone()),
            ("automation-folder", self.folder_focus.clone()),
            ("automation-project", self.project_focus.clone()),
        ];
        fields
            .into_iter()
            .find(|(_, handle)| *handle == focused || handle.contains(&focused, window))
            .map(|(id, _)| id)
    }

    // The op this form asks for, or the field and sentence that say what is missing.
    pub(super) fn op(&self, cx: &gpui_kit::App) -> Result<Op, Invalid> {
        let name = self.name.read(cx).value().trim().to_owned();
        let body = self.text.read(cx).value().to_string();
        let program = self.program.read(cx).value().trim().to_owned();
        // A terminal program takes its flags in the line, and the options field is not drawn.
        let options = if acp_command(&program).is_some() {
            parse_options(self.options.read(cx).value().as_ref()).map_err(Invalid::options)?
        } else {
            Vec::new()
        };
        let when = self.when.read(cx).value().trim().to_owned();
        let (mut every, mut daily, mut weekdays, mut cron, mut in_minutes) =
            (None, None, None, None, None);
        let untouched =
            self.editing.is_some() && self.kind == self.seeded.0 && when == self.seeded.1;
        if !untouched {
            match self.kind {
                Kind::Every => every = Some(minutes(&when).map_err(Invalid::when)?),
                Kind::Once => in_minutes = Some(minutes(&when).map_err(Invalid::when)?),
                Kind::Daily => daily = Some(clock(&when).map_err(Invalid::when)?),
                Kind::Weekdays => weekdays = Some(clock(&when).map_err(Invalid::when)?),
                Kind::Cron => {
                    if when.is_empty() {
                        return Err(Invalid::when("a cron time needs an expression".into()));
                    }
                    cron = Some(when);
                }
            }
        }
        let environment = match &self.folder {
            Folder::Project => EnvironmentSpec::ProjectDefault,
            Folder::Worktree => EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None,
            },
            Folder::Personal => EnvironmentSpec::Personal,
            Folder::Thread(id) => EnvironmentSpec::Reuse {
                environment_id: id.clone(),
            },
            Folder::Kept(spec) => spec.clone(),
        };
        let link = if acp_command(&program).is_some() {
            self.link
        } else {
            Link::Terminal
        };
        Ok(match &self.editing {
            Some(id) => Op::Automation(AutomationOp::Update {
                id: id.clone(),
                name: Some(name),
                text: Some(body),
                program: Some(program),
                every,
                daily,
                weekdays,
                cron,
                in_minutes,
                environment: Some(environment),
                link: Some(link),
                options: Some(options),
            }),
            None => Op::Automation(AutomationOp::Add {
                name,
                body,
                project_id: self.project.clone(),
                program,
                link,
                every,
                daily,
                weekdays,
                cron,
                in_minutes,
                environment,
                options,
            }),
        })
    }

    pub(super) fn render(
        &self,
        projects: &[Project],
        programs: &[String],
        cx: &mut Context<Page>,
    ) -> gpui_kit::AnyElement {
        let radius = cx.theme().radius;
        v_flex()
            .id("automation-form")
            .ui_container()
            .w_full()
            .max_w(px(720.))
            .gap(px(space(SpaceStep::Lg, cx)))
            .p(px(space(SpaceStep::Xl, cx)))
            .rounded(radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().group_box)
            .child(
                v_flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(
                        div()
                            .type_body(cx)
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(if self.editing.is_some() {
                                "Edit automation"
                            } else {
                                "New automation"
                            }),
                    )
                    .child(caption(
                        "While kagan is open, a due one starts a thread in this folder and sends the text.",
                        cx,
                    )),
            )
            .children(self.fields(projects, programs, cx))
            .into_any_element()
    }

    // The form's one commit pair, pinned to the page's foot so it stays in view while the fields
    // above it scroll.
    pub(super) fn actions(cx: &mut Context<Page>) -> AnyElement {
        h_flex()
            .w_full()
            .max_w(px(720.))
            .justify_end()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(control(
                "automation-cancel",
                Facts::button("Cancel"),
                Button::new("button-automation-cancel")
                    .small()
                    .ghost()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            ))
            .child(control(
                "automation-save",
                Facts::button("Save"),
                Button::new("button-automation-save")
                    .small()
                    .primary()
                    .label("Save")
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            ))
            .into_any_element()
    }

    fn fields(
        &self,
        projects: &[Project],
        programs: &[String],
        cx: &mut Context<Page>,
    ) -> Vec<gpui_kit::AnyElement> {
        let project_kind = projects
            .iter()
            .find(|project| project.id == self.project)
            .map_or(ProjectKind::Standard, |project| project.kind);
        let agent = acp_command(self.program.read(cx).value().trim()).is_some();
        let link = if self.link == Link::Acp {
            "Chat"
        } else {
            "Terminal"
        };
        let folder = match &self.folder {
            Folder::Project => "Project folder",
            Folder::Worktree => "New worktree",
            Folder::Personal => "Personal folder",
            Folder::Thread(_) => "This thread's folder",
            Folder::Kept(spec) => super::environment_label(spec),
        };
        let kind = match self.kind {
            Kind::Every => "Every N minutes",
            Kind::Daily => "Every day at a time",
            Kind::Weekdays => "Every weekday at a time",
            Kind::Cron => "Cron expression",
            Kind::Once => "Once, in N minutes",
        };
        let mut rows = vec![
            field("automation-name", "Name", &self.name, cx).into_any_element(),
            section("Text to send", cx)
                .child(control(
                    "automation-text",
                    Facts {
                        role: Role::TextInput,
                        focus: Some(self.text.read(cx).focus_handle(cx)),
                        value: Some(SharedString::from(self.text.read(cx).value().to_string())),
                        ..Facts::button("Text to send")
                    },
                    Textarea::new(&self.text).small().min_h(px(64.)),
                ))
                .into_any_element(),
            field("automation-program", "Program", &self.program, cx).into_any_element(),
        ];
        if !programs.is_empty() {
            rows.push(
                caption(&format!("Installed: {}", program_options(programs)), cx)
                    .into_any_element(),
            );
        }
        let run_as = section("Run as", cx)
            .child(field_choice(
                "automation-link",
                link.to_owned(),
                &self.link_focus,
                link_menu(cx, self.link),
            ))
            .into_any_element();
        let options = field("automation-options", "Options", &self.options, cx).into_any_element();
        if agent {
            rows.push(pair(run_as, options, cx));
        }
        let kind_control = section("Runs", cx)
            .child(field_choice(
                "automation-when-kind",
                kind.to_owned(),
                &self.kind_focus,
                kind_menu(cx, self.kind),
            ))
            .into_any_element();
        let when =
            field("automation-when", when_label(self.kind), &self.when, cx).into_any_element();
        rows.push(pair(kind_control, when, cx));
        let folder_control = section("Folder", cx)
            .child(field_choice(
                "automation-folder",
                folder.to_owned(),
                &self.folder_focus,
                folder_menu(cx, self.folder.clone(), self.thread.clone(), project_kind),
            ))
            .into_any_element();
        // An edit keeps the automation's project, so the menu would have nothing to change.
        if self.editing.is_some() {
            rows.push(folder_control);
        } else {
            let project_control = section("Project", cx)
                .child(field_choice(
                    "automation-project",
                    project_name(projects, &self.project),
                    &self.project_focus,
                    project_menu(cx, projects, self.project.clone()),
                ))
                .into_any_element();
            rows.push(pair(folder_control, project_control, cx));
        }
        rows
    }
}

// A choice the form can focus and the page can scroll into view: the button keeps its own
// Tab stop, and the wrapper reports the focus so `focused_id` can name the field.
fn field_choice(
    id: &'static str,
    shown: String,
    focus: &FocusHandle,
    menu: impl Fn(
        gpui_kit::component::menu::PopupMenu,
        &mut Window,
        &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu
    + 'static,
) -> AnyElement {
    control(
        id,
        Facts {
            value: Some(shown.clone().into()),
            focus: Some(focus.clone()),
            ..Facts::button(shown.clone())
        },
        Button::new(ElementId::Name(format!("button-{id}").into()))
            .small()
            .outline()
            .h(px(CONTROL_HEIGHT))
            .label(shown)
            .dropdown_caret(true)
            .dropdown_menu(menu),
    )
    .into_any_element()
}

// Two fields side by side, so the form's fields and its Save fit one window.
fn pair(
    left: gpui_kit::AnyElement,
    right: gpui_kit::AnyElement,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    let cell =
        |child: gpui_kit::AnyElement| div().flex_1().min_w_0().child(child).into_any_element();
    h_flex()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_start()
        .child(cell(left))
        .child(cell(right))
        .into_any_element()
}

fn caption(text: &str, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .type_small(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn section(label: &str, cx: &gpui_kit::App) -> gpui_kit::Div {
    v_flex()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(caption(label, cx))
}

fn field(
    id: &'static str,
    label: &str,
    state: &Entity<InputState>,
    cx: &mut Context<Page>,
) -> impl IntoElement {
    section(label, cx).child(
        control(
            id,
            Facts::input(label, state, cx),
            div().flex().h(px(CONTROL_HEIGHT)).child(
                Input::new(state)
                    .text_size(px(crate::theme::type_body(cx)))
                    .small(),
            ),
        )
        .w_full(),
    )
}

mod parts;

pub(in crate::kagan) use parts::project_name;
