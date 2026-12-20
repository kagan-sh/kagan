use std::cell::Cell;
use std::rc::Rc;

use super::attention;
use gpui::{App, Global, Subscription};
use kg_core::Workspace;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

struct DockWatch {
    _questions: Subscription,
    _workspace: Subscription,
    _quit: Subscription,
}
impl Global for DockWatch {}
fn label(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        count.to_string()
    }
}
pub(super) fn watch(cx: &mut App) {
    let attention = attention::global(cx);
    let workspace = Workspace::global(cx);
    let last = Rc::new(Cell::new(None));
    let q_last = Rc::clone(&last);
    let questions = cx.observe(&attention, move |_, cx| {
        update(attention::count(cx), &q_last);
    });
    let w_last = Rc::clone(&last);
    let workspace = cx.subscribe(&workspace, move |_, event, cx| {
        if attention::refreshes(event) {
            update(attention::count(cx), &w_last);
        }
    });
    let quit_last = Rc::clone(&last);
    let quit = cx.on_app_quit(move |_| {
        update(0, &quit_last);
        async {}
    });
    update(attention::count(cx), &last);
    cx.set_global(DockWatch {
        _questions: questions,
        _workspace: workspace,
        _quit: quit,
    });
}
fn update(count: usize, last: &Cell<Option<usize>>) {
    if last.get() == Some(count) {
        return;
    }
    last.set(Some(count));
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let label = NSString::from_str(&label(count));
    NSApplication::sharedApplication(marker)
        .dockTile()
        .setBadgeLabel(Some(&label));
}
#[cfg(test)]
mod tests;
