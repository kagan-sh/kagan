use gpui_kit::{Context, Window};
use kg_domain::{PluginId, Slot};

use crate::kagan::Kagan;

pub(crate) fn filled(kagan: &Kagan, slot: Slot) -> bool {
    kagan.slots.replaced.mounted.contains_key(&slot)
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
