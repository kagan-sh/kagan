use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{AppContext as _, Context, Entity, FocusHandle, Subscription, Window};
use kg_core::Workspace;
use kg_domain::{
    Automation, AutomationId, AutomationTime, Clock, EnvironmentId, INTERVAL_MAX, Link,
    OptionChoice, Project, ProjectId, Timestamp,
};

use super::Page;
use super::words::{Folder, Kind, Missing};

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
    pub origin: Option<&'a Automation>,
}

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
    pub(super) seeded: Option<(Kind, String)>,
    pub(super) origin: Option<Automation>,
    pub(super) link: Link,
    pub(super) folder: Folder,
    pub(super) thread: Option<EnvironmentId>,
    pub(super) custom: bool,
    pub(super) program_seeded: bool,
    half: Option<Picked>,
    pub(super) kind_focus: FocusHandle,
    pub(super) hour_focus: FocusHandle,
    pub(super) minute_focus: FocusHandle,
    pub(super) minutes_focus: FocusHandle,
    pub(super) program_focus: FocusHandle,
    pub(super) program_pick_focus: FocusHandle,
    pub(super) folder_focus: FocusHandle,
    pub(super) link_focus: FocusHandle,
    pub(super) project_focus: FocusHandle,
    pub(super) save_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) back_focus: FocusHandle,
    pub(super) runs_focus: FocusHandle,
    pub(super) switch_focus: FocusHandle,
    pub(super) menu_focus: FocusHandle,
    watch: Vec<Subscription>,
}

impl Draft {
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
        let link = default_link(&program, cx);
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
            || self.effective_link(&program, cx) != origin.link
            || self.folder.spec() != origin.environment
            || time
    }

    pub(super) fn keep(&mut self, automation: &Automation, cx: &gpui_kit::App) {
        self.editing = Some(automation.id.clone());
        self.seeded = Some((self.kind, self.value_text(cx)));
        self.origin = Some(automation.clone());
    }

    fn value_text(&self, cx: &gpui_kit::App) -> String {
        self.value.read(cx).value().trim().to_owned()
    }

    // The link a save would write: a terminal program always runs in a terminal.
    fn effective_link(&self, program: &str, cx: &gpui_kit::App) -> Link {
        if crate::kagan::picker::mark::is_acp_program(program, cx) {
            self.link
        } else {
            Link::Terminal
        }
    }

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

    pub(super) fn minutes(&self, cx: &gpui_kit::App) -> Option<u16> {
        self.value_text(cx).parse().ok()
    }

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
        let text = if let (Some(hour), Some(minute)) = (hour, minute) {
            self.half = None;
            Clock { hour, minute }.to_string()
        } else {
            self.half = Some(picked);
            String::new()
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

    pub(super) fn program_seeded(&self, cx: &gpui_kit::App) -> bool {
        self.program_seeded || !self.program.read(cx).value().trim().is_empty()
    }

    pub(super) fn options_problem(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        super::op::option_choices(self.options.read(cx).value().as_ref())
            .err()
            .map(Missing::words)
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

fn default_link(program: &str, cx: &gpui_kit::App) -> Link {
    if crate::kagan::picker::mark::is_acp_program(program.trim(), cx) {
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
