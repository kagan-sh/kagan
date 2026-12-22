use gpui::{Entity, FocusHandle, Subscription};
use kg_domain::EnvironmentSpec;
use kg_domain::{Automation, AutomationId, EnvironmentId, Link, ProjectId};
use kg_kit::component::input::{InputState, TextareaState};

#[derive(Clone, Copy)]
pub(in crate::kagan::automations) enum Picked {
    Hour(u8),
    Minute(u8),
}

// The page's own modules open its fields: `op` reads them to build the op, and the sentence draws
// them; nothing outside `automations` reaches them.
pub(in crate::kagan::automations) struct Draft {
    pub(in crate::kagan) editing: Option<AutomationId>,
    pub(in crate::kagan::automations) project: ProjectId,
    pub(in crate::kagan::automations) name: Entity<InputState>,
    pub(in crate::kagan::automations) text: Entity<TextareaState>,
    pub(in crate::kagan::automations) value: Entity<InputState>,
    pub(in crate::kagan::automations) program: Entity<InputState>,
    pub(in crate::kagan::automations) options: Entity<InputState>,
    pub(in crate::kagan::automations) kind: Kind,
    pub(in crate::kagan::automations) seeded: Option<(Kind, String)>,
    pub(in crate::kagan::automations) origin: Option<Automation>,
    pub(in crate::kagan::automations) link: Link,
    pub(in crate::kagan::automations) folder: Folder,
    pub(in crate::kagan::automations) thread: Option<EnvironmentId>,
    pub(in crate::kagan::automations) custom: bool,
    pub(in crate::kagan::automations) program_seeded: bool,
    pub(super) half: Option<Picked>,
    pub(in crate::kagan::automations) kind_focus: FocusHandle,
    pub(in crate::kagan::automations) hour_focus: FocusHandle,
    pub(in crate::kagan::automations) minute_focus: FocusHandle,
    pub(in crate::kagan::automations) minutes_focus: FocusHandle,
    pub(in crate::kagan::automations) program_focus: FocusHandle,
    pub(in crate::kagan::automations) program_pick_focus: FocusHandle,
    pub(in crate::kagan::automations) folder_focus: FocusHandle,
    pub(in crate::kagan::automations) link_focus: FocusHandle,
    pub(in crate::kagan::automations) project_focus: FocusHandle,
    pub(in crate::kagan::automations) save_focus: FocusHandle,
    pub(in crate::kagan::automations) cancel_focus: FocusHandle,
    pub(in crate::kagan::automations) back_focus: FocusHandle,
    pub(in crate::kagan::automations) runs_focus: FocusHandle,
    pub(in crate::kagan::automations) switch_focus: FocusHandle,
    pub(in crate::kagan::automations) menu_focus: FocusHandle,
    pub(super) watch: Vec<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::kagan::automations) enum Kind {
    Every,
    Daily,
    Weekdays,
    Cron,
    Once,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::kagan::automations) enum Folder {
    Project,
    Worktree,
    Personal,
    Thread(EnvironmentId),
    Kept(EnvironmentSpec),
}
