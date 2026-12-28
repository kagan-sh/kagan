use std::ops::Range;

use gpui::{Along, Axis, Bounds, Context, ElementId, EventEmitter, IsZero, Pixels, Window, px};

mod panel;
mod resize_handle;
pub use panel::*;
pub use resize_handle::{
    HandleEdge, ResizeHandle, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState,
    resize_handle,
};

#[doc(hidden)]
pub const PANEL_MIN_SIZE: Pixels = px(100.);

pub fn h_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    ResizablePanelGroup::new(id).axis(Axis::Horizontal)
}

pub fn v_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    ResizablePanelGroup::new(id).axis(Axis::Vertical)
}

pub fn resizable_panel() -> ResizablePanel {
    ResizablePanel::new()
}

#[derive(Debug, Clone)]
pub struct ResizableState {
    axis: Axis,
    panels: Vec<ResizablePanelState>,
    sizes: Vec<Pixels>,
    resizing_panel_ix: Option<usize>,
    bounds: Bounds<Pixels>,
}

impl Default for ResizableState {
    fn default() -> Self {
        Self {
            axis: Axis::Horizontal,
            panels: vec![],
            sizes: vec![],
            resizing_panel_ix: None,
            bounds: Bounds::default(),
        }
    }
}

impl ResizableState {
    pub fn sizes(&self) -> &Vec<Pixels> {
        &self.sizes
    }

    pub fn is_resizing(&self) -> bool {
        self.resizing_panel_ix.is_some()
    }

    pub fn resize_panel(
        &mut self,
        ix: usize,
        size: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panels.get(ix).is_none_or(|panel| panel.hidden) {
            return;
        }
        if self.next_visible_panel(ix).is_some() {
            self.resize_panel_at_handle(ix, size, window, cx);
        } else if let Some(previous) = self.previous_visible_panel(ix) {
            let delta = self.sizes[ix] - size;
            let previous_size = self.sizes[previous];
            self.resize_panel_at_handle(previous, previous_size + delta, window, cx);
        }
        self.done_resizing(cx);
    }

    pub fn insert_panel(
        &mut self,
        size: Option<Pixels>,
        ix: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let panel_state = ResizablePanelState {
            size,
            ..Default::default()
        };

        let size = size.unwrap_or(PANEL_MIN_SIZE);

        let container_size = self.container_size().max(px(1.));
        let total_leftover_size = (container_size - size).max(px(1.));

        for (i, panel) in self.panels.iter_mut().enumerate() {
            if panel.hidden {
                continue;
            }
            let ratio = self.sizes[i] / container_size;
            self.sizes[i] = total_leftover_size * ratio;
            panel.size = Some(self.sizes[i]);
        }

        if let Some(ix) = ix {
            self.panels.insert(ix, panel_state);
            self.sizes.insert(ix, size);
        } else {
            self.panels.push(panel_state);
            self.sizes.push(size);
        };

        cx.notify();
    }

    pub(crate) fn sync_panels_count(
        &mut self,
        axis: Axis,
        panels_count: usize,
        cx: &mut Context<Self>,
    ) {
        let mut changed = self.axis != axis;
        self.axis = axis;

        if panels_count > self.panels.len() {
            let diff = panels_count - self.panels.len();
            self.panels
                .extend(vec![ResizablePanelState::default(); diff]);
            self.sizes.extend(vec![PANEL_MIN_SIZE; diff]);
            changed = true;
        }

        if panels_count < self.panels.len() {
            self.panels.truncate(panels_count);
            self.sizes.truncate(panels_count);
            changed = true;
        }

        if changed {
            self.adjust_to_container_size(cx);
        }
    }

    fn sync_panel_visibility(
        &mut self,
        visibility: impl Iterator<Item = bool>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        let mut revealed = false;
        for ((panel, size), visible) in self.panels.iter_mut().zip(&mut self.sizes).zip(visibility)
        {
            if panel.hidden == visible {
                panel.hidden = !visible;
                *size = if visible {
                    panel.size.unwrap_or(PANEL_MIN_SIZE)
                } else {
                    px(0.)
                };
                revealed |= visible;
                changed = true;
            }
        }
        if revealed {
            for (panel, size) in self.panels.iter().zip(&mut self.sizes) {
                if let (false, Some(preferred)) = (panel.hidden, panel.size) {
                    *size = preferred;
                }
            }
            self.shrink_to_container();
        }
        if changed {
            self.resizing_panel_ix = None;
            for panel in &mut self.panels {
                panel.dragged = None;
            }
            cx.notify();
        }
    }

