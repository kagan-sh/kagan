use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::{App, Global};
use kg_domain::{Attachment, ThreadId};

use super::handoff::Handoff;

// Each thread's prompt while the app runs: the center drops a chat's box when it shows another
// thread, so the draft waits here between visits (decisions 285 and 294).
#[derive(Default)]
struct Drafts(BTreeMap<ThreadId, Draft>);

impl Global for Drafts {}

#[derive(Clone, Default)]
pub(super) struct Draft {
    pub(super) text: String,
    pub(super) attachments: Vec<Attachment>,
    pub(super) thread_refs: Vec<ThreadId>,
    pub(super) handoff: Option<Handoff>,
}

impl Draft {
    fn empty(&self) -> bool {
        self.text.is_empty()
            && self.attachments.is_empty()
            && self.thread_refs.is_empty()
            && self.handoff.is_none()
    }
}

pub(super) fn of(thread: &ThreadId, cx: &App) -> Option<Draft> {
    cx.try_global::<Drafts>()?.0.get(thread).cloned()
}

// A sent or cleared box holds nothing, so its thread leaves the map.
pub(super) fn keep(thread: &ThreadId, text: String, attachments: Vec<Attachment>, cx: &mut App) {
    let kept = cx
        .try_global::<Drafts>()
        .and_then(|drafts: &Drafts| drafts.0.get(thread).cloned());
    let (thread_refs, handoff) = kept.map_or_else(
        || (Vec::new(), None),
        |draft| (draft.thread_refs, draft.handoff),
    );
    let draft = Draft {
        text,
        attachments,
        thread_refs,
        handoff,
    };
    let drafts = cx.default_global::<Drafts>();
    if draft.empty() {
        drafts.0.remove(thread);
    } else {
        drafts.0.insert(thread.clone(), draft);
    }
}

pub(super) fn keep_all(
    thread: &ThreadId,
    text: String,
    attachments: Vec<Attachment>,
    thread_refs: Vec<ThreadId>,
    handoff: Option<Handoff>,
    cx: &mut App,
) {
    let draft = Draft {
        text,
        attachments,
        thread_refs,
        handoff,
    };
    let drafts = cx.default_global::<Drafts>();
    if draft.empty() {
        drafts.0.remove(thread);
    } else {
        drafts.0.insert(thread.clone(), draft);
    }
}

// Typing changes only the words: the files kept with them are left in place rather than cloned
// on every keystroke, which would copy as much as 80 MiB of payload per letter.
pub(super) fn text(thread: &ThreadId, text: String, cx: &mut App) {
    let drafts = cx.default_global::<Drafts>();
    let Some(draft) = drafts.0.get_mut(thread) else {
        if !text.is_empty() {
            drafts.0.insert(
                thread.clone(),
                Draft {
                    text,
                    attachments: Vec::new(),
                    thread_refs: Vec::new(),
                    handoff: None,
                },
            );
        }
        return;
    };
    draft.text = text;
    if draft.empty() {
        drafts.0.remove(thread);
    }
}

// A deleted thread's draft and its file payload wait for no one, so the map drops those ids on
// the refresh that drops the threads. An archived thread is still a thread, and keeps its draft.
pub(crate) fn retain(known: &BTreeSet<ThreadId>, cx: &mut App) {
    cx.default_global::<Drafts>()
        .0
        .retain(|thread, _| known.contains(thread));
}

#[cfg(test)]
pub(crate) fn text_of(thread: &ThreadId, cx: &App) -> Option<String> {
    of(thread, cx).map(|draft| draft.text)
}
