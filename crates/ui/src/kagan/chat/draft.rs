use std::collections::BTreeMap;

use gpui_kit::{App, Global};
use kg_domain::ThreadId;

// Each thread's prompt text while the app runs: the center drops a chat's box when it shows
// another thread, so the draft waits here between visits (decisions 285 and 294).
#[derive(Default)]
struct Drafts(BTreeMap<ThreadId, String>);

impl Global for Drafts {}

pub(in crate::kagan) fn of(thread: &ThreadId, cx: &App) -> Option<String> {
    cx.try_global::<Drafts>()?.0.get(thread).cloned()
}

// A sent or cleared box holds nothing, so its thread leaves the map.
pub(in crate::kagan) fn keep(thread: &ThreadId, text: String, cx: &mut App) {
    let drafts = cx.default_global::<Drafts>();
    if text.is_empty() {
        drafts.0.remove(thread);
    } else {
        drafts.0.insert(thread.clone(), text);
    }
}
