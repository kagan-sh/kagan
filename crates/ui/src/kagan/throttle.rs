use std::time::{Duration, Instant};

use gpui::{Context, Task};

pub(super) struct Throttle {
    interval: Duration,
    at: Option<Instant>,
    timer: Option<Task<()>>,
}

impl Throttle {
    pub(super) fn new(interval: Duration) -> Self {
        Self {
            interval,
            at: None,
            timer: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.at = None;
        self.timer = None;
    }

    pub(super) fn fire<T: 'static>(
        &mut self,
        slot: fn(&mut T) -> &mut Throttle,
        refresh: fn(&mut T, &mut Context<T>),
        cx: &mut Context<T>,
    ) -> bool {
        let now = cx.background_executor().now();
        if let Some(elapsed) = self
            .at
            .map(|at| now.saturating_duration_since(at))
            .filter(|elapsed| *elapsed < self.interval)
        {
            if self.timer.is_none() {
                let wait = self.interval.saturating_sub(elapsed);
                self.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    _ = this.update(cx, |this, cx| {
                        slot(this).timer = None;
                        refresh(this, cx);
                    });
                }));
            }
            return false;
        }
        self.timer = None;
        self.at = Some(now);
        true
    }
}
