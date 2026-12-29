use crate::kagan::ThreadKey;
use gpui::{AnyWindowHandle, FocusHandle, Image, ScrollHandle, SharedString, Task};
use kg_domain::PreviewFile;
use kg_domain::ThreadId;
use std::sync::Arc;

pub(in crate::kagan) struct Preview {
    pub(super) key: Option<ThreadKey>,
    pub(super) thread: Option<ThreadId>,
    pub(super) path: String,
    pub(super) content: Option<Content>,
    pub(super) image: Option<Arc<Image>>,
    pub(super) notice: Option<SharedString>,
    pub(super) loading: bool,
    // Only the Preview tab can let a page's own script run, and only after the person's press.
    pub(super) scripts: Scripts,
    pub(super) generation: u64,
    pub(super) load: Task<()>,
    pub(super) read: Task<()>,
    pub(super) focus: FocusHandle,
    pub(super) scripts_focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    pub(super) window: AnyWindowHandle,
}

// What the tab shows: a file it read, or a prototype an agent wrote in a reply.
pub(in crate::kagan) enum Content {
    File(PreviewFile),
    #[cfg(feature = "desktop")]
    Prototype(String),
}

// A reply's page runs no script; only the Preview tab, after the person's press, lets its own
// inline script run, and nothing else in the policy changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scripts {
    Inert,
    Run,
}
