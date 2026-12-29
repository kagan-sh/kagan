#[cfg(any(feature = "desktop", test))]
use crate::ui_observe::{FrameBounds, active_frame};
use gpui::{
    App, Bounds, Element, ElementId, Entity, FocusHandle, Focusable as _, GlobalElementId, Hitbox,
    InspectorElementId, InteractiveElement, LayoutId, Pixels, SharedString, Window,
};
#[cfg(any(feature = "desktop", test))]
use gpui::{Point, Visibility, px};
use kg_kit::component::input::InputState;
#[cfg(any(feature = "desktop", test))]
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt,
    rc::{Rc, Weak},
};

#[cfg(any(feature = "desktop", test))]
#[derive(Clone)]
pub struct ElementSnapshot {
    pub role: Option<gpui::Role>,
    pub path: Vec<ElementId>,
    pub value: Option<SharedString>,
    pub bounds: Bounds<Pixels>,
    pub clipped: Bounds<Pixels>,
    pub visible: bool,
    pub focus: Option<FocusHandle>,
    pub focused: Option<bool>,
    pub disabled: Option<bool>,
    pub selected: Option<bool>,
    pub label: Option<SharedString>,
    pub hint: Option<SharedString>,
}
#[cfg(any(feature = "desktop", test))]
impl fmt::Debug for ElementSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElementSnapshot")
            .field("role", &self.role)
            .field("path", &self.path)
            .field("value", &self.value)
            .field("bounds", &self.bounds)
            .field("clipped", &self.clipped)
            .field("visible", &self.visible)
            .field("focus", &self.focus)
            .field("focused", &self.focused)
            .field("disabled", &self.disabled)
            .field("selected", &self.selected)
            .field("label", &self.label)
            .field("hint", &self.hint)
            .finish()
    }
}

pub struct Facts {
    pub role: gpui::Role,
    pub name: SharedString,
    pub value: Option<SharedString>,
    pub disabled: bool,
    pub selected: Option<bool>,
    pub focus: Option<FocusHandle>,
    pub hint: Option<SharedString>,
}

impl Facts {
    pub fn button(name: impl Into<gpui::SharedString>) -> Self {
        Self {
            role: gpui::Role::Button,
            name: name.into(),
            value: None,
            disabled: false,
            selected: None,
            focus: None,
            hint: None,
        }
    }

    pub fn label(
        name: impl Into<gpui::SharedString>,
        value: impl Into<gpui::SharedString>,
    ) -> Self {
        Self {
            role: gpui::Role::Label,
            value: Some(value.into()),
            ..Self::button(name)
        }
    }

    pub fn input(name: impl Into<SharedString>, input: &Entity<InputState>, cx: &App) -> Self {
        let state = input.read(cx);
        let value = if state.presentation().is_masked() {
            if state.value().is_empty() {
                String::new()
            } else {
                "••••••••".to_owned()
            }
        } else {
            state.value().to_string()
        };
        Self {
            role: gpui::Role::TextInput,
            value: Some(value.into()),
            focus: Some(input.focus_handle(cx)),
            ..Self::button(name)
        }
    }
}

#[cfg(any(feature = "desktop", test))]
pub type WindowKey = (usize, gpui::WindowId);

#[cfg(any(feature = "desktop", test))]
pub fn window_key(window: &Window) -> WindowKey {
    (
        std::ptr::from_ref::<gpui::WindowTextSystem>(window.text_system()) as usize,
        window.window_handle().window_id(),
    )
}
#[cfg(any(feature = "desktop", test))]
type Registry = HashMap<WindowKey, HashMap<GlobalElementId, Weak<Registration>>>;
#[cfg(any(feature = "desktop", test))]
thread_local! { static REGISTRY: RefCell<Registry> = RefCell::new(HashMap::new()); }

#[cfg(any(feature = "desktop", test))]
#[doc(hidden)]
pub struct Registration {
    window: WindowKey,
    global_id: GlobalElementId,
    facts: RefCell<ElementSnapshot>,
    local: RefCell<Option<FrameBounds>>,
}
#[cfg(any(feature = "desktop", test))]
impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(local) = self.local.borrow_mut().take() {
            local.remove(&self.global_id);
        }
        let _ = REGISTRY.try_with(|registry| {
            if let Ok(mut registry) = registry.try_borrow_mut()
                && let Some(entries) = registry.get_mut(&self.window)
            {
                entries.remove(&self.global_id);
                if entries.is_empty() {
                    registry.remove(&self.window);
                }
            }
        });
    }
}

