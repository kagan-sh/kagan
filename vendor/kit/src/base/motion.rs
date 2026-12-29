use std::time::Instant;
use std::{rc::Rc, time::Duration};

use gpui::{App, ElementId, SharedString, Window};

use crate::base::animation::{Lerp, ease_out_cubic};

pub trait Interpolate: Clone {
    fn interpolate(&self, target: &Self, progress: f32) -> Self;
}

impl<T: Lerp> Interpolate for T {
    fn interpolate(&self, target: &Self, progress: f32) -> Self {
        self.lerp(target, progress)
    }
}

#[derive(Clone)]
pub struct Transition {
    duration: Duration,
    easing: Rc<dyn Fn(f32) -> f32>,
}

impl Transition {
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            easing: Rc::new(ease_out_cubic),
        }
    }

    fn sample(&self, progress: f32) -> f32 {
        (self.easing)(progress)
    }

    fn progress(&self, elapsed: Duration, duration: Duration) -> (f32, MotionStatus) {
        if duration.is_zero() || elapsed >= duration {
            return (1.0, MotionStatus::Finished);
        }
        (
            elapsed.as_secs_f32() / duration.as_secs_f32(),
            MotionStatus::Running,
        )
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TransitionId(ElementId);

impl From<ElementId> for TransitionId {
    fn from(id: ElementId) -> Self {
        Self(id)
    }
}

impl From<&'static str> for TransitionId {
    fn from(id: &'static str) -> Self {
        Self(id.into())
    }
}

impl From<String> for TransitionId {
    fn from(id: String) -> Self {
        Self(id.into())
    }
}

impl From<SharedString> for TransitionId {
    fn from(id: SharedString) -> Self {
        Self(id.into())
    }
}

impl From<usize> for TransitionId {
    fn from(id: usize) -> Self {
        Self(id.into())
    }
}

impl From<i32> for TransitionId {
    fn from(id: i32) -> Self {
        Self(id.into())
    }
}

impl From<TransitionId> for ElementId {
    fn from(id: TransitionId) -> Self {
        ElementId::NamedChild(id.0.into(), "__base-transition-state".into())
    }
}

impl<I, C> From<(I, C)> for TransitionId
where
    I: Into<ElementId>,
    C: Into<SharedString>,
{
    fn from((id, channel): (I, C)) -> Self {
        Self(ElementId::NamedChild(id.into().into(), channel.into()))
    }
}

#[derive(Clone)]
struct ValueTransition<T> {
    from: T,
    reversing_adjusted_start: T,
    policy: Transition,
    target: T,
    started_at: Instant,
    reversing_factor: f32,
    duration: Duration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionStatus {
    Idle,
    Delayed,
    Running,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionValue<T> {
    pub value: T,
    pub status: MotionStatus,
}

pub fn transition<T>(
    id: impl Into<TransitionId>,
    target: T,
    policy: Transition,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: Interpolate + PartialEq + 'static,
{
    transition_with_status(id, target, policy, window, cx).value
}

pub fn transition_with_status<T>(
    id: impl Into<TransitionId>,
    target: T,
    policy: Transition,
    window: &mut Window,
    cx: &mut App,
) -> MotionValue<T>
where
    T: Interpolate + PartialEq + 'static,
{
    let id: ElementId = id.into().into();
    let now = cx.background_executor().now();
    let state = window.use_keyed_state(id, cx, |_, _| ValueTransition {
        from: target.clone(),
        reversing_adjusted_start: target.clone(),
        policy: policy.clone(),
        target: target.clone(),
        started_at: now,
        reversing_factor: 1.0,
        duration: policy.duration,
    });

    let snapshot = state.read(cx).clone();
    let reduced = cx.reduce_motion();
    let sampled = sample_transition(&snapshot, target, policy, now, reduced, |update| {
        state.update(cx, |state, _| update(state));
    });
    if matches!(
        sampled.status,
        MotionStatus::Delayed | MotionStatus::Running
    ) {
        window.request_animation_frame();
    }
    sampled
}

fn sample_transition<T>(
    snapshot: &ValueTransition<T>,
    target: T,
    policy: Transition,
    now: Instant,
    reduced_motion: bool,
    mut update: impl FnMut(&mut dyn FnMut(&mut ValueTransition<T>)),
) -> MotionValue<T>
where
    T: Interpolate + PartialEq + 'static,
{
    if reduced_motion || policy.duration.is_zero() {
        if snapshot.from != target || snapshot.target != target {
            update(&mut |state| {
                state.from = target.clone();
                state.reversing_adjusted_start = target.clone();
                state.policy = policy.clone();
                state.target = target.clone();
                state.started_at = now;
                state.reversing_factor = 1.0;
                state.duration = policy.duration;
            });
        }
        return MotionValue {
            value: target,
            status: MotionStatus::Finished,
        };
    }

    let elapsed = now.saturating_duration_since(snapshot.started_at);
    let (progress, status) = snapshot.policy.progress(elapsed, snapshot.duration);
    let sampled = snapshot
        .from
        .interpolate(&snapshot.target, snapshot.policy.sample(progress));

    let (value, status) = if snapshot.target != target {
        let reversing = matches!(status, MotionStatus::Running | MotionStatus::Delayed)
            && target == snapshot.reversing_adjusted_start;
        let reversing_factor = if reversing {
            (snapshot.policy.sample(progress) * snapshot.reversing_factor
                + (1.0 - snapshot.reversing_factor))
                .abs()
                .clamp(0.0, 1.0)
        } else {
            1.0
        };
        let duration = policy.duration.mul_f64(f64::from(reversing_factor));
        let active_policy = policy.clone();
        update(&mut |state| {
            state.reversing_adjusted_start = if reversing {
                snapshot.target.clone()
            } else {
                sampled.clone()
            };
            state.policy = active_policy.clone();
            state.from = sampled.clone();
            state.target = target.clone();
            state.started_at = now;
            state.reversing_factor = reversing_factor;
            state.duration = duration;
        });
        let (initial_progress, initial_status) = active_policy.progress(Duration::ZERO, duration);
        (
            sampled.interpolate(&target, active_policy.sample(initial_progress)),
            initial_status,
        )
    } else {
        (
            sampled,
            if snapshot.from == snapshot.target {
                MotionStatus::Idle
            } else {
                status
            },
        )
    };
    MotionValue { value, status }
}
