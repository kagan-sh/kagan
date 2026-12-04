use std::collections::BTreeMap;

use gpui_kit::{App, Global};
use kg_domain::{Attachment, ThreadId};

// Each thread's prompt while the app runs: the center drops a chat's box when it shows another
// thread, so the draft waits here between visits (decisions 285 and 294).
#[derive(Default)]
struct Drafts(BTreeMap<ThreadId, Draft>);

impl Global for Drafts {}

#[derive(Clone, Default)]
pub(super) struct Draft {
    pub(super) text: String,
    pub(super) attachments: Vec<Attachment>,
}

impl Draft {
    fn empty(&self) -> bool {
        self.text.is_empty() && self.attachments.is_empty()
    }
}

pub(super) fn of(thread: &ThreadId, cx: &App) -> Option<Draft> {
    cx.try_global::<Drafts>()?.0.get(thread).cloned()
}

// A sent or cleared box holds nothing, so its thread leaves the map.
pub(super) fn keep(thread: &ThreadId, text: String, attachments: Vec<Attachment>, cx: &mut App) {
    let draft = Draft { text, attachments };
    let drafts = cx.default_global::<Drafts>();
    if draft.empty() {
        drafts.0.remove(thread);
    } else {
        drafts.0.insert(thread.clone(), draft);
    }
}
