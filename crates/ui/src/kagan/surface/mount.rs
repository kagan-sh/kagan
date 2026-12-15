use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{PluginId, SurfacePlacement};
use kg_plugins::{MountError, PluginHost};
use serde_json::Value;

use super::right::plugin_body;
use super::{ClosePage, Declared, Expect, Focus, Slot, body_id};
use crate::kagan::Kagan;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::{Facts, Located, locate};

pub(in crate::kagan) fn mount(
    declared: &Declared,
    details: bool,
    window: &mut Window,
    cx: &mut Context<Kagan>,
    warm: Option<Result<(), String>>,
) -> Slot {
    let mut slot = Slot::new(declared, details, cx);
    let handle = window.window_handle();
    let plugin = declared.plugin.clone();
    let panel = declared.id.clone();
    slot.web = PluginHost::global(cx).read(cx).web_file(&plugin, &panel);
    if let Some(Err(message)) = warm {
        slot.web = None;
        slot.error = Some(message.clone());
        cx.notify();
        return slot;
    }
    if slot.web.is_none() {
        let direct = PluginHost::global(cx).update(cx, |host, cx| {
            host.mount_panel_direct(&plugin, &panel, window, cx)
        });
        match direct {
            Some(Ok(view)) => {
                let watch = std::rc::Rc::new(cx.subscribe(
                    &view,
                    |_, _, _: &gpui_shell::SnapshotPublished, cx| {
                        cx.notify();
                    },
                ));
                slot.view = Some(view);
                slot.snapshot_watch = Some(watch);
                return slot;
            }
            Some(Err(error)) => {
                slot.error = Some(mount_error(&error));
                cx.notify();
                return slot;
            }
            None => {}
        }
    }
    if slot.web.is_some() && warm.is_some() {
        return slot;
    }
    let id = slot.id.clone();
    let weak = cx.weak_entity();
    let task = if slot.web.is_some() {
        let load = PluginHost::global(cx).update(cx, |host, cx| host.load_plugin(&plugin, cx));
        let generation = PluginHost::global(cx)
            .read(cx)
            .load_generation(&plugin)
            .unwrap_or(slot.generation);
        slot.generation = generation;
        let plugin = plugin.clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = load.await {
                let _ = weak.update(cx, |kagan, cx| {
                    kagan.fill_mount(
                        &id,
                        &plugin,
                        generation,
                        None,
                        Some(&mount_error(&error)),
                        cx,
                    );
                });
            } else {
                let _ = weak.update(cx, |_, cx| cx.notify());
            }
        })
    } else {
        let mounted = PluginHost::global(cx)
            .update(cx, |host, cx| host.mount_panel(&plugin, &panel, handle, cx));
        let generation = PluginHost::global(cx)
            .read(cx)
            .load_generation(&plugin)
            .unwrap_or(slot.generation);
        slot.generation = generation;
        let plugin = plugin.clone();
        cx.spawn(async move |_, cx| {
            let (view, error) = match mounted.await {
                Ok(view) => (Some(view), None),
                Err(error) => (None, Some(mount_error(&error))),
            };
            let _ = weak.update(cx, |kagan, cx| {
                kagan.fill_mount(
                    &id,
                    &plugin,
                    generation,
                    view.as_ref(),
                    error.as_deref(),
                    cx,
                );
            });
        })
    };
    slot = Slot {
        _mount: Some(task),
        ..slot
    };
    slot
}

impl Kagan {
    pub(in crate::kagan) fn fill_mount(
        &mut self,
        id: &str,
        plugin: &PluginId,
        generation: u64,
        view: Option<&gpui_kit::Entity<gpui_shell::ScriptView>>,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let generation_now = PluginHost::try_global(cx)
            .and_then(|host| host.read(cx).generation(plugin))
            .unwrap_or(generation);
        let mut filled = false;
        for slot in self
            .slots
            .tool
            .iter_mut()
            .chain(self.screen.page_mut())
            .chain(self.right.slots.iter_mut())
            .chain(self.slots.replaced.mounted.values_mut())
        {
            if slot.id == id && slot.generation == generation {
                if let Some(view) = view {
                    slot.snapshot_watch = Some(std::rc::Rc::new(cx.subscribe(
                        view,
                        |_, _, _: &gpui_shell::SnapshotPublished, cx| {
                            cx.notify();
                        },
                    )));
                    slot.view = Some(view.clone());
                }
                if let Some(error) = error {
                    slot.error = Some(error.to_owned());
                }
                slot.generation = generation_now;
                filled = true;
            }
        }
        if filled {
            cx.notify();
        }
    }
}

