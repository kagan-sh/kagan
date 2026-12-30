#[cfg(feature = "desktop")]
use crate::theme::{SpaceStep, TypeScale as _, space};
#[cfg(feature = "desktop")]
use gpui::App;
#[cfg(feature = "desktop")]
use gpui::ElementId;
use gpui::{AnyElement, Context, IntoElement, Window, div};
#[cfg(feature = "desktop")]
use gpui::{
    InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, px,
};
use kg_domain::{PluginId, SurfacePlacement};
#[cfg(feature = "desktop")]
use kg_kit::component::scroll::ScrollableElement as _;
#[cfg(feature = "desktop")]
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
#[cfg(feature = "desktop")]
use kg_plugins::{MountError, PluginHost};
use serde_json::Value;

use crate::kagan::Kagan;
#[cfg(feature = "desktop")]
use crate::kagan::right::plugin_body;
use crate::kagan::surface::slot::{Declared, Slot, body_id};
#[cfg(feature = "desktop")]
use crate::kagan::surface::state::ClosePage;
use crate::kagan::surface::state::{Expect, Focus};
#[cfg(feature = "desktop")]
use crate::ui_observe::UiObserveExt as _;
#[cfg(feature = "desktop")]
use crate::ui_registry::Facts;
#[cfg(feature = "desktop")]
use crate::ui_registry::{Located, locate};

pub(in crate::kagan) fn mount(
    declared: &Declared,
    details: bool,
    _window: &mut Window,
    cx: &mut Context<Kagan>,
    warm: Option<Result<(), String>>,
) -> Slot {
    #[cfg(not(feature = "desktop"))]
    {
        drop(warm);
        Slot::new(declared, details, cx)
    }
    #[cfg(feature = "desktop")]
    {
        let mut slot = Slot::new(declared, details, cx);
        let plugin = declared.plugin.clone();
        let panel = declared.id.clone();
        slot.web = PluginHost::global(cx).read(cx).web_file(&plugin, &panel);
        if let Some(Err(message)) = warm {
            slot.error = Some(message);
            cx.notify();
            return slot;
        }
        if slot.web.is_none() {
            let host = PluginHost::global(cx);
            if host
                .read(cx)
                .status()
                .iter()
                .any(|status| status.id == plugin)
            {
                host.read(cx).report(
                    &plugin,
                    &format!("plugin {plugin} has no web panel {panel}"),
                    cx,
                );
            }
            slot.error = Some(
                "This panel is missing from the plugin. Update the plugin in Settings → Plugins."
                    .to_owned(),
            );
            cx.notify();
            return slot;
        }
        let id = slot.id.clone();
        let weak = cx.weak_entity();
        let load =
            PluginHost::global(cx).update(&mut **cx, |host, cx| host.load_plugin(&plugin, cx));
        let generation = PluginHost::global(cx)
            .read(cx)
            .load_generation(&plugin)
            .unwrap_or(slot.generation);
        slot.generation = generation;
        let plugin = plugin.clone();
        let task = cx.spawn(async move |_, cx| {
            if let Err(error) = load.await {
                let _ = weak.update(cx, |kagan, cx| {
                    fill_mount(
                        kagan,
                        &id,
                        &plugin,
                        generation,
                        Some(&mount_error(&error)),
                        cx,
                    );
                });
            } else {
                let _ = weak.update(cx, |_, cx| cx.notify());
            }
        });
        slot = Slot {
            _mount: Some(task),
            ..slot
        };
        slot
    }
}

#[cfg(feature = "desktop")]
pub(in crate::kagan) fn fill_mount(
    kagan: &mut Kagan,
    id: &str,
    plugin: &PluginId,
    generation: u64,
    error: Option<&str>,
    cx: &mut Context<Kagan>,
) {
    let generation_now = PluginHost::try_global(cx)
        .and_then(|host| host.read(cx).generation(plugin))
        .unwrap_or(generation);
    let mut filled = false;
    for slot in kagan
        .slots
        .tool
        .iter_mut()
        .chain(kagan.slots.footer.iter_mut())
        .chain(kagan.screen.page_mut())
        .chain(kagan.right.slots.iter_mut())
    {
        if slot.id == id && slot.generation == generation {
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

pub(super) fn matching_slot<'a>(
    tool: Option<&'a Slot>,
    footer: Option<&'a Slot>,
    page: Option<&'a Slot>,
    right: &'a [Slot],
    declared: &Declared,
) -> Option<&'a Slot> {
    let same = |slot: &&Slot| slot.is(declared);
    match declared.placement {
        SurfacePlacement::Left => tool.filter(same),
        SurfacePlacement::Footer => footer.filter(same),
        SurfacePlacement::Center => page.filter(same),
        SurfacePlacement::Right => right.iter().find(same),
    }
}

pub(in crate::kagan) fn footer_row_id(plugin: &PluginId, id: &str) -> String {
    format!("footer-door-{plugin}-{id}")
}

pub(super) fn focus_for(declared: &Declared, open: bool) -> Focus {
    match (declared.placement, open) {
        (SurfacePlacement::Center, true) => Focus::Page,
        (SurfacePlacement::Center, false) => Focus::Work,
        (SurfacePlacement::Left, _) => Focus::Tool,
        (SurfacePlacement::Footer, true) => Focus::Footer,
        (SurfacePlacement::Footer, false) => {
            Focus::FooterClose(footer_row_id(&declared.plugin, &declared.id))
        }
        (SurfacePlacement::Right, _) => Focus::Right,
    }
}

pub(super) fn expect_of(
    declared: &Declared,
    open: bool,
    plugin: Option<PluginId>,
    props: Option<Value>,
) -> Expect {
    #[cfg(not(feature = "desktop"))]
    let _ = (plugin, props);
    Expect {
        id: body_id(&declared.surface_id()),
        present: open,
        #[cfg(feature = "desktop")]
        plugin: if open { plugin } else { None },
        #[cfg(feature = "desktop")]
        props: if open { props } else { None },
        focus: focus_for(declared, open),
    }
}

#[cfg(feature = "desktop")]
pub(super) fn holds_focus(slot: Option<&Slot>, window: &Window, cx: &App) -> bool {
    slot.is_some_and(|slot| slot.focus.contains_focused(window, cx))
}

#[cfg(feature = "desktop")]
pub(in crate::kagan) fn mount_error(error: &MountError) -> String {
    match error {
        MountError::Missing(text) | MountError::Failed(text) => text.clone(),
    }
}

pub(in crate::kagan) fn painted(window: &Window, id: &str) -> bool {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (window, id);
        false
    }
    #[cfg(feature = "desktop")]
    match locate(window, &ElementId::Name(id.into()), None) {
        Located::One(element) => {
            element.visible
                && f32::from(element.bounds.size.width) > 0.
                && f32::from(element.bounds.size.height) > 0.
        }
        Located::Missing | Located::Ambiguous(_) => false,
    }
}

