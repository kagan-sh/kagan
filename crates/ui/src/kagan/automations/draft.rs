//! The editable automation: the words of one sentence, the text under it, and the op they name.
//!
//! One draft serves viewing, editing and creating. The sentence is always editable, and the page
//! shows Save once the draft differs from what is stored.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, Subscription, Window,
};
use kg_core::Workspace;
use kg_domain::{
    Automation, AutomationId, AutomationOp, AutomationTime, Clock, Cron, EnvironmentId,
    INTERVAL_MAX, Link, Op, OptionChoice, Project, ProjectId, Timestamp, acp_command,
};

use super::Page;
use super::words::{Folder, Kind, Missing};

/// The one time flag the draft names, as `AutomationOp` spreads it.
#[derive(Default)]
struct TimeFlags {
    every: Option<u16>,
    daily: Option<Clock>,
    weekdays: Option<Clock>,
    cron: Option<String>,
    in_minutes: Option<u16>,
}

/// The fields a draft opens with: a new automation, an edited one, or a thread's setup.
pub(super) struct Opening<'a> {
    pub name: &'a str,
    pub text: &'a str,
    pub program: String,
    pub options: String,
    pub link: Link,
    pub folder: Folder,
    pub kind: Kind,
    pub value: String,
    pub thread: Option<EnvironmentId>,
    pub editing: Option<AutomationId>,
    /// The stored time, so an edit that leaves the time alone keeps a one-time instant.
    pub stored: Option<AutomationTime>,
}

pub(super) struct Draft {
    editing: Option<AutomationId>,
    project: ProjectId,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    value: Entity<InputState>,
    program: Entity<InputState>,
    options: Entity<InputState>,
    kind: Kind,
    /// The kind and the value the draft opened with, so an untouched time keeps its instant.
    seeded: Option<(Kind, String)>,
    stored: Option<AutomationTime>,
    link: Link,
    folder: Folder,
    thread: Option<EnvironmentId>,
    /// Whether the sentence shows the program line itself, for a line no installed program has.
    custom: bool,
    kind_focus: FocusHandle,
    program_focus: FocusHandle,
    folder_focus: FocusHandle,
    link_focus: FocusHandle,
    project_focus: FocusHandle,
    /// Every write marks the draft changed, so the page shows Save only with something to keep.
    changed: bool,
    watch: Vec<Subscription>,
}

