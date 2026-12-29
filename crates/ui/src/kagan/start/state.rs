use crate::kagan::project_picker::ProjectPicker;
use gpui::{Entity, FocusHandle, Subscription, Task};
use kg_domain::{BranchList, EnvironmentId, OpError, PinnedSetup, ProjectId, ThreadId};
use kg_kit::component::input::InputState;
use kg_kit::component::input::TextareaState;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::kagan) enum BranchPick {
    #[default]
    Current,
    Named(String),
    NewFrom(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::kagan) enum ProjectIntent {
    #[default]
    Current,
    New,
    Checkout,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Panel {
    #[default]
    Closed,
    Open,
}

// The form's rest, folded into one sentence until the person asks for its controls.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::kagan) enum Fold {
    #[default]
    Closed,
    Open,
}

#[derive(Default)]
pub(super) enum Branches {
    #[default]
    Loading,
    Loaded(BranchList),
    Failed(String),
}

// A new thread that runs in the folder of an ended thread. Its folder is not chosen here.
#[derive(Clone)]
pub(in crate::kagan) struct Reuse {
    pub(super) project: ProjectId,
    pub(super) thread: ThreadId,
    pub(super) environment: EnvironmentId,
    pub(super) title: String,
    pub(super) name: String,
    pub(super) shown: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum FolderUse {
    #[default]
    Free,
    Busy,
}

#[derive(Default)]
pub(in crate::kagan) struct StartState {
    pub(super) reuse: Option<Reuse>,
    // The thread that was shown when the screen opened, so Escape returns to it.
    pub(in crate::kagan) return_to: Option<ThreadId>,
    pub(in crate::kagan) link: Option<kg_domain::Link>,
    // The data folder's worktrees, as the line under "Runs in" shows it. Set once when the screen opens.
    pub(in crate::kagan) worktree_root: String,
    pub(super) folder: Option<StartFolder>,
    pub(in crate::kagan) pick: BranchPick,
    pub(in crate::kagan) intent: ProjectIntent,
    pub(super) panel: Panel,
    pub(super) fold: Fold,
    // The thread's own name, typed first. Empty keeps the program's name.
    pub(in crate::kagan) title: Option<Entity<InputState>>,
    pub(in crate::kagan) title_watch: Option<Subscription>,
    pub(in crate::kagan) branch_focus: Option<FocusHandle>,
    pub(in crate::kagan) segments_focus: Option<FocusHandle>,
    pub(in crate::kagan) form_focus: Option<FocusHandle>,
    pub(in crate::kagan) project_focus: Option<FocusHandle>,
    pub(in crate::kagan) project_picker: Option<ProjectPicker>,
    pub(in crate::kagan) scroll: gpui::ScrollHandle,
    pub(super) branch_query: Option<Entity<InputState>>,
    pub(super) branch_watch: Option<Subscription>,
    pub(super) branches: Branches,
    pub(in crate::kagan) busy: FolderUse,
    pub(super) busy_epoch: u64,
    pub(super) setup_epoch: u64,
    pub(super) setup_task: Option<Task<()>>,
    pub(super) setup: Option<PinnedSetup>,
    pub(in crate::kagan) setup_open: bool,
    pub(super) setup_failure: Option<OpError>,
    pub(super) starting: bool,
    pub(super) load: Option<Task<()>>,
    pub(super) run: Option<Task<()>>,
    // The words a new plugin asks for, and the title its thread takes. Both set only by `+`.
    pub(super) ask: Option<Ask>,
    // Why Build plugin did nothing, said under the field until the person types again.
    pub(in crate::kagan) ask_note: Option<&'static str>,
    pub(super) ask_title: Option<String>,
    // The thread the person was on, so Cancel returns to it.
    pub(in crate::kagan) back: Option<ThreadId>,
    pub(in crate::kagan) build_opening: bool,
    pub(in crate::kagan) build_start: Option<Task<()>>,
    pub(in crate::kagan) build_thread: Option<kg_domain::ThreadId>,
    // Text to type into the new thread's program after Start, such as a skill's fork prompt.
    pub(in crate::kagan) prompt: Option<String>,
    // Types the fork prompt once its thread is up. Kept apart from build_start.
    pub(in crate::kagan) fork_follow: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum StartFolder {
    Project,
    Worktree,
}

// Where leaving the ask returns to: the welcome window, or the page that opened it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum AskBack {
    Welcome,
    Installed,
}

// The words the person typed for a new plugin, in the field that holds them.
pub(super) struct Ask {
    pub(super) text: Entity<TextareaState>,
    pub(super) focus: FocusHandle,
    pub(super) back_to: AskBack,
    pub(super) _watch: Subscription,
}

pub(super) fn base_of(branches: &BranchList) -> Option<String> {
    branches.current.clone().or_else(|| branches.head.clone())
}

pub(super) fn base_label(branches: &BranchList) -> String {
    match &branches.current {
        Some(current) => current.clone(),
        None => branches
            .head
            .as_deref()
            .map_or_else(|| "HEAD".into(), |head| head.chars().take(7).collect()),
    }
}
