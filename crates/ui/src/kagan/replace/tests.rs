use gpui_kit::{App, Context, Window};
use kg_domain::{PluginId, Slot};

use crate::kagan::Kagan;

pub(crate) fn filled(kagan: &Kagan, slot: Slot) -> bool {
    kagan.slots.replaced.mounted.contains_key(&slot)
}

pub(crate) fn wake_chat(kagan: &Kagan, cx: &mut App) {
    kagan.wake_chat_plugin(cx);
}

pub(crate) fn holds_focus(kagan: &Kagan, slot: Slot, window: &Window, cx: &App) -> bool {
    kagan
        .slots
        .replaced
        .mounted
        .get(&slot)
        .is_some_and(|mounted| mounted.focus.contains_focused(window, cx))
}

/// Whether the keyboard is on something the window draws, so typing reaches it.
pub(crate) fn window_holds_keys(kagan: &Kagan, window: &Window, cx: &App) -> bool {
    kagan.focus.contains_focused(window, cx)
}

pub(crate) fn use_built_in(
    kagan: &mut Kagan,
    slot: Slot,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    match slot {
        Slot::Threads => kagan.use_built_in_sidebar(&super::UseBuiltInSidebar, window, cx),
        Slot::Review => kagan.use_built_in_review(&super::UseBuiltInReview, window, cx),
        Slot::Chat => kagan.use_built_in_chat(&super::UseBuiltInChat, window, cx),
    }
}

pub(crate) fn choose(
    kagan: &mut Kagan,
    slot: Slot,
    plugin: PluginId,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    kagan.slots.replaced.chosen.insert(slot, plugin);
    kagan.sync_replaced(window, cx);
}