impl Draft {
    /// A new automation for `project`, its sentence waiting for a time.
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
        Self::open(
            project,
            Opening {
                name: "",
                text: "",
                program,
                options: String::new(),
                link,
                folder: Folder::Project,
                kind: Kind::Daily,
                value: String::new(),
                thread: None,
                editing: None,
                stored: None,
            },
            window,
            cx,
        )
    }

    /// An automation being changed, from the sentence it stored.
    pub(super) fn from(
        project: &Project,
        automation: &Automation,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let now = Workspace::global(cx).read(cx).clock_now(cx);
        let (kind, value) = time_choice(&automation.time, now);
        Self::open(
            project,
            Opening {
                name: &automation.name,
                text: &automation.body,
                program: automation.program.clone(),
                options: options_text(&automation.options),
                link: automation.link,
                folder: Folder::from_spec(&automation.environment),
                kind,
                value,
                thread: None,
                editing: Some(automation.id.clone()),
                stored: Some(automation.time.clone()),
            },
            window,
            cx,
        )
    }

    /// A new automation from a thread's own setup, as its menu starts one.
    pub(super) fn seeded(
        project: &Project,
        program: String,
        link: Link,
        thread: Option<EnvironmentId>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let folder = thread.clone().map_or(Folder::Project, Folder::Thread);
        Self::open(
            project,
            Opening {
                name,
                text: "",
                program,
                options: String::new(),
                link,
                folder,
                kind: Kind::Daily,
                value: String::new(),
                thread,
                editing: None,
                stored: None,
            },
            window,
            cx,
        )
    }

    fn open(
        project: &Project,
        opening: Opening<'_>,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let Opening {
            name,
            text,
            program,
            options,
            link,
            folder,
            kind,
            value,
            thread,
            editing,
            stored,
        } = opening;
        let name = field(name, "Name", window, cx);
        let program = field(&program, "claude --model opus", window, cx);
        let options = field(&options, "options", window, cx);
        let seeded = (kind, value.clone());
        let value = field(&value, "", window, cx);
        let text = textarea(text, window, cx);
        let mut draft = Self {
            editing,
            project: project.id.clone(),
            name: name.clone(),
            text: text.clone(),
            value: value.clone(),
            program: program.clone(),
            options: options.clone(),
            kind,
            seeded: Some(seeded),
            stored,
            link,
            folder,
            thread,
            custom: false,
            kind_focus: cx.focus_handle(),
            program_focus: cx.focus_handle(),
            folder_focus: cx.focus_handle(),
            link_focus: cx.focus_handle(),
            project_focus: cx.focus_handle(),
            changed: false,
            watch: Vec::new(),
        };
        for state in [&name, &value, &program, &options] {
            draft.watch(state, window, cx);
        }
        draft.watch(&text, window, cx);
        draft
    }

    // The bracket words and the page's Save read the fields on every render, so a typed value
    // repaints the page.
    fn watch(
        &mut self,
        state: &Entity<impl gpui_kit::EventEmitter<InputEvent>>,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) {
        self.watch.push(
            cx.subscribe_in(state, window, |this, _, _: &InputEvent, _, cx| {
                if let Some(open) = &mut this.open {
                    open.edit.changed = true;
                }
                cx.notify();
            }),
        );
    }

    /// Whether the draft differs from what is stored.
    pub(super) fn changed(&self) -> bool {
        self.changed
    }

    /// A save keeps the sentence's fields where they are and marks them stored.
    pub(super) fn keep(&mut self, automation: &Automation, cx: &gpui_kit::App) {
        self.editing = Some(automation.id.clone());
        self.stored = Some(automation.time.clone());
        self.seeded = Some((self.kind, self.value.read(cx).value().trim().to_owned()));
        self.changed = false;
    }

    /// The automation this draft edits, if it edits one.
    pub(super) fn editing(&self) -> Option<&AutomationId> {
        self.editing.as_ref()
    }

    pub(super) fn project(&self) -> &ProjectId {
        &self.project
    }

    pub(super) fn set_project(&mut self, project: ProjectId) {
        self.project = project;
        self.changed = true;
    }

    pub(super) fn name(&self) -> &Entity<InputState> {
        &self.name
    }

    pub(super) fn text(&self) -> &Entity<TextareaState> {
        &self.text
    }

    pub(super) fn value(&self) -> &Entity<InputState> {
        &self.value
    }

    pub(super) fn program(&self) -> &Entity<InputState> {
        &self.program
    }

    pub(super) fn options(&self) -> &Entity<InputState> {
        &self.options
    }

    pub(super) fn kind(&self) -> Kind {
        self.kind
    }

    pub(super) fn link(&self) -> Link {
        self.link
    }

    pub(super) fn folder(&self) -> &Folder {
        &self.folder
    }

    pub(super) fn thread(&self) -> Option<EnvironmentId> {
        self.thread.clone()
    }

    /// The first bracket, where a new automation's sentence waits for its time.
    pub(super) fn value_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.value.read(cx).focus_handle(cx)
    }

    /// One bracket's own Tab stop, so the keyboard reaches it and the page knows it did.
    pub(super) fn kind_focus(&self) -> FocusHandle {
        self.kind_focus.clone()
    }

    pub(super) fn program_focus(&self) -> FocusHandle {
        self.program_focus.clone()
    }

    pub(super) fn folder_focus(&self) -> FocusHandle {
        self.folder_focus.clone()
    }

    pub(super) fn link_focus(&self) -> FocusHandle {
        self.link_focus.clone()
    }

    pub(super) fn project_focus(&self) -> FocusHandle {
        self.project_focus.clone()
    }

    pub(super) fn custom(&self) -> bool {
        self.custom
    }

    /// A program line of its own, typed in the sentence rather than picked from the installed list.
    pub(super) fn set_custom(&mut self, custom: bool) {
        self.custom = custom;
        self.changed = true;
    }

    pub(super) fn program_line_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.program.read(cx).focus_handle(cx)
    }

    pub(super) fn name_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    pub(super) fn set_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Page>) {
        self.kind = kind;
        let value = match kind {
            Kind::Every | Kind::Once => "60",
            Kind::Daily | Kind::Weekdays => "09:00",
            Kind::Cron => "0 9 * * 1-5",
        };
        self.value
            .update(cx, |state, cx| state.set_value(value, window, cx));
        self.changed = true;
    }

    pub(super) fn set_link(&mut self, link: Link) {
        self.link = link;
        self.changed = true;
    }

    pub(super) fn set_folder(&mut self, folder: Folder) {
        self.folder = folder;
        self.changed = true;
    }

    /// The op the sentence names, or the first word it is still missing.
    pub(super) fn op(&self, cx: &gpui_kit::App) -> Result<Op, Missing> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err(Missing::Name);
        }
        let flags = self.time_flags(cx)?;
        let program = self.program.read(cx).value().trim().to_owned();
        if program.is_empty() {
            return Err(Missing::Program);
        }
        let body = self.text.read(cx).value().to_string();
        if body.trim().is_empty() {
            return Err(Missing::Text);
        }
        let agent = acp_command(&program).is_some();
        let options = if agent {
            option_choices(self.options.read(cx).value().as_ref())?
        } else {
            Vec::new()
        };
        let link = if agent { self.link } else { Link::Terminal };
        let environment = self.folder.spec();
        Ok(match &self.editing {
            Some(id) => Op::Automation(AutomationOp::Update {
                id: id.clone(),
                name: Some(name),
                text: Some(body),
                program: Some(program),
                every: flags.every,
                daily: flags.daily,
                weekdays: flags.weekdays,
                cron: flags.cron,
                in_minutes: flags.in_minutes,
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
                every: flags.every,
                daily: flags.daily,
                weekdays: flags.weekdays,
                cron: flags.cron,
                in_minutes: flags.in_minutes,
                environment,
                options,
            }),
        })
    }

    /// The sentence's missing word, when it has one.
    pub(super) fn missing(&self, cx: &gpui_kit::App) -> Option<Missing> {
        self.op(cx).err()
    }

    fn time_flags(&self, cx: &gpui_kit::App) -> Result<TimeFlags, Missing> {
        let text = self.value.read(cx).value().trim().to_owned();
        if self
            .seeded
            .as_ref()
            .is_some_and(|(kind, seeded)| *kind == self.kind && *seeded == text)
            && self.stored.is_some()
        {
            return Ok(TimeFlags::default());
        }
        if text.is_empty() {
            return Err(Missing::Time);
        }
        Ok(match self.kind {
            Kind::Every => TimeFlags {
                every: Some(minutes(&text)?),
                ..TimeFlags::default()
            },
            Kind::Once => TimeFlags {
                in_minutes: Some(minutes(&text)?),
                ..TimeFlags::default()
            },
            Kind::Daily => TimeFlags {
                daily: Some(clock(&text)?),
                ..TimeFlags::default()
            },
            Kind::Weekdays => TimeFlags {
                weekdays: Some(clock(&text)?),
                ..TimeFlags::default()
            },
            Kind::Cron => {
                Cron::parse(&text).map_err(|_| Missing::Time)?;
                TimeFlags {
                    cron: Some(text),
                    ..TimeFlags::default()
                }
            }
        })
    }
}

