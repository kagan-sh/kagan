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
    Automation, AutomationId, AutomationTime, Clock, EnvironmentId, INTERVAL_MAX, Link,
    OptionChoice, Project, ProjectId, Timestamp, acp_command,
};

use super::Page;
use super::words::{Folder, Kind, Missing};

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
    /// The stored automation, so an edit that leaves a field alone keeps its value and "changed"
    /// has something to be read against.
    pub origin: Option<&'a Automation>,
}

/// One part of a clock picked on its own, while the other part is still unpicked.
#[derive(Clone, Copy)]
pub(super) enum Picked {
    Hour(u8),
    Minute(u8),
}

// The page's own modules open its fields: `op` reads them to build the op, and the sentence draws
// them; nothing outside `automations` reaches them.
pub(super) struct Draft {
    pub(super) editing: Option<AutomationId>,
    pub(super) project: ProjectId,
    pub(super) name: Entity<InputState>,
    pub(super) text: Entity<TextareaState>,
    pub(super) value: Entity<InputState>,
    pub(super) program: Entity<InputState>,
    pub(super) options: Entity<InputState>,
    pub(super) kind: Kind,
    /// The kind and the value the draft opened with, so an untouched time keeps its instant and
    /// an edit put back the way it was reads as unchanged.
    pub(super) seeded: Option<(Kind, String)>,
    /// What is stored, so "changed" is read from the fields rather than remembered beside them.
    pub(super) origin: Option<Automation>,
    pub(super) link: Link,
    pub(super) folder: Folder,
    thread: Option<EnvironmentId>,
    /// Whether the sentence shows the program line itself, for a line no installed program has.
    custom: bool,
    /// Whether the draft has named a program yet, so the first installed one is offered once.
    program_seeded: bool,
    /// The one clock part picked while the other is not, so the time is not whole yet.
    half: Option<Picked>,
    kind_focus: FocusHandle,
    hour_focus: FocusHandle,
    minute_focus: FocusHandle,
    minutes_focus: FocusHandle,
    program_focus: FocusHandle,
    program_pick_focus: FocusHandle,
    folder_focus: FocusHandle,
    link_focus: FocusHandle,
    project_focus: FocusHandle,
    save_focus: FocusHandle,
    cancel_focus: FocusHandle,
    back_focus: FocusHandle,
    runs_focus: FocusHandle,
    switch_focus: FocusHandle,
    menu_focus: FocusHandle,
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
                origin: None,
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
                origin: Some(automation),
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
                origin: None,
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
            origin,
        } = opening;
        let seeded = (kind, value.clone());
        let origin = origin.cloned();
        let name = field(name, "Name", window, cx);
        let program_seeded = !program.trim().is_empty();
        let program = field(&program, "claude --model opus", window, cx);
        let options = field(&options, "options", window, cx);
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
            origin,
            link,
            folder,
            thread,
            custom: false,
            program_seeded,
            half: None,
            kind_focus: cx.focus_handle(),
            hour_focus: cx.focus_handle(),
            minute_focus: cx.focus_handle(),
            minutes_focus: cx.focus_handle(),
            program_focus: cx.focus_handle(),
            program_pick_focus: cx.focus_handle(),
            folder_focus: cx.focus_handle(),
            link_focus: cx.focus_handle(),
            project_focus: cx.focus_handle(),
            save_focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle(),
            back_focus: cx.focus_handle(),
            runs_focus: cx.focus_handle(),
            switch_focus: cx.focus_handle(),
            menu_focus: cx.focus_handle(),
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
        self.watch
            .push(cx.subscribe_in(state, window, |_, _, _: &InputEvent, _, cx| cx.notify()));
    }

    /// Whether the draft differs from what is stored: read from the fields, so putting an edit
    /// back the way it was takes Save away again.
    pub(super) fn changed(&self, cx: &gpui_kit::App) -> bool {
        let Some(origin) = &self.origin else {
            return true;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        let text = self.text.read(cx).value().to_string();
        let program = self.program.read(cx).value().trim().to_owned();
        let options = self.options.read(cx).value().trim().to_owned();
        let time = self
            .seeded
            .as_ref()
            .is_some_and(|(kind, value)| *kind != self.kind || *value != self.value_text(cx));
        name != origin.name
            || text != origin.body
            || program != origin.program
            || options != options_text(&origin.options)
            || self.effective_link(&program) != origin.link
            || self.folder.spec() != origin.environment
            || time
    }

    /// A save keeps the sentence's fields where they are and marks them stored.
    pub(super) fn keep(&mut self, automation: &Automation, cx: &gpui_kit::App) {
        self.editing = Some(automation.id.clone());
        self.seeded = Some((self.kind, self.value_text(cx)));
        self.origin = Some(automation.clone());
    }

    fn value_text(&self, cx: &gpui_kit::App) -> String {
        self.value.read(cx).value().trim().to_owned()
    }

    // The link a save would write: a terminal program always runs in a terminal.
    fn effective_link(&self, program: &str) -> Link {
        if acp_command(program).is_some() {
            self.link
        } else {
            Link::Terminal
        }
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

    /// The agent's options field's own words, when what is typed there is not `id=value`.
    /// One bracket's own Tab stop, so the keyboard reaches it and the page knows it did.
    pub(super) fn kind_focus(&self) -> FocusHandle {
        self.kind_focus.clone()
    }

    pub(super) fn hour_focus(&self) -> FocusHandle {
        self.hour_focus.clone()
    }

    pub(super) fn minute_focus(&self) -> FocusHandle {
        self.minute_focus.clone()
    }

    pub(super) fn minutes_focus(&self) -> FocusHandle {
        self.minutes_focus.clone()
    }

    /// The hour and the minute the draft holds: from the whole time, or the one part picked alone.
    pub(super) fn held(&self, cx: &gpui_kit::App) -> (Option<u8>, Option<u8>) {
        match (self.clock(cx), self.half) {
            (Some(clock), _) => (Some(clock.hour), Some(clock.minute)),
            (None, Some(Picked::Hour(hour))) => (Some(hour), None),
            (None, Some(Picked::Minute(minute))) => (None, Some(minute)),
            (None, None) => (None, None),
        }
    }

    fn clock(&self, cx: &gpui_kit::App) -> Option<Clock> {
        self.value_text(cx).parse().ok()
    }

    /// The minutes the time holds, or `None` while a new draft has not picked a span yet.
    pub(super) fn minutes(&self, cx: &gpui_kit::App) -> Option<u16> {
        self.value_text(cx).parse().ok()
    }

    /// Picks one part. The time is whole, and written, once both parts are picked; until then the
    /// part picked alone waits here and the time stays empty, so Create waits too.
    pub(super) fn pick_clock(
        &mut self,
        picked: Picked,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) {
        let (hour, minute) = self.held(cx);
        let (hour, minute) = match picked {
            Picked::Hour(hour) => (Some(hour), minute),
            Picked::Minute(minute) => (hour, Some(minute)),
        };
        let text = match (hour, minute) {
            (Some(hour), Some(minute)) => {
                self.half = None;
                Clock { hour, minute }.to_string()
            }
            _ => {
                self.half = Some(picked);
                String::new()
            }
        };
        self.value
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    pub(super) fn set_minutes(
        &mut self,
        minutes: u16,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) {
        self.value.update(cx, |state, cx| {
            state.set_value(minutes.to_string(), window, cx);
        });
    }

    pub(super) fn program_focus(&self) -> FocusHandle {
        self.program_focus.clone()
    }

    pub(super) fn program_pick_focus(&self) -> FocusHandle {
        self.program_pick_focus.clone()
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

    pub(super) fn program_seeded(&self, cx: &gpui_kit::App) -> bool {
        self.program_seeded || !self.program.read(cx).value().trim().is_empty()
    }

    pub(super) fn mark_program_seeded(&mut self) {
        self.program_seeded = true;
    }

    pub(super) fn save_focus(&self) -> FocusHandle {
        self.save_focus.clone()
    }

    pub(super) fn cancel_focus(&self) -> FocusHandle {
        self.cancel_focus.clone()
    }

    pub(super) fn back_focus(&self) -> FocusHandle {
        self.back_focus.clone()
    }

    pub(super) fn runs_focus(&self) -> FocusHandle {
        self.runs_focus.clone()
    }

    pub(super) fn switch_focus(&self) -> FocusHandle {
        self.switch_focus.clone()
    }

    pub(super) fn menu_focus(&self) -> FocusHandle {
        self.menu_focus.clone()
    }

    pub(super) fn options_problem(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        super::op::option_choices(self.options.read(cx).value().as_ref())
            .err()
            .map(Missing::words)
    }

    /// A program line of its own, typed in the sentence rather than picked from the installed list.
    pub(super) fn set_custom(&mut self, custom: bool) {
        self.custom = custom;
    }

    pub(super) fn program_line_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.program.read(cx).focus_handle(cx)
    }

    pub(super) fn name_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    pub(super) fn options_focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.options.read(cx).focus_handle(cx)
    }

    pub(super) fn set_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Page>) {
        if kind == self.kind {
            return;
        }
        self.kind = kind;
        self.half = None;
        let value = match kind {
            Kind::Every | Kind::Once => "60",
            Kind::Daily | Kind::Weekdays => "",
            Kind::Cron => "0 9 * * 1-5",
        };
        self.value
            .update(cx, |state, cx| state.set_value(value, window, cx));
    }

    pub(super) fn set_link(&mut self, link: Link) {
        self.link = link;
    }

    pub(super) fn set_folder(&mut self, folder: Folder) {
        self.folder = folder;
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