    fn shrink_to_container(&mut self) {
        let container = self.container_size();
        if container <= px(0.) {
            return;
        }
        let sum = |fixed: bool| {
            self.panels
                .iter()
                .zip(&self.sizes)
                .filter(|(panel, _)| !panel.hidden && panel.fixed == fixed)
                .map(|(_, size)| size.as_f32())
                .sum::<f32>()
        };
        let (fixed_size, flexible) = (px(sum(true)), sum(false));
        let available = container - fixed_size;
        if !flexible.is_finite() || flexible <= 0. || available <= px(0.) {
            return;
        }
        let flexible_size = px(flexible);
        if flexible_size <= available {
            return;
        }

        let record_preference = !self.panels.iter().any(|panel| panel.hidden);
        for (panel, size) in self.panels.iter_mut().zip(&mut self.sizes) {
            if panel.hidden || panel.fixed {
                continue;
            }
            *size = available * (*size / flexible_size);
            if record_preference {
                panel.size = Some(*size);
            }
        }
    }

    fn previous_visible_panel(&self, ix: usize) -> Option<usize> {
        (0..ix).rfind(|&ix| !self.panels[ix].hidden)
    }

    fn next_visible_panel(&self, ix: usize) -> Option<usize> {
        (ix + 1..self.panels.len()).find(|&ix| !self.panels[ix].hidden)
    }

    pub(crate) fn panel_size_changes(
        &self,
        panel_ix: usize,
        bounds: Bounds<Pixels>,
        size_range: &Range<Pixels>,
        fixed: bool,
    ) -> bool {
        let Some(panel) = self.panels.get(panel_ix) else {
            return true;
        };
        let first_measure = self.sizes.get(panel_ix).map(|size| size.as_f32())
            == Some(PANEL_MIN_SIZE.as_f32())
            && panel.bounds.size.along(self.axis).is_zero();
        first_measure
            || panel.bounds != bounds
            || panel.size_range != *size_range
            || panel.fixed != fixed
            || panel.measured_preference != panel.size
    }

    pub(crate) fn update_panel_size(
        &mut self,
        panel_ix: usize,
        bounds: Bounds<Pixels>,
        size_range: Range<Pixels>,
        fixed: bool,
        cx: &mut Context<Self>,
    ) {
        self.panels[panel_ix].fixed = fixed;
        let size = bounds.size.along(self.axis);
        if self.sizes[panel_ix].as_f32() == PANEL_MIN_SIZE.as_f32()
            && self.panels[panel_ix].bounds.size.along(self.axis).is_zero()
        {
            self.sizes[panel_ix] = size;
            self.panels[panel_ix].size = Some(size);
        }
        self.panels[panel_ix].measured_preference = self.panels[panel_ix].size;
        self.panels[panel_ix].bounds = bounds;
        self.panels[panel_ix].size_range = size_range;
        cx.notify();
    }

    pub fn remove_panel(&mut self, panel_ix: usize, cx: &mut Context<Self>) {
        self.panels.remove(panel_ix);
        self.sizes.remove(panel_ix);
        if let Some(resizing_panel_ix) = self.resizing_panel_ix {
            if resizing_panel_ix > panel_ix {
                self.resizing_panel_ix = Some(resizing_panel_ix - 1);
            }
        }
        self.adjust_to_container_size(cx);
    }

    pub fn reset_panel(&mut self, panel_ix: usize, cx: &mut Context<Self>) {
        let panel = &mut self.panels[panel_ix];
        *panel = ResizablePanelState {
            hidden: panel.hidden,
            size: if panel.hidden { panel.size } else { None },
            ..Default::default()
        };
        self.adjust_to_container_size(cx);
    }

    pub fn clear(&mut self) {
        self.panels.clear();
        self.sizes.clear();
        self.resizing_panel_ix = None;
    }

    #[inline]
    pub fn container_size(&self) -> Pixels {
        self.bounds.size.along(self.axis)
    }

    pub(crate) fn done_resizing(&mut self, cx: &mut Context<Self>) {
        self.resizing_panel_ix = None;
        cx.emit(ResizablePanelEvent::Resized);
    }