pub(super) fn matching_slot<'a>(
    tool: Option<&'a Slot>,
    page: Option<&'a Slot>,
    right: &'a [Slot],
    declared: &Declared,
) -> Option<&'a Slot> {
    let same = |slot: &&Slot| slot.is(declared);
    match declared.placement {
        SurfacePlacement::Left => tool.filter(same),
        SurfacePlacement::Center => page.filter(same),
        SurfacePlacement::Right => right.iter().find(same),
    }
}

pub(super) fn focus_for(placement: SurfacePlacement, open: bool) -> Focus {
    match (placement, open) {
        (SurfacePlacement::Center, true) => Focus::Page,
        (SurfacePlacement::Center, false) => Focus::Work,
        (SurfacePlacement::Left, _) => Focus::Tool,
        (SurfacePlacement::Right, _) => Focus::Right,
    }
}

pub(super) fn expect_of(
    declared: &Declared,
    open: bool,
    plugin: Option<PluginId>,
    props: Option<Value>,
) -> Expect {
    Expect {
        id: body_id(&declared.surface_id()),
        present: open,
        plugin: if open { plugin } else { None },
        props: if open { props } else { None },
        focus: focus_for(declared.placement, open),
    }
}

pub(super) fn holds_focus(slot: Option<&Slot>, window: &Window, cx: &App) -> bool {
    slot.is_some_and(|slot| slot.focus.contains_focused(window, cx))
}

pub(in crate::kagan) fn mount_error(error: &MountError) -> String {
    match error {
        MountError::Missing(text) | MountError::Failed(text) => text.clone(),
    }
}

pub(in crate::kagan) fn painted(window: &Window, id: &str) -> bool {
    match locate(window, &ElementId::Name(id.into()), None) {
        Located::One(element) => {
            element.visible
                && f32::from(element.bounds.size.width) > 0.
                && f32::from(element.bounds.size.height) > 0.
        }
        Located::Missing | Located::Ambiguous(_) => false,
    }
}

pub(in crate::kagan) fn tool_region(
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    kagan.slots.tool.as_ref().map(|slot| {
        div()
            .id("surface-tool")
            .child(
                div()
                    .id(ElementId::Name(body_id(&slot.id).into()))
                    .ui_container()
                    .track_focus(&slot.focus)
                    .child(plugin_body(slot, false, window, cx)),
            )
            .into_any_element()
    })
}

pub(super) fn center_body(slot: &Slot, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let id = ElementId::Name(format!("surface-scroll-{}", slot.id).into());
    let body = plugin_body(slot, true, window, cx);
    if super::fills(slot, cx) {
        div()
            .size_full()
            .overflow_hidden()
            .id(id)
            .child(body)
            .into_any_element()
    } else if slot.web.is_none() {
        div()
            .size_full()
            .p(px(space(SpaceStep::Lg, cx)))
            .ui_container()
            .overflow_y_scrollbar()
            .id(id)
            .child(body)
            .into_any_element()
    } else {
        div()
            .size_full()
            .overflow_hidden()
            .id(id)
            .child(body)
            .into_any_element()
    }
}

pub(in crate::kagan) fn page(
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let Some(slot) = kagan.screen.page() else {
        return div().into_any_element();
    };
    let focus = kagan.surface_close_focus.clone();
    let title = slot.title.clone();
    v_flex()
        .id("surface-page")
        .ui_container()
        .size_full()
        .min_h_0()
        .key_context("Page")
        .child(
            h_flex()
                .px(px(space(SpaceStep::Lg, cx)))
                .py(px(space(SpaceStep::Sm, cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .id("surface-title")
                        .ui_container()
                        .flex_1()
                        .min_w_0()
                        .type_title(cx)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .child(title.clone()),
                )
                .child(
                    div()
                        .id("surface-close")
                        .key_context("SurfaceClose")
                        .tab_stop(true)
                        .px(px(space(SpaceStep::Sm, cx)))
                        .py(px(space(SpaceStep::Xs, cx)))
                        .rounded(cx.theme().radius)
                        .type_body(cx)
                        .focus(|close| close.border_1().border_color(cx.theme().ring))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_page(&ClosePage, window, cx);
                        }))
                        .child("Close")
                        .ui_observe_as(Facts {
                            focus: Some(focus.clone()),
                            ..Facts::button("Close")
                        }),
                ),
        )
        .child(
            div().flex_1().min_h_0().child(
                div()
                    .id(ElementId::Name(body_id(&slot.id).into()))
                    .size_full()
                    .min_h_0()
                    .ui_container()
                    .track_focus(&slot.focus)
                    .child(center_body(slot, window, cx)),
            ),
        )
        .into_any_element()
}
