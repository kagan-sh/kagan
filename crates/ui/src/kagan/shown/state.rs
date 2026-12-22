use crate::kagan::project_picker::ProjectPicker;
use crate::kagan::search::SearchCard;
use gpui::FocusHandle;
use gpui::{Entity, Subscription};
use kg_domain::Thread;
use kg_domain::{ThreadId, ThreadNotify};
use kg_kit::component::{input::InputState, menu::PopupMenu};

#[derive(Default)]
pub(in crate::kagan) struct TitleState {
    pub(in crate::kagan) menu: Option<(Entity<PopupMenu>, Subscription)>,
    pub(in crate::kagan) move_card: Option<MoveCard>,
    pub(in crate::kagan) parent_card: Option<ParentCard>,
    pub(in crate::kagan) rename: Option<Entity<InputState>>,
    pub(in crate::kagan) rename_watch: Option<Subscription>,
}

#[derive(Clone)]
pub(in crate::kagan) enum ThreadPick {
    Stop,
    Pin,
    Notify(ThreadNotify),
    Archive,
    Rename,
    OpenMove,
    OpenParent(ThreadId),
    AttachParent,
    DetachParent,
    CopyId,
    NewAutomation,
    SaveDiagnostics,
}

// The one Move to project card: a search over every project, then each as a row. It opens
// from the thread menu, a sidebar row's menu and the MoveThread shortcut alike.
pub(in crate::kagan) struct MoveCard {
    pub(super) thread: ThreadId,
    pub(super) title: String,
    pub(super) picker: ProjectPicker,
    pub(super) from_personal: bool,
    // The control the keyboard goes back to on close; `None` hands it to the terminal.
    pub(super) back: Option<FocusHandle>,
}

pub(in crate::kagan) struct ParentCard {
    pub(in crate::kagan) thread: ThreadId,
    pub(in crate::kagan) title: String,
    pub(in crate::kagan) card: SearchCard<Thread>,
    pub(in crate::kagan) back: Option<FocusHandle>,
}
