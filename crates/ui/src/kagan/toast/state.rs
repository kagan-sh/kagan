use gpui::{FocusHandle, SharedString, Subscription};
use kg_domain::ThreadId;
use std::time::Duration;

#[derive(Clone)]
pub(in crate::kagan) struct Toast {
    pub(in crate::kagan) message: SharedString,
    pub(in crate::kagan) action: Option<ToastCommand>,
    pub(in crate::kagan) undo: Vec<ThreadId>,
}

#[derive(Clone)]
pub(super) struct ShownToast {
    pub(super) toast: Toast,
    pub(super) id: u64,
    pub(super) timer: u64,
    pub(super) timeout: Duration,
    pub(super) hovered: bool,
}

#[derive(Clone)]
pub(in crate::kagan) struct ToastCommand {
    pub(in crate::kagan) plugin: kg_domain::PluginId,
    pub(in crate::kagan) command: String,
    pub(in crate::kagan) label: SharedString,
}

pub(in crate::kagan) struct Toasts {
    pub(super) shown: Vec<ShownToast>,
    pub(super) seq: u64,
    pub(super) focus: FocusHandle,
    pub(super) back: Option<FocusHandle>,
    pub(super) focused: bool,
    pub(super) visible: bool,
    // None while the current screen's band has not painted: the stack waits for the frame that
    // measures it instead of reusing the previous screen's top.
    pub(super) top: Option<f32>,
    pub(super) watch: Vec<Subscription>,
}