fn field(
    value: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let placeholder = placeholder.to_owned();
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        if !value.is_empty() {
            state.set_value(value, window, cx);
        }
        state
    })
}

fn textarea(value: &str, window: &mut Window, cx: &mut Context<Page>) -> Entity<TextareaState> {
    let value = value.to_owned();
    cx.new(|cx| {
        let mut state = TextareaState::new(window, cx).auto_grow(3, 8);
        if !value.is_empty() {
            state.set_value(value, window, cx);
        }
        state
    })
}

fn default_link(program: &str) -> Link {
    if acp_command(program.trim()).is_some() {
        Link::Acp
    } else {
        Link::Terminal
    }
}

fn options_text(options: &[OptionChoice]) -> String {
    options
        .iter()
        .map(|option| format!("{}={}", option.id, option.value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn minutes(text: &str) -> Result<u16, Missing> {
    let value: u16 = text.trim().parse().map_err(|_| Missing::Time)?;
    if (1..=INTERVAL_MAX).contains(&value) {
        Ok(value)
    } else {
        Err(Missing::Time)
    }
}

fn clock(text: &str) -> Result<Clock, Missing> {
    text.trim().parse().map_err(|_| Missing::Time)
}

fn option_choices(text: &str) -> Result<Vec<OptionChoice>, Missing> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (id, value) = part.split_once('=').ok_or(Missing::Options)?;
            let (id, value) = (id.trim(), value.trim());
            if id.is_empty() || value.is_empty() {
                return Err(Missing::Options);
            }
            Ok(OptionChoice {
                id: id.to_owned(),
                value: value.to_owned(),
            })
        })
        .collect()
}

/// The kind and value a stored time reads as, so the sentence opens where the automation is.
pub(super) fn time_choice(time: &AutomationTime, now: Timestamp) -> (Kind, String) {
    match time {
        AutomationTime::Every { minutes } => (Kind::Every, minutes.to_string()),
        AutomationTime::Daily { hour, minute } => (
            Kind::Daily,
            Clock {
                hour: *hour,
                minute: *minute,
            }
            .to_string(),
        ),
        AutomationTime::Weekdays { hour, minute } => (
            Kind::Weekdays,
            Clock {
                hour: *hour,
                minute: *minute,
            }
            .to_string(),
        ),
        AutomationTime::Cron { expression } => (Kind::Cron, expression.clone()),
        AutomationTime::Once { at } => {
            // How long is left, so leaving the field alone keeps the stored instant exactly.
            let left = (at.0 - now.0).max(0);
            let minutes = (left + 59_999) / 60_000;
            (
                Kind::Once,
                minutes.clamp(1, i64::from(INTERVAL_MAX)).to_string(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::option_choices;

    #[test]
    fn a_typed_option_pair_reads_as_an_id_and_a_value() {
        let options = option_choices("model=opus, effort=high").unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[1].id, "effort");
        assert_eq!(options[1].value, "high");
    }

    #[test]
    fn an_option_without_a_value_is_refused() {
        assert!(option_choices("model").is_err());
        assert!(option_choices("=opus").is_err());
    }
}
