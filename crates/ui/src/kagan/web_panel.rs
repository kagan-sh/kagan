use crate::kagan::web_panel::frame::frame;
#[cfg(test)]
use crate::kagan::web_panel::native::pages;
use gpui::{AnyElement, App, IntoElement as _, Window, div};

use crate::kagan::surface::slot::Slot;
pub(crate) mod agent;
mod drive;
mod native;
mod page_watch;

pub(super) fn body(slot: &Slot, window: &mut Window, cx: &mut App) -> AnyElement {
    let Some(file) = slot.web.clone() else {
        return div().into_any_element();
    };
    let content = native::body(slot, &file, window, cx);
    frame(&slot.id, &slot.title, content)
}

pub(crate) use drive::{
    action as evaluate_action, has_page, panel_for_node, panels, snapshot as evaluate_snapshot,
};
pub(crate) use native::{clear, deliver, forget, load, make_room, panel_closed, repaint, sync};

pub(crate) fn drop_plugin(plugin: &kg_domain::PluginId, cx: &mut App) {
    native::drop_plugin(plugin, cx);
    if let Some((_, kagan)) = crate::kagan::front(cx) {
        kagan.update(cx, |kagan, _| {
            kagan.panel_snapshots.retain(|(id, _), _| id != plugin);
        });
    }
}

#[cfg(test)]
pub(crate) fn failed(slot: &str, cx: &App) -> Option<String> {
    pages::failure(slot, cx)
}

pub(crate) mod frame;
#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::inject;
#[cfg(test)]
pub(crate) use tests::{
    FakeControl, FakePage, TestPage, fake_page, page_failed, page_held, page_load_failed,
    testing_page, testing_page_retried, testing_pages, testing_set_seen,
};
#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::{mark_stale, queue_page};