#[cfg(feature = "desktop")]
pub enum Located {
    Missing,
    One(ElementSnapshot),
    Ambiguous(Vec<String>),
}

#[cfg(feature = "desktop")]
pub fn locate(window: &Window, id: &ElementId, within: Option<&ElementId>) -> Located {
    let matches: Vec<_> = snapshots(window)
        .into_iter()
        .filter(|element| {
            let Some((last, ancestors)) = element.path.split_last() else {
                return false;
            };
            last == id && within.is_none_or(|within| ancestors.contains(within))
        })
        .collect();
    match matches.as_slice() {
        [] => Located::Missing,
        [only] => Located::One(only.clone()),
        many => Located::Ambiguous(
            many.iter()
                .map(|element| {
                    element
                        .path
                        .iter()
                        .map(|part| format!("{part:?}"))
                        .collect::<Vec<_>>()
                        .join(" > ")
                })
                .collect(),
        ),
    }
}

/// # Panics
///
/// Panics when the element id is ambiguous in the window.
#[cfg(feature = "desktop")]
pub fn find(window: &Window, id: &ElementId) -> Option<ElementSnapshot> {
    match locate(window, id, None) {
        Located::Missing => None,
        Located::One(element) => Some(element),
        Located::Ambiguous(paths) => panic!("ambiguous ElementId {id:?}: {}", paths.join("; ")),
    }
}

