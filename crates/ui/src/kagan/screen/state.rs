use crate::kagan::archived::state::List;
use crate::kagan::chat::view::ChatView;
use crate::kagan::skills::state::Open;
use crate::kagan::surface::slot::Slot;
use crate::terminal::TerminalView;
use gpui::{Entity, Subscription, WeakFocusHandle};
use kg_domain::ProjectId;

#[derive(Clone)]
pub(in crate::kagan) enum Shown {
    Nothing,
    Start(ProjectId),
    Thread(Entity<TerminalView>),
    Chat(Entity<ChatView>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan) enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy)]
pub(in crate::kagan) enum Activation {
    Focus,
    Quiet,
}

pub(super) struct Overlay {
    pub(super) side: Side,
    pub(super) activation: Option<Activation>,
    // The question rule takes its overlay down when nothing waits; any other drawing stays until
    // it is dismissed.
    pub(super) question: bool,
}

pub(in crate::kagan) enum Center {
    Work(Shown),
    Review(Box<crate::kagan::review::model::Review>),
    Page(Box<Slot>),
    Settings,
    Archived(List),
    Skills(Open),
    Project {
        page: Entity<crate::kagan::settings::project::state::Page>,
        _leave: Subscription,
    },
    Automations {
        page: Entity<crate::kagan::automations::state::Page>,
        _leave: Subscription,
    },
    Design {
        page: Entity<crate::kagan::design::state::Page>,
        _leave: Subscription,
    },
}

pub(super) struct Pending {
    pub(super) previous: Option<Center>,
    pub(super) focus: Option<WeakFocusHandle>,
}

pub(in crate::kagan) struct Screen {
    pub(super) draw: Option<Overlay>,
    pub(super) current: Center,
    pub(super) work: Shown,
    pub(super) pending: Option<Pending>,
    pub(super) center_focus: Option<WeakFocusHandle>,
    pub(super) overlay_focus: Option<WeakFocusHandle>,
    // A page op the person started with its own button may ask: the question it raises is the
    // one the keyboard goes to. Cleared when the op ends, or when the question takes it.
    pub(super) page_asks: bool,
}
