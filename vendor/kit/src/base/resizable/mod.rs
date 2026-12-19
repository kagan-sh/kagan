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

/// Create a [`ResizablePanelGroup`] with horizontal resizing
pub fn h_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    ResizablePanelGroup::new(id).axis(Axis::Horizontal)
}

/// Create a [`ResizablePanelGroup`] with vertical resizing
pub fn v_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    ResizablePanelGroup::new(id).axis(Axis::Vertical)
}

/// Create a [`ResizablePanel`].
pub fn resizable_panel() -> ResizablePanel {
    ResizablePanel::new()
}

/// State for a [`ResizablePanel`]
#[derive(Debug, Clone)]
pub struct ResizableState {
    /// The `axis` will sync to actual axis of the ResizablePanelGroup in use.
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
    /// Get the size of the panels.
    pub fn sizes(&self) -> &Vec<Pixels> {
        &self.sizes
    }

    /// Whether a resize handle is being dragged.
    ///
    /// Starting a drag does not notify, so read this while rendering during
    /// the drag rather than relying on a notification when it starts.
    pub fn is_resizing(&self) -> bool {
        self.resizing_panel_ix.is_some()
    }

    /// Programmatically resize the panel at `ix` to `size`, redistributing
    /// space among siblings using the same logic as a drag.
    ///
    /// The size change respects the visible panels' `size_range` and available space.
    /// Emits `ResizablePanelEvent::Resized` so subscribers (e.g. preference
    /// persistence) see the change just as if the user had dragged a handle.
    ///
    /// Hidden panels and out-of-range indices are ignored. The last visible
    /// panel resizes using the boundary with its previous visible sibling.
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
            // Last panel: drive its size by resizing the previous sibling so
            // the freed space lands here.
            let delta = self.sizes[ix] - size;
            let previous_size = self.sizes[previous];
            self.resize_panel_at_handle(previous, previous_size + delta, window, cx);
        }
        self.done_resizing(cx);
    }

    /// Insert a panel state at `ix`, or append it when no index is supplied.
    ///
    /// Existing panel sizes are redistributed so their total remains equal to
    /// the current container size.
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

        // We make sure that the size always sums up to the container size
        // by reducing the size of all other panels first.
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
            // We need to make sure the total size is in line with the container size.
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
                // Hidden panels keep their slot and preferred size but occupy no space.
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
            // While a panel was hidden its siblings filled its space, and a
            // container resize in the meantime may have stretched their
            // measured sizes. Bring every shown panel back to its preferred
            // size so the revealed one finds its share again instead of being
            // pushed out of view.
            for (panel, size) in self.panels.iter().zip(&mut self.sizes) {
                if let (false, Some(preferred)) = (panel.hidden, panel.size) {
                    *size = preferred;
                }
            }
            self.shrink_to_container();
        }
        if changed {
            self.resizing_panel_ix = None;
            // A drag's layout was for the panels that were hidden then.
            for panel in &mut self.panels {
                panel.dragged = None;
            }
            // Flex lays out the visible panels without replacing their preferred sizes.
            cx.notify();
        }
    }

    /// Scale the shown panels that are not fixed down until the group fits
    /// its container.
    ///
    /// Preferred sizes can add up to more than the container: a layout saved
    /// while a panel was hidden may have recorded its siblings' stretched
    /// sizes as their preference. Restoring them as they are pushes the
    /// revealed panel out of view, so they keep their proportions instead.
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

    /// Whether [`Self::update_panel_size`] with these arguments would change
    /// anything. A panel reports its bounds as it prepaints, every frame it
    /// is drawn; updating the state for the same bounds would mark it, and
    /// every view that reads it, changed on every frame.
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
        // `PANEL_MIN_SIZE` is the placeholder of a panel that has not been
        // laid out yet, but it is also a size a panel can legitimately have.
        // Only the former is a first measure to adopt: once the panel has
        // bounds, the same ones change nothing and must not mark the state
        // changed again on every frame.
        let first_measure = self.sizes.get(panel_ix).map(|size| size.as_f32())
            == Some(PANEL_MIN_SIZE.as_f32())
            && panel.bounds.size.along(self.axis).is_zero();
        first_measure
            || panel.bounds != bounds
            || panel.size_range != *size_range
            || panel.fixed != fixed
            // A panel alone in taking up the slack keeps its bounds when its
            // preferred size moves, and the next drag reads what it moves the
            // panel against the preferred size of the last measure.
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
        // The first measure gives a freshly created panel its size. It is
        // recognized by the placeholder in `sizes` and the absence of bounds:
        // `PANEL_MIN_SIZE` alone cannot tell it from a panel measured at the
        // minimum, whose preference must not be rewritten by its bounds.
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

    /// Remove the panel at `panel_ix` and redistribute the remaining space.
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

    /// Reset the panel at `panel_ix` while preserving its current size.
    pub fn reset_panel(&mut self, panel_ix: usize, cx: &mut Context<Self>) {
        let panel = &mut self.panels[panel_ix];
        *panel = ResizablePanelState {
            hidden: panel.hidden,
            size: if panel.hidden { panel.size } else { None },
            ..Default::default()
        };
        self.adjust_to_container_size(cx);
    }

    /// Remove all panel state.
    pub fn clear(&mut self) {
        self.panels.clear();
        self.sizes.clear();
        self.resizing_panel_ix = None;
    }

    #[inline]
    /// Return the measured size of the group along its resize axis.
    pub fn container_size(&self) -> Pixels {
        self.bounds.size.along(self.axis)
    }

    pub(crate) fn done_resizing(&mut self, cx: &mut Context<Self>) {
        self.resizing_panel_ix = None;
        cx.emit(ResizablePanelEvent::Resized);
    }

    /// Resize the panel at `ix` by treating `ix` as the drag-handle position
    /// between it and the next visible panel.
    ///
    /// This is the worker behind drag interactions and the public
    /// [`Self::resize_panel`] API.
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
        // Start from the recorded sizes, not the drawn ones: a panel the
        // container squeezed keeps the size it was given, and a drag elsewhere
        // must not write the squeezed width back as that panel's own size.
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
            // With a panel hidden, the shown panels stand in for its space, and
            // as in `adjust_to_container_size` their stretched size is not a
            // preference. Each one is laid out at its new size, and its
            // preference moves by what the drag moved it, so the hidden panel
            // finds its room again when it returns. What it moved is read
            // against the last layout and the preference that layout had,
            // which two moves before the next paint share. A drag into the
            // hidden panel's room stops the preference at the panel's minimum,
            // and leaves the hidden panel less room.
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
            // A fixed panel can shrink only if it borders the dragged handle.
            if panel.hidden || (panel.fixed && index != 0) {
                continue;
            }
            let amount = remaining.min((sizes[donor] - panel.size_range.start).max(px(0.)));
            sizes[donor] -= amount;
            sizes[receiver] += amount;
            remaining -= amount;
        }
    }

    /// Adjust panel sizes according to the container size.
    ///
    /// When the container size changes, the panels should take up the same percentage as they did before.
    fn adjust_to_container_size(&mut self, cx: &mut Context<Self>) {
        if self.container_size().is_zero() {
            return;
        }

        // A panel with no size preference is laid out by flex, and its entry
        // in `sizes` is a placeholder until something measures it. Rescaling
        // by a ratio computed from that placeholder drags the panels that
        // *do* have a preference along with it: a 200px sidebar beside one
        // flexible panel comes back 587px wide on the frame after the first,
        // which reads as the layout jumping once for no reason. Flex already
        // fits the container, so there is nothing here to adjust.
        if self
            .panels
            .iter()
            .any(|panel| !panel.hidden && panel.size.is_none())
        {
            return;
        }

        // Fixed panels keep their size; the other panels share what is left
        // in the same proportions as before. A container too small for the
        // fixed panels leaves every size alone, so the proportions survive
        // until it grows again.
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

        // With a panel hidden, the shown panels only stand in for its space
        // until it returns. Their stretched size is not a preference, and
        // recording it as one would leave no room for the hidden panel later.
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
    /// The preferred size the panel had when `bounds` were measured.
    measured_preference: Option<Pixels>,
    /// While a sibling is hidden, the preferred size a drag recorded and the
    /// size it gave the panel, stretch included. The panel is laid out at that
    /// size for as long as its preferred size is the one recorded.
    dragged: Option<(Pixels, Pixels)>,
    /// See [`ResizablePanel::fixed`].
    pub(crate) fixed: bool,
    hidden: bool,
}

impl ResizablePanelState {
    /// The size the panel is laid out from: its preferred size, or the size a
    /// drag gave it while a sibling is hidden.
    fn layout_size(&self) -> Option<Pixels> {
        match self.dragged {
            Some((preferred, size)) if self.size == Some(preferred) => Some(size),
            _ => self.size,
        }
    }
}
