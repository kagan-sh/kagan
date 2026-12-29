use gpui::actions;
use gpui::{Entity, Subscription, Task};
use kg_domain::{ProjectId, Skill, SkillSource, SkillTemplate};
use kg_kit::component::input::{InputState, TextareaState};
use std::path::PathBuf;

pub(in crate::kagan) struct Page {
    pub(in crate::kagan) frame: crate::ui_observe::FrameBounds,
    pub(super) project: Option<ProjectId>,
    pub(super) listing: Option<Vec<Skill>>,
    pub(super) errors: Vec<String>,
    pub(super) notice: Option<String>,
    pub(in crate::kagan) query: Entity<InputState>,
    pub(super) filter: Option<SkillSource>,
    pub(super) sort: Sort,
    pub(super) descending: bool,
    pub(super) template: SkillTemplate,
    pub(super) save: Save,
    pub(super) selected: Option<Shown>,
    pub(super) editor: Option<Entity<TextareaState>>,
    // The SKILL.md text the editor was opened on; Save refuses if the file changed since.
    pub(super) expected: String,
    pub(super) new: Option<New>,
    // Typing in the new-skill box clears the error from the last Create.
    pub(super) new_watch: Option<Subscription>,
    pub(super) confirming: bool,
    pub(super) list_task: Option<Task<()>>,
    pub(super) detail_task: Option<Task<()>>,
    // A render cannot move the keyboard; it hands the frame after to the control named here.
    pub(super) land: Option<Land>,
    pub(in crate::kagan) _watch: Subscription,
}

// The control the frame after a render gives the keyboard to, when the one that held it is gone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Land {
    // The detail's `Skills` back link.
    Back,
    // The question's safe answer, first in its row.
    ConfirmCancel,
    // The `Delete` the question opened from, or the one left after it fails.
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum Sort {
    Name,
    Source,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum Save {
    Yours,
    Project,
}

pub(in crate::kagan) struct Open {
    pub(in crate::kagan) page: Entity<Page>,
    pub(super) _fork: Subscription,
    pub(super) _build: Subscription,
    pub(super) _leave: Subscription,
}

pub(in crate::kagan) struct Shown {
    pub(super) skill: Skill,
    pub(super) body: String,
    pub(super) files: Vec<PathBuf>,
    pub(super) text: String,
}

// The one new-skill row on screen: the agent's, or the blank file's.
#[derive(Clone)]
pub(super) enum New {
    Ask(Entity<InputState>),
    Blank(Entity<InputState>),
}

pub(super) fn source_label(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Bundled => "Built in",
        SkillSource::Plugin => "Plugin",
        SkillSource::User => "Yours",
        SkillSource::Project => "Project",
    }
}

pub(in crate::kagan) const ROW_CONTEXT: &str = "SkillRow";

actions!(skills, [Back, OpenRow]);

// The page's header Close: leaving the page is not one of `back`'s layers.
pub(crate) struct LeaveSkills;
