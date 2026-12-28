use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::{Rc, Weak},
};

use gpui::{Bounds, Element, ElementId, FocusHandle, Hitbox, InteractiveElement, Pixels, Window};

use crate::ui_registry::{Facts, Observed, WindowKey, window_key};

type Observations = Rc<RefCell<VecDeque<LocalObservation>>>;
type ActiveFrame = Weak<RefCell<VecDeque<LocalObservation>>>;

#[derive(Clone)]
pub(crate) struct FrameBounds(Observations);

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

    pub(crate) fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn downgrade(&self) -> ActiveFrame {
        Rc::downgrade(&self.0)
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
    static ACTIVE_FRAMES: RefCell<HashMap<WindowKey, ActiveFrame>> = RefCell::new(HashMap::new());
}

pub(crate) struct FrameGuard {
    window: WindowKey,
    previous: Option<FrameBounds>,
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        ACTIVE_FRAMES.with(|slot| {
            let mut frames = slot.borrow_mut();
            match self.previous.take() {
                Some(previous) => {
                    frames.insert(self.window, previous.downgrade());
                }
                None => {
                    frames.remove(&self.window);
                }
            }
        });
    }
}

pub(crate) fn frame_guard(window: &Window, bounds: &FrameBounds) -> FrameGuard {
    let window = window_key(window);
    let previous = ACTIVE_FRAMES.with(|slot| {
        slot.borrow_mut()
            .insert(window, bounds.downgrade())
            .and_then(|previous| previous.upgrade())
            .map(FrameBounds)
    });
    FrameGuard { window, previous }
}

pub(crate) fn frame_anchor(window: &Window, bounds: &FrameBounds) {
    let window = window_key(window);
    ACTIVE_FRAMES.with(|slot| {
        slot.borrow_mut().insert(window, bounds.downgrade());
    });
}

pub(crate) fn active_frame(window: &Window) -> Option<FrameBounds> {
    let key = window_key(window);
    ACTIVE_FRAMES.with(|slot| {
        let mut frames = slot.borrow_mut();
        let upgraded = frames.get(&key).and_then(Weak::upgrade);
        if let Some(frame) = upgraded {
            Some(FrameBounds(frame))
        } else {
            frames.remove(&key);
            None
        }
    })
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
