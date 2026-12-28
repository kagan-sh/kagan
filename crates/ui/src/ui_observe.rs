use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use gpui::{Bounds, Element, ElementId, FocusHandle, Hitbox, InteractiveElement, Pixels};

use crate::ui_registry::{Facts, Observed};

#[derive(Clone)]
pub(crate) struct FrameBounds(Rc<RefCell<VecDeque<LocalObservation>>>);

struct LocalObservation {
    path: Vec<ElementId>,
    focus: Option<FocusHandle>,
    bounds: Bounds<Pixels>,
}

impl Default for FrameBounds {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(VecDeque::new())))
    }
}

impl FrameBounds {
    pub(crate) fn record(
        &self,
        path: &[ElementId],
        focus: Option<FocusHandle>,
        bounds: Bounds<Pixels>,
    ) {
        let mut entries = self.0.borrow_mut();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.path == path) {
            entry.focus = focus;
            entry.bounds = bounds;
            return;
        }
        entries.push_back(LocalObservation {
            path: path.to_vec(),
            focus,
            bounds,
        });
    }

    pub(crate) fn remove(&self, path: &[ElementId]) {
        self.0.borrow_mut().retain(|entry| entry.path != path);
    }

    pub(crate) fn bounds(&self, name: &str) -> Option<Bounds<Pixels>> {
        let id = ElementId::Name(name.into());
        let entries = self.0.borrow();
        let mut found = entries
            .iter()
            .filter(|entry| entry.path.last() == Some(&id));
        let only = found.next()?;
        found.next().is_none().then_some(only.bounds)
    }

    pub(crate) fn focused_bounds(&self, focus: &FocusHandle) -> Option<Bounds<Pixels>> {
        self.0
            .borrow()
            .iter()
            .filter(|entry| entry.focus.as_ref() == Some(focus))
            .max_by_key(|entry| entry.path.len())
            .map(|entry| entry.bounds)
    }

    pub(crate) fn focused_row_bounds(
        &self,
        focus: &FocusHandle,
        prefix: &str,
    ) -> Option<Bounds<Pixels>> {
        let entries = self.0.borrow();
        let element = entries
            .iter()
            .find(|entry| entry.focus.as_ref() == Some(focus))?;
        let row = element.path.iter().rev().find_map(|id| match id {
            ElementId::Name(name) if name.starts_with(prefix) => Some(name.clone()),
            _ => None,
        })?;
        let only = |name: gpui::SharedString| {
            let id = ElementId::Name(name);
            let mut found = entries
                .iter()
                .filter(|entry| entry.path.last() == Some(&id));
            let only = found.next()?;
            found.next().is_none().then_some(only.bounds)
        };
        let mut bounds = only(row.clone())?;
        if let Some(note) = only(format!("{row}-note").into()) {
            bounds = bounds.union(&note);
        }
        Some(bounds)
    }
}

thread_local! {
    static ACTIVE_FRAME: RefCell<Option<FrameBounds>> = const { RefCell::new(None) };
}

pub(crate) struct FrameGuard {
    previous: Option<FrameBounds>,
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        ACTIVE_FRAME.with(|slot| *slot.borrow_mut() = self.previous.take());
    }
}

pub(crate) fn frame_guard(bounds: &FrameBounds) -> FrameGuard {
    let previous = ACTIVE_FRAME.with(|slot| slot.borrow_mut().replace(bounds.clone()));
    FrameGuard { previous }
}

pub(crate) fn frame_anchor(bounds: &FrameBounds) {
    ACTIVE_FRAME.with(|slot| {
        *slot.borrow_mut() = Some(bounds.clone());
    });
}

pub(crate) fn active_frame() -> Option<FrameBounds> {
    ACTIVE_FRAME.with(|slot| slot.borrow().clone())
}

pub(crate) trait UiObserveExt:
    Element<PrepaintState = Option<Hitbox>> + InteractiveElement + Sized
{
    fn ui_container(self) -> Observed<Self> {
        Observed::new(self)
    }

    fn ui_observe_as(self, facts: Facts) -> Observed<Self> {
        let element = match &facts.focus {
            Some(focus) => self.track_focus(focus),
            None => self,
        };
        Observed::with_facts(element, facts)
    }

    // The element inside already tracks the handle in `facts.focus`, such as a Button that was
    // given it: the wrapper reports that focus and adds no second focusable node for it.
    fn ui_report_as(self, facts: Facts) -> Observed<Self> {
        Observed::with_facts(self, facts)
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> UiObserveExt for E {}