/// The bounds the last frame gave the one element named `name`, when exactly one has that name.
#[cfg(feature = "desktop")]
pub fn bounds(window: &Window, name: &str) -> Option<Bounds<Pixels>> {
    let id = ElementId::Name(name.into());
    let found: Vec<Bounds<Pixels>> = REGISTRY.with(|registry| {
        registry
            .borrow()
            .get(&window_key(window))
            .map_or_default(|entries| {
                entries
                    .values()
                    .filter_map(Weak::upgrade)
                    .filter_map(|entry| {
                        let facts = entry.facts.borrow();
                        (facts.path.last() == Some(&id)).then_some(facts.bounds)
                    })
                    .collect()
            })
    });
    match found.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

#[doc(hidden)]
#[cfg(feature = "desktop")]
pub fn snapshots(window: &Window) -> Vec<ElementSnapshot> {
    let elements: Vec<ElementSnapshot> = REGISTRY.with(|registry| {
        registry
            .borrow()
            .get(&window_key(window))
            .map_or_default(|entries| {
                entries
                    .values()
                    .filter_map(Weak::upgrade)
                    .map(|entry| entry.facts.borrow().clone())
                    .collect()
            })
    });
    elements
}

pub struct Observed<E> {
    inner: E,
    #[cfg(any(feature = "desktop", test))]
    focus: Option<FocusHandle>,
    #[cfg(any(feature = "desktop", test))]
    facts: Option<Facts>,
}
impl<E: Element> Observed<E> {
    pub fn new(inner: E) -> Self {
        Self {
            inner,
            #[cfg(any(feature = "desktop", test))]
            focus: None,
            #[cfg(any(feature = "desktop", test))]
            facts: None,
        }
    }
    #[cfg(any(feature = "desktop", test))]
    pub fn with_facts(inner: E, facts: Facts) -> Self {
        Self {
            inner,
            focus: facts.focus.clone(),
            facts: Some(facts),
        }
    }
    #[cfg(not(any(feature = "desktop", test)))]
    pub fn with_facts(inner: E, _facts: Facts) -> Self {
        Self { inner }
    }
}
impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> Element for Observed<E> {
    type RequestLayoutState = E::RequestLayoutState;
    #[cfg(any(feature = "desktop", test))]
    type PrepaintState = (Option<Hitbox>, Option<Rc<Registration>>);
    #[cfg(not(any(feature = "desktop", test)))]
    type PrepaintState = (Option<Hitbox>, ());
    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        #[cfg(any(feature = "desktop", test))]
        {
            let Some(global_id) = id else {
                return (
                    self.inner
                        .prepaint(id, inspector, bounds, layout, window, cx),
                    None,
                );
            };
            let stated = self.facts.as_ref();
            let role = stated.map(|stated| stated.role).or(self.inner.a11y_role());
            let mut node = gpui::accesskit::Node::new(role.unwrap_or(gpui::Role::Unknown));
            self.inner.write_a11y_info(&mut node);
            let facts = ElementSnapshot {
                role,
                path: global_id.to_vec(),
                value: match stated {
                    Some(stated) => stated.value.clone(),
                    None => node.value().map(|value| value.to_owned().into()),
                },
                bounds,
                clipped: bounds,
                visible: false,
                focus: stated
                    .and_then(|stated| stated.focus.clone())
                    .or_else(|| self.focus.clone()),
                focused: None,
                disabled: match stated {
                    Some(stated) => Some(stated.disabled),
                    None => node.is_disabled().then_some(true),
                },
                selected: match stated {
                    Some(stated) => stated.selected,
                    None => node.is_selected(),
                },
                label: match stated {
                    Some(stated) => Some(stated.name.clone()),
                    None => node.label().map(|label| label.to_owned().into()),
                },
                hint: stated.and_then(|stated| stated.hint.clone()),
            };
            let registration =
                window.with_element_state(global_id, |state: Option<Rc<Registration>>, window| {
                    let registration = state.unwrap_or_else(|| {
                        Rc::new(Registration {
                            window: window_key(window),
                            global_id: global_id.clone(),
                            facts: RefCell::new(facts.clone()),
                            local: RefCell::new(None),
                        })
                    });
                    *registration.facts.borrow_mut() = facts.clone();
                    if let Some(frame) = active_frame(window) {
                        frame.record(&facts.path, facts.focus.clone(), facts.bounds);
                        let old = registration.local.borrow_mut().replace(frame.clone());
                        if let Some(old) = old
                            && !old.same(&frame)
                        {
                            old.remove(&facts.path);
                        }
                    } else if let Some(old) = registration.local.borrow_mut().take() {
                        old.remove(&facts.path);
                    }
                    REGISTRY.with(|registry| {
                        registry
                            .borrow_mut()
                            .entry(registration.window)
                            .or_default()
                            .insert(global_id.clone(), Rc::downgrade(&registration));
                    });
                    (registration.clone(), registration)
                });
            (
                self.inner
                    .prepaint(id, inspector, bounds, layout, window, cx),
                Some(registration),
            )
        }
        #[cfg(not(any(feature = "desktop", test)))]
        {
            (
                self.inner
                    .prepaint(id, inspector, bounds, layout, window, cx),
                (),
            )
        }
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        paint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(any(feature = "desktop", test))]
        {
            let style = self
                .inner
                .interactivity()
                .compute_style(id, paint.0.as_ref(), window, cx);
            let clipped = bounds
                .intersect(&window.content_mask().bounds)
                .intersect(&Bounds::new(Point::default(), window.viewport_size()));
            if let Some(registration) = &paint.1 {
                let mut facts = registration.facts.borrow_mut();
                facts.clipped = clipped;
                facts.visible = style.visibility != Visibility::Hidden
                    && style.opacity.unwrap_or(1.) > 0.
                    && clipped.size.width > px(0.)
                    && clipped.size.height > px(0.);
                facts.focused = self
                    .focus
                    .as_ref()
                    .map(|focus| focus.contains_focused(window, cx));
            }
        }
        self.inner
            .paint(id, inspector, bounds, layout, &mut paint.0, window, cx);
    }
    fn a11y_role(&self) -> Option<gpui::Role> {
        self.inner.a11y_role()
    }
    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
    }
    fn a11y_synthetic_children(
        &mut self,
        paint: &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(&mut paint.0, builder);
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement + gpui::Styled> gpui::Styled
    for Observed<E>
{
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.inner.style()
    }
}
impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> InteractiveElement
    for Observed<E>
{
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.inner.interactivity()
    }
    fn track_focus(mut self, focus: &FocusHandle) -> Self {
        #[cfg(any(feature = "desktop", test))]
        {
            self.focus = Some(focus.clone());
        }
        self.inner = self.inner.track_focus(focus);
        self
    }
}
impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement + gpui::ParentElement>
    gpui::ParentElement for Observed<E>
{
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.inner.extend(elements);
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + gpui::StatefulInteractiveElement>
    gpui::StatefulInteractiveElement for Observed<E>
{
}

impl<
    E: Element<PrepaintState = Option<Hitbox>>
        + InteractiveElement
        + gpui::Styled
        + gpui::ParentElement,
> kg_kit::component::scroll::ScrollableElement for Observed<E>
{
}

#[cfg(test)]
#[path = "ui_registry_test.rs"]
mod tests;
