use gpui::{BackGestureEvent, BackGesturePhase, TouchPhase};
use kg_domain::ThreadId;

pub const SWIPE_ACTION_WIDTH: f32 = 148.0;
const SWIPE_SNAP_THRESHOLD: f32 = 48.0;
pub const BACK_EDGE_WIDTH: f32 = 36.0;
const BACK_SCROLL_COMMIT_PX: f32 = 72.0;
const BACK_SCROLL_AUTO_COMMIT_PX: f32 = 128.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwipeActions {
    active_row: Option<ThreadId>,
    offset: f32,
}

impl SwipeActions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn open_row(&self) -> Option<&ThreadId> {
        (self.offset > 0.5)
            .then_some(self.active_row.as_ref())
            .flatten()
    }

    #[must_use]
    pub fn offset_for(&self, id: &ThreadId) -> f32 {
        if self.active_row.as_ref() == Some(id) {
            self.offset
        } else {
            0.0
        }
    }

    pub fn close(&mut self) -> bool {
        let had = self.active_row.is_some() || self.offset > 0.0;
        self.active_row = None;
        self.offset = 0.0;
        had
    }

    pub fn open(&mut self, id: ThreadId) {
        self.active_row = Some(id);
        self.offset = SWIPE_ACTION_WIDTH;
    }

    pub fn handle_horizontal_scroll(
        &mut self,
        id: &ThreadId,
        dx: f32,
        dy: f32,
        phase: TouchPhase,
    ) -> bool {
        let horizontal = dx.abs() > 0.0 && dx.abs() >= dy.abs() * 1.15;
        match phase {
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if self.active_row.as_ref() != Some(id) {
                    return false;
                }
                if self.offset >= SWIPE_SNAP_THRESHOLD {
                    self.offset = SWIPE_ACTION_WIDTH;
                } else {
                    self.active_row = None;
                    self.offset = 0.0;
                }
                true
            }
            TouchPhase::Started | TouchPhase::Moved => {
                if !horizontal {
                    return false;
                }
                if self.active_row.as_ref() != Some(id) {
                    if dx >= 0.0 {
                        return false;
                    }
                    self.active_row = Some(id.clone());
                    self.offset = 0.0;
                }
                let next = (self.offset - dx).clamp(0.0, SWIPE_ACTION_WIDTH);
                self.offset = next;
                if next <= 0.0 && dx > 0.0 {
                    self.active_row = None;
                }
                true
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackSwipeOutcome {
    Ignored,
    Claimed,
    Updated,
    Committed,
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BackSwipe {
    progress: Option<f32>,
    scroll_travel: Option<f32>,
}

impl BackSwipe {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    pub fn reset(&mut self) {
        self.progress = None;
        self.scroll_travel = None;
    }

    pub fn handle_back_gesture(
        &mut self,
        event: &BackGestureEvent,
        can_go_back: bool,
    ) -> BackSwipeOutcome {
        match event.phase {
            BackGesturePhase::Started => {
                if !can_go_back {
                    self.reset();
                    return BackSwipeOutcome::Ignored;
                }
                self.scroll_travel = None;
                self.progress = Some(0.0);
                BackSwipeOutcome::Claimed
            }
            BackGesturePhase::Progressed => {
                if self.progress.is_none() {
                    return BackSwipeOutcome::Ignored;
                }
                self.progress = Some(event.progress.clamp(0.0, 1.0));
                BackSwipeOutcome::Updated
            }
            BackGesturePhase::Committed => {
                self.reset();
                if can_go_back {
                    BackSwipeOutcome::Committed
                } else {
                    BackSwipeOutcome::Ignored
                }
            }
            BackGesturePhase::Cancelled => {
                if self.progress.is_none() {
                    return BackSwipeOutcome::Ignored;
                }
                self.reset();
                BackSwipeOutcome::Cancelled
            }
        }
    }

    pub fn handle_edge_scroll(
        &mut self,
        start_x: f32,
        dx: f32,
        dy: f32,
        phase: TouchPhase,
        can_go_back: bool,
    ) -> BackSwipeOutcome {
        if !can_go_back {
            self.scroll_travel = None;
            return BackSwipeOutcome::Ignored;
        }
        match phase {
            TouchPhase::Started => {
                if start_x <= BACK_EDGE_WIDTH && dx > 0.0 && dx >= dy.abs() * 1.25 {
                    self.scroll_travel = Some(dx);
                    self.progress = Some((dx / 240.0).clamp(0.0, 1.0));
                    BackSwipeOutcome::Claimed
                } else {
                    self.scroll_travel = None;
                    BackSwipeOutcome::Ignored
                }
            }
            TouchPhase::Moved => {
                let Some(travel) = self.scroll_travel.as_mut() else {
                    if start_x <= BACK_EDGE_WIDTH && dx > 0.0 && dx >= dy.abs() * 1.25 {
                        self.scroll_travel = Some(dx);
                        self.progress = Some((dx / 240.0).clamp(0.0, 1.0));
                        return BackSwipeOutcome::Claimed;
                    }
                    return BackSwipeOutcome::Ignored;
                };
                *travel = (*travel + dx).max(0.0);
                let total = *travel;
                if total >= BACK_SCROLL_AUTO_COMMIT_PX {
                    self.reset();
                    return BackSwipeOutcome::Committed;
                }
                self.progress = Some((total / 240.0).clamp(0.0, 1.0));
                BackSwipeOutcome::Updated
            }
            TouchPhase::Ended => {
                let Some(total) = self.scroll_travel.take() else {
                    return BackSwipeOutcome::Ignored;
                };
                self.progress = None;
                if total >= BACK_SCROLL_COMMIT_PX {
                    BackSwipeOutcome::Committed
                } else {
                    BackSwipeOutcome::Cancelled
                }
            }
            TouchPhase::Cancelled => {
                if self.scroll_travel.take().is_none() {
                    return BackSwipeOutcome::Ignored;
                }
                self.progress = None;
                BackSwipeOutcome::Cancelled
            }
        }
    }
}
