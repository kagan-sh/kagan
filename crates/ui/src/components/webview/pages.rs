use gpui_kit::App;
use gpui_kit::{Entity, WeakEntity};
use gpui_shell::ScriptView;

use super::{Held, PageKey, PageMeta, Pages};
use crate::web_page::SyncAction;

pub(super) fn write(cx: &mut App, index: usize, url: &str, note: Option<String>) {
    let slot = &mut cx.default_global::<Pages>().pages[index];
    url.clone_into(&mut slot.meta.url);
    slot.note = note;
}

pub(super) fn write_page(
    cx: &mut App,
    index: usize,
    url: &str,
    page: Entity<crate::web_page::WebPage>,
) {
    let view = page.read(cx).view().clone();
    let slot = &mut cx.default_global::<Pages>().pages[index];
    url.clone_into(&mut slot.meta.url);
    slot.note = None;
    slot.view = Some(view);
    slot.meta.page = Some(page);
}

pub(super) fn held(
    owner: WeakEntity<ScriptView>,
    id: &str,
    url: &str,
    grants: &[kg_plugins::ViewGrant],
    store: Option<[u8; 16]>,
    page: Option<Entity<crate::web_page::WebPage>>,
    note: Option<String>,
) -> Held {
    Held {
        key: PageKey {
            owner,
            id: id.to_owned(),
        },
        view: None,
        note,
        meta: PageMeta {
            url: url.to_owned(),
            grants: grants.to_vec(),
            store,
            page,
        },
    }
}

pub(super) fn find(cx: &App, owner: gpui_kit::EntityId, id: &str) -> Option<usize> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .position(|page| page.key.owner.entity_id() == owner && page.key.id == id)
}

// Drops native pages that hold these stores so `WebKit` releases them before removal.
pub(crate) fn drop_stores(stores: &[[u8; 16]], cx: &mut App) {
    #[cfg(target_os = "macos")]
    if !stores.is_empty() && cx.has_global::<Pages>() {
        cx.default_global::<Pages>().pages.retain(|page| {
            page.meta
                .store
                .is_none_or(|id| !stores.iter().any(|store| store == &id))
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (stores, cx);
}

pub(crate) fn sync_pages(shown: &[gpui_kit::EntityId], cx: &mut App) {
    crate::web_page::sync_global_visibility::<PageKey, PageMeta>(cx, |page| {
        if page.key.owner.upgrade().is_none() {
            SyncAction::Evict
        } else {
            let visible = page.note.is_none() && shown.contains(&page.key.owner.entity_id());
            SyncAction::Keep { visible }
        }
    });
}

#[cfg(test)]
pub(crate) fn native_shown(cx: &App, id: &str) -> Option<bool> {
    cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.key.id == id)
            .and_then(|page| {
                page.meta
                    .page
                    .as_ref()
                    .map(|view| view.read(cx).visible(cx))
            })
    })
}

#[cfg(test)]
#[path = "pages_test.rs"]
mod tests;