#[cfg(feature = "desktop")]
fn slot_body(slot: &Slot, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    div()
        .id(ElementId::Name(body_id(&slot.id).into()))
        .ui_container()
        .size_full()
        .track_focus(&slot.focus)
        .child(plugin_body(slot, false, window, cx))
        .into_any_element()
}

#[cfg(not(feature = "desktop"))]
pub(in crate::kagan) fn footer_region(
    _kagan: &Kagan,
    _window: &mut Window,
    _cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    None
}

#[cfg(feature = "desktop")]
pub(in crate::kagan) fn footer_region(
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    kagan.slots.footer.as_ref().map(|slot| {
        let plugin = slot.plugin.clone();
        let id = slot.contribution.clone();
        v_flex()
            .id("surface-footer")
            .w(px(crate::design::geometry::pages::FOOTER_POPOVER_WIDTH))
            .h(px(crate::design::geometry::pages::FOOTER_POPOVER_HEIGHT))
            .overflow_hidden()
            .rounded(px(crate::theme::radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow(crate::design::popover::elevation(cx))
            .child(
                h_flex()
                    .id("surface-footer-head")
                    .flex_shrink_0()
                    .h(px(crate::theme::fixed::BAR_HEIGHT))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .type_caption(cx)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .text_ellipsis()
                            .child(slot.title.clone()),
                    )
                    .child(crate::kagan::controls::reported(
                        "surface-footer-close",
                        Facts::button("Close"),
                        crate::design::IconButton::new(
                            "surface-footer-close-button",
                            kg_kit::icons::IconName::Close,
                            "Close",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                crate::kagan::surface::ops::run_surface(
                                    this,
                                    kg_domain::SurfaceOp::Close {
                                        plugin: plugin.clone(),
                                        id: id.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )),
            )
            .child(div().flex_1().min_h_0().child(slot_body(slot, window, cx)))
            .into_any_element()
    })
}

pub(in crate::kagan) fn tool_region(
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Option<AnyElement> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (kagan, window, cx);
        None
    }
    #[cfg(feature = "desktop")]
    kagan.slots.tool.as_ref().map(|slot| {
        div()
            .id("surface-tool")
            .size_full()
            .child(slot_body(slot, window, cx))
            .into_any_element()
    })
}

#[cfg(feature = "desktop")]
pub(super) fn center_body(slot: &Slot, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let id = ElementId::Name(format!("surface-scroll-{}", slot.id).into());
    let body = plugin_body(slot, true, window, cx);
    if crate::kagan::surface::slot::fills(slot, cx) {
        div()
            .size_full()
            .overflow_hidden()
            .id(id)
            .child(body)
            .into_any_element()
    } else {
        div()
            .size_full()
            .p(px(space(SpaceStep::Lg, cx)))
            .ui_container()
            .overflow_y_scrollbar()
            .id(id)
            .child(body)
            .into_any_element()
    }
}

#[cfg(not(feature = "desktop"))]
pub(in crate::kagan) fn page(
    _kagan: &Kagan,
    _window: &mut Window,
    _cx: &mut Context<Kagan>,
) -> AnyElement {
    div().into_any_element()
}

#[cfg(feature = "desktop")]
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
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .child(title),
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
                            crate::kagan::surface::ops::close_page(this, &ClosePage, window, cx);
                        }))
                        .child("Close")
                        .ui_observe_as(Facts {
                            focus: Some(focus),
                            ..Facts::button("Close")
                        }),
                ),
        )
        .children(kagan.approval_strip(window, cx))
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