    fn resize_panel_at_handle(
        &mut self,
        ix: usize,
        size: Pixels,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panels.get(ix).is_none_or(|panel| panel.hidden) {
            return;
        }
        let Some(next) = self.next_visible_panel(ix) else {
            return;
        };
        let mut sizes: Vec<_> = (0..self.panels.len())
            .map(|index| {
                if self.panels[index].hidden {
                    px(0.)
                } else {
                    self.sizes[index]
                }
            })
            .collect();
        let delta = size - sizes[ix];
        if delta > px(0.) {
            self.transfer_size(&mut sizes, ix, next..self.panels.len(), delta);
        } else if delta < px(0.) {
            self.transfer_size(&mut sizes, next, (0..=ix).rev(), -delta);
        }

        if sizes != self.sizes {
            let stand_in = self.panels.iter().any(|panel| panel.hidden);
            for (panel, &size) in self.panels.iter_mut().zip(&sizes) {
                if panel.hidden {
                    continue;
                }
                match (stand_in, panel.measured_preference) {
                    (true, Some(measured)) => {
                        let moved = size - panel.bounds.size.along(self.axis);
                        let preferred = (measured + moved).max(panel.size_range.start);
                        panel.size = Some(preferred);
                        panel.dragged = Some((preferred, size));
                    }
                    _ => panel.size = Some(size),
                }
            }
            self.sizes = sizes;
            cx.notify();
        }
    }

    fn transfer_size(
        &self,
        sizes: &mut [Pixels],
        receiver: usize,
        donors: impl Iterator<Item = usize>,
        delta: Pixels,
    ) {
        let capacity = (self.panels[receiver].size_range.end - sizes[receiver]).max(px(0.));
        let mut remaining = delta.min(capacity);
        for (index, donor) in donors.enumerate() {
            if remaining.is_zero() {
                break;
            }
            let panel = &self.panels[donor];
            if panel.hidden || (panel.fixed && index != 0) {
                continue;
            }
            let amount = remaining.min((sizes[donor] - panel.size_range.start).max(px(0.)));
            sizes[donor] -= amount;
            sizes[receiver] += amount;
            remaining -= amount;
        }
    }

    fn adjust_to_container_size(&mut self, cx: &mut Context<Self>) {
        if self.container_size().is_zero() {
            return;
        }

        if self
            .panels
            .iter()
            .any(|panel| !panel.hidden && panel.size.is_none())
        {
            return;
        }

        let sum = |fixed: bool| {
            self.panels
                .iter()
                .zip(&self.sizes)
                .filter(|(panel, _)| !panel.hidden && panel.fixed == fixed)
                .map(|(_, size)| size.as_f32())
                .sum::<f32>()
        };
        let (fixed_size, total) = (px(sum(true)), sum(false));
        if !total.is_finite() || total <= 0. {
            return;
        }
        let total_size = px(total);
        let available = self.container_size() - fixed_size;
        if available <= px(0.) {
            return;
        }

        let record_preference = !self.panels.iter().any(|panel| panel.hidden);
        for i in 0..self.panels.len() {
            if self.panels[i].hidden {
                continue;
            }
            if self.panels[i].fixed {
                if record_preference {
                    self.panels[i].size = Some(self.sizes[i]);
                }
                continue;
            }
            let size = self.sizes[i];
            let ratio = size / total_size;
            let new_size = available * ratio;

            self.sizes[i] = new_size;
            if record_preference {
                self.panels[i].size = Some(new_size);
            }
        }
        cx.notify();
    }
}

impl EventEmitter<ResizablePanelEvent> for ResizableState {}

#[derive(Debug, Clone, Default)]
pub(crate) struct ResizablePanelState {
    pub size: Option<Pixels>,
    pub size_range: Range<Pixels>,
    bounds: Bounds<Pixels>,
    measured_preference: Option<Pixels>,
    dragged: Option<(Pixels, Pixels)>,
    pub(crate) fixed: bool,
    hidden: bool,
}

impl ResizablePanelState {
    fn layout_size(&self) -> Option<Pixels> {
        match self.dragged {
            Some((preferred, size)) if self.size == Some(preferred) => Some(size),
            _ => self.size,
        }
    }
}
