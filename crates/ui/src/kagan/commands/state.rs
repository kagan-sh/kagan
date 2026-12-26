use gpui::{Action, AnyElement, actions};
use gpui::{Entity, FocusHandle, SharedString, Task};
use kg_domain::Found;
use kg_domain::Op;
use kg_kit::component::command::Command;
use kg_kit::component::{command::CommandState, input::InputState};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum Mode {
    Commands,
    Threads,
    Saved,
    Sheet,
}

pub(in crate::kagan) struct CommandList {
    pub(super) state: Entity<CommandState>,
    pub(super) query: Entity<InputState>,
    pub(super) changes: gpui::Subscription,
    pub(super) mode: Mode,
    pub(super) back: Option<FocusHandle>,
    pub(super) found: Vec<Found>,
    pub(super) prompts: Vec<kg_domain::SavedPrompt>,
    pub(super) draft: Option<crate::kagan::commands::saved::state::Draft>,
    // The search the draft hid, so cancelling the draft puts it back.
    pub(super) query_before: Option<String>,
    pub(super) failed: Option<SharedString>,
    pub(super) search: Task<()>,
    pub(super) menu: Option<(
        Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
        kg_domain::SavedPromptId,
    )>,
    pub(super) catalog: Option<Catalog>,
    pub(super) last_search: Option<std::time::Instant>,
    pub(super) last_query: Option<String>,
}

actions!(
    kagan,
    [
        OpenCommandList,
        ShortcutSheet,
        SearchThreads,
        OpenSavedPrompts,
        StarSavedPrompt,
        NewSavedPrompt,
        EditSavedPrompt,
        DeleteSavedPrompt,
        SaveSavedPrompt,
        LayerNext,
        LayerPrevious,
        SavedPromptEnter,
    ]
);

#[derive(Clone)]
pub(super) enum Run {
    Action(Rc<dyn Action>),
    Op(Rc<Op>),
}

pub(super) type Catalog = (String, Vec<(String, Vec<Entry>)>);

#[derive(Clone)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) run: Run,
    pub(super) off: Option<&'static str>,
    pub(super) plugin: Option<String>,
    pub(super) chord: Option<String>,
}

pub(in crate::kagan) enum Content {
    List(Box<Command>, usize),
    Draft(AnyElement),
}
