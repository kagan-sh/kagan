use gpui::{App, Context, Window};
use kg_domain::{SurfaceItem, SurfaceOp};

use super::mount::{matching_slot, painted};
use crate::kagan::Kagan;
use crate::kagan::surface::slot::{body_id, panels};
use crate::kagan::surface::state::ClosePage;

pub(in crate::kagan) fn supersede_surface(kagan: &mut Kagan) {
    if kagan.slots.surface_check.is_some() {
        kagan.screen.commit();
        kagan.slots.surface_epoch = kagan.slots.surface_epoch.wrapping_add(1);
        kagan.slots.surface_hold = false;
    }
}

pub(super) fn surface_list(kagan: &Kagan, window: &Window, cx: &App) -> Vec<SurfaceItem> {
    panels(cx)
        .into_iter()
        .map(|declared| {
            let placement = declared.placement;
            let current = matching_slot(
                kagan.slots.tool.as_ref(),
                kagan.slots.footer.as_ref(),
                kagan.screen.page(),
                &kagan.right.slots,
                &declared,
            );
            let committed = kagan.slots.surface_check.as_ref().map_or(current, |check| {
                matching_slot(
                    check.hold.tool.as_ref(),
                    check.hold.footer.as_ref(),
                    kagan.screen.committed_page(),
                    &check.hold.slots,
                    &declared,
                )
            });
            let open = committed.is_some();
            let visible = painted(window, &body_id(&declared.surface_id()))
                && committed.is_some_and(|slot| {
                    current.is_none_or(|current| current.generation == slot.generation)
                });
            SurfaceItem {
                plugin: declared.plugin,
                id: declared.id,
                title: declared.title,
                placement,
                open,
                visible,
            }
        })
        .collect()
}

pub(in crate::kagan) fn run_surface(
    kagan: &mut Kagan,
    op: SurfaceOp,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    let step = kagan.commit(op, None, window, cx, None);
    kagan.after_commit(step, window, cx);
}

pub(in crate::kagan) fn close_page(
    kagan: &mut Kagan,
    _: &ClosePage,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    let Some(slot) = kagan.screen.page().cloned() else {
        return;
    };
    let op = SurfaceOp::Close {
        plugin: slot.plugin,
        id: slot.contribution,
    };
    run_surface(kagan, op, window, cx);
}
