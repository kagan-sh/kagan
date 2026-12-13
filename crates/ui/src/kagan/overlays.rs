use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels,
    Styled as _, Task, Window, canvas, div,
};
use gpui_shell::ScriptView;
use kg_core::Workspace;
use kg_domain::PluginId;
use kg_plugins::{HostUi, PluginHost};

use super::screen::Center;
use super::surface::mount_error;
use super::{Kagan, Shown};
use crate::ui_observe::UiObserveExt as _;

// A plugin's paint-only view drawn over the center (decision 100).
pub(super) struct Overlay {
    plugin: PluginId,
    activation: Option<u64>,
    generation: Option<u64>,
    view: Option<Entity<ScriptView>>,
    _mount: Option<Task<()>>,
}

impl Kagan {
    pub(super) fn sync_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = PluginHost::try_global(cx) else {
            return;
        };
        let declared: Vec<PluginId> = kg_plugins::contributions(cx).map_or_default(|list| {
            list.into_iter()
                .filter(|(_, ui)| ui.overlay.as_deref().is_some())
                .map(|(plugin, _)| plugin)
                .collect()
        });
        let current = |plugin: &PluginId, cx: &App| {
            let host = host.read(cx);
            (host.activation(plugin), host.load_generation(plugin))
        };
        self.slots.overlays.retain(|overlay| {
            let (activation, generation) = current(&overlay.plugin, cx);
            declared.contains(&overlay.plugin)
                && activation == overlay.activation
                && (overlay.view.is_none() || generation == overlay.generation)
        });
        for plugin in declared {
            if self
                .slots
                .overlays
                .iter()
                .any(|overlay| overlay.plugin == plugin)
            {
                continue;
            }
            let handle = window.window_handle();
            let mount = host.update(cx, |host, cx| host.mount_overlay(&plugin, handle, cx));
            let (activation, generation) = current(&plugin, cx);
            let weak = cx.weak_entity();
            let mounting = plugin.clone();
            let task = cx.spawn(async move |_, cx| match mount.await {
                Ok(view) => {
                    let _ = weak.update(cx, |kagan, cx| {
                        let current = PluginHost::try_global(cx).map(|host| {
                            let host = host.read(cx);
                            (host.activation(&mounting), host.load_generation(&mounting))
                        });
                        let Some(current) = current else {
                            return;
                        };
                        if current != (activation, generation) {
                            return;
                        }
                        if let Some(overlay) = kagan
                            .slots
                            .overlays
                            .iter_mut()
                            .find(|overlay| overlay.plugin == mounting)
                        {
                            overlay.activation = current.0;
                            overlay.generation = current.1;
                            overlay.view = Some(view);
                            cx.notify();
                        }
                    });
                }
                Err(error) => {
                    let message = format!("could not draw the overlay: {}", mount_error(&error));
                    let _ = weak.update(cx, |_, cx| {
                        if let Some(host) = PluginHost::try_global(cx) {
                            host.read(cx).report(&mounting, &message, cx);
                        }
                    });
                }
            });
            self.slots.overlays.push(Overlay {
                plugin,
                activation,
                generation,
                view: None,
                _mount: Some(task),
            });
        }
        cx.notify();
    }
}

fn drawn_over(kagan: &Kagan, cx: &App) -> bool {
    let work = match kagan.screen.current() {
        Center::Work(Shown::Thread(_) | Shown::Chat(_)) | Center::Page(_) => true,
        Center::Work(Shown::Nothing | Shown::Start(_))
        | Center::Review(_)
        | Center::Settings
        | Center::Archived(_)
        | Center::Skills(..)
        | Center::Project(..)
        | Center::Automations(..)
        | Center::Design(..) => false,
    };
    let shown = kagan.shown_thread(cx);
    let waiting = Workspace::global(cx).read(cx).approvals().next().is_some()
        || kagan
            .questions
            .read(cx)
            .questions
            .iter()
            .any(|question| Some(&question.thread_id) == shown.as_ref());
    work && !waiting
}

pub(super) fn render(kagan: &Kagan, cx: &App) -> Option<AnyElement> {
    if !drawn_over(kagan, cx) {
        return None;
    }
    let drawn: Vec<_> = kagan
        .slots
        .overlays
        .iter()
        .filter_map(|overlay| Some((overlay, overlay.view.clone()?)))
        .filter(|(_, view)| view.read(cx).build_error().is_none())
        .collect();
    if drawn.is_empty() {
        return None;
    }
    let id = kagan.window.window_id();
    let measure = canvas(
        move |bounds, window, cx| {
            let size = bounds.size;
            if let Some(ui) = HostUi::global(cx)
                && !ui.read(cx).overlay_is(id, size)
            {
                window.defer(cx, move |_, cx| {
                    ui.update(cx, |ui, _| ui.set_overlay(id, size));
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full();
    Some(
        div()
            .id("plugin-overlays")
            .ui_container()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(measure)
            .children(drawn.into_iter().map(|(overlay, view)| {
                div()
                    .id(ElementId::Name(
                        format!("plugin-overlay-{}", overlay.plugin).into(),
                    ))
                    .ui_container()
                    .absolute()
                    .inset_0()
                    .child(Inert {
                        view: view.clone(),
                        child: div().size_full().child(view).into_any_element(),
                    })
            }))
            .into_any_element(),
    )
}

// Paints a paint-only view, or nothing once its build failed: the error box would cover the
// terminal. Any hitbox inside is clipped to nothing as well, though a paint-only view has none.
struct Inert {
    view: Entity<ScriptView>,
    child: AnyElement,
}

impl Element for Inert {
    type RequestLayoutState = ();
    type PrepaintState = bool;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let drawn = self.view.read(cx).build_error().is_none();
        if drawn {
            window.with_content_mask(Some(ContentMask::default()), |window| {
                self.child.prepaint(window, cx);
            });
        }
        drawn
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        drawn: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *drawn {
            self.child.paint(window, cx);
        }
    }
}
